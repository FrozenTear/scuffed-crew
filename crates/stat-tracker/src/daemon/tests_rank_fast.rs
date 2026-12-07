//! The fast poll window after the accolade screen: when it opens and
//! closes, that the poll goes back to its regular pace, and, on a simulated
//! poll of a short rank screen, that a faster poll gets two agreeing reads
//! where the regular one gets one, and that the settle rule is as strict as
//! before.

use super::*;
use crate::daemon::rank::{RankFeed, Settled};
use crate::main_tests::*;
use chrono::Utc;
use stat_tracker::detect::match_end::OutcomeSource;
use stat_tracker::model::{RankNumber, RankTags, RankText, RankUpdate};
use std::sync::Arc;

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
    assert!(!fast.step(t0, false, false), "no accolade yet: no window");
    assert!(
        !fast.step(t0 + ms(1000), true, false),
        "the accolade screen itself keeps the regular pace"
    );
    assert!(!fast.step(t0 + ms(2500), true, false));
    assert!(fast.step(t0 + ms(4000), false, false), "it is gone: open");
    assert!(
        fast.step(t0 + ms(2500) + RANK_FAST_AFTER - ms(1), false, false),
        "still open just before its end"
    );
    assert!(
        !fast.step(t0 + ms(2500) + RANK_FAST_AFTER, false, false),
        "closed {RANK_FAST_AFTER:?} after the last accolade read"
    );
    assert!(fast.last_accolade.is_none());
    assert!(
        !fast.step(t0 + ms(2500) + RANK_FAST_AFTER + ms(500), false, false),
        "and it stays closed"
    );
}

#[test]
fn a_late_accolade_read_moves_the_window() {
    // the accolade screen flickers: a tick that misses it is no end
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    assert!(!fast.step(t0, true, false));
    assert!(fast.step(t0 + ms(1500), false, false), "a missed tick");
    assert!(!fast.step(t0 + ms(3000), true, false), "read again");
    let end = t0 + ms(3000) + RANK_FAST_AFTER;
    assert!(fast.step(end - ms(1), false, false));
    assert!(!fast.step(end, false, false));
}

#[test]
fn a_game_that_never_reads_the_accolade_screen_gets_no_window() {
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    for i in 0..40 {
        assert!(!fast.step(t0 + ms(500) * i, false, i > 20));
    }
}

#[test]
fn the_window_closes_early_when_the_held_rank_screen_settles() {
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    assert!(!fast.step(t0, true, false));
    assert!(fast.step(t0 + ms(2000), false, false));
    assert!(fast.step(t0 + ms(2500), false, true), "a rank screen held");
    assert!(fast.step(t0 + ms(3000), false, true));
    assert!(
        !fast.step(t0 + ms(3500), false, false),
        "it settled: the window is done, seconds before its end"
    );
    assert!(fast.last_accolade.is_none());
    assert!(!fast.step(t0 + ms(4000), false, false));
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
    let accolade = Some(OutcomeSource::ResultWord);
    let mut fast = RankFastPoll::default();
    // no rank feed (reader off): nothing, no window, and what the
    // post-game saves asked for stays
    assert_eq!(
        fast.sooner(&st, None, accolade, ticked, REGULAR, None),
        None
    );
    assert_eq!(
        fast.sooner(&st, None, None, ticked, REGULAR, Some(ms(900))),
        Some(ms(900))
    );
    assert!(fast.last_accolade.is_none(), "no window without a feed");
    // the accolade screen: the regular pace
    let got = fast.sooner(&st, Some(&feed), accolade, ticked, REGULAR, None);
    assert_eq!(got, None);
    // the other sources are not the accolade screen
    for source in [OutcomeSource::RankScreen, OutcomeSource::EndTitle] {
        let mut other = RankFastPoll::default();
        let got = other.sooner(&st, Some(&feed), Some(source), ticked, REGULAR, None);
        assert_eq!(got, None, "{source:?}");
        assert!(other.last_accolade.is_none(), "{source:?}");
    }
    // the tick after it: brought forward
    let next = fast
        .sooner(&st, Some(&feed), None, ticked, REGULAR, None)
        .expect("brought forward");
    assert!(
        next <= RANK_FAST_POLL && next >= RANK_FAST_FLOOR,
        "{next:?}"
    );
    // the post-game saves' step is kept when it is sooner
    assert_eq!(
        fast.sooner(&st, Some(&feed), None, ticked, REGULAR, Some(ms(120))),
        Some(ms(120))
    );
    // a poll interval of the fast pace or less is left alone
    assert_eq!(
        fast.sooner(&st, Some(&feed), None, ticked, RANK_FAST_POLL, None),
        None
    );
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
    settled: Option<Settled>,
    /// The reads the rank screen gave (frames read as the rank screen).
    reads: usize,
    /// The wait before each tick after the first, in order.
    gaps: Vec<Duration>,
}

/// Poll the post-game as the loop does, from `at` 0, the accolade screen
/// up until `accolade_end` and the rank screen from `from` to `to`. The
/// stability gate reads a word only on the second tick in a row that shows
/// its screen. While the window (when `window`) is open the next tick
/// comes [`fast_tick`] after the last, else the regular interval. `read(n)`
/// is the n-th read of the rank screen.
fn poll(
    accolade_end: Duration,
    from: Duration,
    to: Duration,
    window: bool,
    read: impl Fn(usize) -> RankUpdate,
) -> Run {
    let t0 = test_now();
    let mut fast = RankFastPoll::default();
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    let mut at = Duration::ZERO;
    let (mut acc_before, mut rank_before) = (false, false);
    let (mut reads, mut settled, mut gaps) = (0, None, Vec::new());
    // long enough to see the poll return to its regular pace
    while at < to + RANK_FAST_AFTER * 2 {
        let accolade_on = at < accolade_end;
        let rank_on = from <= at && at < to;
        let accolade = accolade_on && acc_before;
        let seen = (rank_on && rank_before).then(|| {
            reads += 1;
            Some(read(reads))
        });
        (acc_before, rank_before) = (accolade_on, rank_on);
        if let Some(done) = feed.observe(seen, Some("game"), Utc::now()) {
            settled = Some(done);
        }
        let open = fast.step(t0 + at, accolade, feed.holds_screen());
        let gap = (window && open)
            .then(|| fast_tick(TICK_COST, REGULAR))
            .flatten()
            .unwrap_or(REGULAR - TICK_COST);
        gaps.push(gap + TICK_COST);
        at += gap + TICK_COST;
    }
    if let Some(done) = feed.close() {
        settled = Some(done);
    }
    Run {
        settled,
        reads,
        gaps,
    }
}

const ACCOLADE_END: Duration = Duration::from_secs(15);

#[test]
fn a_short_rank_screen_settles_with_the_window_and_not_without() {
    // up for 2.6 s, 4.4 s after the accolade screen, between two regular
    // ticks of 1.5 s: the regular poll gets one read of it, the fast poll
    // more
    let (from, to) = (ACCOLADE_END + ms(4400), ACCOLADE_END + ms(7000));
    let slow = poll(ACCOLADE_END, from, to, false, |_| update(1));
    assert_eq!(slow.reads, 1, "{slow:?}");
    assert!(slow.settled.is_none(), "one read keeps nothing: {slow:?}");
    let quick = poll(ACCOLADE_END, from, to, true, |_| update(1));
    assert!(quick.reads >= 2, "{quick:?}");
    let settled = quick.settled.expect("two agreeing reads settle");
    assert_eq!(settled.rank, update(1));
}

#[test]
fn a_rank_screen_after_the_window_gets_the_regular_poll() {
    // the window ends 12 s after the last accolade read: the 45 s outlier
    // of the saved games is not helped, and is not hurt
    let (from, to) = (ACCOLADE_END + ms(30_000), ACCOLADE_END + ms(32_500));
    let slow = poll(ACCOLADE_END, from, to, false, |_| update(1));
    let quick = poll(ACCOLADE_END, from, to, true, |_| update(1));
    assert_eq!(quick.reads, slow.reads, "{quick:?}");
    assert_eq!(quick.settled, slow.settled);
}

#[test]
fn a_single_read_still_settles_nothing() {
    // up for 0.7 s: seen on one fast tick, read on the next, gone on the
    // third
    let from = ACCOLADE_END + ms(4900);
    let run = poll(ACCOLADE_END, from, from + ms(700), true, |_| update(1));
    assert_eq!(run.reads, 1, "{run:?}");
    assert!(run.settled.is_none(), "{run:?}");
}

#[test]
fn two_disagreeing_reads_settle_nothing() {
    let from = ACCOLADE_END + ms(4900);
    for pair in [[1, 2], [2, 1]] {
        let to = from + ms(1200);
        let run = poll(ACCOLADE_END, from, to, true, |n| update(pair[(n - 1) % 2]));
        assert_eq!(run.reads, 2, "{run:?}");
        assert!(
            run.settled.is_none(),
            "reads that disagree on every field keep none: {run:?}"
        );
    }
    // a value that changes on the newest read is not kept either
    let to = from + ms(1700);
    let run = poll(ACCOLADE_END, from, to, true, |n| {
        update(if n < 3 { 1 } else { 2 })
    });
    assert_eq!(run.reads, 3, "{run:?}");
    assert!(run.settled.is_none(), "[A, A, B] keeps nothing: {run:?}");
}

#[test]
fn the_poll_returns_to_its_regular_pace_after_the_window() {
    // no rank screen at all: fast ticks only inside the window
    let run = poll(ACCOLADE_END, ms(900_000), ms(900_001), true, |_| update(1));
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
    let run = poll(Duration::ZERO, ms(5000), ms(7500), true, |_| update(1));
    assert!(run.gaps.iter().all(|g| *g == REGULAR), "{:?}", run.gaps);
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
    // no window: the regular tick stays
    fast.retry_after_skip(&st, &mut timer, ticked, REGULAR);
    timer.tick().await;
    assert_eq!(ticked.elapsed(), REGULAR, "no window, no change");
    // an open window brings the retry forward
    assert!(!fast.step(Instant::now(), true, false));
    assert!(fast.step(Instant::now(), false, false));
    let ticked = tokio::time::Instant::now();
    fast.retry_after_skip(&st, &mut timer, ticked, REGULAR);
    timer.tick().await;
    assert_eq!(ticked.elapsed(), RANK_FAST_POLL);
    // once its end has come, the regular tick stays
    fast.last_accolade = Some(Instant::now() - RANK_FAST_AFTER);
    let ticked = tokio::time::Instant::now();
    fast.retry_after_skip(&st, &mut timer, ticked, REGULAR);
    timer.tick().await;
    assert_eq!(ticked.elapsed(), REGULAR, "past the window's end");
}
