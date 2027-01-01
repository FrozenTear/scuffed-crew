//! The sleep check of the run loop ([`reset_if_suspended`]).

use crate::*;

/// How long the machine slept since the last check of the run loop, when it
/// did: wall time went on and monotonic time did not.
pub(crate) fn slept_since_check(st: &SessionState) -> Option<std::time::Duration> {
    let mono = st.suspend_probe.0.elapsed();
    let wall = (Utc::now() - st.suspend_probe.1).to_std().unwrap_or(mono);
    (wall > mono + SUSPEND_RESET_GAP).then(|| wall - mono)
}

/// Reset the session windows when the machine slept since the last check
/// (m4). After a sleep, every `Instant`-based window believes no time
/// passed. So resume is treated like a daemon restart: the volatile windows
/// are dropped, and the active game is re-admitted only through the
/// wall-clock recovery bound. The skeleton on disk was saved with correct
/// wall times before the sleep. A skeleton past that bound is dropped:
/// decided rows upload, unknown rows of that session are held locally.
///
/// The Tab, capture report, poll and command tick arms of the run loop call
/// this before they can save the game. A save before the check would put
/// "now" on the old game's times, and the old game would then look recent.
/// A shutdown has its own check ([`slept_since_check`]). Returns whether the
/// windows were reset.
pub(crate) async fn reset_if_suspended(
    st: &mut SessionState,
    data_dir: &std::path::Path,
    sync_task: &mut Option<tokio::task::JoinHandle<()>>,
    backoff: &Arc<std::sync::Mutex<sync::SyncBackoff>>,
    store: &storage::LocalStore,
    client: Option<&sync::SyncClient>,
) -> bool {
    let slept = slept_since_check(st);
    if let Some(gap) = slept {
        tracing::info!(
            target: "scuffed_stat_tracker",
            gap_secs = gap.as_secs(),
            "suspend/clock-jump detected: resetting session windows"
        );
        // Schedule the upload, including a stale skeleton, then re-admit
        // through `startup_session`, so the debounce comes back from
        // `opened_at`. HTTP does not run here.
        let restored = begin_daemon_session(data_dir, sync_task, backoff, store, client).await;
        adopt_startup_session(st, restored);
    }
    st.suspend_probe = (Instant::now(), Utc::now());
    slept.is_some()
}

#[cfg(test)]
#[path = "tests_suspend.rs"]
mod tests;
