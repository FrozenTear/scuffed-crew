//! Publish the pre-game stage for the companion (0.7.1 C3).
//!
//! The poll calls [`publish`] with each tick's [`GamePhase`] and result
//! word tick. A known phase becomes the status file's stage
//! ([`stat_tracker::companion_stage::CompanionStage`]). With no known
//! phase, a confirmed result (the same two agreeing reads the session
//! machine trusts) publishes `match_end`, so the companion knows the match
//! is over without waiting for the next map vote. Anything else publishes
//! nothing, so the last stage stays in the file. The sighting gap
//! ([`stat_tracker::companion_stage::SIGHTING_GAP_SECS`]) does not clear
//! it: a later known phase after that long is a new sighting (new `since`).
//! The write keeps everything else in the file, and later OCR status writes
//! keep the stage (`ocr_switch` copies the held slot).
//!
//! Vote `maps` are canonical `MAPS` display names from the latest tick,
//! deduped, in first-seen order (order is not meaningful). The list can
//! shrink within a sighting. ocr-v1 fills them from the vote OCR text. The
//! default reader fills them from card art (`cv-v1`), and from that same
//! text matcher when a card is low-margin and OCR is on.
//!
//! On `hero_ban` and `hero_select`, `maps` holds the locked map name when
//! the pick or ban screen read named exactly one known map. The name is
//! held for this game so a later unread tick does not blank a name already
//! read. A new map vote, a match end, a disagreeing later read, or a lock
//! screen after [`SIGHTING_GAP_SECS`] with no lock clears the hold. An
//! unread name publishes an empty list: Companion then shows that the
//! locked map was not read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use stat_tracker::companion_stage::{
    CompanionStage, SIGHTING_GAP_SECS, StageKind, publish_companion_stage,
};
use stat_tracker::detect::GamePhase;

/// Canonical `MAPS` display names, deduped in first-seen order. Raw
/// detector keys that do not map to a name are dropped.
fn canonical_maps(maps: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    for raw in maps {
        let Some(name) = stat_tracker::parse::canonical_map(raw) else {
            continue;
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// One known display name, or `None` when the text is empty or unknown.
fn known_locked_map(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    let name = stat_tracker::parse::canonical_map(raw)?;
    stat_tracker::parse::map_is_known(&name).then_some(name)
}

fn lock_maps(held: Option<&str>) -> Vec<String> {
    held.map(|name| vec![name.to_string()]).unwrap_or_default()
}

/// The stage for a phase, first seen at `now` (Unix seconds), or `None`
/// for [`GamePhase::Unknown`]. Map vote names are canonical `MAPS`
/// display names from this tick's read, deduped, empty when none was read.
/// Lock stages carry `locked_map` when it is a known name.
pub(crate) fn stage_of(
    phase: &GamePhase,
    now: i64,
    locked_map: Option<&str>,
) -> Option<CompanionStage> {
    let locked = known_locked_map(locked_map);
    let (kind, maps) = match phase {
        GamePhase::MapVote { maps } => (StageKind::MapVote, canonical_maps(maps)),
        GamePhase::PreferredHero | GamePhase::HeroSelect => {
            (StageKind::HeroSelect, lock_maps(locked.as_deref()))
        }
        GamePhase::HeroBan => (StageKind::HeroBan, lock_maps(locked.as_deref())),
        GamePhase::InGame => (StageKind::InGame, Vec::new()),
        GamePhase::Unknown => return None,
    };
    Some(CompanionStage::new(kind, maps, now))
}

/// True when this tick confirmed a decided result: a second agreeing read
/// inside the confirm window. A single read is not enough.
pub(crate) fn match_ended(tick: &crate::daemon::ResolvedWordTick) -> bool {
    tick.signal_confirmed && tick.signal.is_some_and(|o| o.is_decided())
}

/// The stage for this tick: the phase's stage when it is known, else
/// `match_end` when the tick confirmed a result, else `None`.
pub(crate) fn tick_stage(
    phase: &GamePhase,
    ended: bool,
    now: i64,
    locked_map: Option<&str>,
) -> Option<CompanionStage> {
    stage_of(phase, now, locked_map)
        .or_else(|| ended.then(|| CompanionStage::new(StageKind::MatchEnd, Vec::new(), now)))
}

#[derive(Default)]
struct HeldLock {
    map: Option<String>,
    last_lock_at: i64,
    poisoned: bool,
}

static HELD: OnceLock<Mutex<HashMap<PathBuf, HeldLock>>> = OnceLock::new();

fn held() -> MutexGuard<'static, HashMap<PathBuf, HeldLock>> {
    HELD.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|err| err.into_inner())
}

fn clear_held(data_dir: &Path) {
    held().remove(data_dir);
}

/// Fold this tick's locked-map read into the hold for `data_dir`.
/// Returns the name to publish, or `None` when unread or fail-closed.
pub(crate) fn hold_locked_map(
    data_dir: &Path,
    phase: &GamePhase,
    ended: bool,
    read: Option<&str>,
    now: i64,
) -> Option<String> {
    if matches!(phase, GamePhase::MapVote { .. }) || ended {
        clear_held(data_dir);
        return None;
    }
    let lock = matches!(
        phase,
        GamePhase::PreferredHero | GamePhase::HeroBan | GamePhase::HeroSelect
    );
    if !lock {
        return held()
            .get(data_dir)
            .and_then(|slot| (!slot.poisoned).then(|| slot.map.clone()).flatten());
    }
    let mut slots = held();
    let slot = slots.entry(data_dir.to_path_buf()).or_default();
    if slot.last_lock_at != 0 && now.saturating_sub(slot.last_lock_at) >= SIGHTING_GAP_SECS {
        slot.map = None;
        slot.poisoned = false;
    }
    slot.last_lock_at = now;
    if slot.poisoned {
        return None;
    }
    if let Some(name) = known_locked_map(read) {
        match slot.map.as_deref() {
            Some(held) if held != name => {
                slot.map = None;
                slot.poisoned = true;
                return None;
            }
            _ => slot.map = Some(name),
        }
    }
    slot.map.clone()
}

/// True while two lock screens of this game named different maps.
fn locked_map_disputed(data_dir: &Path) -> bool {
    held().get(data_dir).is_some_and(|slot| slot.poisoned)
}

/// This tick's locked-map read from a focused frame. Unfocused ticks and
/// non-lock phases return `None` and do not invent a name.
pub(crate) fn read_locked_map_frame(
    phase: &GamePhase,
    img: &image::DynamicImage,
) -> Option<String> {
    stat_tracker::detect::locked_map::read_if_lock_screen(phase, img)
}

/// Lock map tied to the session that lock belongs to. Written after the
/// session for that lock is settled. The companion carries the lock map
/// only when this session_id matches the live unfinished game.
pub(crate) const LOCK_SESSION_FILE: &str = "companion_lock_session.json";

fn lock_phase(phase: &GamePhase) -> bool {
    matches!(
        phase,
        GamePhase::PreferredHero | GamePhase::HeroBan | GamePhase::HeroSelect | GamePhase::InGame
    )
}

fn write_lock_session(data_dir: &Path, session: &str, map: Option<&str>) {
    let path = data_dir.join(LOCK_SESSION_FILE);
    let body = serde_json::json!({
        "pid": std::process::id(),
        "session_id": session,
        "map": map,
    });
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, body.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// After the boundary decision: bind this tick's lock to the open
/// session, or clear the bind when the game ends or a new vote starts.
/// A leftover lock is not rebound to a later session.
pub(crate) fn associate_after_tick(
    data_dir: &Path,
    phase: &GamePhase,
    ended: bool,
    session: Option<&str>,
) {
    let path = data_dir.join(LOCK_SESSION_FILE);
    let Some(session) = session.map(str::trim).filter(|s| !s.is_empty()) else {
        let _ = std::fs::remove_file(&path);
        return;
    };
    if ended || matches!(phase, GamePhase::MapVote { .. }) {
        let _ = std::fs::remove_file(&path);
        return;
    }
    if lock_phase(phase) {
        let map = stat_tracker::companion_stage::companion_stage_for(data_dir)
            .and_then(|stage| (stage.maps.len() == 1).then(|| stage.maps[0].clone()));
        write_lock_session(data_dir, session, map.as_deref());
    }
    // Unknown phase: keep an association that already names this session.
    // A leftover lock from an earlier session is not rebound.
}

/// Write this tick's stage into the status file when there is one. Only
/// the status file is touched; a failed write is logged and retried by
/// the core publisher, and never stops the poll.
///
/// `locked_read` is this tick's pick or ban map-name read, or `None` when
/// that name was not read. The hold keeps a name already read this game.
pub(crate) fn publish(
    data_dir: &Path,
    phase: &GamePhase,
    tick: &crate::daemon::ResolvedWordTick,
    locked_read: Option<&str>,
) {
    let now = chrono::Utc::now().timestamp();
    let ended = match_ended(tick);
    let held_map = hold_locked_map(data_dir, phase, ended, locked_read, now);
    if let Some(stage) = tick_stage(phase, ended, now, held_map.as_deref()) {
        publish_companion_stage(data_dir, Some((stage.kind, stage.maps, stage.since)));
    }
}

/// Record Map vote and Bans and picks memory after the session boundary.
/// A disputed locked map forgets the memory too: the remembered maps may be
/// from the game before, and the Companion would fall back to them.
pub(crate) fn note_game_memory(
    data_dir: &Path,
    phase: &GamePhase,
    tick: &crate::daemon::ResolvedWordTick,
    locked_read: Option<&str>,
    names: &[String],
    session: Option<(&str, bool)>,
) {
    let now = chrono::Utc::now().timestamp();
    let ended = match_ended(tick);
    let held_map = hold_locked_map(data_dir, phase, ended, locked_read, now);
    if locked_map_disputed(data_dir) {
        stat_tracker::companion_game::clear(data_dir);
        return;
    }
    stat_tracker::companion_game::note_tick(
        data_dir,
        phase,
        ended,
        held_map.as_deref(),
        names,
        session,
        now,
    );
}
