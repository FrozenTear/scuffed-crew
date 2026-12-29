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

use serde::{Deserialize, Serialize};

use crate::detect::GamePhase;
use crate::game_running::{find_named_process, process_still};

/// File name under the data dir.
pub const FILE_NAME: &str = "companion_game.json";

/// How long remembered maps may last after the last confirming write.
/// Matches the overlay sitting window for a live unfinished game.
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

/// True when `daemon.pid` names a process that is still alive with the
/// recorded start ticks. A leftover pid file for a dead daemon is not live.
/// This does not delete the pid file.
pub fn daemon_alive(data_dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(data_dir.join("daemon.pid")) else {
        return false;
    };
    let Some(rec) = crate::proc_id::parse_pid_record(&text) else {
        return false;
    };
    let ticks = rec
        .start_ticks
        .or_else(|| crate::proc_id::proc_start_ticks(rec.pid));
    process_still(rec.pid, ticks)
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

/// Remembered maps for this tick, or `None` when they cannot be tied to
/// the current Overwatch process.
pub fn current(data_dir: &Path, now: i64) -> Option<CompanionGame> {
    let game = load(data_dir)?;
    if now.saturating_sub(game.updated_at) > MEMORY_SECS || game.updated_at > now + 2 {
        return None;
    }
    // The daemon stored the Overwatch pid and start ticks when it wrote
    // the file. A closed or restarted Overwatch fails this check.
    if !process_still(game.ow_pid, game.ow_start_ticks) {
        return None;
    }
    if !daemon_alive(data_dir) {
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
    let (pid, ticks) = find_named_process(names)?;
    ticks?;
    Some((pid, ticks))
}

/// Drop memory that is not this Overwatch process, then keep the file
/// when the same process is still running. Called at daemon start.
pub fn reconcile_on_start(data_dir: &Path, now: i64) {
    if current(data_dir, now).is_none() {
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
    now: i64,
) {
    let Some((ow_pid, ow_start_ticks)) = live_process(names) else {
        clear(data_dir);
        return;
    };
    if ended || active_game_now(data_dir).is_some_and(|g| g.decided) {
        clear(data_dir);
        return;
    }
    let session = session_id_now(data_dir);
    let mut game = match load(data_dir) {
        Some(old)
            if old.ow_pid == ow_pid
                && old.ow_start_ticks == ow_start_ticks
                && now.saturating_sub(old.updated_at) <= MEMORY_SECS =>
        {
            if let (Some(stored), Some(live)) = (old.session_id.as_deref(), session.as_deref())
                && stored != live
            {
                CompanionGame {
                    ow_pid,
                    ow_start_ticks,
                    session_id: session.clone(),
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
            session_id: session.clone(),
            vote_maps: Vec::new(),
            locked_map: None,
            updated_at: now,
        },
    };
    if game.session_id.is_none() {
        game.session_id = session;
    }
    match phase {
        GamePhase::MapVote { maps } => {
            if game.locked_map.is_some() {
                game.vote_maps.clear();
                game.locked_map = None;
                game.session_id = session_id_now(data_dir);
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
    if let Err(e) = save(data_dir, &game) {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            error = %e,
            "could not write companion_game.json"
        );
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

    fn write_live_daemon(dir: &Path) {
        let pid = std::process::id();
        let ticks = crate::proc_id::proc_start_ticks(pid).expect("start ticks");
        std::fs::write(dir.join("daemon.pid"), format!("{pid}\n{ticks}\n")).unwrap();
    }

    #[test]
    fn vote_and_lock_survive_a_later_unknown_tick() {
        let dir = tempfile::tempdir().unwrap();
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::MapVote {
                maps: vec!["Havana".into(), "Busan".into(), "Rialto".into()],
            },
            false,
            None,
            &names,
            t,
        );
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Circuit Royal"),
            &names,
            t + 5,
        );
        note_tick(dir.path(), &GamePhase::Unknown, false, None, &names, t + 20);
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
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Ilios"),
            &names,
            t,
        );
        note_tick(dir.path(), &GamePhase::Unknown, true, None, &names, t + 1);
        assert_eq!(locked_map(dir.path(), t + 1), None);
        assert!(!path(dir.path()).exists());
    }

    #[test]
    fn a_new_vote_after_a_lock_starts_a_new_game() {
        let dir = tempfile::tempdir().unwrap();
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::MapVote {
                maps: vec!["Havana".into(), "Busan".into(), "Rialto".into()],
            },
            false,
            None,
            &names,
            t,
        );
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            t + 2,
        );
        note_tick(
            dir.path(),
            &GamePhase::MapVote {
                maps: vec!["Ilios".into(), "Oasis".into(), "Busan".into()],
            },
            false,
            None,
            &names,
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
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            t,
        );
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Ilios"),
            &names,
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
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Oasis"),
            &names,
            t,
        );
        assert_eq!(locked_map(dir.path(), t + MEMORY_SECS + 1), None);
    }

    #[test]
    fn a_session_change_does_not_keep_the_old_maps() {
        let dir = tempfile::tempdir().unwrap();
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a"}"#,
        )
        .unwrap();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Busan"),
            &names,
            t,
        );
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-b"}"#,
        )
        .unwrap();
        assert_eq!(locked_map(dir.path(), t), None);
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Rialto"),
            &names,
            t + 1,
        );
        assert_eq!(locked_map(dir.path(), t + 1).as_deref(), Some("Rialto"));
    }

    #[test]
    fn daemon_start_keeps_memory_for_the_same_overwatch_process() {
        let dir = tempfile::tempdir().unwrap();
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Dorado"),
            &names,
            t,
        );
        reconcile_on_start(dir.path(), t + 2);
        assert_eq!(locked_map(dir.path(), t + 2).as_deref(), Some("Dorado"));
    }

    #[test]
    fn missing_process_names_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Dorado"),
            &[],
            t,
        );
        assert!(!path(dir.path()).exists());
    }

    #[test]
    fn a_decided_or_missing_session_does_not_keep_maps_after_a_missed_match_end() {
        let dir = tempfile::tempdir().unwrap();
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a","outcome":"unknown"}"#,
        )
        .unwrap();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Circuit Royal"),
            &names,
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
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-a"}"#,
        )
        .unwrap();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Havana"),
            &names,
            t,
        );
        std::fs::write(
            dir.path().join("active_game.json"),
            r#"{"session_id":"game-b"}"#,
        )
        .unwrap();
        note_tick(dir.path(), &GamePhase::Unknown, false, None, &names, t + 5);
        assert_eq!(locked_map(dir.path(), t + 5), None);
        assert_eq!(vote_maps(dir.path(), t + 5), None);
    }

    #[test]
    fn a_dead_daemon_pid_file_does_not_keep_maps() {
        let dir = tempfile::tempdir().unwrap();
        write_live_daemon(dir.path());
        let names = self_names();
        let t = now();
        note_tick(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Ilios"),
            &names,
            t,
        );
        assert_eq!(locked_map(dir.path(), t).as_deref(), Some("Ilios"));
        std::fs::write(dir.path().join("daemon.pid"), "1\n1\n").unwrap();
        assert_eq!(locked_map(dir.path(), t), None);
        assert!(!daemon_alive(dir.path()));
    }
}
