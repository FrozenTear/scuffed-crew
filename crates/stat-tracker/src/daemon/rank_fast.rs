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
//! 3, 3, 5, 5, 6, 6, 7, 8, 12, 12, 16 and 45 s; of the 130 games of Scuffed
//! Vision's sidecars with no sampling hole over 3.5 s, 126 are within 12 s,
//! median 4 s). So once a tick read the accolade screen and a later tick
//! did not, ticks come about every [`RANK_FAST_POLL`] until
//! [`RANK_FAST_AFTER`] after the last accolade read, which is a little
//! earlier than the last saved accolade frame those figures count from. The
//! accolade screen itself, which lasts up to about 19 s, keeps the regular
//! pace. The settle rule, the stability wait and the held reads are
//! untouched: a field needs two agreeing reads, or one confident read that
//! no other read contradicts at least [`super::rank::RANK_LONE_READ_MIN_AGE`]
//! after the screen's first read ([`super::rank::settle_held`]), so a
//! screen read only once still settles nothing. The miss count that ends a rank screen is also a wall
//! time here ([`super::rank::RANK_SETTLE_GAP`]), so a gap inside one screen
//! costs the same at either pace.
//!
//! The window:
//! - opens only after an accolade read, and a game that never reads one
//!   (a skipped accolade screen) gets none;
//! - closes [`RANK_FAST_AFTER`] after the last accolade read, or sooner
//!   when the store took a rank (a screen that settled with no rank
//!   stored, or none yet, keeps the window);
//! - speeds up only a route that polls every tick: the screencast, wayshot
//!   and X11, and only for a tick whose frame came from that route. A
//!   per-grab screenshot route (KDE direct, the portal) keeps its pace, each
//!   grab there being a compositor render, and so does a screencast that
//!   fell back to a screenshot for the tick. A stream that pauses between
//!   grabs (niri, KWin 6.1+) may wait up to about a second for the frame a
//!   resume brings, so a tick there can run longer than [`RANK_FAST_POLL`],
//!   and the next one then comes after [`RANK_FAST_FLOOR`] at the least;
//! - is never slower than the regular tick, so a configured poll interval
//!   of [`RANK_FAST_POLL`] or less changes nothing;
//! - sees only ticks whose analysis ran: a failed one neither opens, moves
//!   nor closes it, and keeps the regular tick.
//!
//! It opens after every accolade read, Quick Play and Arcade too. A
//! confident Competitive title is usually read by then, but the title pack
//! knows only Competitive titles, so a Quick Play or Arcade title reads as
//! unsure, the same as a Competitive title the read missed, and the window
//! does not gate on the queue: those games get about 16 extra grabs that
//! read no rank screen.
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
    /// [`RankFeed::stored_count`] on the newest tick that ran.
    stored: u32,
}

impl RankFastPoll {
    /// One analyzed poll tick at `now`. `accolade` is whether it read the
    /// accolade screen, `stored` the feed's [`RankFeed::stored_count`]
    /// after the tick. Returns whether the window is open after this tick.
    pub(crate) fn step(&mut self, now: Instant, accolade: bool, stored: u32) -> bool {
        let took_rank = std::mem::replace(&mut self.stored, stored) != stored;
        if accolade {
            self.last_accolade = Some(now);
            return false;
        }
        if took_rank {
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
    /// post-game saves ask for (`other`): the sooner of the two. `seen` is
    /// the tick's confirmed outcome source, whether its frame came from the
    /// stream, and whether rank-v1 reads that frame size, or `None` for a
    /// tick whose analysis failed (it changes nothing here). An unconfirmed
    /// source is passed as `None`, so one mid-match ResultWord does not
    /// open the window. A size rank-v1 will not read drops the window.
    /// `ticked` is when the tick started, `regular` the poll interval. With
    /// no `feed` (rank reader off) the window is dropped and `other` stays.
    pub(crate) fn sooner(
        &mut self,
        st: &SessionState,
        feed: Option<&RankFeed>,
        seen: Option<(Option<detect::match_end::OutcomeSource>, bool, bool)>,
        ticked: tokio::time::Instant,
        regular: Duration,
        other: Option<Duration>,
    ) -> Option<Duration> {
        let Some(feed) = feed else {
            *self = Self::default();
            return other;
        };
        let Some((source, from_stream, size_ok)) = seen else {
            return other;
        };
        if !size_ok {
            self.last_accolade = None;
            return other;
        }
        let now = Instant::now();
        let accolade = source == Some(detect::match_end::OutcomeSource::ResultWord);
        let open = self.step(now, accolade, feed.stored_count());
        let fast = (open && paces_fast(st, now, regular, from_stream))
            .then(|| fast_tick(ticked.elapsed(), regular))
            .flatten();
        sooner_of(fast, other)
    }

    /// A poll tick that got no new stream frame reads nothing and returns
    /// before [`Self::sooner`] runs, so the regular tick would follow. While
    /// the window is open (by the clock, as nothing was read) the next tick
    /// comes at the fast pace instead, and the window's end is not moved.
    /// Like any tick brought forward, it sets `post_regular` to the regular
    /// tick it comes before ([`tick_brought_forward_too_soon`]). A reused
    /// frame is a stream frame.
    pub(crate) fn retry_after_skip(
        &self,
        st: &SessionState,
        timer: &mut tokio::time::Interval,
        post_regular: &mut Option<tokio::time::Instant>,
        ticked: tokio::time::Instant,
        regular: Duration,
    ) {
        let now = Instant::now();
        if self
            .last_accolade
            .is_some_and(|at| now < at + RANK_FAST_AFTER)
            && paces_fast(st, now, regular, true)
            && let Some(next) = fast_tick(ticked.elapsed(), regular)
        {
            timer.reset_after(next);
            *post_regular = Some(ticked + regular);
        }
    }
}

/// Whether the route can poll at the fast pace now: it polls every tick
/// (not slowed mid-match, not floored out of a match as a per-grab
/// screenshot route is), is not one of those per-grab routes, and the
/// tick's frame was not a screenshot taken instead of the stream's.
pub(crate) fn paces_fast(
    st: &SessionState,
    now: Instant,
    regular: Duration,
    from_stream: bool,
) -> bool {
    paces_fast_on(
        capture::shot_route(),
        capture::stream_route_active(),
        from_stream,
        st,
        now,
        regular,
    )
}

/// [`paces_fast`] for a given `route`, with `stream_route` whether the
/// process captures through the stream, and `from_stream` whether this
/// tick's frame came from it.
pub(crate) fn paces_fast_on(
    route: capture::ShotRoute,
    stream_route: bool,
    from_stream: bool,
    st: &SessionState,
    now: Instant,
    regular: Duration,
) -> bool {
    !route.polls_less_out_of_a_match()
        && (from_stream || !stream_route)
        && poll_divisor(st, now, route, regular) == 1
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
