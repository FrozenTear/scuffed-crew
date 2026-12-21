//! The open game of the pre-game saves, kept across a restart. The open
//! game ([`GameKey`] plus its times) is written to [`OPEN_GAME_FILE`] under
//! the data dir when it changes, and while it stays the same at most every
//! [`OPEN_GAME_REFRESH`]. It is written at shutdown with the phase that was
//! on screen, and deleted once no game is open, but never while the last
//! run's game is not decided yet (no session known since the start).
//!
//! The first [`PregameDump::set_session`] after a start takes it back when
//! it is the same session, its last screen is at most
//! [`RESUME_AFTER_RESTART_MAX_GAP`] ago (the session restore's rule), and
//! its folder is still there. So a restart mid pre-game (an update, a
//! systemd restart) keeps one folder for the game, and no first frame or
//! saved-once screen is written twice. Anything else is ignored with one
//! info line, and the next map vote or ban opens a new folder as before.
//! A restored game is the newest game for the post-game saves too, as it
//! would be with no restart. A child module of [`super`].

use super::*;
use crate::daemon::session::RESUME_AFTER_RESTART_MAX_GAP;
use std::path::{Path, PathBuf};

/// The open game's file under the data dir, next to `active_game.json`.
pub(crate) const OPEN_GAME_FILE: &str = "pregame_open_game.json";

/// The last event and last-seen times move on every phase tick: with the
/// rest unchanged they are rewritten at most this often, so a crash loses
/// at most this much of them.
pub(super) const OPEN_GAME_REFRESH: Duration = Duration::from_secs(10);

/// What a restart must keep of the open game, apart from its times. A
/// change of any of it is written at once.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct GameKey {
    /// The session the game was open in: restored only into the same one.
    pub(super) session_id: String,
    pub(super) folder: String,
    /// [`PregamePhase::bit`]s whose first frame is written.
    pub(super) firsts: u8,
    pub(super) loading_saved: bool,
    pub(super) ban_results_saved: bool,
    pub(super) roster_done: bool,
    #[serde(default)]
    pub(super) roster_closed: bool,
    /// The phase on screen, if any.
    pub(super) on_screen: Option<PregamePhase>,
    /// The game's vote end, if its vote was kept ([`vote_end`]).
    pub(super) vote: Option<VoteKey>,
}

/// The open game as the tracker holds it ([`PregameTracker::open_game`]).
pub(super) struct OpenGame {
    pub(super) key: GameKey,
    pub(super) last_event: Instant,
    pub(super) last_seen: [Option<Instant>; 3],
}

/// A game [`restore_game`] gives back, with the tracker state it implies.
pub(super) struct Restored {
    pub(super) game: PregameGame,
    /// When the ban-results wait starts: set when the hero ban was on
    /// screen at the stop and its results frame is not saved. The ban
    /// counts as on screen until the restore, so it ends there, as
    /// `end_phase` would end it on the first tick past it.
    pub(super) ban_ended_at: Option<Instant>,
    pub(super) vote: Option<VoteKey>,
}

/// [`OpenGame`] on disk, its times on the wall clock.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SavedGame {
    pub(super) game: GameKey,
    pub(super) last_event: chrono::DateTime<Utc>,
    pub(super) last_seen: [Option<chrono::DateTime<Utc>>; 3],
}

/// Keeps [`OPEN_GAME_FILE`] in step with the open game, and holds what the
/// last run left there until the first session is known.
pub(crate) struct PregameResume {
    path: PathBuf,
    /// Read at start, taken by the first [`PregameDump::set_session`].
    saved: Option<Box<SavedGame>>,
    /// The key and last event last written.
    written: Option<(GameKey, Instant)>,
    /// The file may be on disk.
    on_disk: bool,
    /// When the last write failed and what it tried to write. After a
    /// failure the same key is tried again only once
    /// [`OPEN_GAME_REFRESH`] has passed, not on every tick.
    failed: Option<(GameKey, Instant)>,
}

impl PregameResume {
    /// The file under `data_dir`, read now; a missing or unreadable one
    /// restores nothing (logged at debug), and is never an error.
    pub(crate) fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(OPEN_GAME_FILE);
        let (saved, on_disk) = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<SavedGame>(&bytes) {
                Ok(saved) => (Some(Box::new(saved)), true),
                Err(e) => {
                    tracing::debug!(target: "scuffed_stat_tracker", error = %e, "pre-game open game file unreadable, ignored");
                    (None, true)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, false),
            Err(e) => {
                tracing::debug!(target: "scuffed_stat_tracker", error = %e, "pre-game open game file not read, ignored");
                (None, false)
            }
        };
        Self {
            path,
            saved,
            written: None,
            on_disk,
            failed: None,
        }
    }

    /// The open game at `now` (`None`: no game open, the file is deleted,
    /// unless the last run's game is still to be decided). Written when its
    /// key changed, `force` is set, or its last event is
    /// [`OPEN_GAME_REFRESH`] past the one written. A failed write is logged
    /// at debug and tried again on the next call.
    pub(super) fn note(&mut self, open: Option<OpenGame>, now: Instant, force: bool) {
        let Some(open) = open else {
            // Not decided yet (no session since the start, a second stop
            // with no tick between): the next run may still take it back.
            if self.on_disk && self.saved.is_none() {
                let _ = std::fs::remove_file(&self.path);
                self.on_disk = false;
            }
            self.written = None;
            self.failed = None;
            return;
        };
        if !force
            && let Some((key, at)) = &self.failed
            && *key == open.key
            && now < *at + OPEN_GAME_REFRESH
        {
            return;
        }
        let due = force
            || self.written.as_ref().is_none_or(|(key, at)| {
                *key != open.key || open.last_event >= *at + OPEN_GAME_REFRESH
            });
        if !due {
            return;
        }
        // The same mapping as the session's file: the age at `now`, taken
        // from the wall clock now.
        let now_w = Utc::now();
        let to_wall = |i: Instant| {
            now_w - chrono::Duration::from_std(now.saturating_duration_since(i)).unwrap_or_default()
        };
        let saved = SavedGame {
            game: open.key.clone(),
            last_event: to_wall(open.last_event),
            last_seen: open.last_seen.map(|at| at.map(to_wall)),
        };
        let write = || -> std::io::Result<()> {
            let tmp = self.path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec(&saved)?)?;
            std::fs::rename(&tmp, &self.path)
        };
        match write() {
            Ok(()) => {
                self.written = Some((open.key, open.last_event));
                self.on_disk = true;
                self.failed = None;
            }
            Err(e) => {
                self.failed = Some((open.key, now));
                tracing::debug!(target: "scuffed_stat_tracker", error = %e, "pre-game open game not persisted");
            }
        }
    }
}

/// The game `saved` holds, back on this run's clock, when it may be
/// resumed in `session` with its folder under `root`; else why not. The
/// clocks are parameters so tests can set them.
///
/// The phase on screen at the stop counts as on screen until now, so the
/// restart gap is neither a late return ([`PHASE_FLICKER`]) nor the end
/// of the game ([`PREGAME_GAME_GAP`]): a map vote still up after a restart
/// longer than that would open a new game otherwise, and the game stays
/// open up to [`RESUME_AFTER_RESTART_MAX_GAP`]. With no phase on screen at
/// the stop, the game gap runs from the last screen as with no restart: a
/// game past it closed, and is not restored. A hero ban on screen ends at
/// the restore, so the ban-results wait starts there.
pub(super) fn restore_game(
    saved: &SavedGame,
    session: Option<&str>,
    root: &Path,
    now_i: Instant,
    now_w: chrono::DateTime<Utc>,
) -> Result<Restored, &'static str> {
    let key = &saved.game;
    if session != Some(key.session_id.as_str()) {
        return Err("another session");
    }
    // Before any join: a name from the file cannot point out of `root`.
    if !is_game_folder(&key.folder) {
        return Err("not a game folder name");
    }
    let age = (now_w - saved.last_event)
        .to_std()
        .map_err(|_| "last screen later than now (clock moved back)")?;
    if age > RESUME_AFTER_RESTART_MAX_GAP {
        return Err("last screen too long ago");
    }
    if key.on_screen.is_none() && age > PREGAME_GAME_GAP {
        return Err("no screen on at the stop, and the game gap passed");
    }
    if !root.join(&key.folder).is_dir() {
        return Err("folder gone");
    }
    let mut last_event = now_i.checked_sub(age).ok_or("older than this boot")?;
    let mut last_seen = saved
        .last_seen
        .map(|w| w.and_then(|w| now_i.checked_sub((now_w - w).to_std().ok()?)));
    let mut ban_ended_at = None;
    let mut ban_on_screen = false;
    if let Some(phase) = key.on_screen {
        last_seen[phase.index()] = Some(now_i);
        last_event = now_i;
        ban_on_screen = phase == PregamePhase::HeroBan;
    }
    // The saved-once flags are written when their save is queued, before
    // the writer thread puts the file on disk. A flag whose file is not in
    // the folder is cleared, so the save is made again instead of never.
    let folder = root.join(&key.folder);
    let mut firsts = key.firsts & 0b111;
    for phase in [
        PregamePhase::MapVote,
        PregamePhase::HeroBan,
        PregamePhase::HeroSelect,
    ] {
        if !folder.join(phase.first_name()).is_file() {
            firsts &= !phase.bit();
        }
    }
    let loading_saved = key.loading_saved && folder.join(LOADING_NAME).is_file();
    let ban_results_saved = key.ban_results_saved && folder.join(BAN_RESULTS_NAME).is_file();
    if ban_on_screen && !ban_results_saved {
        ban_ended_at = Some(now_i);
    }
    Ok(Restored {
        game: PregameGame {
            folder: key.folder.clone(),
            last_event,
            firsts,
            last_seen,
            loading_saved,
            ban_results_saved,
            roster_done: key.roster_done,
            roster_closed: key.roster_closed,
        },
        ban_ended_at,
        vote: key.vote,
    })
}

impl<F: Clone> PregameTracker<F> {
    /// The open game at `now`, to keep across a restart. `None` with no
    /// session: there is nothing to match the restart against.
    pub(super) fn open_game(&self, now: Instant) -> Option<OpenGame> {
        let session_id = self.session.clone()?;
        let g = self.game_open(now)?;
        Some(OpenGame {
            key: GameKey {
                session_id,
                folder: g.folder.clone(),
                firsts: g.firsts,
                loading_saved: g.loading_saved,
                ban_results_saved: g.ban_results_saved,
                roster_done: g.roster_done,
                roster_closed: g.roster_closed,
                on_screen: self.on_screen_phase(),
                vote: self.vote_key(&g.folder),
            },
            last_event: g.last_event,
            last_seen: g.last_seen,
        })
    }

    /// The phase on screen, if any.
    pub(super) fn on_screen_phase(&self) -> Option<PregamePhase> {
        self.on_screen.as_ref().map(|s| s.phase)
    }

    /// Take `restored` back from the last run, unless a game is open
    /// already.
    pub(super) fn resume_game(&mut self, restored: Restored) {
        if self.game.is_none() {
            self.resume_vote(&restored.game.folder, restored.vote);
            self.game = Some(restored.game);
            self.ban_ended_at = restored.ban_ended_at;
        }
    }
}

impl PregameDump {
    /// Keep [`OPEN_GAME_FILE`] in step with the open game after a tick.
    pub(super) fn note_open_game(&mut self, now: Instant) {
        if let Some(r) = self.resume.as_mut() {
            r.note(self.tracker.open_game(now), now, false);
        }
    }

    /// The first session after a start: take back the last run's open game
    /// when [`restore_game`] allows it. Decided once; the file stays until
    /// the next tick writes or deletes it.
    pub(super) fn resume_open_game(&mut self, session: Option<&str>) {
        let Some(saved) = self.resume.as_mut().and_then(|r| r.saved.take()) else {
            return;
        };
        let session_name = session.unwrap_or("none");
        match restore_game(&saved, session, &self.root, Instant::now(), Utc::now()) {
            Ok(restored) => {
                tracing::info!(
                    target: "scuffed_stat_tracker",
                    game = %restored.game.folder,
                    session = session_name,
                    "pre-game folder resumed after restart"
                );
                self.tracker.resume_game(restored);
            }
            Err(why) => {
                tracing::info!(
                    target: "scuffed_stat_tracker",
                    reason = why,
                    session = session_name,
                    "pre-game folder not resumed after restart: the next map vote or ban opens a new one"
                );
            }
        }
    }

    /// [`Self::release`] at shutdown, then the open game written with the
    /// phase that was on screen before the release ended it. Written after
    /// the release, so a ban-results frame it saved counts as saved.
    pub(super) fn release_at_stop(&mut self, now: Instant) {
        let on_screen = self.tracker.on_screen_phase();
        self.release(now);
        if let Some(r) = self.resume.as_mut() {
            let open = self.tracker.open_game(now).map(|mut g| {
                g.key.on_screen = on_screen;
                g
            });
            r.note(open, now, true);
        }
    }
}

#[cfg(test)]
#[path = "tests_resume.rs"]
mod tests;
