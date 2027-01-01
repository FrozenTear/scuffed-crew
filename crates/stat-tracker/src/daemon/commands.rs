//! The command tick: apply the store commands the app queued, and try a
//! failed one again.

use crate::*;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The wait before a failed command is tried again. It doubles with every
/// failure, up to [`RETRY_MAX`], so a full disk does not cost a write and a
/// log line on every 3 s tick.
const RETRY_FIRST: Duration = Duration::from_secs(3);
const RETRY_MAX: Duration = Duration::from_secs(5 * 60);

struct Retry {
    failures: u32,
    not_before: Instant,
}

/// The failed commands still in the queue, by file. Memory only: a restart
/// tries them at once.
static RETRIES: std::sync::Mutex<BTreeMap<PathBuf, Retry>> = std::sync::Mutex::new(BTreeMap::new());

fn retries() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Retry>> {
    RETRIES.lock().unwrap_or_else(|e| e.into_inner())
}

/// This command failed not long ago and its wait is not over.
pub(crate) fn command_waits(file: &Path, now: Instant) -> bool {
    retries().get(file).is_some_and(|r| now < r.not_before)
}

/// Record a failure at `now`. Returns the wait before the next try.
pub(crate) fn note_command_failure(file: &Path, now: Instant) -> Duration {
    let mut retries = retries();
    let retry = retries.entry(file.to_path_buf()).or_insert(Retry {
        failures: 0,
        not_before: now,
    });
    let wait = RETRY_FIRST
        .saturating_mul(1 << retry.failures.min(16))
        .min(RETRY_MAX);
    retry.failures += 1;
    retry.not_before = now + wait;
    wait
}

/// The command is done with (applied or refused): drop its file.
fn finish_command(file: &Path, cmd: &storage::StoreCommand) {
    storage::remove_command_file(file, cmd);
    retries().remove(file);
}

/// Forget the waits of the commands queued in `data_dir`, as a restart does.
#[cfg(test)]
pub(crate) fn forget_command_waits(data_dir: &Path) {
    retries().retain(|file, _| !file.starts_with(data_dir));
}

/// One command tick of the GUI queue. A SetOutcome or a delete schedules
/// an upload on this same tick, so a deleted game leaves the site right
/// away instead of at the next Tab sync or daemon restart (O3). An edit
/// does not; the idle sync tick picks it up.
///
/// A command whose write failed keeps its file and is tried again, with a
/// growing wait ([`RETRY_FIRST`]). Until it lands, the later commands of the
/// same game wait behind it: applied first, the newer edit would lose to the
/// older one. A delete does not wait, and leaves the older ones nothing to
/// change.
pub(crate) async fn apply_queued_commands(
    st: &mut SessionState,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
    sync_task: &mut Option<tokio::task::JoinHandle<()>>,
    sync_backoff: &Arc<std::sync::Mutex<sync::SyncBackoff>>,
    sync_client: Option<&sync::SyncClient>,
) {
    let cmds = storage::read_commands(data_dir);
    let mut held: HashSet<&str> = HashSet::new();
    let mut finished = false;
    for (cmd_file, cmd) in &cmds {
        let game = cmd.session_id();
        let behind = game.is_some_and(|sid| held.contains(sid))
            && !matches!(cmd, storage::StoreCommand::DeleteSession { .. });
        if behind || command_waits(cmd_file, Instant::now()) {
            held.extend(game);
            continue;
        }
        tracing::info!(target: "scuffed_stat_tracker", ?cmd, "applying GUI command");
        match store.apply_command(cmd).await {
            Ok(()) => {
                note_applied_command(st, data_dir, cmd);
                finish_command(cmd_file, cmd);
                finished = true;
                if matches!(
                    cmd,
                    storage::StoreCommand::SetOutcome { .. }
                        | storage::StoreCommand::DeleteSession { .. }
                        | storage::StoreCommand::RetryUpload { .. }
                        | storage::StoreCommand::RetryRejectedUploads
                ) {
                    schedule_store_sync(
                        sync_task,
                        sync_backoff,
                        store,
                        sync_client,
                        data_dir,
                        None,
                    );
                }
            }
            Err(e) if e.downcast_ref::<storage::Refused>().is_some() => {
                tracing::warn!(target: "scuffed_stat_tracker", error = %e, "GUI command refused; dropped");
                finish_command(cmd_file, cmd);
                finished = true;
            }
            Err(e) => {
                let wait = note_command_failure(cmd_file, Instant::now());
                held.extend(game);
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    error = %e,
                    retry_in_secs = wait.as_secs(),
                    "GUI command failed; will retry"
                );
            }
        }
    }
    if finished {
        daemon::snapshot_writer::after_gui_commands(store, data_dir).await;
    } else {
        flush_snapshot_if_due(store, data_dir).await;
    }
}

/// The open game and the report kit follow a command only once the store has
/// it, so a failed one changes nothing.
fn note_applied_command(
    st: &mut SessionState,
    data_dir: &std::path::Path,
    cmd: &storage::StoreCommand,
) {
    let mut member_outcome = |session_id: &str, outcome: &str| {
        if let Some(g) = st.active_game.as_mut()
            && g.session_id == session_id
        {
            g.record_member_outcome(outcome.parse().unwrap_or(detect::MatchOutcome::Unknown));
            persist_active_game(data_dir, Some(g));
        }
    };
    match cmd {
        storage::StoreCommand::SetOutcome {
            session_id,
            outcome,
        } => member_outcome(session_id, outcome),
        storage::StoreCommand::EditMatch { session_id, edit } => {
            if let Some(outcome) = &edit.outcome {
                member_outcome(session_id, outcome);
            }
            let tab_running = st.tab_press.is_some();
            if let Some(g) = st.active_game.as_mut()
                && g.session_id == *session_id
            {
                follow_member_stats(g, edit, tab_running);
                persist_active_game(data_dir, Some(g));
            }
        }
        storage::StoreCommand::DeleteSession { session_id } => {
            // A deleted game's report kit goes too (QC1-6).
            stat_tracker::report::kit::remove(
                data_dir,
                session_id,
                stat_tracker::report::kit::KitRemoval::GameDeleted,
            );
            if st
                .active_game
                .as_ref()
                .is_some_and(|g| g.session_id == *session_id)
            {
                st.active_game = None;
                persist_active_game(data_dir, None);
            }
        }
        storage::StoreCommand::ResolveSegment { .. }
        | storage::StoreCommand::RetryUpload { .. }
        | storage::StoreCommand::RetryRejectedUploads => {}
    }
}
