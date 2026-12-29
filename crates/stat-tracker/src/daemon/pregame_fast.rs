//! A faster poll while a pre-game screen is up.
//!
//! Map vote, Preferred Hero and hero ban each need two agreeing polls:
//! the first sighting only primes the top-crop stability gate
//! (`frame/stability.rs`, `detect/match_start.rs`), the second can
//! confirm. At the regular 1.5 s poll that second read is 1.5 to 3 s
//! after the screen appears. This window brings the next tick forward to
//! about [`PREGAME_FAST_POLL`], the same pace as the rank window after
//! the accolade screen, so the second read comes sooner. The two-poll
//! confirm is unchanged: a single read still never confirms.
//!
//! The window:
//! - opens on the first sighting of a pre-game gate, or on a confirmed
//!   map vote, Preferred Hero or hero ban;
//! - stays open while those screens are still up;
//! - closes when the pre-game ends, a game starts, hero select is the
//!   confirmed screen, or [`PREGAME_FAST_CAP`] after it opened;
//! - is never slower than the regular tick, so a configured poll of
//!   [`PREGAME_FAST_POLL`] or less changes nothing;
//! - uses the same route and mid-match pace rules as the rank window:
//!   a slowed mid-match cadence is never sped up, and a per-grab
//!   screenshot route keeps its pace;
//! - sees only ticks whose analysis ran. A failed one neither opens,
//!   moves nor closes it.
//!
//! Tabbed-out pre-game polls and the focus gate are unchanged: a paused
//! tick never reaches this window, and a tabbed-out tick still only
//! reads the phase.

use super::rank_fast::{paces_fast, sooner_of};
use crate::*;
use std::time::Duration;

/// Time between the starts of two poll ticks while the window is open.
/// Same pace as the rank fast window.
pub(crate) const PREGAME_FAST_POLL: Duration = super::rank_fast::RANK_FAST_POLL;

/// How long the window stays open at most, from the tick that opened it.
/// Map vote is the shortest start screen (~15 s); vote, Preferred Hero
/// and ban together fit well inside this. Once the cap hits, the window
/// stays closed until a non-pre-game sighting, so a stuck gate cannot
/// open a fresh 90 s window on the next tick.
pub(crate) const PREGAME_FAST_CAP: Duration = Duration::from_secs(90);

/// The least wait before a fast tick, when the last tick took most of
/// [`PREGAME_FAST_POLL`].
pub(crate) const PREGAME_FAST_FLOOR: Duration = super::rank_fast::RANK_FAST_FLOOR;

/// What this poll tick saw of the pre-game screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sighting {
    None,
    /// Pixel gate passed, stability deferred the confirm.
    Pending,
    MapVote,
    PreferredHero,
    HeroBan,
    HeroSelect,
    InGame,
}

impl Sighting {
    /// This tick's sighting. `pending` is a first sighting of the phase
    /// top crop: the gate passed and the two-poll confirm deferred.
    pub(crate) fn of_tick(
        analysis_ok: bool,
        phase: &detect::GamePhase,
        stability: &detect::stability::FrameStability,
    ) -> Self {
        let pending = analysis_ok
            && matches!(phase, detect::GamePhase::Unknown)
            && stability.first_seen("phase_top");
        Self::from_phase(phase, pending)
    }

    /// Confirmed pre-game phases, or a deferred first sighting.
    pub(crate) fn from_phase(phase: &detect::GamePhase, pending: bool) -> Self {
        match phase {
            detect::GamePhase::MapVote { .. } => Self::MapVote,
            detect::GamePhase::PreferredHero => Self::PreferredHero,
            detect::GamePhase::HeroBan => Self::HeroBan,
            detect::GamePhase::HeroSelect => Self::HeroSelect,
            detect::GamePhase::InGame => Self::InGame,
            detect::GamePhase::Unknown if pending => Self::Pending,
            detect::GamePhase::Unknown => Self::None,
        }
    }

    fn keeps_window(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::MapVote | Self::PreferredHero | Self::HeroBan
        )
    }
}

/// The pre-game fast-poll window of one run of the daemon.
#[derive(Debug, Default)]
pub(crate) struct PregameFastPoll {
    /// When the window opened, while it may still be open.
    opened: Option<Instant>,
    /// Set when the cap ends the window. Cleared only when a
    /// non-keeping sighting shows the pre-game phase is gone.
    capped: bool,
}

impl PregameFastPoll {
    /// One analyzed poll tick at `now`. Returns whether the window is
    /// open after this tick.
    pub(crate) fn step(&mut self, now: Instant, seen: Sighting) -> bool {
        if seen.keeps_window() {
            if self.capped {
                return false;
            }
            let opened = *self.opened.get_or_insert(now);
            if now >= opened + PREGAME_FAST_CAP {
                self.opened = None;
                self.capped = true;
                return false;
            }
            return true;
        }
        self.opened = None;
        self.capped = false;
        false
    }

    fn open_at(&self, now: Instant) -> bool {
        self.opened.is_some_and(|at| now < at + PREGAME_FAST_CAP)
    }

    /// The next tick of a poll loop that just ran a tick. `seen` is the
    /// tick's sighting and whether its frame came from the stream, or
    /// `None` for a tick whose analysis failed. `ticked` is when the tick
    /// started, `regular` the poll interval, `other` what an earlier
    /// window already asked for.
    pub(crate) fn sooner(
        &mut self,
        st: &SessionState,
        seen: Option<(Sighting, bool)>,
        ticked: tokio::time::Instant,
        regular: Duration,
        other: Option<Duration>,
    ) -> Option<Duration> {
        let Some((seen, from_stream)) = seen else {
            return other;
        };
        let now = Instant::now();
        let open = self.step(now, seen);
        let fast = (open && paces_fast(st, now, regular, from_stream))
            .then(|| fast_tick(ticked.elapsed(), regular))
            .flatten();
        sooner_of(fast, other)
    }

    /// A poll tick that got no new stream frame reads nothing. While the
    /// window is open by the clock, the next tick comes at the fast pace.
    pub(crate) fn retry_after_skip(
        &self,
        st: &SessionState,
        timer: &mut tokio::time::Interval,
        post_regular: &mut Option<tokio::time::Instant>,
        ticked: tokio::time::Instant,
        regular: Duration,
    ) {
        let now = Instant::now();
        if self.open_at(now)
            && paces_fast(st, now, regular, true)
            && let Some(next) = fast_tick(ticked.elapsed(), regular)
        {
            timer.reset_after(next);
            *post_regular = Some(ticked + regular);
        }
    }
}

/// How soon the next tick should come, or `None` when the regular tick
/// comes as soon. Same floor and "never slower than regular" rule as the
/// rank window.
pub(crate) fn fast_tick(since_tick: Duration, regular: Duration) -> Option<Duration> {
    let due = PREGAME_FAST_POLL
        .saturating_sub(since_tick)
        .max(PREGAME_FAST_FLOOR);
    (due < regular.saturating_sub(since_tick)).then_some(due)
}

#[cfg(test)]
#[path = "tests_pregame_fast.rs"]
mod tests;
