//! A faster poll after the accolade screen, while the rank screen may come.
//!
//! The rank update screen is short. The 11 Competitive games of 30 Nov to
//! 7 Dec 2026 that kept no rank had at most one good read each, 9 of them
//! one rank screen tick, and in the saved frames of one of them the words
//! went dark 2.5 s after the screen came up. [`super::rank::settle`] keeps
//! a field only when the newest two reads agree, and the rank word is read
//! only once its crop held still since the poll before (the stability
//! wait), so a screen needs three polls: one that sees the crop, and two
//! that read it. At the regular 1.5 s poll that is a screen of 3 s or more,
//! at the post-game saves' 1 s step 2 s or more.
//!
//! This module only brings the next poll tick forward, the way the
//! post-game saves do ([`super::pregame_dump::PregameDump::post_after_decision`]).
//! The accolade screen (the poll's `OutcomeSource::ResultWord`) comes
//! first, and the rank screen follows it mostly 2 to 16 s after its last saved
//! frame (14 games of 5 and 6 Dec 2026 that kept a rank screen frame: 2, 3,
//! 3, 3, 5, 5, 6, 6, 7, 8, 12, 12, 16 and 45 s). So once a tick read the
//! accolade screen and a later tick did not, ticks come about every
//! [`RANK_FAST_POLL`] until [`RANK_FAST_AFTER`] after the last accolade
//! read. The accolade screen itself, which lasts up to about 19 s, keeps
//! the regular pace. The settle rule, the stability wait and the held reads
//! are untouched: two agreeing reads are still needed, and a single read
//! still settles nothing.
//!
//! The window:
//! - opens only after an accolade read, and a game that never reads one
//!   (a skipped accolade screen) gets none;
//! - closes [`RANK_FAST_AFTER`] after the last accolade read, or sooner
//!   when a rank screen the feed held has settled;
//! - speeds up only a route that polls every tick and takes a grab for a
//!   few milliseconds: the screencast, wayshot and X11. A per-grab
//!   screenshot route (KDE direct, the portal) keeps its pace, each grab
//!   there being a compositor render;
//! - is never slower than the regular tick, so a configured poll interval
//!   of [`RANK_FAST_POLL`] or less changes nothing.
//!
//! Nothing here reads, keeps or writes a frame, and the state is two small
//! fields, so memory stays flat. The ticks are ordinary polls: a Tab press,
//! the end-of-game decision and the recording of the game run as on any
//! tick, and without a rank feed (reader off) nothing here runs.

use super::rank::RankFeed;
use crate::*;
use std::time::Duration;

/// Time between the starts of two poll ticks while the window is open. The
/// configured poll interval floor (`POLL_INTERVAL_MS_MIN`), and two stream
/// copies apart at the default 4 fps cap (one copy per 250 ms).
pub(crate) const RANK_FAST_POLL: Duration = Duration::from_millis(500);

/// How long after the last accolade read the window stays open at most.
pub(crate) const RANK_FAST_AFTER: Duration = Duration::from_secs(12);

/// The least wait before a fast tick, when the last tick took most of
/// [`RANK_FAST_POLL`].
pub(crate) const RANK_FAST_FLOOR: Duration = Duration::from_millis(100);

/// The fast-poll window of one run of the daemon.
#[derive(Debug, Default)]
pub(crate) struct RankFastPoll {
    /// The newest tick that read the accolade screen, while its window may
    /// still be open.
    last_accolade: Option<Instant>,
    /// The feed held a rank screen on the newest tick that ran.
    held: bool,
}

impl RankFastPoll {
    /// One analyzed poll tick at `now`. `accolade` is whether it read the
    /// accolade screen, `holds_screen` whether the feed holds a rank
    /// screen. Returns whether the window is open after this tick.
    pub(crate) fn step(&mut self, now: Instant, accolade: bool, holds_screen: bool) -> bool {
        let settled = std::mem::replace(&mut self.held, holds_screen) && !holds_screen;
        if accolade {
            self.last_accolade = Some(now);
            return false;
        }
        if settled {
            self.last_accolade = None;
        }
        match self.last_accolade {
            Some(at) if now < at + RANK_FAST_AFTER => true,
            _ => {
                self.last_accolade = None;
                false
            }
        }
    }

    /// The next tick of a poll loop that just ran a tick, given what the
    /// post-game saves ask for (`other`): the sooner of the two. `source`
    /// is the tick's outcome source, `ticked` when the tick started,
    /// `regular` the poll interval. With no `feed` (rank reader off) the
    /// window is dropped and `other` stays.
    pub(crate) fn sooner(
        &mut self,
        st: &SessionState,
        feed: Option<&RankFeed>,
        source: Option<detect::match_end::OutcomeSource>,
        ticked: tokio::time::Instant,
        regular: Duration,
        other: Option<Duration>,
    ) -> Option<Duration> {
        let Some(feed) = feed else {
            *self = Self::default();
            return other;
        };
        let now = Instant::now();
        let accolade = source == Some(detect::match_end::OutcomeSource::ResultWord);
        let open = self.step(now, accolade, feed.holds_screen());
        let fast = (open && paces_fast(st, now, regular))
            .then(|| fast_tick(ticked.elapsed(), regular))
            .flatten();
        sooner_of(fast, other)
    }

    /// A poll tick that got no new stream frame reads nothing and returns
    /// before [`Self::sooner`] runs, so the regular tick would follow. While
    /// the window is open (by the clock, as nothing was read) the next tick
    /// comes at the fast pace instead, and the window's end is not moved.
    pub(crate) fn retry_after_skip(
        &self,
        st: &SessionState,
        timer: &mut tokio::time::Interval,
        ticked: tokio::time::Instant,
        regular: Duration,
    ) {
        let now = Instant::now();
        if self
            .last_accolade
            .is_some_and(|at| now < at + RANK_FAST_AFTER)
            && paces_fast(st, now, regular)
            && let Some(next) = fast_tick(ticked.elapsed(), regular)
        {
            timer.reset_after(next);
        }
    }
}

/// Whether the route can poll at the fast pace now: it polls every tick
/// (not slowed mid-match, not floored out of a match as a per-grab
/// screenshot route is) and is not one of those per-grab routes.
fn paces_fast(st: &SessionState, now: Instant, regular: Duration) -> bool {
    let route = capture::shot_route();
    !route.polls_less_out_of_a_match() && poll_divisor(st, now, route, regular) == 1
}

/// How soon the next tick should come in an open window, `since_tick` after
/// the last one started, or `None` when the regular tick (`regular` after
/// that start) comes as soon.
pub(crate) fn fast_tick(since_tick: Duration, regular: Duration) -> Option<Duration> {
    let due = RANK_FAST_POLL
        .saturating_sub(since_tick)
        .max(RANK_FAST_FLOOR);
    (due < regular.saturating_sub(since_tick)).then_some(due)
}

/// The sooner of two optional waits; `None` is no request.
pub(crate) fn sooner_of(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
#[path = "tests_rank_fast.rs"]
mod tests;
