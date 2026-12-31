//! A member's edit of a stat of the open game, on the gate state.
//!
//! The edit becomes the column's accepted value, so later reads are compared
//! with the member's number and not with the misread. The column stays
//! confirmed. The gate also remembers the numbers the edit replaced, so the
//! same misread, read again, does not take the member's number away.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::limits::plausible_from_shown;
use super::state::{Counters, GATE_COLS, GateState};

/// The member's number for one column, and what it replaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberFix {
    pub value: u32,
    /// The numbers from a read that the member's edits replaced, newest
    /// first.
    #[serde(default)]
    pub replaced: [Option<u32>; 3],
    /// The edit was made while a Tab capture ran: the accepted value that
    /// capture was started with. Its report carries the state from before
    /// the edit. Memory only.
    #[serde(skip)]
    pub during_tab_from: Option<u32>,
}

impl GateState {
    /// The number the last stored row shows in `col`.
    fn shown(&self, col: usize) -> u32 {
        match self.fallback_shown {
            Some(shown) => shown.to_array()[col],
            None if self.has_unsure_shown[col] => self.unsure_shown[col],
            None => self.accepted.to_array()[col],
        }
    }

    /// Take the member's `value` as the accepted, confirmed value of `col`.
    /// A column the game never read stays unread: the game has no row to
    /// edit then.
    pub fn apply_member_fix(&mut self, col: usize, value: u32) {
        if self.unread[col] {
            return;
        }
        let old = self.member_fix[col];
        let numbers = [
            Some(self.shown(col)),
            Some(self.accepted.to_array()[col]),
            old.and_then(|fix| fix.replaced[0]),
            old.and_then(|fix| fix.replaced[1]),
            old.and_then(|fix| fix.replaced[2]),
        ];
        let mut replaced = [None; 3];
        let mut kept = 0;
        for number in numbers {
            let known = number == Some(value) || replaced.contains(&number);
            // The member's own earlier number is no misread: it can be a
            // typo, and the game can still reach it.
            let typed = old.is_some_and(|fix| number == Some(fix.value));
            if kept < replaced.len() && !known && !typed {
                replaced[kept] = number;
                kept += 1;
            }
        }
        self.member_fix[col] = Some(MemberFix {
            value,
            replaced,
            during_tab_from: old.and_then(|fix| fix.during_tab_from),
        });
        self.set_accepted(col, value);
        self.down_streak_len[col] = 0;
        self.down_streak_last[col] = 0;
        self.unconfirmed[col] = false;
        self.low_trust = self.unconfirmed.contains(&true);
        self.confirmed_floor[col] = 0;
        self.has_confirmed_floor[col] = false;
        self.row_shift[col] = false;
        self.held_secs[col] = 0;
        self.unsure_shown[col] = 0;
        self.has_unsure_shown[col] = false;
        self.unsure_base[col] = 0;
        self.has_unsure_base[col] = false;
        self.unsure_base_secs[col] = 0;
        self.high_shown[col] = value;
        if let Some(shown) = &mut self.fallback_shown {
            *shown = with_col(*shown, col, value);
        }
    }

    /// Let an earlier board of the same game, kept as the reset baseline,
    /// follow the edit: when it holds the misread `was`, or is above the
    /// member's number.
    pub fn follow_member_fix(&mut self, col: usize, was: u32, value: u32) {
        let accepted = self.accepted.to_array()[col];
        if !self.unread[col] && (accepted == was || accepted > value) {
            self.set_accepted(col, value);
        }
    }

    /// The last raw read never stays above the accepted value here: a too
    /// high misread must not vouch for the next one. A too low one stays, so
    /// one more such read is not seen as a drop (a new game).
    fn set_accepted(&mut self, col: usize, value: u32) {
        self.accepted = with_col(self.accepted, col, value);
        let raw = self.last_raw.to_array()[col];
        self.last_raw = with_col(self.last_raw, col, raw.min(value));
    }

    /// Whether `read` is a misread the member already fixed in `col`: a
    /// number the edit replaced, while the member's number is still the
    /// accepted one. Once a later read has replaced that, only a number the
    /// game cannot have reached in `elapsed` still counts.
    pub fn is_fixed_misread(&self, col: usize, read: u32, elapsed: Duration) -> bool {
        let Some(fix) = self.member_fix[col] else {
            return false;
        };
        let accepted = self.accepted.to_array()[col];
        let age = elapsed + Duration::from_secs(u64::from(self.held_secs[col]));
        fix.replaced.contains(&Some(read))
            && (accepted == fix.value || !plausible_from_shown(col, accepted, read, age, false))
    }

    /// This state as a board `cur` of the same finished game is compared
    /// with it. The last board shown again can hold the misread again: that
    /// column is compared with the misread, as before the edit.
    pub fn as_before_member_fix(&self, cur: &Counters) -> GateState {
        let mut state = *self;
        let now = cur.to_array();
        for (col, fix) in self.member_fix.iter().enumerate() {
            let misread = fix.is_some_and(|fix| {
                fix.value == self.accepted.to_array()[col] && fix.replaced.contains(&Some(now[col]))
            });
            if misread {
                state.accepted = with_col(state.accepted, col, now[col]);
            }
        }
        state
    }
}

/// `c` with `value` in column `col`.
fn with_col(c: Counters, col: usize, value: u32) -> Counters {
    let mut cols: [u32; GATE_COLS] = c.to_array();
    cols[col] = value;
    Counters::from_array(cols)
}
