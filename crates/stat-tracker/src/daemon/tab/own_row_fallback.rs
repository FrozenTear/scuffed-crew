//! Guarded fallback for a suspect own row on an open game.
//!
//! A suspect row still does not seed or raise `accepted` or `high_shown`.
//! When the game already has a sure row, the capture is the same row, every
//! stat is readable and not below the last shown values, and the jumps pass
//! the capture gate, the newer numbers are stored flagged. A later sure
//! read replaces them even when lower.

use crate::*;
use std::time::Duration;

/// What the capture path knows about this Tab when the gate has already
/// held a suspect own row.
pub(crate) struct OwnRowFallback {
    pub stats_suspect: bool,
    pub split: bool,
    pub own_row: Option<usize>,
    pub last_sure_row: Option<usize>,
    pub held: [bool; capture_gate::GATE_COLS],
    pub raw: Counters,
    pub prior: Option<(GateState, Duration)>,
}

/// Run the new-reader gate, then the suspect-row fallback.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hold_stats_with_own_row_fallback(
    parsed: &mut storage::PersonalMatch,
    prior: Option<(GateState, Duration)>,
    suspect: [bool; capture_gate::GATE_COLS],
    held_cells: [bool; capture_gate::GATE_COLS],
    split: bool,
    trusted: bool,
    carried: Option<(Counters, Duration)>,
    guesses: [Option<u32>; capture_gate::GATE_COLS],
    stats_suspect: bool,
    own_row: Option<detect::own_row::OwnRow>,
    store: Option<&Arc<std::sync::Mutex<detect::own_row::SeedStore>>>,
    session_id: &str,
    raw: Counters,
) -> capture_gate::GateOutcome {
    let mut gate = hold_new_reader_stats_with_guesses(
        parsed, prior, suspect, held_cells, split, trusted, carried, guesses,
    );
    apply_own_row_fallback(
        parsed,
        &mut gate,
        OwnRowFallback {
            stats_suspect,
            split,
            own_row: own_row.and_then(|own| own.row),
            last_sure_row: last_sure_row_for_capture(store, session_id, false),
            held: held_cells,
            raw,
            prior,
        },
    );
    gate
}

/// After the gate kept the accepted values, maybe store newer flagged
/// stats from a suspect own row. Never writes `accepted`, `high_shown` or
/// `unsure_shown`.
pub(crate) fn apply_own_row_fallback(
    parsed: &mut storage::PersonalMatch,
    gate: &mut capture_gate::GateOutcome,
    cap: OwnRowFallback,
) {
    if !cap.stats_suspect || cap.split {
        gate.state.fallback_shown = None;
        return;
    }
    let prior_shown = cap.prior.and_then(|(state, _)| state.fallback_shown);
    let floor = prior_shown.unwrap_or(gate.accepted);
    if can_store_fallback(&cap, floor, gate) {
        write_stats(parsed, cap.raw);
        reader_apply::mark_own_row_suspect(&mut parsed.suspect_fields);
        gate.state.fallback_shown = Some(cap.raw);
        tracing::info!(
            target: "scuffed_stat_tracker",
            elims = cap.raw.elims,
            assists = cap.raw.assists,
            deaths = cap.raw.deaths,
            damage = cap.raw.damage,
            healing = cap.raw.healing,
            mitigation = cap.raw.mitigation,
            "suspect own row stores newer stats, flagged, without raising the totals"
        );
        return;
    }
    if let Some(shown) = prior_shown {
        write_stats(parsed, shown);
        reader_apply::mark_own_row_suspect(&mut parsed.suspect_fields);
        gate.state.fallback_shown = Some(shown);
        tracing::info!(
            target: "scuffed_stat_tracker",
            elims = shown.elims,
            assists = shown.assists,
            deaths = shown.deaths,
            damage = shown.damage,
            healing = shown.healing,
            mitigation = shown.mitigation,
            "suspect own row keeps the flagged stats already shown"
        );
    }
}

/// Log the six raw counters when a suspect first board is not stored.
pub(crate) fn log_unread_suspect_stats(
    session_id: &str,
    raw: Option<[u32; capture_gate::GATE_COLS]>,
    stats_suspect: bool,
) {
    let Some(raw) = raw.filter(|_| stats_suspect) else {
        return;
    };
    let raw = counters_from_cols(raw);
    tracing::info!(
        target: "scuffed_stat_tracker",
        session_id,
        elims = raw.elims,
        assists = raw.assists,
        deaths = raw.deaths,
        damage = raw.damage,
        healing = raw.healing,
        mitigation = raw.mitigation,
        "suspect first board not stored: raw stats"
    );
}

fn can_store_fallback(
    cap: &OwnRowFallback,
    floor: Counters,
    gate: &capture_gate::GateOutcome,
) -> bool {
    let Some((prior, elapsed)) = cap.prior else {
        return false;
    };
    if !prior.unread_cols().is_empty() || !gate.state.unread_cols().is_empty() {
        return false;
    }
    if cap.last_sure_row.is_none() || cap.last_sure_row != cap.own_row {
        return false;
    }
    if cap.held.iter().any(|&held| held) {
        return false;
    }
    if !all_at_least(cap.raw, floor) {
        return false;
    }
    let span = rate_span(prior, elapsed, prior.fallback_shown.is_some());
    passes_gate_limits(floor, cap.raw, span)
}

fn rate_span(prior: GateState, elapsed: Duration, from_fallback: bool) -> Duration {
    if from_fallback {
        return elapsed;
    }
    let held = prior.held_secs.iter().copied().max().unwrap_or(0);
    elapsed + Duration::from_secs(u64::from(held))
}

fn all_at_least(raw: Counters, floor: Counters) -> bool {
    let raw = cols(raw);
    let floor = cols(floor);
    (0..capture_gate::GATE_COLS).all(|col| raw[col] >= floor[col])
}

fn passes_gate_limits(from: Counters, raw: Counters, elapsed: Duration) -> bool {
    let prior = GateState {
        accepted: from,
        last_raw: from,
        ..GateState::default()
    };
    let dry = capture_gate::apply_gate_seeded(
        Some((prior, elapsed)),
        raw,
        [false; capture_gate::GATE_COLS],
        [false; capture_gate::GATE_COLS],
        false,
        true,
        None,
    );
    if !dry.holds.is_empty() {
        return false;
    }
    let from = cols(from);
    let raw = cols(raw);
    (3..capture_gate::GATE_COLS).all(|col| {
        let clean = capture_gate::plausible_from_shown(col, from[col], raw[col], elapsed, false);
        let suspect = capture_gate::plausible_from_shown(col, from[col], raw[col], elapsed, true);
        // Dry-run already applied jump and inject. A clean pass that fails
        // when the read is treated as suspect is the wide rate cap.
        !(clean && !suspect)
    })
}

fn write_stats(parsed: &mut storage::PersonalMatch, stats: Counters) {
    parsed.elims = stats.elims;
    parsed.assists = stats.assists;
    parsed.deaths = stats.deaths;
    parsed.damage = stats.damage;
    parsed.healing = stats.healing;
    parsed.mitigation = stats.mitigation;
}

fn cols(c: Counters) -> [u32; capture_gate::GATE_COLS] {
    [
        c.elims,
        c.assists,
        c.deaths,
        c.damage,
        c.healing,
        c.mitigation,
    ]
}
