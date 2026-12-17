//! Frame to frame smoothing of [`HudMatch`] verdicts.

use super::HudMatch;

/// Matched frames in a row that confirm a new hero.
pub const STABLE_FRAMES: usize = 5;

/// Confirms a new hero only after `n` matched frames in a row name it.
/// Rejected frames are ignored: they neither advance nor reset a pending
/// switch. A frame naming the confirmed hero drops any pending switch.
#[derive(Clone, Debug)]
pub struct StableHeroTracker {
    n: usize,
    confirmed: Option<String>,
    pending: Option<(String, usize)>,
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
        }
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
        if let HudMatch::Matched { hero_id, .. } = outcome {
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
        self.confirmed()
    }
}
