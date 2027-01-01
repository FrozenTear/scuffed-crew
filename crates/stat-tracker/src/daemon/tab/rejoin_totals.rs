//! The totals from before a crash: on the new reader's own row, and not on
//! the next game's board.

use crate::*;
use capture_gate::GATE_COLS;
use stat_tracker::games::stat_reads::TabReads;

/// The game's totals in place of the raw digits `apply_new_reader` wrote.
///
/// After a rejoin the scoreboard starts again from zero ([`rejoin_board`]),
/// so the sure cells of `parsed`, the unsure `guesses` and the reads of the
/// Unsure rule (`tab`) all need the part from before it. Without it the gate
/// holds every later board as a drop (Q11). A `held` cell of `parsed` has no
/// read, and the gate ignores it. Does nothing on a game no rejoin
/// continued. Not for a split: the next game has no part from before.
pub(crate) fn add_rejoin_totals(
    rejoin: &RejoinRead,
    held: &[bool; GATE_COLS],
    parsed: &mut storage::PersonalMatch,
    guesses: &mut [Option<u32>; GATE_COLS],
    tab: &mut TabReads,
) {
    let Some(carry) = rejoin.carry else {
        return;
    };
    let totals = gate_cols(rejoin.counters);
    let cells = [
        &mut parsed.elims,
        &mut parsed.assists,
        &mut parsed.deaths,
        &mut parsed.damage,
        &mut parsed.healing,
        &mut parsed.mitigation,
    ];
    for (col, cell) in cells.into_iter().enumerate() {
        if !held[col] {
            *cell = totals[col];
        }
    }
    for (col, before) in gate_cols(carry).into_iter().enumerate() {
        let read = tab[col].as_mut().and_then(|read| read.value.as_mut());
        for value in guesses[col].as_mut().into_iter().chain(read) {
            *value = value.saturating_add(before);
        }
    }
}

/// The next game has no part from before the crash: its board, split off now
/// or held for the split (`deferred_counters`), goes on as `raw`, this Tab's
/// own read. Changes nothing on a game no rejoin continued.
pub(crate) fn next_game_board_as_read(
    plan: &mut boundary::CapturePlan,
    facts: &mut BoardFacts<'_>,
    raw: Counters,
) {
    if plan.split {
        facts.counters = raw;
    }
    plan.deferred_counters = plan.deferred_counters.and(Some(raw));
}
