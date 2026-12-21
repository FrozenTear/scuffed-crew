//! Frame to frame smoothing of [`HudMatch`] verdicts.

use super::{HudMatch, RejectReason};

/// Matched frames in a row that confirm a new hero.
pub const STABLE_FRAMES: usize = 5;

/// Live portraits in a row that score under the bar
/// ([`RejectReason::LowConfidence`]: the gate passed, so the portrait is
/// on screen, but no learned hero is close) that drop the confirmed hero.
/// After a swap to a hero not learned yet the old hero does not stay
/// confirmed.
pub const UNKNOWN_FRAMES: usize = STABLE_FRAMES;

/// Dim or flat gate rejects in a row ([`RejectReason::TooDim`] or
/// [`RejectReason::LowContrast`], with no matched frame in between) that
/// drop the confirmed hero. Long enough to ride out a Tab overlay hold
/// (about 30 s at the 1.5 s poll cadence), while keeping a swap to a hero
/// whose portrait the gate keeps rejecting from leaving the old hero
/// confirmed until game end.
pub const GATED_UNKNOWN_FRAMES: usize = 20;

/// Confirms a new hero only after `n` matched frames in a row name it.
/// Dead-portrait rejects ([`RejectReason::GreyscaleOrDead`]), close calls
/// between two learned heroes ([`RejectReason::LowMargin`]), empty-cache
/// rejects, and short runs of dim or flat rejects neither advance nor
/// reset a pending switch. A frame naming the confirmed hero drops any
/// pending switch. [`UNKNOWN_FRAMES`] low-confidence frames in a row, or
/// [`GATED_UNKNOWN_FRAMES`] dim or flat rejects in a row (any matched
/// frame resets both counts), drop the confirmed hero and any pending
/// switch.
#[derive(Clone, Debug)]
pub struct StableHeroTracker {
    n: usize,
    confirmed: Option<String>,
    pending: Option<(String, usize)>,
    unknown: usize,
    gated_unknown: usize,
}

impl Default for StableHeroTracker {
    fn default() -> Self {
        Self::new(STABLE_FRAMES)
    }
}

impl StableHeroTracker {
    /// A tracker that needs `n` frames (at least 1) to confirm.
    pub fn new(n: usize) -> Self {
        Self {
            n: n.max(1),
            confirmed: None,
            pending: None,
            unknown: 0,
            gated_unknown: 0,
        }
    }

    /// Forget everything seen: no confirmed hero, no pending switch. Called
    /// at the start and the end of each game, so one game's hero never
    /// carries into the next.
    pub fn reset(&mut self) {
        self.confirmed = None;
        self.pending = None;
        self.unknown = 0;
        self.gated_unknown = 0;
    }

    /// The confirmed hero, if any.
    pub fn confirmed(&self) -> Option<&str> {
        self.confirmed.as_deref()
    }

    /// The hero a switch is pending to, and its count so far.
    pub fn pending(&self) -> Option<(&str, usize)> {
        self.pending.as_ref().map(|(h, c)| (h.as_str(), *c))
    }

    /// Feed one frame's verdict; returns the confirmed hero after it.
    pub fn observe(&mut self, outcome: &HudMatch) -> Option<&str> {
        match outcome {
            HudMatch::Matched { hero_id, .. } => {
                self.unknown = 0;
                self.gated_unknown = 0;
                if self.confirmed.as_deref() == Some(hero_id.as_str()) {
                    self.pending = None;
                } else {
                    let count = match &self.pending {
                        Some((h, c)) if h == hero_id => c + 1,
                        _ => 1,
                    };
                    if count >= self.n {
                        self.confirmed = Some(hero_id.clone());
                        self.pending = None;
                    } else {
                        self.pending = Some((hero_id.clone(), count));
                    }
                }
            }
            HudMatch::Rejected {
                reason: RejectReason::LowConfidence,
                ..
            } => {
                self.unknown += 1;
                if self.unknown >= UNKNOWN_FRAMES {
                    self.confirmed = None;
                    self.pending = None;
                }
            }
            HudMatch::Rejected {
                reason: RejectReason::TooDim | RejectReason::LowContrast,
                ..
            } => {
                self.gated_unknown += 1;
                if self.gated_unknown >= GATED_UNKNOWN_FRAMES {
                    self.confirmed = None;
                    self.pending = None;
                }
            }
            HudMatch::Rejected { .. } => {}
        }
        self.confirmed()
    }
}
