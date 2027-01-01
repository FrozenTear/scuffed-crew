//! Which ban-results frame is saved, by its ban slots ([`BanSlots`]) as
//! well as by its confirmation. The bans are revealed one by one, so a
//! frame with all four shown is the one worth keeping:
//!
//! * The held frame is saved when it shows all four bans and is confirmed
//!   or steady: it shows the same icons as the frame it replaced, so the
//!   screen did not move under it (the select sliding in moves it).
//! * Otherwise a staged frame with all four bans is saved, even over a
//!   confirmed held frame with fewer.
//! * Otherwise the latest frame that passes is: the held one when it is
//!   confirmed, the staged one before it if not, none with neither.
//! * A frame with fewer bans is never staged over one with all four: it
//!   is dropped, and the complete one stays owed a write.
//!
//! A lone first candidate right before the select read is still dropped,
//! complete or not: no frame before it shows that it is steady. A release
//! saves a steady complete held frame.

use super::*;

/// One debug line for a frame with the ban-results title that no candidate
/// took, `since` after the ban ended, and why.
pub(super) fn log_ban_frame_turned_down(since: Duration, why: &'static str) {
    tracing::debug!(
        target: "scuffed_stat_tracker",
        since_s = since.as_secs_f32(),
        reason = why,
        "ban-results frame turned down"
    );
}

impl<F> BanResults<F> {
    /// The held frame shows all four bans.
    fn full(&self) -> bool {
        self.slots.is_some_and(|s| s.complete())
    }

    /// Whether the held frame is the one saved when the results end.
    pub(super) fn keep_held(&self) -> bool {
        if self.full() {
            self.confirmed || self.steady
        } else {
            self.confirmed && !(self.owed_full && self.owed.is_some())
        }
    }

    /// A complete four-ban frame is eligible to keep past the window: the
    /// held one when it shows all four and [`Self::keep_held`], or a
    /// staged one that shows all four.
    pub(super) fn keep_complete(&self) -> bool {
        (self.full() && self.keep_held()) || (self.owed_full && self.owed.is_some())
    }

    /// One debug line with what decided the choice, to tune the slot rule
    /// from real runs.
    pub(super) fn log_choice(&self, keep: bool) {
        tracing::debug!(
            target: "scuffed_stat_tracker",
            held_filled = self.slots.map(|s| s.filled()),
            steady = self.steady,
            confirmed = self.confirmed,
            staged_full = self.owed_full && self.owed.is_some(),
            keep,
            "ban results settled"
        );
    }
}

/// A hero ban back at most this long after its last frame, with no later
/// screen seen, is that ban after a cover (the Settings menu, another
/// window), like [`VOTE_RESULT_BACK`] for the vote.
pub(crate) const BAN_BACK: Duration = Duration::from_secs(45);

impl<F: Clone> PregameTracker<F> {
    /// Whether a `phase` frame at `now` is the open game's hero ban, back
    /// after a cover ([`BAN_BACK`]): its last frame then holds the final
    /// bans. Not once a screen after the ban was seen
    /// (`roster_closed`: the hero select).
    pub(super) fn ban_back(&self, phase: PregamePhase, now: Instant) -> bool {
        let Some(g) = self.game_open(now) else {
            return false;
        };
        let Some(ban) = g.last_seen[PregamePhase::HeroBan.index()] else {
            return false;
        };
        phase == PregamePhase::HeroBan
            && now.saturating_duration_since(ban) <= BAN_BACK
            && !g.roster_closed
            && !g.ban_results_saved
            && !g.roster_done
    }

    /// A frame with the ban-results title `since` after the ban ended,
    /// with its ban slots: the first candidate, or the replacement of the
    /// held one. A replacement shows the results still up, more of the bans
    /// shown: the held frame is confirmed and staged, owed a write (over an
    /// earlier staged one), unless it shows fewer bans than the staged one,
    /// and the new frame waits for its own confirmation.
    pub(super) fn take_ban_frame(
        &mut self,
        now: Instant,
        since: Duration,
        frame: F,
        slots: Option<BanSlots>,
        shots: &mut Vec<PregameOp<F>>,
    ) {
        match (self.ban_results.as_mut(), self.game.as_ref()) {
            (Some(c), Some(game)) => {
                let steady = slots
                    .zip(c.slots)
                    .is_some_and(|(s, held)| s.complete() && s.holds(&held));
                let held_full = c.full();
                let held = std::mem::replace(&mut c.frame, frame);
                if c.owed_full && !held_full {
                    // The staged frame with all four bans stays on disk.
                    tracing::debug!(
                        target: "scuffed_stat_tracker",
                        "ban-results frame with fewer bans not staged over one with all four"
                    );
                    drop(held);
                } else {
                    shots.push(PregameOp::Stage(PregameShot {
                        folder: game.folder.clone(),
                        name: BAN_RESULTS_NAME,
                        frame: held,
                    }));
                    c.owed_before = c.owed.replace(game.folder.clone());
                    c.owed_full_before = c.owed_full;
                    c.owed_full = held_full;
                }
                c.slots = slots;
                c.steady = steady;
                c.confirmed = false;
                c.replaced = true;
                c.passed = false;
                c.frame_at = now;
            }
            (None, _) if since >= BAN_RESULTS_DELAY => {
                self.ban_results = Some(BanResults {
                    frame,
                    taken_at: now,
                    confirmed: false,
                    replaced: false,
                    passed: false,
                    frame_at: now,
                    owed: None,
                    owed_before: None,
                    slots,
                    steady: false,
                    owed_full: false,
                    owed_full_before: false,
                });
            }
            (None, _) => log_ban_frame_turned_down(
                since,
                "before BAN_RESULTS_DELAY (the screen may still be moving)",
            ),
            (Some(_), None) => log_ban_frame_turned_down(since, "no game folder"),
        }
    }
}

#[cfg(test)]
#[path = "tests_ban_choice.rs"]
mod tests;

#[cfg(test)]
#[path = "tests_ban_back.rs"]
mod tests_back;
