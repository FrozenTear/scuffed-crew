//! A member's edit of the open game's stats: the gate, the reset baseline
//! and the rejoin carry follow it, and a misread it fixed is no read.

use crate::*;
use capture_gate::GATE_COLS;

/// Put the stats of `edit`, now in the store, on the open game `g`, so later
/// reads are compared with the member's numbers. `tab_running`: a capture
/// started before the edit has not reported yet.
pub(crate) fn follow_member_stats(
    g: &mut ActiveGame,
    edit: &storage::MatchEdit,
    tab_running: bool,
) {
    let Some(gate) = g.gate.as_mut() else {
        return;
    };
    let stats = [
        edit.elims,
        edit.assists,
        edit.deaths,
        edit.damage,
        edit.healing,
        edit.mitigation,
    ];
    for (col, value) in stats.into_iter().enumerate() {
        let Some(value) = value else { continue };
        let was = gate_cols(gate.accepted)[col];
        gate.apply_member_fix(col, value);
        if let Some(fix) = gate.member_fix[col].as_mut().filter(|_| tab_running) {
            fix.during_tab_from.get_or_insert(was);
        }
        if let Some(baseline) = g.reset_baseline.as_mut() {
            baseline.follow_member_fix(col, was, value);
        }
        carry_follows(&mut g.rejoin_carry, col, was, value);
    }
}

/// The part from before a rejoin cannot be above the member's total: it held
/// the misread. What was read since the rejoin stays. A part that was read
/// too low stays too low: nothing tells which of the two parts the member
/// corrected. The member's number then stays until the sum passes it.
fn carry_follows(carry: &mut Option<Counters>, col: usize, was: u32, value: u32) {
    let Some(before) = carry.as_mut() else { return };
    let mut cols = gate_cols(*before);
    if cols[col] > value {
        cols[col] = value.saturating_sub(was.saturating_sub(cols[col]));
        *before = counters_from_cols(cols);
    }
}

/// A Tab capture starts: the edits made so far are in its request.
pub(crate) fn forget_edits_during_tab(g: &mut ActiveGame) {
    let fixes = g.gate.iter_mut().flat_map(|gate| &mut gate.member_fix);
    for fix in fixes.flatten() {
        fix.during_tab_from = None;
    }
}

/// Edits made while this report's capture ran are not in its gate state and
/// baseline, which replace the game's: put them there. A sure read of that
/// capture above a number the member raised or confirmed already won, so its
/// accepted value stays.
pub(crate) fn keep_edits_during_tab(g: &ActiveGame, report: &mut CaptureReport) {
    let Some(gate) = g.gate.filter(|_| !report.split) else {
        return;
    };
    for (col, fix) in gate.member_fix.into_iter().enumerate() {
        let Some((fix, from)) = fix.and_then(|fix| Some((fix, fix.during_tab_from?))) else {
            continue;
        };
        let value = fix.value;
        if let Some(state) = report.gate_state.as_mut() {
            let read = gate_cols(state.accepted)[col];
            let won = from <= value && read > value && !fix.replaced.contains(&Some(read));
            // The game's list of replaced numbers goes along either way.
            state.member_fix[col] = Some(fix);
            if !won {
                state.apply_member_fix(col, value);
            }
        }
        if let Some(baseline) = report.reset_baseline.as_mut() {
            baseline.follow_member_fix(col, from, value);
        }
        carry_follows(&mut report.rejoin_carry, col, from, value);
    }
}

/// [`plan_from_board`], with each misread the member already fixed taken as
/// a cell with no number: it neither moves the board nor drops it, and the
/// gate keeps the member's number. A board that opens the next game keeps
/// its reads: that game has no edit.
pub(crate) fn plan_with_member_fixes(
    req: &CaptureRequest,
    facts: &mut BoardFacts<'_>,
    held_cols: &mut [bool; GATE_COLS],
) -> boundary::CapturePlan {
    let read = gate_cols(facts.counters);
    let fixed: [bool; GATE_COLS] =
        match gate_prev_for_store(req.prev_gate, req.awaiting_first_board) {
            Some((state, age)) => std::array::from_fn(|col| {
                !facts.held[col] && state.is_fixed_misread(col, read[col], age)
            }),
            None => [false; GATE_COLS],
        };
    if !fixed.contains(&true) {
        return plan_from_board(req, facts);
    }
    let (held, suspect) = (facts.held, facts.suspect);
    for col in 0..GATE_COLS {
        facts.held[col] |= fixed[col];
        facts.suspect[col] |= fixed[col];
    }
    let plan = plan_from_board(req, facts);
    if plan.split {
        (facts.held, facts.suspect) = (held, suspect);
    } else {
        *held_cols = facts.held;
        tracing::info!(
            target: "scuffed_stat_tracker",
            session_id = %req.session_id,
            ?fixed,
            ?read,
            "a misread the member fixed was read again: the member's number stays"
        );
    }
    plan
}

/// The reader's unsure reads without the misreads the member already fixed:
/// such a read must not be shown over the member's number either.
pub(crate) fn guesses_without_fixed_misreads(
    prior: Option<(GateState, std::time::Duration)>,
    mut guesses: [Option<u32>; GATE_COLS],
) -> [Option<u32>; GATE_COLS] {
    if let Some((state, age)) = prior {
        for (col, guess) in guesses.iter_mut().enumerate() {
            *guess = guess.filter(|&read| !state.is_fixed_misread(col, read, age));
        }
    }
    guesses
}
