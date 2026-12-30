use std::path::Path;
use std::time::SystemTime;

use stat_tracker::storage::{self, Snapshot};

use crate::cli::FixtureKind;
use crate::fixtures;
#[cfg(test)]
use crate::model::Game;

/// A game list read for the GUI.
#[derive(Debug, Clone)]
pub struct LoadedSnapshot {
    pub snapshot: Snapshot,
    /// Set when `live_snapshot.json` is present but could not be parsed.
    /// The string is the parser's error, for one warning in the log.
    /// `None` when the file is missing (first run) or valid.
    pub unreadable: Option<String>,
}

/// Read the daemon snapshot via the existing lib API.
///
/// A missing file is an empty list (first run). A file that does not parse
/// is an empty list with [`LoadedSnapshot::unreadable`] set: that is not a
/// healthy empty store. Games the player deleted are left out of a list
/// that did parse, so every tab and total skips them: a `DeleteSession`
/// still queued in `commands/` (the tracker may be stopped, and the GUI
/// never applies commands itself). The tracker removes the rows when it
/// applies the delete. A pending tombstone alone hides nothing (the store
/// keeps some for games it keeps); it only feeds the "next sync" line, as
/// does a queued delete. A queued Edit (from the edit form or a Set map or
/// Set hero pick) and a queued upload retry show the same way
/// ([`overlay_queued`]), so a reload brings back neither Needs a look nor
/// Upload rejected while they wait. Queued commands are not applied onto a
/// list that did not parse.
pub fn load_with_status(data_dir: &Path) -> LoadedSnapshot {
    match storage::read_snapshot(data_dir) {
        Ok(mut snap) => {
            apply_queued(data_dir, &mut snap);
            LoadedSnapshot {
                snapshot: snap,
                unreadable: None,
            }
        }
        Err(storage::SnapshotReadError::Missing) => {
            let mut snap = Snapshot::default();
            apply_queued(data_dir, &mut snap);
            LoadedSnapshot {
                snapshot: snap,
                unreadable: None,
            }
        }
        Err(storage::SnapshotReadError::Unreadable(error)) => LoadedSnapshot {
            snapshot: Snapshot::default(),
            unreadable: Some(error),
        },
    }
}

/// [`load_with_status`], dropping a parse error. Prefer
/// [`load_with_status`] when the caller can show that error.
pub fn load_snapshot(data_dir: &Path) -> Snapshot {
    load_with_status(data_dir).snapshot
}

/// Read the game list for a window start. The mtime is taken before the
/// read on a live dir, so a write that lands during the read is seen again
/// on the next poll instead of being stored as the new mtime of the old
/// bytes. A fixture writes its file first, then the mtime is taken.
pub fn open_games(
    data_dir: &Path,
    fixture: Option<crate::cli::FixtureKind>,
) -> (Option<SystemTime>, LoadedSnapshot) {
    if let Some(kind) = fixture {
        let loaded = match install_fixture(data_dir, kind) {
            Ok(snapshot) => LoadedSnapshot {
                snapshot,
                unreadable: None,
            },
            Err(e) => {
                tracing::warn!(error = %e, "fixture install failed");
                load_with_status(data_dir)
            }
        };
        return (snapshot_mtime(data_dir), loaded);
    }
    let mtime = snapshot_mtime(data_dir);
    (mtime, load_with_status(data_dir))
}

/// Commands this GUI queued. The tracker deletes the file when it applies
/// the command, which can be before the next `live_snapshot.json` write.
/// The overlay stays until that snapshot already shows the change.
static HELD_OVERLAY: std::sync::Mutex<Vec<(std::path::PathBuf, storage::StoreCommand)>> =
    std::sync::Mutex::new(Vec::new());

/// Remember `cmd` so a reload still shows it after the tracker removes the
/// command file and before the snapshot catches up.
pub fn hold_overlay(data_dir: &Path, cmd: storage::StoreCommand) {
    HELD_OVERLAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((data_dir.to_path_buf(), cmd));
}

fn held_overlay(data_dir: &Path) -> Vec<storage::StoreCommand> {
    HELD_OVERLAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(dir, _)| dir == data_dir)
        .map(|(_, cmd)| cmd.clone())
        .collect()
}

fn drop_reflected_overlay(data_dir: &Path, snap: &Snapshot) {
    HELD_OVERLAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(dir, cmd)| dir != data_dir || !overlay_reflected(snap, cmd));
}

fn overlay_reflected(snap: &Snapshot, cmd: &storage::StoreCommand) -> bool {
    match cmd {
        storage::StoreCommand::DeleteSession { session_id } => {
            snap.matches.iter().all(|m| m.session_id != *session_id)
                && snap.sessions.iter().all(|s| s.session_id != *session_id)
        }
        storage::StoreCommand::EditMatch { session_id, edit } => snap
            .matches
            .iter()
            .filter(|m| m.session_id == *session_id)
            .all(|m| edit_reflected(m, edit)),
        storage::StoreCommand::SetOutcome {
            session_id,
            outcome,
        } => snap
            .matches
            .iter()
            .filter(|m| m.session_id == *session_id)
            .all(|m| m.corrected_outcome.as_deref().unwrap_or(m.outcome.as_str()) == outcome),
        storage::StoreCommand::RetryUpload { session_id } => snap
            .matches
            .iter()
            .filter(|m| m.session_id == *session_id)
            .all(|m| m.upload_reject.is_none()),
        storage::StoreCommand::RetryRejectedUploads => {
            snap.matches.iter().all(|m| m.upload_reject.is_none())
        }
        storage::StoreCommand::ResolveSegment { .. } => true,
    }
}

fn edit_reflected(m: &storage::PersonalMatch, edit: &storage::MatchEdit) -> bool {
    edit.hero
        .as_ref()
        .is_none_or(|v| m.corrected_hero.as_ref() == Some(v))
        && edit
            .role
            .as_ref()
            .is_none_or(|v| m.corrected_role.as_ref() == Some(v))
        && edit
            .map_name
            .as_ref()
            .is_none_or(|v| m.corrected_map_name.as_ref() == Some(v))
        && edit
            .outcome
            .as_ref()
            .is_none_or(|v| m.corrected_outcome.as_ref() == Some(v))
        && edit.elims.is_none_or(|v| m.corrected_elims == Some(v))
        && edit.deaths.is_none_or(|v| m.corrected_deaths == Some(v))
        && edit.assists.is_none_or(|v| m.corrected_assists == Some(v))
        && edit.damage.is_none_or(|v| m.corrected_damage == Some(v))
        && edit.healing.is_none_or(|v| m.corrected_healing == Some(v))
        && edit
            .mitigation
            .is_none_or(|v| m.corrected_mitigation == Some(v))
}

fn apply_queued(data_dir: &Path, snap: &mut Snapshot) {
    // Drop holds the fresh file already shows, then overlay what is still
    // queued on disk and what this GUI is still waiting to see.
    drop_reflected_overlay(data_dir, snap);
    let mut cmds = queued_commands(data_dir);
    cmds.extend(held_overlay(data_dir));
    let queued: Vec<String> = cmds
        .iter()
        .filter_map(|c| match c {
            storage::StoreCommand::DeleteSession { session_id } => Some(session_id.clone()),
            _ => None,
        })
        .collect();
    for sid in &queued {
        if !snap.pending_deletes.contains(sid) {
            snap.pending_deletes.push(sid.clone());
        }
    }
    drop_sessions(snap, &queued);
    overlay_queued(snap, &cmds);
    crate::unsure_reads::apply(data_dir, snap);
}

/// Log `error` at WARN until the list reads again. `logged` is the message
/// already written. The same message on a later poll does not log. A
/// different error does.
pub fn log_unreadable_once(logged: &mut Option<String>, error: Option<&str>) {
    match error {
        Some(message) if logged.as_deref() != Some(message) => {
            tracing::warn!(error = %message, "could not read the game list");
            *logged = Some(message.to_string());
        }
        Some(_) => {}
        None => *logged = None,
    }
}

pub use stat_tracker::games::rows::{
    drop_sessions, overlay_queued, queued_commands, queued_deletes,
};

pub fn snapshot_mtime(data_dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(data_dir.join("live_snapshot.json"))
        .and_then(|m| m.modified())
        .ok()
}

/// Materialize a fixture through `live_snapshot.json` and `read_snapshot`.
/// Queued commands are cleared only in the kind's default fixture dir: a
/// `--data-dir` the user passed may be a live tree, and its queued edits,
/// results and deletes must stay.
pub fn install_fixture(data_dir: &Path, kind: FixtureKind) -> anyhow::Result<Snapshot> {
    install_fixture_in(data_dir, kind, clears_commands(data_dir, kind))
}

/// Whether a fixture run in `data_dir` clears `commands/`: only in the
/// kind's default fixture dir.
fn clears_commands(data_dir: &Path, kind: FixtureKind) -> bool {
    data_dir == crate::cli::default_fixture_dir(kind)
}

/// [`install_fixture`], with `clear_commands` deciding whether queued
/// commands go. Each kind reuses its default dir, so clearing it there
/// brings back a game deleted in an earlier run.
fn install_fixture_in(
    data_dir: &Path,
    kind: FixtureKind,
    clear_commands: bool,
) -> anyhow::Result<Snapshot> {
    std::fs::create_dir_all(data_dir)?;
    if clear_commands {
        let _ = std::fs::remove_dir_all(data_dir.join("commands"));
        HELD_OVERLAY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(dir, _)| dir != data_dir);
    }
    let snap = fixtures::snapshot(kind);
    let bytes = serde_json::to_vec_pretty(&snap)?;
    std::fs::write(data_dir.join("live_snapshot.json"), bytes)?;
    if let Some(json) = fixtures::seasons_json(kind) {
        std::fs::write(data_dir.join("seasons.json"), json)?;
    } else {
        let _ = std::fs::remove_file(data_dir.join("seasons.json"));
    }
    if kind == FixtureKind::Games {
        crate::fixtures_games::write_kits(data_dir)?;
    }
    Ok(load_snapshot(data_dir))
}

/// The game list every page shows (`stat_tracker::games::rows`, shared
/// with the tracker's page totals).
pub use stat_tracker::games::rows::games_from_snapshot;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::FixtureKind;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn a_truncated_file_is_an_error_not_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("live_snapshot.json"), br#"{"matches":["#).unwrap();
        let loaded = load_with_status(dir.path());
        let message = loaded.unreadable.expect("parse error kept");
        assert!(message.contains("could not parse"), "{message}");
        assert!(loaded.snapshot.matches.is_empty());
    }

    #[test]
    fn a_missing_file_is_the_normal_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load_with_status(dir.path());
        assert!(loaded.unreadable.is_none());
        assert!(loaded.snapshot.matches.is_empty());
        assert!(loaded.snapshot.sessions.is_empty());
    }

    #[test]
    fn a_valid_file_reads_its_games() {
        let dir = tempfile::tempdir().unwrap();
        let snap = install_fixture(dir.path(), FixtureKind::Sample).expect("install");
        assert!(!snap.matches.is_empty());
        let loaded = load_with_status(dir.path());
        assert!(loaded.unreadable.is_none());
        assert_eq!(loaded.snapshot.matches.len(), snap.matches.len());
    }

    #[test]
    fn the_same_parse_error_is_logged_once() {
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let subscriber = tracing_subscriber::registry().with(WarnCount(count.clone()));
        tracing::subscriber::with_default(subscriber, || {
            let mut logged = None;
            let same = "could not parse live_snapshot.json: eof";
            log_unreadable_once(&mut logged, Some(same));
            log_unreadable_once(&mut logged, Some(same));
            assert_eq!(logged.as_deref(), Some(same));
            log_unreadable_once(
                &mut logged,
                Some("could not read live_snapshot.json: denied"),
            );
            log_unreadable_once(&mut logged, None);
            assert!(logged.is_none());
            log_unreadable_once(&mut logged, Some(same));
        });
        assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 3);
    }

    struct WarnCount(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl<S> tracing_subscriber::Layer<S> for WarnCount
    where
        S: tracing::Subscriber,
    {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if *event.metadata().level() == tracing::Level::WARN {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    #[test]
    fn sample_fixture_roundtrips_through_read_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "sst-ui-snap-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let snap = install_fixture(&dir, FixtureKind::Sample).expect("install");
        assert_eq!(snap.matches.len(), 5);
        assert_eq!(snap.sessions.len(), 2);
        let games = games_from_snapshot(&snap);
        assert_eq!(games.len(), 5);
        assert_eq!(games[0].hero, "Junker Queen");
        assert_eq!(games[0].map_name, "King's Row");
        assert!(
            games[1].edited,
            "sample Ashe row carries an elims correction"
        );
        assert!(
            games[2].show_timeline(),
            "sample Ana row has two hero segments"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A delete made while the tracker is stopped stays queued; a GUI
    /// restart reads the old snapshot, and the game must not come back.
    #[test]
    fn a_game_deleted_while_the_tracker_is_stopped_stays_gone_on_reload() {
        let dir = std::env::temp_dir().join(format!(
            "sst-ui-del-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let snap = install_fixture(&dir, FixtureKind::Sample).expect("install");
        let sid = snap.matches[0].session_id.clone();
        let before = games_from_snapshot(&snap).len();
        crate::commands::delete_session(&dir, &sid).expect("queue");

        let reloaded = load_snapshot(&dir);
        let games = games_from_snapshot(&reloaded);
        assert_eq!(games.len(), before - 1);
        assert!(games.iter().all(|g| g.session_id != sid), "row gone");
        assert!(reloaded.sessions.iter().all(|s| s.session_id != sid));
        assert!(
            reloaded.pending_deletes.contains(&sid),
            "pending for the site"
        );
        assert!(
            crate::commands::queued(&dir).iter().any(|c| matches!(
                c,
                storage::StoreCommand::DeleteSession { session_id } if *session_id == sid
            )),
            "still queued for the tracker to apply and upload"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// After the tracker applies a delete it removes the command file. The
    /// game stays hidden until a snapshot written after that apply arrives.
    #[test]
    fn a_delete_stays_hidden_after_the_command_file_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let snap = install_fixture(dir.path(), FixtureKind::Sample).expect("install");
        let sid = snap.matches[0].session_id.clone();
        crate::commands::delete_session(dir.path(), &sid).expect("queue");
        for (path, _) in storage::read_commands(dir.path()) {
            storage::remove_command_file(&path);
        }
        assert!(storage::read_commands(dir.path()).is_empty());
        let reloaded = load_snapshot(dir.path());
        assert!(
            games_from_snapshot(&reloaded)
                .iter()
                .all(|g| g.session_id != sid),
            "the overlay stays after the command file is gone"
        );
        // A snapshot that already dropped the game releases the hold.
        let mut caught_up = snap;
        caught_up.matches.retain(|m| m.session_id != sid);
        caught_up.sessions.retain(|s| s.session_id != sid);
        std::fs::write(
            dir.path().join("live_snapshot.json"),
            serde_json::to_vec(&caught_up).unwrap(),
        )
        .unwrap();
        let after = load_snapshot(dir.path());
        assert!(
            games_from_snapshot(&after)
                .iter()
                .all(|g| g.session_id != sid)
        );
    }

    /// A map or hero pick and an upload retry made while the tracker has
    /// not applied them yet survive a reload: the held game keeps its
    /// picks (no Needs a look) and a retried game reads not rejected.
    #[test]
    fn queued_picks_and_retries_survive_a_reload() {
        use crate::fixtures_games::{HELD, REJECTED_2, UNDECIDED};
        let dir = tempfile::tempdir().unwrap();
        install_fixture(dir.path(), FixtureKind::Games).expect("install");
        let game = |snap: &Snapshot, sid: &str| -> Game {
            games_from_snapshot(snap)
                .into_iter()
                .find(|g| g.session_id == sid)
                .unwrap()
        };
        let before = load_snapshot(dir.path());
        assert!(game(&before, HELD).needs_review());
        assert!(game(&before, UNDECIDED).upload_reject.is_some());
        crate::commands::pick_map(dir.path(), HELD, "Busan").unwrap();
        crate::commands::pick_map(dir.path(), HELD, "Ilios").unwrap();
        crate::commands::pick_hero(dir.path(), HELD, "Mei").unwrap();
        crate::commands::retry_upload(dir.path(), UNDECIDED).unwrap();

        let reloaded = load_snapshot(dir.path());
        let held = game(&reloaded, HELD);
        assert_eq!(
            (held.map_name.as_str(), held.hero.as_str()),
            ("Ilios", "Mei")
        );
        assert!(!held.needs_review(), "no Needs a look");
        for f in ["map_name", "hero"] {
            assert!(held.edited_fields.iter().any(|e| e == f), "{f}");
        }
        assert_eq!(held.role, crate::model::Role::Damage);
        assert!(game(&reloaded, UNDECIDED).upload_reject.is_none());
        assert!(
            game(&reloaded, REJECTED_2).upload_reject.is_some(),
            "only the retried game"
        );

        crate::commands::retry_rejected_uploads(dir.path()).unwrap();
        let reloaded = load_snapshot(dir.path());
        assert!(game(&reloaded, REJECTED_2).upload_reject.is_none());
        assert_eq!(
            crate::commands::queued(dir.path()).len(),
            5,
            "all still queued"
        );
    }

    /// A pending tombstone alone is not a delete: the store keeps them
    /// for games it keeps, so the game still shows.
    #[test]
    fn a_kept_game_with_a_pending_tombstone_still_shows() {
        let dir = tempfile::tempdir().unwrap();
        let mut snap = install_fixture(dir.path(), FixtureKind::Sample).expect("install");
        let sid = snap.matches[0].session_id.clone();
        snap.pending_deletes = vec![sid.clone()];
        std::fs::write(
            dir.path().join("live_snapshot.json"),
            serde_json::to_vec(&snap).unwrap(),
        )
        .unwrap();
        let reloaded = load_snapshot(dir.path());
        assert!(
            games_from_snapshot(&reloaded)
                .iter()
                .any(|g| g.session_id == sid)
        );
        assert!(reloaded.sessions.iter().any(|s| s.session_id == sid));
        assert_eq!(reloaded.pending_deletes, vec![sid]);
    }

    /// Reading the queue to hide deletes leaves every file in place, even
    /// one it can't parse: removing those is the tracker's call.
    #[test]
    fn the_reload_only_reads_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let cmds = dir.path().join("commands");
        std::fs::create_dir_all(&cmds).unwrap();
        std::fs::write(cmds.join("cmd_1_1.json"), b"not json").unwrap();
        crate::commands::delete_session(dir.path(), "sess-x").unwrap();
        assert_eq!(queued_deletes(dir.path()), vec!["sess-x".to_string()]);
        let _ = load_snapshot(dir.path());
        assert!(cmds.join("cmd_1_1.json").exists());
        assert_eq!(std::fs::read_dir(&cmds).unwrap().count(), 2);
    }

    /// A run in the default fixture dir starts clean: a delete queued in an
    /// earlier run of the same kind doesn't hide the game.
    #[test]
    fn a_fixture_run_in_the_default_dir_starts_with_no_queued_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let snap = install_fixture_in(dir.path(), FixtureKind::Sample, true).expect("install");
        let sid = snap.matches[0].session_id.clone();
        crate::commands::delete_session(dir.path(), &sid).unwrap();
        let again = install_fixture_in(dir.path(), FixtureKind::Sample, true).expect("install");
        assert!(
            games_from_snapshot(&again)
                .iter()
                .any(|g| g.session_id == sid)
        );
        assert!(queued_deletes(dir.path()).is_empty());
    }

    /// A `--data-dir` the user passed may be a live tree: a fixture run
    /// there keeps every queued command, and the deleted game stays gone.
    #[test]
    fn a_fixture_run_in_a_given_data_dir_keeps_queued_commands() {
        let dir = tempfile::tempdir().unwrap();
        let snap = install_fixture(dir.path(), FixtureKind::Sample).expect("install");
        let sid = snap.matches[0].session_id.clone();
        crate::commands::delete_session(dir.path(), &sid).unwrap();
        let cmds = dir.path().join("commands");
        std::fs::write(cmds.join("cmd_1_1.json"), b"not json").unwrap();
        let again = install_fixture(dir.path(), FixtureKind::Sample).expect("install");
        assert!(
            games_from_snapshot(&again)
                .iter()
                .all(|g| g.session_id != sid)
        );
        assert_eq!(queued_deletes(dir.path()), vec![sid]);
        assert_eq!(std::fs::read_dir(&cmds).unwrap().count(), 2);
    }

    /// Only the kind's own default dir clears `commands/`; a `--data-dir`
    /// the user passed never does.
    #[test]
    fn only_the_default_fixture_dir_clears_commands() {
        let dir = tempfile::tempdir().unwrap();
        let games = crate::cli::default_fixture_dir(FixtureKind::Games);
        assert_eq!(
            crate::cli::Cli::parse_args(["--fixture", "games"]).data_dir,
            games
        );
        assert!(clears_commands(&games, FixtureKind::Games));
        assert!(!clears_commands(&games, FixtureKind::Sample));
        let given = crate::cli::Cli::parse_args([
            "--fixture",
            "games",
            "--data-dir",
            dir.path().to_str().unwrap(),
        ]);
        assert!(!clears_commands(&given.data_dir, FixtureKind::Games));
    }

    #[test]
    fn empty_fixture_is_empty_overview_data() {
        let dir = std::env::temp_dir().join(format!(
            "sst-ui-empty-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let snap = install_fixture(&dir, FixtureKind::Empty).expect("install");
        assert!(snap.matches.is_empty());
        assert!(games_from_snapshot(&snap).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejected_upload_keeps_the_server_message() {
        let mut snap = fixtures::snapshot(FixtureKind::Sample);
        snap.matches[0].upload_reject = Some("matches[0]: hero is not allowed".into());
        let games = games_from_snapshot(&snap);
        assert_eq!(
            games[0].upload_reject.as_deref(),
            Some("matches[0]: hero is not allowed")
        );
        assert_eq!(crate::model::UPLOAD_REJECTED_LABEL, "Upload rejected");
    }

    #[test]
    fn deathmatch_rows_are_left_out_of_history_and_totals() {
        let mut snap = fixtures::snapshot(FixtureKind::Sample);
        let tracked = games_from_snapshot(&snap).len();
        let mut dm = snap.matches[0].clone();
        dm.session_id = "dm-guillard".into();
        dm.map_name = "Château Guillard".into();
        dm.game_mode = "Deathmatch".into();
        dm.outcome = "victory".into();
        snap.matches.insert(0, dm);
        let games = games_from_snapshot(&snap);
        assert_eq!(games.len(), tracked);
        assert!(games.iter().all(|game| game.session_id != "dm-guillard"));
        let totals = crate::aggregate::aggregate(&games, None, None);
        assert_eq!(totals.record.games, tracked);
        assert!(
            totals
                .maps
                .iter()
                .all(|map| map.map_name != "Château Guillard")
        );

        let mut corrected = snap.matches[0].clone();
        corrected.session_id = "edited-to-dm".into();
        corrected.map_name = "Busan".into();
        corrected.game_mode = "Control".into();
        corrected.corrected_map_name = Some("Château Guillard".into());
        snap.matches.insert(0, corrected);
        let games = games_from_snapshot(&snap);
        assert!(games.iter().all(|game| game.session_id != "edited-to-dm"));
        assert_eq!(games.len(), tracked);
    }

    #[test]
    fn practice_range_is_left_out_of_history() {
        let mut snap = fixtures::snapshot(FixtureKind::Sample);
        let tracked = games_from_snapshot(&snap).len();
        let mut practice = snap.matches[0].clone();
        practice.session_id = "practice-range".into();
        practice.map_name = "Practice Range".into();
        practice.game_mode = "Practice".into();
        practice.outcome = "victory".into();
        snap.matches.insert(0, practice);
        let games = games_from_snapshot(&snap);
        assert_eq!(games.len(), tracked);
        assert!(games.iter().all(|game| game.session_id != "practice-range"));

        let mut assault = snap.matches[0].clone();
        assault.session_id = "hanamura".into();
        assault.map_name = "Hanamura".into();
        assault.game_mode = "Assault".into();
        snap.matches.insert(0, assault);
        let games = games_from_snapshot(&snap);
        assert_eq!(games.len(), tracked);
        assert!(games.iter().all(|game| game.session_id != "hanamura"));
    }

    /// Games captured in the same instant have no defined order in the
    /// store; order those by session id so only real order is compared.
    fn in_order(mut games: Vec<Game>) -> Vec<Game> {
        games.sort_by(|a, b| {
            b.played_at
                .cmp(&a.played_at)
                .then(a.session_id.cmp(&b.session_id))
                .then(a.elims.cmp(&b.elims))
        });
        games
    }

    /// The tracker's full store, as the old export wrote it: every row.
    async fn full_snapshot(store: &storage::LocalStore) -> Snapshot {
        Snapshot {
            matches: store.get_all_matches().await.unwrap(),
            sessions: store.get_all_sessions().await.unwrap(),
            pending_deletes: store.get_pending_tombstones().await.unwrap(),
        }
    }

    /// The daemon's compact `live_snapshot.json` (newest tracked row per
    /// game) shows exactly the games, in the same order, as the old full
    /// export did. Run on every fixture plus extra capture rows per game,
    /// a game whose newest row is untracked, and a deleted game.
    #[tokio::test]
    async fn the_compact_snapshot_shows_the_same_games_as_the_full_one() {
        for kind in [FixtureKind::Sample, FixtureKind::Games, FixtureKind::Full] {
            let dir = tempfile::tempdir().unwrap();
            let store = storage::LocalStore::open(dir.path()).await.unwrap();
            let fixture = fixtures::snapshot(kind);
            for (i, m) in fixture.matches.iter().enumerate() {
                let mut m = m.clone();
                store.insert_match(m.clone()).await.unwrap();
                // Two older captures of the same game with other numbers.
                if !m.session_id.is_empty() && i % 3 == 0 {
                    let newest: chrono::DateTime<chrono::Utc> = m.played_at.into();
                    for back in [60, 120] {
                        m.played_at = (newest - chrono::TimeDelta::seconds(back)).into();
                        m.elims += 1;
                        store.insert_match(m.clone()).await.unwrap();
                    }
                }
            }
            for s in &fixture.sessions {
                store.create_session(s).await.unwrap();
            }
            if let Some(first) = fixture.matches.iter().find(|m| !m.session_id.is_empty()) {
                // The newest row corrected to a deathmatch map: the GUI shows
                // the game's newest tracked row instead.
                let mut dm = first.clone();
                let at: chrono::DateTime<chrono::Utc> = first.played_at.into();
                dm.played_at = (at + chrono::TimeDelta::seconds(30)).into();
                dm.corrected_map_name = Some("Château Guillard".into());
                store.insert_match(dm).await.unwrap();
            }
            if let Some(last) = fixture
                .matches
                .iter()
                .rev()
                .find(|m| !m.session_id.is_empty())
            {
                store.delete_session(&last.session_id).await.unwrap();
            }

            let full = full_snapshot(&store).await;
            store.export_snapshot(dir.path()).await.unwrap();
            let compact = load_snapshot(dir.path());
            assert!(compact.matches.len() <= full.matches.len(), "{kind:?}");
            assert_eq!(
                format!("{:?}", in_order(games_from_snapshot(&compact))),
                format!("{:?}", in_order(games_from_snapshot(&full))),
                "{kind:?}"
            );
            assert_eq!(compact.pending_deletes, full.pending_deletes, "{kind:?}");
            assert_eq!(compact.sessions.len(), full.sessions.len(), "{kind:?}");
        }
    }

    /// The same parity on a copy of a real store. Ignored: needs
    /// `MEMFIX_PARITY_STORE` = a data dir holding `stats.surrealkv`
    /// (copied to a temp dir first; the given dir is never opened).
    #[tokio::test]
    #[ignore]
    async fn the_compact_snapshot_matches_on_a_real_store_copy() {
        let Some(src) = std::env::var_os("MEMFIX_PARITY_STORE") else {
            panic!("set MEMFIX_PARITY_STORE");
        };
        let dir = tempfile::tempdir().unwrap();
        let status = std::process::Command::new("cp")
            .arg("-a")
            .arg(std::path::Path::new(&src).join("stats.surrealkv"))
            .arg(dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let full = full_snapshot(&store).await;
        let t = std::time::Instant::now();
        store.export_snapshot(dir.path()).await.unwrap();
        let ms = t.elapsed().as_millis();
        let bytes = std::fs::metadata(dir.path().join("live_snapshot.json"))
            .unwrap()
            .len();
        let compact = load_snapshot(dir.path());
        let (old, new) = (
            in_order(games_from_snapshot(&full)),
            in_order(games_from_snapshot(&compact)),
        );
        println!(
            "rows {} -> {}, sessions {}, games {} -> {}, compact file {bytes} B, write {ms} ms",
            full.matches.len(),
            compact.matches.len(),
            compact.sessions.len(),
            old.len(),
            new.len()
        );
        assert_eq!(format!("{new:?}"), format!("{old:?}"));
    }
}
