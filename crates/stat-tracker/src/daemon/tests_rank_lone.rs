//! The lone-read fallback of [`settle_held`]: a rank screen with no pair of
//! reads that agree still keeps the fields of one confident read taken late
//! after the screen's first read that no other read disagrees with, and
//! nothing else changes.

use super::tests::{MENU, PROGRESSION, RANK, first_seen_on, lit_word_crop, poll_at, shows};
use super::*;
use crate::SessionState;
use crate::daemon::focus::{GateDecision, poll_pause};
use crate::main_tests::{session, test_now};
use stat_tracker::detect::stability::FrameStability;
use stat_tracker::shadow::rank::OPEN_CONFIDENCE;

fn n(value: i64, confidence: f32) -> Option<RankNumber> {
    Some(RankNumber { value, confidence })
}

fn t(value: &str, confidence: f32) -> Option<RankText> {
    Some(RankText {
        value: value.to_string(),
        confidence,
    })
}

/// A full read with every field at confidence `c`.
fn read(pct: i64, c: f32) -> RankUpdate {
    RankUpdate {
        role: t("Support", c),
        role_rank: t("Diamond", c),
        division: n(3, c),
        progress_pct: n(pct, c),
        progress_change: n(-15, c),
        change_tags: Some(RankTags {
            value: vec!["Defeat".to_string()],
            confidence: c,
        }),
        higher_than_pct: n(88, c),
        hero_sr: n(3412, c),
        hero_sr_change: n(21, c),
        next_mode_hint: t("COMPETITIVE: ROLE QUEUE", c),
    }
}

/// Confident enough for the gate, and below it.
fn sure() -> f32 {
    (RANK_LONE_READ_MIN_CONFIDENCE + 1.0) / 2.0
}
fn weak() -> f32 {
    RANK_LONE_READ_MIN_CONFIDENCE - 0.05
}

/// The monotonic time a test's poll time stands for: the same spacing on the
/// monotonic clock, from one fixed pair of times per thread, so a test that
/// sets its poll times sets the lone-read age the same way.
pub(super) fn mono(now: DateTime<Utc>) -> Instant {
    thread_local! {
        static BASE: (Instant, DateTime<Utc>) = (Instant::now(), Utc::now());
    }
    BASE.with(|&(base, wall)| match (now - wall).to_std() {
        Ok(after) => base + after,
        Err(_) => base
            .checked_sub((wall - now).to_std().unwrap_or_default())
            .expect("an instant before the base"),
    })
}

impl RankFeed {
    /// [`RankFeed::observe`] at the monotonic time `now` stands for
    /// ([`mono`]).
    pub(super) fn observe_at(
        &mut self,
        seen: Option<Option<RankUpdate>>,
        game: Option<&str>,
        now: DateTime<Utc>,
    ) -> Option<Settled> {
        self.observe(seen, game, now, mono(now))
    }

    /// [`RankFeed::observe_tick`] at the monotonic time `now` stands for
    /// ([`mono`]).
    pub(super) fn observe_tick_at(
        &mut self,
        seen: Option<Option<RankUpdate>>,
        held_back: bool,
        game: Option<&str>,
        now: DateTime<Utc>,
    ) -> Option<Settled> {
        self.observe_tick(seen, held_back, game, now, mono(now))
    }
}

/// The poll time `ms` milliseconds after `t0`: the clock the feed takes
/// from each tick ([`RankFeed::observe`]).
fn at(t0: DateTime<Utc>, ms: i64) -> DateTime<Utc> {
    t0 + chrono::Duration::milliseconds(ms)
}

/// [`settle_held`] with `reads` as every read of the screen, as when none
/// was pushed out of the held ticks ([`ScreenReads::of`]).
fn settle_reads(reads: &[Option<RankUpdate>], ages: &[Duration]) -> (RankUpdate, Vec<LoneField>) {
    settle_held(reads, ages, &ScreenReads::of(reads))
}

/// An early read that gives only the role rank.
fn early() -> RankUpdate {
    RankUpdate {
        role_rank: t("Diamond", 1.0),
        ..RankUpdate::default()
    }
}

fn late() -> Duration {
    RANK_LONE_READ_MIN_AGE + Duration::from_secs(1)
}

/// A rank screen as the feed holds it: the first entry (`first`, a frame
/// the end detector read as the rank screen), a break, then the held-back
/// frame after the focus pause read once at +17 s, then the screen is gone
/// (two misses 1.5 s apart, the second one past [`RANK_SETTLE_GAP`]).
fn screen(first: Option<RankUpdate>, lone: RankUpdate) -> Option<Settled> {
    let t0 = Utc::now();
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    let mut tick =
        |seen, held_back, ms| feed.observe_tick_at(seen, held_back, Some("g1"), at(t0, ms));
    assert_eq!(tick(Some(first), false, 0), None);
    assert_eq!(tick(None, false, 1_000), None);
    assert_eq!(tick(Some(Some(lone)), true, 17_000), None);
    assert_eq!(tick(None, false, 18_500), None);
    tick(None, false, 20_000)
}

/// A rank screen watched without a pause: the first entry (`first`), rank
/// screen frames rank-v1 did not read every second, the one full read at
/// +17 s, then the screen is gone (two misses 1.5 s apart, the second one
/// past [`RANK_SETTLE_GAP`]). No tick is held back.
fn steady(first: Option<RankUpdate>, lone: RankUpdate) -> Option<Settled> {
    let t0 = Utc::now();
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    let mut tick = |seen, ms| feed.observe_tick_at(seen, false, Some("g1"), at(t0, ms));
    assert_eq!(tick(Some(first), 0), None);
    for s in 1..17 {
        assert_eq!(tick(Some(None), s * 1_000), None);
    }
    assert_eq!(tick(Some(Some(lone)), 17_000), None);
    assert_eq!(tick(None, 18_500), None);
    tick(None, 20_000)
}

/// Dorado 2026-11-17: the first entry is a frame rank-v1 did not read, so
/// the one read is the screen's first read, at age zero.
fn dorado(lone: RankUpdate) -> Option<Settled> {
    screen(None, lone)
}

#[test]
fn the_dorado_case_keeps_nothing_as_its_one_read_starts_the_clock() {
    assert_eq!(dorado(read(40, 1.0)), None);
    // with no pause at all, a first entry rank-v1 did not read still does
    // not start the clock: the one read at +17 s is the first read, age zero
    assert_eq!(steady(None, read(40, 1.0)), None);
    // with an earlier read that does not disagree, the late read is still
    // the first read after the pause: the clock starts again there
    assert_eq!(screen(Some(early()), read(40, 1.0)), None);
    // with no pause the clock starts 17 s before the late read
    let s = steady(Some(early()), read(40, sure())).expect("settled with a rank");
    assert_eq!(s.session, "g1");
    assert_eq!(s.rank, read(40, sure()), "the read's own confidence");
}

#[test]
fn a_lone_read_keeps_only_its_fields_that_pass_the_confidence_gate() {
    let mut lone = read(40, sure());
    lone.hero_sr = n(3412, weak());
    lone.division = None;
    let s = steady(Some(early()), lone).expect("settled with a rank");
    assert_eq!(s.rank.hero_sr, None, "under the gate");
    assert_eq!(s.rank.division, None, "not read");
    assert_eq!(s.rank.role_rank, t("Diamond", sure()));
    // a lone read under the gate on every field keeps nothing
    assert_eq!(steady(Some(early()), read(40, weak())), None);
}

#[test]
fn a_lone_read_under_the_min_age_keeps_nothing() {
    let early = RANK_LONE_READ_MIN_AGE - Duration::from_secs(1);
    let (r, lone) = settle_reads(&[None, Some(read(40, 1.0))], &[Duration::ZERO, early]);
    assert!(r.is_empty() && lone.is_empty(), "{r:?}");
    // through the feed: a screen read once
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    feed.observe_at(Some(Some(read(40, 1.0))), Some("g1"), Utc::now());
    assert_eq!(feed.close(), None);
    // the age counts from the first read, not the previous entry
    let (r, lone) = settle_reads(&[None, Some(read(40, 1.0))], &[Duration::ZERO, late()]);
    assert_eq!(r, read(40, 1.0));
    assert_eq!(lone.len(), 10);
}

#[test]
fn two_reads_that_disagree_on_every_field_keep_nothing() {
    // Flashpoint 2026-11-14: entries=3 read=2, a transition frame
    let mut other = read(10, 1.0);
    other.role = t("Tank", 1.0);
    other.role_rank = t("Gold", 1.0);
    other.division = n(1, 1.0);
    other.progress_change = n(20, 1.0);
    other.change_tags = Some(RankTags {
        value: vec!["Victory".to_string()],
        confidence: 1.0,
    });
    other.higher_than_pct = n(40, 1.0);
    other.hero_sr = n(2100, 1.0);
    other.hero_sr_change = n(-3, 1.0);
    other.next_mode_hint = t("COMPETITIVE: 6V6 OPEN QUEUE", 1.0);
    let reads = [Some(other), None, Some(read(40, 1.0))];
    let ages = [late(), late(), late()];
    let (r, lone) = settle_reads(&reads, &ages);
    assert!(r.is_empty() && lone.is_empty(), "{r:?}");
}

#[test]
fn a_lone_read_with_another_value_anywhere_keeps_nothing_for_that_field() {
    // the older read disagrees only on the progress, and is not next to it
    let mut older = read(40, 1.0);
    older.progress_pct = n(25, 1.0);
    let reads = [Some(older), None, None, Some(read(40, 1.0))];
    let ages = [Duration::ZERO, late(), late(), late()];
    let (r, lone) = settle_reads(&reads, &ages);
    assert_eq!(r.progress_pct, None);
    assert!(!lone.iter().any(|l| l.field == "progress_pct"));
    assert_eq!(r.division, n(3, 1.0), "every other field agrees");
    // same values on both sides of a break: kept at the lower confidence
    let reads = [Some(read(40, 1.0)), None, Some(read(40, sure()))];
    let (r, _) = settle_reads(&reads, &[Duration::ZERO, late(), late()]);
    assert_eq!(r, read(40, sure()));
    let reads = [Some(read(40, weak())), None, Some(read(40, 1.0))];
    let (r, _) = settle_reads(&reads, &[Duration::ZERO, late(), late()]);
    assert!(r.is_empty(), "the lower confidence is under the gate");
}

#[test]
fn the_pair_rule_still_decides_where_it_keeps_a_field() {
    // an agreed pair stays as the pair rule keeps it, whatever the age
    for age in [Duration::ZERO, late()] {
        let reads = [Some(read(40, 0.3)), Some(read(40, 0.4))];
        let (r, lone) = settle_reads(&reads, &[age, age]);
        assert_eq!(r, settle(&reads));
        assert_eq!(r, read(40, 0.3));
        assert!(lone.is_empty());
    }
    // a pair agreed on an older value and a newer read that disagrees
    // ([A, A, B]) keeps nothing, as before: B is not alone
    let reads = [
        Some(read(72, 1.0)),
        Some(read(72, 1.0)),
        Some(read(10, 1.0)),
    ];
    let (r, lone) = settle_reads(&reads, &[late(), late(), late()]);
    assert_eq!(r.progress_pct, None);
    assert!(lone.is_empty());
    assert_eq!(r.division, n(3, 1.0));
}

#[test]
fn a_lone_read_at_exactly_the_min_age_is_kept_and_a_hair_under_is_not() {
    assert_eq!(RANK_LONE_READ_MIN_AGE, Duration::from_secs(12));
    let reads = [None, Some(read(40, 1.0))];
    let at = Duration::from_millis(12_000);
    let (r, lone) = settle_reads(&reads, &[Duration::ZERO, at]);
    assert_eq!(r, read(40, 1.0), "at the gate");
    assert_eq!(lone.len(), 10);
    let under = Duration::from_millis(11_999);
    let (r, lone) = settle_reads(&reads, &[Duration::ZERO, under]);
    assert!(r.is_empty() && lone.is_empty(), "under the gate: {r:?}");
}

#[test]
fn a_field_at_exactly_the_min_confidence_is_kept_and_a_hair_under_is_not() {
    // the same f32 the gate compares with, no rounding in between
    let at: f32 = 0.7;
    assert_eq!(at, RANK_LONE_READ_MIN_CONFIDENCE);
    let under: f32 = 0.699;
    assert!(under < RANK_LONE_READ_MIN_CONFIDENCE);
    let mut lone = read(40, 1.0);
    lone.hero_sr = n(3412, at);
    lone.division = n(3, under);
    let reads = [None, Some(lone)];
    let (r, kept) = settle_reads(&reads, &[Duration::ZERO, late()]);
    assert_eq!(r.hero_sr, n(3412, at), "at the gate");
    assert!(kept.iter().any(|l| l.field == "hero_sr"));
    assert_eq!(r.division, None, "under the gate");
    assert!(!kept.iter().any(|l| l.field == "division"));
    // a read at the gate on every field keeps every field, a hair under
    // keeps nothing
    let (r, _) = settle_reads(&[None, Some(read(40, at))], &[Duration::ZERO, late()]);
    assert_eq!(r, read(40, at));
    let (r, _) = settle_reads(&[None, Some(read(40, under))], &[Duration::ZERO, late()]);
    assert!(r.is_empty(), "{r:?}");
}

/// Numbani 2026-11-13 with a count-up read: the end detector took a
/// progression frame for the rank screen (rank-v1 rejects it), the next
/// tick missed, the focus pause, then the first tick back is held back on
/// the real rank screen 12 s after the false fire and reads values still
/// counting up, then the player leaves the screen (two misses 1.5 s apart,
/// the second one past [`RANK_SETTLE_GAP`]). Through the loop's own
/// held-back gate, as `numbani` in the rank tests runs it.
#[test]
fn a_false_fire_before_the_rank_screen_does_not_start_the_lone_read_clock() {
    // the review's scratch values; the final ones are 40 %, 3412 and +21
    let counting = RankUpdate {
        progress_pct: n(12, 1.0),
        hero_sr: n(3390, 1.0),
        hero_sr_change: n(5, 1.0),
        ..read(40, 1.0)
    };
    let mut feed = RankFeed::with_read(Arc::new(move |img: &RgbImage| {
        (img.get_pixel(0, 0).0[0] == RANK).then(|| counting.clone())
    }));
    let mut stability = FrameStability::default();
    let rank_screen = Some(OutcomeSource::RankScreen);
    let mut rank = lit_word_crop();
    rank.put_pixel(0, 0, image::Rgb([RANK, 0, 0]));
    let progression = shows(PROGRESSION);
    let menu = shows(MENU);
    let t0 = Utc::now();
    let back = RANK_LONE_READ_MIN_AGE.as_millis() as i64;
    let mut tick = |feed: &mut RankFeed, source, img: &RgbImage, ms| {
        if ms == back {
            // the focus pause before this tick: no tick reached the feed,
            // and the pause edge dropped the stability history
            stability.reset();
        }
        let first_seen = first_seen_on(img, &mut stability);
        poll_at(feed, source, first_seen, img, at(t0, ms))
    };
    let mut out = vec![
        tick(&mut feed, rank_screen, &progression, 0),
        tick(&mut feed, None, &progression, 1_000),
    ];
    assert!(feed.holds_screen(), "the false fire is held");
    out.push(tick(&mut feed, None, &rank, back));
    assert!(feed.holds_screen(), "the held-back frame was read");
    out.push(tick(&mut feed, None, &menu, back + 1_500));
    out.push(tick(&mut feed, None, &menu, back + 3_000));
    assert!(!feed.holds_screen(), "settled");
    assert!(out.iter().all(Option::is_none), "{out:?}");
}

#[test]
fn the_clock_keeps_its_start_when_the_first_read_leaves_the_held_ring() {
    let t0 = Utc::now();
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    feed.observe_at(Some(Some(early())), Some("g1"), t0);
    // more rank screen frames rank-v1 did not read than the ring holds
    for k in 1..=RANK_HELD_READS as i64 {
        feed.observe_at(Some(None), Some("g1"), at(t0, k * 500));
    }
    feed.observe_at(Some(Some(read(40, 1.0))), Some("g1"), at(t0, 17_000));
    let held = feed.held.as_ref().expect("held");
    assert_eq!(held.reads.len(), RANK_HELD_READS);
    assert!(
        held.reads.iter().all(|(r, _)| r.as_ref() != Some(&early())),
        "the first read was trimmed"
    );
    feed.observe_at(None, Some("g1"), at(t0, 18_500));
    let s = feed.observe_at(None, Some("g1"), at(t0, 20_000));
    assert_eq!(s.expect("settled").rank, read(40, 1.0));
}

/// The pause comes after the screen's first read: a held-back tick that
/// reads nothing, then the first read after it restarts the clock, so a
/// later read counts its age from there, not from the screen's first read.
#[test]
fn the_first_read_after_a_pause_restarts_the_lone_read_clock() {
    // the late read's poll time, in seconds after the screen's first read
    let run = |late_at: i64| {
        let t0 = Utc::now();
        let mut feed = RankFeed::with_read(Arc::new(|_| None));
        let mut tick = |seen, held_back, s: i64| {
            feed.observe_tick_at(seen, held_back, Some("g1"), at(t0, s * 1_000))
        };
        assert_eq!(tick(Some(Some(early())), false, 0), None);
        // the focus pause, then a held-back tick rank-v1 does not read
        assert_eq!(tick(None, true, 15), None);
        // the first read after the pause: the clock starts again here
        assert_eq!(tick(Some(Some(early())), false, 16), None);
        for at in 17..late_at {
            assert_eq!(tick(Some(None), false, at), None);
        }
        assert_eq!(tick(Some(Some(read(40, 1.0))), false, late_at), None);
        // three misses 1 s apart: the second is still under
        // RANK_SETTLE_GAP, the third is past it
        assert_eq!(tick(None, false, late_at + 1), None);
        assert_eq!(tick(None, false, late_at + 2), None, "under the gap");
        tick(None, false, late_at + 3).map(|s| s.rank)
    };
    // 27 s after the screen's first read, but 11 s after the restart
    assert_eq!(run(27), None);
    // 12 s after the restart
    assert_eq!(
        run(16 + RANK_LONE_READ_MIN_AGE.as_secs() as i64),
        Some(read(40, 1.0))
    );
}

/// A read whose monotonic time is before the first read's (the clock
/// does not go back, so only a test can inject one) is age zero, not a
/// negative age or a huge one, so it gives no lone read: the safe way.
#[test]
fn a_read_timed_before_the_first_read_has_age_zero() {
    let t0 = Utc::now();
    let first = at(t0, 20_000);
    let min_age = RANK_LONE_READ_MIN_AGE.as_millis() as i64;
    // the same read 12 s after the first read is kept
    for (when, kept) in [(t0, false), (at(first, min_age), true)] {
        let mut feed = RankFeed::with_read(Arc::new(|_| None));
        feed.observe_at(Some(Some(early())), Some("g1"), first);
        feed.observe_at(None, Some("g1"), at(first, 1_000));
        feed.observe_at(Some(Some(read(40, 1.0))), Some("g1"), when);
        let rank = feed.close().map(|s| s.rank);
        assert_eq!(rank, kept.then(|| read(40, 1.0)), "{when:?}");
    }
}

/// The Open role is fixed at [`OPEN_CONFIDENCE`] and only means no role
/// icon was seen: it stays under the lone-read floor, so a lone read never
/// stores it.
#[test]
fn a_lone_read_never_keeps_the_open_role() {
    const { assert!(OPEN_CONFIDENCE < RANK_LONE_READ_MIN_CONFIDENCE) };
    let mut lone = read(40, 1.0);
    lone.role = t("Open", OPEN_CONFIDENCE);
    let (r, kept) = settle_reads(&[None, Some(lone)], &[Duration::ZERO, late()]);
    assert_eq!(r.role, None);
    assert_eq!(r.role_rank, t("Diamond", 1.0));
    assert_eq!(kept.len(), 9);
    // what the log line names: the read's age and the confidence kept
    assert!(kept.iter().all(|l| l.age == late() && l.confidence == 1.0));
}

/// Design point: the lone read is only the fallback inside the settle the
/// gap rule already makes. A read that would qualify (13.5 s after the
/// screen's first read, confident, no other read disagrees) is not used
/// while the screen is still held: two misses under [`RANK_SETTLE_GAP`]
/// settle nothing, and the screen settles with the lone fields only once
/// the gap has passed, exactly when it would without the lone read.
#[test]
fn a_qualifying_lone_read_waits_for_the_gap_rule_to_settle() {
    assert_eq!(RANK_SETTLE_MISSES, 2);
    assert_eq!(RANK_SETTLE_GAP, Duration::from_millis(2_500));
    let t0 = Utc::now();
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    let mut tick = |seen, ms| feed.observe_tick_at(seen, false, Some("g1"), at(t0, ms));
    assert_eq!(tick(Some(Some(early())), 0), None);
    // rank screen frames rank-v1 did not read, at the 500 ms fast pace
    for k in 1..27 {
        assert_eq!(tick(Some(None), k * 500), None);
    }
    let lone_at = 13_500;
    assert!(Duration::from_millis(lone_at as u64) >= RANK_LONE_READ_MIN_AGE);
    assert_eq!(tick(Some(Some(read(40, sure()))), lone_at), None);
    // two misses at the fast pace: still under the gap, nothing settles
    assert_eq!(tick(None, lone_at + 500), None, "one miss");
    assert_eq!(
        tick(None, lone_at + 1_000),
        None,
        "two misses, but under RANK_SETTLE_GAP"
    );
    assert_eq!(
        tick(None, lone_at + 2_499),
        None,
        "three misses, a hair under RANK_SETTLE_GAP"
    );
    let s = tick(None, lone_at + 2_500).expect("settled at the gap");
    assert_eq!(s.session, "g1");
    assert_eq!(s.rank, read(40, sure()), "the lone read's fields");
    assert_eq!(s.at, at(t0, lone_at), "the newest read's time");
}

/// #1010 with the lone read: a fallback frame `focus::skip_fallback` drops
/// while another window has focus calls `focus::poll_pause` with
/// [`GateDecision::Pause`] and skips the tick. Every tick that reaches the
/// grab first passed `poll_pause` with a read (`focus::poll_skip`), so the
/// skip is always a pause edge and drops the stability history. The next
/// analyzed tick on the held screen is then held back on a first sighting,
/// and its read restarts the lone-read clock ([`Held::paused`]). So a read
/// 13.5 s after the screen's first read but 1.5 s after the skip keeps
/// nothing; the same ticks with no skip keep it. Through the real
/// `poll_pause`, the session's own `ocr_stability`, the outcome detector's
/// stability step and the loop's held-back gate.
#[test]
fn a_skipped_fallback_frame_restarts_the_lone_read_clock() {
    const EARLY: u8 = 4;
    const UNREAD: u8 = 5;
    // lit bars in the rank word crop on every rank screen frame, so the
    // stability gate has history for the crop; pixel (0, 0) (outside the
    // crop) says what rank-v1 reads
    let lit = |what: u8| {
        let mut img = lit_word_crop();
        img.put_pixel(0, 0, image::Rgb([what, 0, 0]));
        img
    };
    let run = |skip: bool| {
        let mut feed =
            RankFeed::with_read(Arc::new(|img: &RgbImage| match img.get_pixel(0, 0).0[0] {
                RANK => Some(read(40, 1.0)),
                EARLY => Some(early()),
                _ => None,
            }));
        let mut st = session(None, test_now());
        let mut paused = false;
        let t0 = Utc::now();
        // one analyzed tick: the poll's focus read, then the stability step
        // and the rank tick. The detector classifies the rank screen only
        // when the gate let the word through (no first sighting), as on a
        // real rank screen.
        let tick = |feed: &mut RankFeed,
                    st: &mut SessionState,
                    paused: &mut bool,
                    img: &RgbImage,
                    rank_screen: bool,
                    ms| {
            assert!(!poll_pause(paused, GateDecision::Read, st));
            let first_seen = first_seen_on(img, &mut st.ocr_stability);
            let source = (rank_screen && !first_seen).then_some(OutcomeSource::RankScreen);
            (
                first_seen,
                poll_at(feed, source, first_seen, img, at(t0, ms)),
            )
        };
        // the screen's first frame: a first sighting, so the detector does
        // not classify it yet and, with no screen held, nothing is read
        let (first_seen, out) = tick(&mut feed, &mut st, &mut paused, &lit(UNREAD), true, -1_500);
        assert!(first_seen);
        assert_eq!(out, None);
        assert!(!feed.holds_screen());
        let (first_seen, out) = tick(&mut feed, &mut st, &mut paused, &lit(EARLY), true, 0);
        assert!(!first_seen, "the second sighting is classified");
        assert_eq!(out, None);
        assert!(feed.holds_screen(), "the first read is held");
        for k in 1..=7 {
            let (first_seen, out) = tick(
                &mut feed,
                &mut st,
                &mut paused,
                &lit(UNREAD),
                true,
                k * 1_500,
            );
            assert!(!first_seen, "the crop has history, tick {k}");
            assert_eq!(out, None);
        }
        if skip {
            // the event loop's skip_fallback branch at 12 s: the pause edge,
            // then `continue` before any analysis or rank tick
            assert!(poll_pause(&mut paused, GateDecision::Pause, &mut st));
        }
        let (first_seen, out) = tick(&mut feed, &mut st, &mut paused, &lit(RANK), true, 13_500);
        assert_eq!(out, None);
        assert_eq!(first_seen, skip, "held back only after the skip");
        assert!(feed.holds_screen(), "the late frame was read");
        // the player leaves the screen: two misses past RANK_SETTLE_GAP
        let menu = shows(MENU);
        assert_eq!(
            tick(&mut feed, &mut st, &mut paused, &menu, false, 15_000).1,
            None
        );
        tick(&mut feed, &mut st, &mut paused, &menu, false, 16_500).1
    };
    // with no skip the read is 13.5 s after the screen's first read: kept
    let kept = run(false).expect("settled with a rank");
    assert_eq!(kept.rank, read(40, 1.0));
    // with the skip at 12 s the read restarts the clock itself (age zero,
    // 1.5 s after the skip): nothing
    assert_eq!(run(true), None);
}

/// The event loop's skip_fallback branch is the pause the test above runs:
/// `poll_pause` with [`GateDecision::Pause`], then `continue` before the
/// tick reaches the analysis or the rank wiring.
#[test]
fn the_skip_fallback_branch_pauses_before_any_rank_tick() {
    let run_loop = crate::main_tests::source_text::fn_source("run_loop");
    let skip = run_loop
        .find("if daemon::focus::skip_fallback(")
        .expect("the skip_fallback branch");
    let branch = &run_loop[skip..];
    let branch = &branch[..branch.find("continue;").expect("the branch continues")];
    let pause = branch
        .find("daemon::focus::poll_pause(")
        .expect("the branch calls poll_pause");
    assert!(
        branch[pause..].contains("daemon::focus::GateDecision::Pause"),
        "{branch}"
    );
    let rank_tick = run_loop.find("daemon::rank::tick(").expect("the rank tick");
    assert!(skip < rank_tick, "the skip comes before the rank tick");
}

/// Every field of [`read`] read as another value.
fn other_values() -> RankUpdate {
    RankUpdate {
        role: t("Tank", 1.0),
        role_rank: t("Gold", 1.0),
        division: n(1, 1.0),
        progress_pct: n(10, 1.0),
        progress_change: n(20, 1.0),
        change_tags: Some(RankTags {
            value: vec!["Victory".to_string()],
            confidence: 1.0,
        }),
        higher_than_pct: n(40, 1.0),
        hero_sr: n(2100, 1.0),
        hero_sr_change: n(-3, 1.0),
        next_mode_hint: t("COMPETITIVE: 6V6 OPEN QUEUE", 1.0),
    }
}

/// #749 review: at the fast pace (0.5 s, [`super::rank_fast`]) the
/// [`RANK_HELD_READS`] ticks the pair rule holds cover 7.5 s, less than
/// [`RANK_LONE_READ_MIN_AGE`], so the screen's first read is pushed out of
/// them before a late read can qualify. The late read still sees it: a
/// screen read as A at 0 s, then frames rank-v1 does not read, then B at
/// 13.5 s that disagrees with A on every field keeps nothing, at the fast
/// and the regular pace. The same screen with a late read that agrees with
/// A keeps it, so only the disagreement drops B.
#[test]
fn a_late_read_is_not_kept_when_a_read_pushed_out_of_the_held_ticks_disagrees() {
    let lone_at = 13_500;
    assert!(
        lone_at / 500 > RANK_HELD_READS as i64,
        "A leaves the held ticks"
    );
    let screen = |pace: i64, late: RankUpdate| {
        let t0 = Utc::now();
        let mut feed = RankFeed::with_read(Arc::new(|_| None));
        let mut tick = |seen, ms| feed.observe_tick_at(seen, false, Some("g1"), at(t0, ms));
        assert_eq!(tick(Some(Some(read(40, 1.0))), 0), None);
        for ms in (pace..lone_at).step_by(pace as usize) {
            assert_eq!(tick(Some(None), ms), None);
        }
        assert_eq!(tick(Some(Some(late)), lone_at), None);
        assert_eq!(tick(None, lone_at + 500), None);
        tick(None, lone_at + 2_500)
    };
    for pace in [500, 1_500] {
        assert_eq!(screen(pace, other_values()), None, "pace {pace} ms");
        let s = screen(pace, read(40, sure())).expect("settled with a rank");
        assert_eq!(s.rank, read(40, sure()), "pace {pace} ms");
    }
}

/// #749 review: the lone-read age counts on the monotonic clock, not the
/// wall clock. A wall clock that steps 60 s forward between two ticks 1 s
/// apart (an NTP step, or a suspend, which the monotonic clock does not
/// count) gives the late read no age, and a late read ticked 13 s after
/// the first read is kept whatever the wall clock says. The gap rule still
/// counts on the wall clock.
#[test]
fn a_wall_clock_jump_does_not_count_toward_the_lone_read_age() {
    let lone = |wall_ms: i64, mono_ms: u64| {
        let (t0, i0) = (Utc::now(), Instant::now());
        let mono = |ms: u64| i0 + Duration::from_millis(ms);
        let mut feed = RankFeed::with_read(Arc::new(|_| None));
        feed.observe(Some(Some(early())), Some("g1"), t0, mono(0));
        feed.observe(None, Some("g1"), at(t0, 500), mono(500));
        let late = read(40, sure());
        let s = feed.observe(Some(Some(late)), Some("g1"), at(t0, wall_ms), mono(mono_ms));
        assert_eq!(s, None);
        feed.close().map(|s| s.rank)
    };
    assert_eq!(lone(60_000, 1_000), None, "a wall clock jump is no age");
    assert_eq!(
        lone(1_000, 13_000),
        Some(read(40, sure())),
        "13 s later on the monotonic clock"
    );
}
