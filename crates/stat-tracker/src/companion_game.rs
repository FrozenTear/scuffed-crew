//! Per-game Companion memory for Map vote and Bans and picks.
//!
//! The live `companion_stage` is only current while that screen is up.
//! Manual paging later in the same game still needs the vote names and
//! the locked map. This file keeps those for the current Overwatch
//! process. Auto page switching does not read it.
//!
//! The daemon writes the file. The Companion reads it. A GUI restart or
//! a daemon restart during the same game leaves the file in place.
//! Anything that cannot be tied to the current game is ignored.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::detect::GamePhase;
use crate::game_running::{find_named_process, process_still};

const OW_CACHE_TTL: Duration = Duration::from_secs(5);

struct OwCache {
    names: Vec<String>,
    pid: u32,
    ticks: Option<u64>,
    checked_at: Instant,
}

static OW_CACHE: Mutex<Option<OwCache>> = Mutex::new(None);
static WRITE_FAILED: AtomicBool = AtomicBool::new(false);

/// File name under the data dir.
pub const FILE_NAME: &str = "companion_game.json";

/// How long remembered maps may last when they have no session yet.
/// A live unfinished session keeps the maps for the whole game.
pub const MEMORY_SECS: i64 = 1800;

/// Vote names and locked map for one Overwatch process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionGame {
    pub ow_pid: u32,
    pub ow_start_ticks: Option<u64>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub vote_maps: Vec<String>,
    #[serde(default)]
    pub locked_map: Option<String>,
    pub updated_at: i64,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

/// Load the file, or `None` when it is missing or unreadable.
pub fn load(data_dir: &Path) -> Option<CompanionGame> {
    let bytes = std::fs::read(path(data_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save(data_dir: &Path, game: &CompanionGame) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let bytes = serde_json::to_vec_pretty(game)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = data_dir.join(format!("{FILE_NAME}.tmp"));
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path(data_dir)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    crate::fs_mode::tighten_private_file(&path(data_dir));
    Ok(())
}

/// Delete the remembered game. Missing file is fine.
pub fn clear(data_dir: &Path) {
    let _ = std::fs::remove_file(path(data_dir));
}

fn known_map(raw: &str) -> Option<String> {
    let name = crate::parse::canonical_map(raw.trim())?;
    crate::parse::map_is_known(&name).then_some(name)
}

fn three_vote_maps(maps: &[String]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for raw in maps {
        let name = known_map(raw)?;
        if names.iter().any(|n| n == &name) {
            return None;
        }
        names.push(name);
    }
    (names.len() == 3).then_some(names)
}

fn one_locked_map(raw: Option<&str>) -> Option<String> {
    known_map(raw?)
}

struct ActiveGameRead {
    session_id: String,
    decided: bool,
}

fn active_game_now(data_dir: &Path) -> Option<ActiveGameRead> {
    let bytes = std::fs::read(data_dir.join("active_game.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let id = v.get("session_id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let outcome = v.get("outcome").and_then(|o| o.as_str()).unwrap_or("");
    Some(ActiveGameRead {
        session_id: id.to_string(),
        decided: crate::model::MatchOutcome::parse_lenient(outcome).is_decided(),
    })
}

fn session_id_now(data_dir: &Path) -> Option<String> {
    active_game_now(data_dir)
        .filter(|g| !g.decided)
        .map(|g| g.session_id)
}

/// True when `daemon.pid` names a live tracker with the recorded start
/// ticks. A leftover pid file for a dead daemon is not live. This does
/// not delete the pid file.
pub fn daemon_alive(data_dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(data_dir.join("daemon.pid")) else {
        return false;
    };
    let Some(rec) = crate::proc_id::parse_pid_record(&text) else {
        return false;
    };
    crate::proc_id::pid_is_live_tracker_started(rec.pid, rec.start_ticks)
}

fn status_says_match_end(data_dir: &Path) -> bool {
    let Some(status) = crate::ocr_status::read_status(data_dir) else {
        return false;
    };
    status
        .companion_stage
        .is_some_and(|stage| stage.kind == crate::companion_stage::StageKind::MatchEnd)
}

fn game_over(data_dir: &Path, stored_session: Option<&str>) -> bool {
    if status_says_match_end(data_dir) {
        return true;
    }
    match active_game_now(data_dir) {
        Some(game) if game.decided => true,
        Some(game) => stored_session.is_some_and(|stored| stored != game.session_id),
        // A stored session whose active_game.json is gone is a sealed or
        // dropped game. Memory with no session yet is still pre-Tab.
        None => stored_session.is_some(),
    }
}

fn memory_fresh(game: &CompanionGame, data_dir: &Path, now: i64) -> bool {
    writer_fresh(game, session_id_now(data_dir).as_deref(), now)
}

fn writer_fresh(game: &CompanionGame, live_session: Option<&str>, now: i64) -> bool {
    if game.updated_at > now + 2 {
        return false;
    }
    // A live unfinished session keeps the maps for the whole game.
    if let (Some(stored), Some(live)) = (game.session_id.as_deref(), live_session)
        && stored == live
    {
        return true;
    }
    now.saturating_sub(game.updated_at) <= MEMORY_SECS
}

/// Remembered maps for this tick, or `None` when they cannot be tied to
/// the current Overwatch process.
pub fn current(data_dir: &Path, now: i64) -> Option<CompanionGame> {
    current_tied_to_game(data_dir, now, true)
}

fn current_tied_to_game(
    data_dir: &Path,
    now: i64,
    require_live_daemon: bool,
) -> Option<CompanionGame> {
    let game = load(data_dir)?;
    if !memory_fresh(&game, data_dir, now) {
        return None;
    }
    // ow_pid 0 means the process gate was off: identity is the session.
    if game.ow_pid != 0 && !process_still(game.ow_pid, game.ow_start_ticks) {
        return None;
    }
    // The Companion reader requires a live tracker. Daemon start cannot:
    // `pid_is_live_tracker_started` rejects the caller's own pid, and
    // `reconcile_on_start` runs in that daemon right after it writes
    // `daemon.pid`.
    if require_live_daemon && !daemon_alive(data_dir) {
        return None;
    }
    if game_over(data_dir, game.session_id.as_deref()) {
        return None;
    }
    Some(game)
}

/// Three remembered vote names, when they belong to the current game.
pub fn vote_maps(data_dir: &Path, now: i64) -> Option<Vec<String>> {
    let game = current(data_dir, now)?;
    three_vote_maps(&game.vote_maps)
}

/// Remembered locked map, when it belongs to the current game.
pub fn locked_map(data_dir: &Path, now: i64) -> Option<String> {
    let game = current(data_dir, now)?;
    one_locked_map(game.locked_map.as_deref())
}

fn live_process(names: &[String]) -> Option<(u32, Option<u64>)> {
    if names.is_empty() {
        return Some((0, None));
    }
    let mut cache = OW_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(held) = cache.as_ref()
        && held.names == names
        && process_still(held.pid, held.ticks)
        && held.checked_at.elapsed() < OW_CACHE_TTL
    {
        return Some((held.pid, held.ticks));
    }
    let (pid, ticks) = find_named_process(names)?;
    ticks?;
    *cache = Some(OwCache {
        names: names.to_vec(),
        pid,
        ticks,
        checked_at: Instant::now(),
    });
    Some((pid, ticks))
}

fn same_content(a: &CompanionGame, b: &CompanionGame) -> bool {
    a.ow_pid == b.ow_pid
        && a.ow_start_ticks == b.ow_start_ticks
        && a.session_id == b.session_id
        && a.vote_maps == b.vote_maps
        && a.locked_map == b.locked_map
}

/// Drop memory that is not this Overwatch process, then keep the file
/// when the same process is still running. Called at daemon start.
pub fn reconcile_on_start(data_dir: &Path, now: i64) {
    if current_tied_to_game(data_dir, now, false).is_none() {
        clear(data_dir);
    }
}

/// Fold this poll tick into the remembered game.
pub fn note_tick(
    data_dir: &Path,
    phase: &GamePhase,
    ended: bool,
    locked_map: Option<&str>,
    names: &[String],
    session: Option<(&str, bool)>,
    now: i64,
) {
    let Some((ow_pid, ow_start_ticks)) = live_process(names) else {
        clear(data_dir);
        return;
    };
    if ended || session.is_some_and(|(_, decided)| decided) {
        clear(data_dir);
        return;
    }
    let session_id = session.map(|(id, _)| id.to_string());
    if session_id.is_none()
        && load(data_dir)
            .as_ref()
            .is_some_and(|old| old.session_id.is_some())
    {
        clear(data_dir);
        return;
    }
    let mut game = match load(data_dir) {
        Some(old)
            if old.ow_pid == ow_pid
                && old.ow_start_ticks == ow_start_ticks
                && writer_fresh(&old, session_id.as_deref(), now) =>
        {
            if let (Some(stored), Some(live)) = (old.session_id.as_deref(), session_id.as_deref())
                && stored != live
            {
                CompanionGame {
                    ow_pid,
                    ow_start_ticks,
                    session_id: session_id.clone(),
                    vote_maps: Vec::new(),
                    locked_map: None,
                    updated_at: now,
                }
            } else {
                old
            }
        }
        _ => CompanionGame {
            ow_pid,
            ow_start_ticks,
            session_id: session_id.clone(),
            vote_maps: Vec::new(),
            locked_map: None,
            updated_at: now,
        },
    };
    if game.session_id.is_none() {
        game.session_id = session_id;
    }
    match phase {
        GamePhase::MapVote { maps } => {
            if game.locked_map.is_some() {
                game.vote_maps.clear();
                game.locked_map = None;
            }
            if let Some(vote) = three_vote_maps(maps) {
                if !game.vote_maps.is_empty() && game.vote_maps != vote && game.locked_map.is_none()
                {
                    game.locked_map = None;
                }
                game.vote_maps = vote;
                game.updated_at = now;
            }
        }
        GamePhase::PreferredHero | GamePhase::HeroBan | GamePhase::HeroSelect => {
            if let Some(map) = one_locked_map(locked_map) {
                if game.locked_map.as_deref().is_some_and(|held| held != map) {
                    game.vote_maps.clear();
                }
                game.locked_map = Some(map);
                game.updated_at = now;
            }
        }
        GamePhase::InGame | GamePhase::Unknown => {}
    }
    if game.vote_maps.is_empty() && game.locked_map.is_none() {
        if load(data_dir).is_some() {
            clear(data_dir);
        }
        return;
    }
    if load(data_dir)
        .as_ref()
        .is_some_and(|old| same_content(old, &game))
    {
        return;
    }
    if let Err(e) = save(data_dir, &game) {
        if !WRITE_FAILED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                error = %e,
                "could not write companion_game.json"
            );
        }
    } else {
        WRITE_FAILED.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::GamePhase;

    fn self_names() -> Vec<String> {
        let comm = std::fs::read_to_string("/proc/self/comm").unwrap();
        vec![comm.trim().to_string()]
    }

    fn now() -> i64 {
        chrono::Utc::now().timestamp()
    }

    fn tracker_standin() -> PathBuf {
        use std::sync::OnceLock;
        static BIN: OnceLock<PathBuf> = OnceLock::new();
        BIN.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!(
                "scuffed-stat-tracker-standin-{}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("standin.c");
            let bin = dir.join("scuffed-stat-tracker");
            std::fs::write(
                &src,
                "#include <unistd.h>\nint main(void){for(;;)pause();}\n",
            )
            .unwrap();
            let status = std::process::Command::new("cc")
                .args(["-O2", "-o"])
                .arg(&bin)
                .arg(&src)
                .status()
                .expect("cc");
            assert!(status.success(), "stand-in compile failed");
            bin
        })
        .clone()
    }

    struct LiveDaemon {
        child: std::process::Child,
    }

    impl Drop for LiveDaemon {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn write_live_daemon(dir: &Path) -> LiveDaemon {
        let mut child = std::process::Command::new(tracker_standin())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(
            child.try_wait().unwrap().is_none(),
            "stand-in tracker exited immediately"
        );
        let pid = child.id();
        let ticks = crate::proc_id::proc_start_ticks(pid).expect("start ticks");
        std::fs::write(dir.join("daemon.pid"), format!("{pid}\n{ticks}\n")).unwrap();
        assert!(daemon_alive(dir), "stand-in tracker must count as live");
        LiveDaemon { child }
    }

    fn tick(
        dir: &Path,
        phase: &GamePhase,
        ended: bool,
        locked: Option<&str>,
        names: &[String],
        session: Option<(&str, bool)>,
        now: i64,
    ) {
        note_tick(dir, phase, ended, locked, names, session, now);
    }

    #[test]
    fn vote_and_lock_survive_a_later_unknown_tick() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::MapVote {
                maps: vec!["Havana".into(), "Busan".into(), "Rialto".into()],
            },
            false,
            None,
            &names,
            None,
            t,
        );
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Circuit Royal"),
            &names,
            None,
            t + 5,
        );
        tick(
            dir.path(),
            &GamePhase::Unknown,
            false,
            None,
            &names,
            None,
            t + 20,
        );
        assert_eq!(
            vote_maps(dir.path(), t + 20).as_deref(),
            Some(["Havana".into(), "Busan".into(), "Rialto".into()].as_slice())
        );
        assert_eq!(
            locked_map(dir.path(), t + 20).as_deref(),
            Some("Circuit Royal")
        );
    }

    #[test]
    fn match_end_clears_the_remembered_game() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Ilios"),
            &names,
            None,
            t,
        );
        tick(
            dir.path(),
            &GamePhase::Unknown,
            true,
            None,
            &names,
            None,
            t + 1,
        );
        assert_eq!(locked_map(dir.path(), t + 1), None);
        assert!(!path(dir.path()).exists());
    }

    #[test]
    fn a_new_vote_after_a_lock_starts_a_new_game() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::MapVote {
                maps: vec!["Havana".into(), "Busan".into(), "Rialto".into()],
            },
            false,
            None,
            &names,
            None,
            t,
        );
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            None,
            t + 2,
        );
        tick(
            dir.path(),
            &GamePhase::MapVote {
                maps: vec!["Ilios".into(), "Oasis".into(), "Busan".into()],
            },
            false,
            None,
            &names,
            None,
            t + 40,
        );
        assert_eq!(
            vote_maps(dir.path(), t + 40).as_deref(),
            Some(["Ilios".into(), "Oasis".into(), "Busan".into()].as_slice())
        );
        assert_eq!(locked_map(dir.path(), t + 40), None);
    }

    #[test]
    fn a_different_locked_map_replaces_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            None,
            t,
        );
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Ilios"),
            &names,
            None,
            t + 3,
        );
        assert_eq!(locked_map(dir.path(), t + 3).as_deref(), Some("Ilios"));
    }

    #[test]
    fn a_dead_or_restarted_overwatch_process_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let t = now();
        let game = CompanionGame {
            ow_pid: 1,
            ow_start_ticks: Some(1),
            session_id: None,
            vote_maps: vec!["Havana".into(), "Busan".into(), "Rialto".into()],
            locked_map: Some("Havana".into()),
            updated_at: t,
        };
        save(dir.path(), &game).unwrap();
        assert_eq!(vote_maps(dir.path(), t), None);
        assert_eq!(locked_map(dir.path(), t), None);
    }

    #[test]
    fn an_old_write_past_the_bound_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Oasis"),
            &names,
            None,
            t,
        );
        assert_eq!(locked_map(dir.path(), t + MEMORY_SECS + 1), None);
    }

    #[test]
    fn a_session_change_does_not_keep_the_old_maps() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Busan"),
            &names,
            Some(("game-a", false)),
            t,
        );
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-b"}"#,
        )
        .unwrap();
        assert_eq!(locked_map(dir.path(), t), None);
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Rialto"),
            &names,
            Some(("game-b", false)),
            t + 1,
        );
        assert_eq!(locked_map(dir.path(), t + 1).as_deref(), Some("Rialto"));
    }

    #[test]
    fn daemon_start_keeps_memory_for_the_same_overwatch_process() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Dorado"),
            &names,
            None,
            t,
        );
        reconcile_on_start(dir.path(), t + 2);
        assert_eq!(locked_map(dir.path(), t + 2).as_deref(), Some("Dorado"));
    }

    #[test]
    fn daemon_start_keeps_memory_when_daemon_pid_is_this_process() {
        let dir = tempfile::tempdir().unwrap();
        let pid = std::process::id();
        let ticks = crate::proc_id::proc_start_ticks(pid).expect("start ticks");
        let t = now();
        let game = CompanionGame {
            ow_pid: pid,
            ow_start_ticks: Some(ticks),
            session_id: None,
            vote_maps: vec!["Havana".into(), "Busan".into(), "Rialto".into()],
            locked_map: Some("Dorado".into()),
            updated_at: t,
        };
        save(dir.path(), &game).unwrap();
        std::fs::write(dir.path().join("daemon.pid"), format!("{pid}\n{ticks}\n")).unwrap();
        assert!(
            !daemon_alive(dir.path()),
            "the Companion reader must not treat this process as the daemon"
        );
        reconcile_on_start(dir.path(), t + 2);
        assert!(
            path(dir.path()).exists(),
            "daemon start must keep memory for the same Overwatch process"
        );
        let kept = load(dir.path()).expect("memory file");
        assert_eq!(kept.locked_map.as_deref(), Some("Dorado"));
        assert_eq!(
            kept.vote_maps,
            ["Havana".to_string(), "Busan".into(), "Rialto".into()]
        );
    }

    #[test]
    fn empty_process_names_keep_memory_tied_to_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Dorado"),
            &[],
            Some(("game-a", false)),
            t,
        );
        assert_eq!(locked_map(dir.path(), t).as_deref(), Some("Dorado"));
        let stored = load(dir.path()).unwrap();
        assert_eq!(stored.ow_pid, 0);
        assert_eq!(stored.session_id.as_deref(), Some("game-a"));
    }

    #[test]
    fn a_decided_or_missing_session_does_not_keep_maps_after_a_missed_match_end() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a","outcome":"unknown"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Circuit Royal"),
            &names,
            Some(("game-a", false)),
            t,
        );
        assert_eq!(locked_map(dir.path(), t).as_deref(), Some("Circuit Royal"));
        // Missed match_end: the leftover lock is not enough once the game
        // is decided or the session file is gone.
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a","outcome":"victory"}"#,
        )
        .unwrap();
        assert_eq!(locked_map(dir.path(), t), None);
        std::fs::remove_file(dir.path().join("active_game.json")).unwrap();
        assert_eq!(locked_map(dir.path(), t), None);
    }

    #[test]
    fn a_later_game_with_no_new_stage_does_not_keep_the_previous_map() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            Some(("game-a", false)),
            t,
        );
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-b"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::Unknown,
            false,
            None,
            &names,
            Some(("game-b", false)),
            t + 5,
        );
        assert_eq!(locked_map(dir.path(), t + 5), None);
        assert_eq!(vote_maps(dir.path(), t + 5), None);
    }

    #[test]
    fn a_dead_daemon_pid_file_does_not_keep_maps() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Ilios"),
            &names,
            None,
            t,
        );
        assert_eq!(locked_map(dir.path(), t).as_deref(), Some("Ilios"));
        std::fs::write(dir.path().join("daemon.pid"), "1\n1\n").unwrap();
        assert_eq!(locked_map(dir.path(), t), None);
        assert!(!daemon_alive(dir.path()));
    }

    #[test]
    fn a_live_unfinished_session_keeps_maps_past_the_sitting_window() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Oasis"),
            &names,
            Some(("game-a", false)),
            t,
        );
        assert_eq!(
            locked_map(dir.path(), t + MEMORY_SECS + 1).as_deref(),
            Some("Oasis")
        );
    }

    #[test]
    fn a_gone_session_is_dropped_instead_of_carried_forward() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            Some(("game-a", false)),
            t,
        );
        std::fs::remove_file(dir.path().join("active_game.json")).unwrap();
        tick(
            dir.path(),
            &GamePhase::Unknown,
            false,
            None,
            &names,
            None,
            t + 1,
        );
        assert!(!path(dir.path()).exists());
        assert_eq!(locked_map(dir.path(), t + 1), None);
    }

    #[test]
    fn the_first_vote_after_a_session_opens_is_stored_on_that_session() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a","outcome":"victory"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            Some(("game-a", true)),
            t,
        );
        assert!(!path(dir.path()).exists());
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-b"}"#,
        )
        .unwrap();
        tick(
            dir.path(),
            &GamePhase::MapVote {
                maps: vec!["Ilios".into(), "Oasis".into(), "Busan".into()],
            },
            false,
            None,
            &names,
            Some(("game-b", false)),
            t + 1,
        );
        let stored = load(dir.path()).unwrap();
        assert_eq!(stored.session_id.as_deref(), Some("game-b"));
        assert_eq!(
            vote_maps(dir.path(), t + 1).as_deref(),
            Some(["Ilios".into(), "Oasis".into(), "Busan".into()].as_slice())
        );
    }

    #[test]
    fn an_unchanged_tick_does_not_rewrite_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let _daemon = write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Ilios"),
            &names,
            None,
            t,
        );
        let first = std::fs::read(path(dir.path())).unwrap();
        let mtime = std::fs::metadata(path(dir.path()))
            .unwrap()
            .modified()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        tick(
            dir.path(),
            &GamePhase::Unknown,
            false,
            None,
            &names,
            None,
            t + 1,
        );
        assert_eq!(std::fs::read(path(dir.path())).unwrap(), first);
        assert_eq!(
            std::fs::metadata(path(dir.path()))
                .unwrap()
                .modified()
                .unwrap(),
            mtime
        );
    }

    #[test]
    fn a_self_pid_file_is_not_a_live_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let pid = std::process::id();
        let ticks = crate::proc_id::proc_start_ticks(pid).expect("start ticks");
        std::fs::write(dir.path().join("daemon.pid"), format!("{pid}\n{ticks}\n")).unwrap();
        assert!(!daemon_alive(dir.path()));
    }
}
