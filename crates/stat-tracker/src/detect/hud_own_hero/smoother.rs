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

/// Confirms a new hero only after `n` matched frames in a row name it.
/// Gate rejects (dead, Tab, flat) and close calls between two learned heroes
/// ([`RejectReason::LowMargin`]) are ignored: they neither advance nor
/// reset a pending switch. A frame naming the confirmed hero drops any
/// pending switch. [`UNKNOWN_FRAMES`] low-confidence frames in a row (a
/// matched frame resets that count) drop the confirmed hero and any
/// pending switch.
#[derive(Clone, Debug)]
pub struct StableHeroTracker {
    n: usize,
    confirmed: Option<String>,
    pending: Option<(String, usize)>,
    unknown: usize,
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
        }
    }

    /// Forget everything seen: no confirmed hero, no pending switch. Called
    /// at the start and the end of each game, so one game's hero never
    /// carries into the next.
    pub fn reset(&mut self) {
        self.confirmed = None;
        self.pending = None;
        self.unknown = 0;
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
            HudMatch::Rejected { .. } => {}
        }
        self.confirmed()
    }
}
