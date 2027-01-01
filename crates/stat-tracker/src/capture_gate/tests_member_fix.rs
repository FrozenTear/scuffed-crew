//! Tests of a member's edit on the gate state.

use super::tests::{CLEAN, c, secs, state};
use super::*;

const DMG: usize = 3;

fn fixed(from: u32, to: u32) -> GateState {
    let mut gate = state(c(9, 3, 4, from, 0, 900));
    gate.apply_member_fix(DMG, to);
    gate
}

#[test]
fn an_edit_is_the_accepted_confirmed_number() {
    let mut gate = state(c(9, 3, 4, 56_000, 0, 900));
    gate.unconfirmed[DMG] = true;
    gate.low_trust = true;
    gate.confirmed_floor[DMG] = 50_000;
    gate.has_confirmed_floor[DMG] = true;
    gate.row_shift[DMG] = true;
    gate.held_secs[DMG] = 300;
    gate.unsure_shown[DMG] = 57_000;
    gate.has_unsure_shown[DMG] = true;
    gate.unsure_base[DMG] = 56_500;
    gate.has_unsure_base[DMG] = true;
    gate.unsure_base_secs[DMG] = 20;
    gate.high_shown = c(9, 3, 4, 57_000, 0, 900).to_array();
    gate.fallback_shown = Some(c(9, 3, 4, 58_000, 0, 900));
    gate.apply_member_fix(DMG, 5_600);

    let mut want = state(c(9, 3, 4, 5_600, 0, 900));
    want.high_shown = c(9, 3, 4, 5_600, 0, 900).to_array();
    want.fallback_shown = Some(c(9, 3, 4, 5_600, 0, 900));
    want.member_fix[DMG] = Some(MemberFix {
        value: 5_600,
        replaced: [Some(58_000), Some(56_000), None],
        during_tab_from: None,
    });
    assert_eq!(gate, want);
}

/// A second edit does not forget the misread of the first, and saving the
/// same number again changes nothing.
#[test]
fn a_second_edit_still_knows_the_misread() {
    let mut gate = fixed(56_000, 5_600);
    gate.apply_member_fix(DMG, 5_600);
    assert_eq!(gate, fixed(56_000, 5_600));
    gate.apply_member_fix(DMG, 5_650);
    assert!(gate.is_fixed_misread(DMG, 56_000, secs(20)));
    // Back to the first number: it is not a misread any more.
    gate.apply_member_fix(DMG, 5_600);
    assert!(!gate.is_fixed_misread(DMG, 5_600, secs(20)));
    assert!(gate.is_fixed_misread(DMG, 56_000, secs(20)));
}

/// A number the member typed and corrected is not a misread. The numbers
/// that were read stay known.
#[test]
fn a_typo_of_the_member_is_no_misread() {
    let mut gate = fixed(56_000, 6_500);
    gate.apply_member_fix(DMG, 5_600);
    assert!(!gate.is_fixed_misread(DMG, 6_500, secs(20)));
    assert!(gate.is_fixed_misread(DMG, 56_000, secs(20)));
}

#[test]
fn the_misread_counts_until_the_game_can_have_reached_it() {
    let kills = |now: u32| {
        let mut gate = state(c(28, 3, 4, 5_000, 0, 900));
        gate.apply_member_fix(0, 23);
        gate.accepted.elims = now;
        gate.is_fixed_misread(0, 28, secs(20))
    };
    assert!(kills(23), "the member's number is the accepted one");
    assert!(!kills(25), "28 is a normal rise from a later read of 25");
    let mut gate = fixed(56_000, 5_600);
    gate.accepted.damage = 8_000;
    assert!(gate.is_fixed_misread(DMG, 56_000, secs(1_200)));
}

#[test]
fn a_column_the_game_never_read_stays_unread() {
    let mut gate = state(c(9, 3, 4, 0, 0, 900));
    gate.unread[DMG] = true;
    let before = gate;
    gate.apply_member_fix(DMG, 5_600);
    gate.follow_member_fix(DMG, 0, 5_600);
    assert_eq!(gate, before);
}

/// The reset baseline follows only where it holds the misread, or a number
/// the member's total rules out.
#[test]
fn the_baseline_follows_the_edit() {
    let baseline = |own: u32, was: u32| {
        let mut gate = state(c(9, 3, 4, own, 0, 900));
        gate.follow_member_fix(DMG, was, 5_600);
        gate.accepted.damage
    };
    assert_eq!(baseline(560, 560), 5_600);
    assert_eq!(baseline(56_000, 56_000), 5_600);
    assert_eq!(baseline(56_000, 57_000), 5_600);
    assert_eq!(baseline(5_000, 56_000), 5_000, "an earlier right read");
}

/// The gate carries the edit, and a save from before the field loads.
#[test]
fn the_edit_is_carried_and_saved() {
    let gate = fixed(56_000, 5_600);
    let read = c(10, 3, 4, 6_100, 0, 1_200);
    let out = apply_gate(Some((gate, secs(20))), read, CLEAN, false);
    assert_eq!(out.accepted, read);
    assert_eq!(out.state.member_fix, gate.member_fix);
    let mut saved = serde_json::to_value(out.state).unwrap();
    let loaded: GateState = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(loaded, out.state);
    saved.as_object_mut().unwrap().remove("member_fix");
    let old: GateState = serde_json::from_value(saved).unwrap();
    assert_eq!(old.member_fix, [None; GATE_COLS]);
    // A new game has no edit.
    let next = apply_gate(Some((gate, secs(200))), c(0, 0, 0, 90, 0, 0), CLEAN, true);
    assert_eq!(next.state.member_fix, [None; GATE_COLS]);
}
