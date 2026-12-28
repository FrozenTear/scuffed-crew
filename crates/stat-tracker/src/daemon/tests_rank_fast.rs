//! The fast poll window after the accolade screen: when it opens and
//! closes, that the poll goes back to its regular pace, and, on a simulated
//! poll of a short rank screen, that a faster poll gets two agreeing reads
//! where the regular one gets one, and that the settle rule is as strict as
//! before.

use super::*;
use crate::daemon::rank::{RANK_SETTLE_GAP, RankFeed, Settled};
use crate::main_tests::*;
use chrono::Utc;
use stat_tracker::detect::match_end::OutcomeSource;
use stat_tracker::model::{RankNumber, RankTags, RankText, RankUpdate};
use std::sync::Arc;
use std::time::Instant;

const REGULAR: Duration = Duration::from_millis(1500);
/// What a tick takes: the grab and the read.
const TICK_COST: Duration = Duration::from_millis(50);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// ---- the window ----

#[test]
fn the_window_opens_after_the_accolade_screen_and_closes_after_its_time() {
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    assert!(!fast.step(t0, false, 0), "no accolade yet: no window");
    assert!(
        !fast.step(t0 + ms(1000), true, 0),
        "the accolade screen itself keeps the regular pace"
    );
    assert!(!fast.step(t0 + ms(2500), true, 0));
    assert!(fast.step(t0 + ms(4000), false, 0), "it is gone: open");
    assert!(
        fast.step(t0 + ms(2500) + RANK_FAST_AFTER - ms(1), false, 0),
        "still open just before its end"
    );
    assert!(
        !fast.step(t0 + ms(2500) + RANK_FAST_AFTER, false, 0),
        "closed {RANK_FAST_AFTER:?} after the last accolade read"
    );
    assert!(fast.last_accolade.is_none());
    assert!(
        !fast.step(t0 + ms(2500) + RANK_FAST_AFTER + ms(500), false, 0),
        "and it stays closed"
    );
}

#[test]
fn a_late_accolade_read_moves_the_window() {
    // the accolade screen flickers: a tick that misses it is no end
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    assert!(!fast.step(t0, true, 0));
    assert!(fast.step(t0 + ms(1500), false, 0), "a missed tick");
    assert!(!fast.step(t0 + ms(3000), true, 0), "read again");
    let end = t0 + ms(3000) + RANK_FAST_AFTER;
    assert!(fast.step(end - ms(1), false, 0));
    assert!(!fast.step(end, false, 0));
}

#[test]
fn a_game_that_never_reads_the_accolade_screen_gets_no_window() {
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    for i in 0..40 {
        assert!(!fast.step(t0 + ms(500) * i, false, i / 7));
    }
}

#[test]
fn the_window_closes_early_only_when_the_store_took_a_rank() {
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    assert!(!fast.step(t0, true, 0));
    assert!(fast.step(t0 + ms(2000), false, 0));
    assert!(fast.step(t0 + ms(2500), false, 0), "a rank screen held");
    assert!(
        !fast.step(t0 + ms(3500), false, 1),
        "the store took a rank: the window is done, seconds before its end"
    );
    assert!(fast.last_accolade.is_none());
    assert!(!fast.step(t0 + ms(4000), false, 1));
}

#[test]
fn a_screen_that_settled_nothing_keeps_the_window_open() {
    // one read, or reads that disagree: the feed lets go of the screen
    // (the stored count stays) and the returning screen still needs its
    // second read
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    assert!(!fast.step(t0, true, feed.stored_count()));
    let (a, b) = (Some(Some(update(1))), Some(Some(update(2))));
    let (now, mono0) = (Utc::now(), Instant::now());
    for (i, seen) in [a, b, None, None, None].into_iter().enumerate() {
        feed.observe(
            seen,
            Some("game"),
            now + chrono::Duration::seconds(3 * i as i64),
            mono0 + Duration::from_secs(3 * i as u64),
        );
        assert!(
            fast.step(t0 + ms(2000 + 500 * i as u64), false, feed.stored_count()),
            "tick {i}"
        );
    }
    assert!(!feed.holds_screen(), "the disagreeing reads were let go");
    assert_eq!(feed.stored_count(), 0);
}

/// A store that takes every rank update (`true`) or none (`false`).
struct Takes(bool);

impl crate::daemon::rank::RankStore for Takes {
    async fn attach_rank_update(
        &self,
        _session_id: &str,
        _rank: &RankUpdate,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        Ok(self.0)
    }
}

#[tokio::test]
async fn a_rank_the_store_took_closes_the_window_through_the_loop_step() {
    // the feed counts a rank only when the store took it, and the loop
    // step sees that count change and closes the window before its end
    let st = session(None, test_now());
    let accolade = Some((Some(OutcomeSource::ResultWord), true, true));
    let none = Some((None, true, true));
    for took in [true, false] {
        let mut feed = RankFeed::with_read(Arc::new(|_| None));
        let mut fast = RankFastPoll::default();
        let ticked = tokio::time::Instant::now();
        let step = |fast: &mut RankFastPoll,
                    feed: &RankFeed,
                    seen: Option<(Option<OutcomeSource>, bool, bool)>| {
            fast.sooner(&st, Some(feed), seen, ticked, REGULAR, None)
        };
        assert_eq!(step(&mut fast, &feed, accolade), None, "{took}");
        assert!(step(&mut fast, &feed, none).is_some(), "{took}: open");
        let (now, mono0) = (Utc::now(), Instant::now());
        feed.observe(Some(Some(update(1))), Some("game"), now, mono0);
        let later = now + chrono::Duration::seconds(1);
        feed.observe(
            Some(Some(update(1))),
            Some("game"),
            later,
            mono0 + Duration::from_secs(1),
        );
        let stored = crate::daemon::rank::close(&mut feed, &Takes(took), None).await;
        assert_eq!(stored, took);
        assert_eq!(feed.stored_count(), u32::from(took), "{took}");
        let after = step(&mut fast, &feed, none);
        if took {
            assert_eq!(after, None, "the store took a rank: closed");
            assert!(fast.last_accolade.is_none());
        } else {
            assert!(after.is_some(), "nothing stored: still open");
        }
    }
}

// ---- the pace ----

#[test]
fn an_open_window_ticks_about_every_half_second_and_never_slower_than_regular() {
    assert_eq!(fast_tick(TICK_COST, REGULAR), Some(ms(450)));
    // a tick that took most of the step waits the floor
    assert_eq!(fast_tick(ms(480), REGULAR), Some(RANK_FAST_FLOOR));
    assert_eq!(fast_tick(ms(900), REGULAR), Some(RANK_FAST_FLOOR));
    // the regular tick comes as soon, or sooner: nothing is brought forward
    assert_eq!(fast_tick(TICK_COST, RANK_FAST_POLL), None);
    assert_eq!(fast_tick(TICK_COST, ms(500)), None);
    assert_eq!(fast_tick(TICK_COST, ms(400)), None);
    assert_eq!(fast_tick(ms(1400), REGULAR), None, "regular is 100 ms away");
}

#[test]
fn the_sooner_of_two_requests_wins() {
    assert_eq!(sooner_of(None, None), None);
    assert_eq!(sooner_of(Some(ms(450)), None), Some(ms(450)));
    assert_eq!(sooner_of(None, Some(ms(900))), Some(ms(900)));
    assert_eq!(sooner_of(Some(ms(450)), Some(ms(900))), Some(ms(450)));
    assert_eq!(sooner_of(Some(ms(900)), Some(ms(450))), Some(ms(450)));
}

#[test]
fn the_loop_step_brings_the_tick_forward_only_with_a_feed_after_an_accolade() {
    let now = test_now();
    let ticked = tokio::time::Instant::now();
    let st = session(None, now);
    let feed = RankFeed::with_read(Arc::new(|_| None));
    let accolade = Some((Some(OutcomeSource::ResultWord), true, true));
    let none = Some((None, true, true)); // an analyzed tick that read no outcome screen
    let mut fast = RankFastPoll::default();
    // no rank feed (reader off): nothing, no window, and what the
    // post-game saves asked for stays
    assert_eq!(
        fast.sooner(&st, None, accolade, ticked, REGULAR, None),
        None
    );
    assert_eq!(
        fast.sooner(&st, None, none, ticked, REGULAR, Some(ms(900))),
        Some(ms(900))
    );
    assert!(fast.last_accolade.is_none(), "no window without a feed");
    // the accolade screen: the regular pace
    let got = fast.sooner(&st, Some(&feed), accolade, ticked, REGULAR, None);
    assert_eq!(got, None);
    // the other sources are not the accolade screen
    for source in [OutcomeSource::RankScreen, OutcomeSource::EndTitle] {
        let mut other = RankFastPoll::default();
        let got = other.sooner(
            &st,
            Some(&feed),
            Some((Some(source), true, true)),
            ticked,
            REGULAR,
            None,
        );
        assert_eq!(got, None, "{source:?}");
        assert!(other.last_accolade.is_none(), "{source:?}");
    }
    // the tick after it: brought forward
    let next = fast
        .sooner(&st, Some(&feed), none, ticked, REGULAR, None)
        .expect("brought forward");
    assert!(
        next <= RANK_FAST_POLL && next >= RANK_FAST_FLOOR,
        "{next:?}"
    );
    // the post-game saves' step is kept when it is sooner
    assert_eq!(
        fast.sooner(&st, Some(&feed), none, ticked, REGULAR, Some(ms(120))),
        Some(ms(120))
    );
    // a poll interval of the fast pace or less is left alone
    assert_eq!(
        fast.sooner(&st, Some(&feed), none, ticked, RANK_FAST_POLL, None),
        None
    );
    // a tick whose analysis failed says nothing: the regular tick stays
    // (or what the saves asked for), and it neither opens nor closes the
    // window
    assert_eq!(
        fast.sooner(&st, Some(&feed), None, ticked, REGULAR, None),
        None
    );
    assert_eq!(
        fast.sooner(&st, Some(&feed), None, ticked, REGULAR, Some(ms(900))),
        Some(ms(900))
    );
    let mut failed = RankFastPoll::default();
    assert_eq!(
        failed.sooner(&st, Some(&feed), None, ticked, REGULAR, None),
        None
    );
    assert!(
        failed.last_accolade.is_none(),
        "no window from a failed tick"
    );
    assert!(fast.last_accolade.is_some(), "and none closed by one");
}

#[test]
fn an_unconfirmed_result_word_does_not_open_the_window() {
    // The poll loop passes the source only when the tick confirmed it.
    // One mid-match ResultWord is unconfirmed, so the window sees no
    // accolade and stays closed.
    let now = test_now();
    let ticked = tokio::time::Instant::now();
    let st = session(None, now);
    let feed = RankFeed::with_read(Arc::new(|_| None));
    let source = Some(OutcomeSource::ResultWord);
    let unconfirmed = Some((source.filter(|_| false), true, true));
    let confirmed = Some((source.filter(|_| true), true, true));
    let mut fast = RankFastPoll::default();
    assert_eq!(
        fast.sooner(&st, Some(&feed), unconfirmed, ticked, REGULAR, None),
        None
    );
    assert!(fast.last_accolade.is_none());
    assert_eq!(
        fast.sooner(&st, Some(&feed), unconfirmed, ticked, REGULAR, None),
        None,
        "no confirmed accolade: the next tick stays regular"
    );
    let _ = fast.sooner(&st, Some(&feed), confirmed, ticked, REGULAR, None);
    assert!(
        fast.last_accolade.is_some(),
        "a confirmed result word opens the window"
    );
}

#[test]
fn an_unsupported_frame_size_does_not_open_the_window() {
    let now = test_now();
    let ticked = tokio::time::Instant::now();
    let st = session(None, now);
    let feed = RankFeed::with_read(Arc::new(|_| None));
    let accolade = Some((Some(OutcomeSource::ResultWord), true, false));
    let none = Some((None, true, false));
    let mut fast = RankFastPoll::default();
    assert_eq!(
        fast.sooner(&st, Some(&feed), accolade, ticked, REGULAR, None),
        None
    );
    assert!(
        fast.last_accolade.is_none(),
        "rank-v1 cannot read this size: no window"
    );
    assert_eq!(
        fast.sooner(&st, Some(&feed), none, ticked, REGULAR, None),
        None
    );
    assert!(stat_tracker::shadow::rank::game::reads_frame_size(
        1920, 1080
    ));
    assert!(stat_tracker::shadow::rank::game::reads_frame_size(
        stat_tracker::shadow::rank::FRAME_W,
        stat_tracker::shadow::rank::FRAME_H
    ));
    assert!(!stat_tracker::shadow::rank::game::reads_frame_size(
        2560, 1080
    ));
    assert!(!stat_tracker::shadow::rank::game::reads_frame_size(
        2560, 1600
    ));
    assert!(!stat_tracker::shadow::rank::game::reads_frame_size(
        3840, 2160
    ));
}

#[test]
fn a_supported_1080p_frame_can_open_the_window() {
    let now = test_now();
    let ticked = tokio::time::Instant::now();
    let st = session(None, now);
    let feed = RankFeed::with_read(Arc::new(|_| None));
    assert!(stat_tracker::shadow::rank::game::reads_frame_size(
        1920, 1080
    ));
    let accolade = Some((Some(OutcomeSource::ResultWord), true, true));
    let none = Some((None, true, true));
    let mut fast = RankFastPoll::default();
    assert_eq!(
        fast.sooner(&st, Some(&feed), accolade, ticked, REGULAR, None),
        None
    );
    assert!(
        fast.last_accolade.is_some(),
        "1080p is a size rank-v1 reads"
    );
    let next = fast
        .sooner(&st, Some(&feed), none, ticked, REGULAR, None)
        .expect("brought forward");
    assert!(next <= RANK_FAST_POLL && next >= RANK_FAST_FLOOR);
}

#[test]
fn only_a_route_that_polls_every_tick_with_a_stream_frame_paces_fast() {
    use stat_tracker::capture::ShotRoute;
    let now = test_now();
    let st = session(None, now);
    let on = |route, stream_route, from_stream| {
        paces_fast_on(
            route,
            stream_route,
            from_stream,
            &st,
            Instant::now(),
            REGULAR,
        )
    };
    // the stream, wayshot and X11 (route None)
    assert!(on(ShotRoute::None, true, true), "screencast");
    assert!(on(ShotRoute::None, false, false), "wayshot or X11");
    // a per-grab screenshot route keeps its pace
    for stream_route in [false, true] {
        assert!(!on(ShotRoute::Kwin, stream_route, false), "KDE direct");
        assert!(!on(ShotRoute::Portal, stream_route, false), "portal");
    }
    // a screencast whose tick took a screenshot instead keeps its pace
    assert!(!on(ShotRoute::None, true, false), "fallback shot");
}

#[test]
fn the_slow_mid_match_cadence_is_never_sped_up() {
    use stat_tracker::capture::ShotRoute;
    // a mid-match game whose outcome is not known polls every few ticks
    // ([`poll_divisor`] over 1), on any route: the fast pace stays off
    let now = test_now();
    let st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    assert!(poll_divisor(&st, now, ShotRoute::None, REGULAR) > 1);
    assert!(!paces_fast_on(
        ShotRoute::None,
        true,
        true,
        &st,
        now,
        REGULAR
    ));
    // with no match in progress the same route polls every tick
    let idle = session(None, now);
    assert!(paces_fast_on(
        ShotRoute::None,
        true,
        true,
        &idle,
        now,
        REGULAR
    ));
}

#[test]
fn paces_fast_takes_the_route_this_process_chose() {
    use stat_tracker::capture::ShotRoute;
    // `paces_fast` is the call the loop makes: the route this process
    // chose, which the test binary never sets (no per-grab route, no
    // stream), so it is the wayshot or X11 case
    assert_eq!(capture::shot_route(), ShotRoute::None);
    assert!(!capture::stream_route_active());
    let now = test_now();
    let idle = session(None, now);
    let mid = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    for from_stream in [false, true] {
        assert!(
            paces_fast(&idle, now, REGULAR, from_stream),
            "{from_stream}"
        );
        // the slow mid-match cadence is never sped up
        assert!(
            !paces_fast(&mid, now, REGULAR, from_stream),
            "{from_stream}"
        );
        for st in [&idle, &mid] {
            assert_eq!(
                paces_fast(st, now, REGULAR, from_stream),
                paces_fast_on(ShotRoute::None, false, from_stream, st, now, REGULAR),
                "{from_stream}"
            );
        }
    }
}

// ---- the poll of a short rank screen ----

/// A rank update every field of which is set from `v`, so reads with
/// different `v` disagree on every field.
fn update(v: i64) -> RankUpdate {
    let text = |s: String| {
        Some(RankText {
            value: s,
            confidence: 0.9,
        })
    };
    let num = |n: i64| {
        Some(RankNumber {
            value: n,
            confidence: 0.9,
        })
    };
    RankUpdate {
        role: text(format!("Role{v}")),
        role_rank: text(format!("Tier{v}")),
        division: num(v),
        progress_pct: num(10 + v),
        progress_change: num(20 + v),
        change_tags: Some(RankTags {
            value: vec![format!("Tag{v}")],
            confidence: 0.9,
        }),
        higher_than_pct: num(30 + v),
        hero_sr: num(1000 + v),
        hero_sr_change: num(40 + v),
        next_mode_hint: text(format!("Hint{v}")),
    }
}

/// What a poll of one game's post-game screens came to.
#[derive(Debug)]
struct Run {
    /// The newest settle.
    settled: Option<Settled>,
    /// Every settle, with the poll time it came at.
    all: Vec<(Duration, Settled)>,
    /// The reads the rank screen gave (frames read as the rank screen).
    reads: usize,
    /// The wait before each tick after the first, in order.
    gaps: Vec<Duration>,
    /// The poll times the rank screen was read at.
    read_times: Vec<Duration>,
}

/// Poll the post-game as the loop does, from `at` 0, the accolade screen
/// up until `accolade_end` and the rank screen from `from` to `to`. The
/// stability gate reads a word only on the second tick in a row that shows
/// its screen. While the window (when `window`) is open the next tick
/// comes [`fast_tick`] after the last, else the regular interval. `read(n)`
/// is the n-th read of the rank screen, taken at poll time `at`. Time is the poll's own: the feed
/// sees `at` as its clock.
fn poll(
    accolade_end: Duration,
    from: Duration,
    to: Duration,
    window: bool,
    read: impl Fn(usize, Duration) -> RankUpdate,
) -> Run {
    poll_dark(accolade_end, from, to, None, window, read)
}

/// [`poll`] with the rank screen dark (a misread or a header change, so
/// the frame is not read as the rank screen) from `dark.0` to `dark.1`.
/// A screen the feed holds is read at once when it comes back, as
/// `read_rank_screen` does; a first sighting waits for the stability gate.
fn poll_dark(
    accolade_end: Duration,
    from: Duration,
    to: Duration,
    dark: Option<(Duration, Duration)>,
    window: bool,
    read: impl Fn(usize, Duration) -> RankUpdate,
) -> Run {
    let t0 = test_now();
    let (clock, mono0) = (Utc::now(), Instant::now());
    let mut fast = RankFastPoll::default();
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    let mut at = Duration::ZERO;
    let (mut acc_before, mut rank_before) = (false, false);
    let (mut reads, mut all, mut gaps) = (0, Vec::new(), Vec::new());
    let mut read_times = Vec::new();
    // long enough to see the poll return to its regular pace
    while at < to + RANK_FAST_AFTER * 2 {
        let accolade_on = at < accolade_end;
        let rank_on = from <= at && at < to && !dark.is_some_and(|(a, b)| a <= at && at < b);
        let accolade = accolade_on && acc_before;
        let seen = (rank_on && (rank_before || feed.holds_screen())).then(|| {
            reads += 1;
            read_times.push(at);
            Some(read(reads, at))
        });
        (acc_before, rank_before) = (accolade_on, rank_on);
        let now = clock + chrono::Duration::from_std(at).unwrap();
        if let Some(done) = feed.observe(seen, Some("game"), now, mono0 + at) {
            all.push((at, done));
        }
        let open = fast.step(t0 + at, accolade, feed.stored_count());
        let gap = (window && open)
            .then(|| fast_tick(TICK_COST, REGULAR))
            .flatten()
            .unwrap_or(REGULAR - TICK_COST);
        gaps.push(gap + TICK_COST);
        at += gap + TICK_COST;
    }
    if let Some(done) = feed.close() {
        all.push((at, done));
    }
    Run {
        settled: all.last().map(|(_, s)| s.clone()),
        all,
        reads,
        gaps,
        read_times,
    }
}

const ACCOLADE_END: Duration = Duration::from_secs(15);

#[test]
fn a_short_rank_screen_settles_with_the_window_and_not_without() {
    // up for 2.6 s, 4.4 s after the accolade screen, between two regular
    // ticks of 1.5 s: the regular poll gets one read of it, the fast poll
    // more
    let (from, to) = (ACCOLADE_END + ms(4400), ACCOLADE_END + ms(7000));
    let slow = poll(ACCOLADE_END, from, to, false, |_, _| update(1));
    assert_eq!(slow.reads, 1, "{slow:?}");
    assert!(slow.settled.is_none(), "one read keeps nothing: {slow:?}");
    let quick = poll(ACCOLADE_END, from, to, true, |_, _| update(1));
    assert!(quick.reads >= 2, "{quick:?}");
    let settled = quick.settled.expect("two agreeing reads settle");
    assert_eq!(settled.rank, update(1));
}

#[test]
fn a_rank_screen_after_the_window_gets_the_regular_poll() {
    // the window ends 12 s after the last accolade read: the 45 s outlier
    // of the saved games is not helped, and is not hurt
    let (from, to) = (ACCOLADE_END + ms(30_000), ACCOLADE_END + ms(32_500));
    let slow = poll(ACCOLADE_END, from, to, false, |_, _| update(1));
    let quick = poll(ACCOLADE_END, from, to, true, |_, _| update(1));
    assert_eq!(quick.reads, slow.reads, "{quick:?}");
    assert_eq!(quick.settled, slow.settled);
}

#[test]
fn a_single_read_still_settles_nothing() {
    // up for 0.7 s: seen on one fast tick, read on the next, gone on the
    // third
    let from = ACCOLADE_END + ms(4900);
    let run = poll(ACCOLADE_END, from, from + ms(700), true, |_, _| update(1));
    assert_eq!(run.reads, 1, "{run:?}");
    assert!(run.settled.is_none(), "{run:?}");
}

#[test]
fn two_disagreeing_reads_settle_nothing() {
    let from = ACCOLADE_END + ms(4900);
    for pair in [[1, 2], [2, 1]] {
        let to = from + ms(1200);
        let run = poll(ACCOLADE_END, from, to, true, |n, _| {
            update(pair[(n - 1) % 2])
        });
        assert_eq!(run.reads, 2, "{run:?}");
        assert!(
            run.settled.is_none(),
            "reads that disagree on every field keep none: {run:?}"
        );
    }
    // a value that changes on the newest read is not kept either
    let to = from + ms(1700);
    let run = poll(ACCOLADE_END, from, to, true, |n, _| {
        update(if n < 3 { 1 } else { 2 })
    });
    assert_eq!(run.reads, 3, "{run:?}");
    assert!(run.settled.is_none(), "[A, A, B] keeps nothing: {run:?}");
}

#[test]
fn the_poll_returns_to_its_regular_pace_after_the_window() {
    // no rank screen at all: fast ticks only inside the window
    let run = poll(ACCOLADE_END, ms(900_000), ms(900_001), true, |_, _| {
        update(1)
    });
    let fast_ticks = run.gaps.iter().filter(|g| **g < REGULAR).count();
    let budget = (RANK_FAST_AFTER.as_millis() / RANK_FAST_POLL.as_millis()) as usize + 2;
    assert!(
        (1..=budget).contains(&fast_ticks),
        "{fast_ticks} fast ticks, at most {budget}: {:?}",
        run.gaps
    );
    // regular during the accolade screen, the fast ticks in a row, then
    // regular ones for good
    let first_fast = run.gaps.iter().position(|g| *g < REGULAR).unwrap();
    let after = run.gaps.iter().rposition(|g| *g < REGULAR).unwrap() + 1;
    assert_eq!(after - first_fast, fast_ticks, "{:?}", run.gaps);
    assert!(
        run.gaps[..first_fast].iter().all(|g| *g == REGULAR),
        "{:?}",
        run.gaps
    );
    assert!(
        run.gaps[after..].iter().all(|g| *g == REGULAR),
        "no fast tick after the window: {:?}",
        run.gaps
    );
    assert_eq!(*run.gaps.last().unwrap(), REGULAR);
}

#[test]
fn without_an_accolade_screen_the_poll_never_leaves_its_regular_pace() {
    let run = poll(Duration::ZERO, ms(5000), ms(7500), true, |_, _| update(1));
    assert!(run.gaps.iter().all(|g| *g == REGULAR), "{:?}", run.gaps);
}

// ---- a gap inside one rank screen ----

/// One rank screen from `from` for 9 s with the words dark for `dark_for`
/// from `dark_at` on. The reads before the gap are `update(1)`, those after
/// it `update(2)`: the final reads are the ones to keep.
fn gap_run(dark_at: Duration, dark_for: Duration, window: bool) -> Run {
    let from = ACCOLADE_END + ms(2000);
    let dark = (from + dark_at, from + dark_at + dark_for);
    poll_dark(
        ACCOLADE_END,
        from,
        from + ms(9000),
        Some(dark),
        window,
        |_, at| update(if at < dark.1 { 1 } else { 2 }),
    )
}

#[test]
fn a_gap_inside_one_rank_screen_settles_nothing_at_the_fast_pace() {
    // The miss count was ticks, so at a 500 ms poll a dark stretch of 1 s
    // ended the screen and settled the reads before it; the store keeps
    // the first rank of a game, so the reads after the gap were refused.
    // The budget is time now ([`RANK_SETTLE_GAP`]): every dark stretch the
    // regular poll lets through (one tick lost, 1.5 to 3 s) up to 1.8 s
    // does not split the screen here, whatever the phase of the ticks.
    for phase in [0, 130, 250, 370, 490] {
        for dark in [600, 900, 1200, 1500, 1800] {
            let run = gap_run(ms(3000 + phase), ms(dark), true);
            let kept: Vec<_> = run.all.iter().map(|(_, s)| &s.rank).collect();
            assert_eq!(
                kept,
                [&update(2)],
                "a {dark} ms gap at +{phase} ms settled early: {run:?}"
            );
            assert!(run.reads >= 4, "{run:?}");
        }
    }
}

#[test]
fn a_gap_inside_one_rank_screen_settles_nothing_at_the_regular_pace_too() {
    for phase in [0, 400, 800, 1200] {
        for dark in [600, 900, 1200] {
            let run = gap_run(ms(3000 + phase), ms(dark), false);
            let kept: Vec<_> = run.all.iter().map(|(_, s)| &s.rank).collect();
            assert_eq!(kept, [&update(2)], "{dark} ms at +{phase} ms: {run:?}");
        }
    }
}

#[test]
fn a_gone_rank_screen_settles_after_the_same_wall_time_at_either_pace() {
    // the screen leaves for good after its newest read: the regular poll
    // settles on its second missed tick, 3 s later, and the fast one when
    // [`RANK_SETTLE_GAP`] has passed, not sooner
    let from = ACCOLADE_END + ms(2000);
    // long enough that the regular 1.5 s poll, after the stability wait,
    // still gets two agreeing reads
    let to = from + ms(5000);
    for (window, early, late) in [
        (false, REGULAR * 2, REGULAR * 2),
        (true, RANK_SETTLE_GAP, RANK_SETTLE_GAP + RANK_FAST_POLL),
    ] {
        let run = poll(ACCOLADE_END, from, to, window, |_, _| update(1));
        assert_eq!(run.all.len(), 1, "{run:?}");
        let (settled_at, settled) = &run.all[0];
        assert_eq!(settled.rank, update(1));
        let quiet = *settled_at - *run.read_times.last().expect("read");
        assert!(
            quiet >= early && quiet <= late,
            "window {window}: settled {quiet:?} after the newest read, wanted {early:?} to {late:?}"
        );
    }
}

// ---- the call sites in the poll loop ----

#[test]
fn the_poll_loop_calls_the_window_where_these_tests_assume() {
    // a call left out or moved would pass every behavior test above
    let src: String = include_str!("event_loop.rs").split_whitespace().collect();
    let at = |needle: &str| {
        assert_eq!(src.matches(needle).count(), 1, "{needle} once");
        src.find(needle).expect("counted above")
    };
    let made = at("letmutrank_fast=daemon::rank_fast::RankFastPoll::default();");
    // the reused-frame skip: retried at the fast pace, then on to the
    // next tick
    let skip = at(
        "log_reused_frame_skip();rank_fast.retry_after_skip(&st,&mutpoll_timer,&mutpost_regular_tick,ticked,poll_interval);pregame_fast.retry_after_skip(&st,&mutpoll_timer,&mutpost_regular_tick,ticked,poll_interval);continue;",
    );
    // after the post-game saves' request, merged with it, and the timer
    // and the regular tick it comes before set from the result; a tick
    // whose analysis failed and a frame that was not the stream's are told
    let saves = at("PregameDump::post_after_decision(");
    let sooner = at(
        "letsooner=rank_fast.sooner(&st,rank_feed.as_ref(),analysis_ok.then(||(tick.source.filter(|_|tick.signal_confirmed),captured.stream.is_some(),stat_tracker::shadow::rank::game::reads_frame_size(frame_size.0,frame_size.1))),ticked,poll_interval,sooner);",
    );
    let set = at(
        "ifletSome(next)=sooner{poll_timer.reset_after(next);post_regular_tick=Some(ticked+poll_interval);}",
    );
    assert!(made < skip && skip < saves && saves < sooner && sooner < set);
}

// ---- a tick with no new frame ----

#[tokio::test(start_paused = true)]
async fn a_tick_without_a_new_frame_retries_at_the_fast_pace_inside_the_window_only() {
    let now = test_now();
    let st = session(None, now);
    let mut timer = tokio::time::interval(REGULAR);
    timer.tick().await; // the first tick is at once
    let ticked = tokio::time::Instant::now();
    let mut fast = RankFastPoll::default();
    let mut post = None;
    // no window: the regular tick stays
    fast.retry_after_skip(&st, &mut timer, &mut post, ticked, REGULAR);
    timer.tick().await;
    assert_eq!(ticked.elapsed(), REGULAR, "no window, no change");
    assert_eq!(post, None);
    // an open window brings the retry forward
    assert!(!fast.step(Instant::now(), true, 0));
    assert!(fast.step(Instant::now(), false, 0));
    let ticked = tokio::time::Instant::now();
    fast.retry_after_skip(&st, &mut timer, &mut post, ticked, REGULAR);
    timer.tick().await;
    assert_eq!(ticked.elapsed(), RANK_FAST_POLL);
    assert_eq!(
        post,
        Some(ticked + REGULAR),
        "the regular tick it came before, as for any tick brought forward"
    );
    post = None;
    // once its end has come, the regular tick stays
    fast.last_accolade = Some(Instant::now() - RANK_FAST_AFTER);
    let ticked = tokio::time::Instant::now();
    fast.retry_after_skip(&st, &mut timer, &mut post, ticked, REGULAR);
    timer.tick().await;
    assert_eq!(ticked.elapsed(), REGULAR, "past the window's end");
    assert_eq!(post, None);
}
