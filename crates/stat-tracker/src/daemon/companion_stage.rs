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

use std::path::Path;

use stat_tracker::companion_stage::{CompanionStage, StageKind, publish_companion_stage};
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

/// The stage for a phase, first seen at `now` (Unix seconds), or `None`
/// for [`GamePhase::Unknown`]. Map vote names are canonical `MAPS`
/// display names from this tick's read, deduped, empty when none was read.
pub(crate) fn stage_of(phase: &GamePhase, now: i64) -> Option<CompanionStage> {
    let (kind, maps) = match phase {
        GamePhase::MapVote { maps } => (StageKind::MapVote, canonical_maps(maps)),
        GamePhase::PreferredHero | GamePhase::HeroSelect => (StageKind::HeroSelect, Vec::new()),
        GamePhase::HeroBan => (StageKind::HeroBan, Vec::new()),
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
pub(crate) fn tick_stage(phase: &GamePhase, ended: bool, now: i64) -> Option<CompanionStage> {
    stage_of(phase, now)
        .or_else(|| ended.then(|| CompanionStage::new(StageKind::MatchEnd, Vec::new(), now)))
}

/// Write this tick's stage into the status file when there is one. Only
/// the status file is touched; a failed write is logged and retried by
/// the core publisher, and never stops the poll.
pub(crate) fn publish(data_dir: &Path, phase: &GamePhase, tick: &crate::daemon::ResolvedWordTick) {
    let now = chrono::Utc::now().timestamp();
    if let Some(stage) = tick_stage(phase, match_ended(tick), now) {
        publish_companion_stage(data_dir, Some((stage.kind, stage.maps, stage.since)));
    }
}
