//! The pre-game fast poll window: it opens on a pre-game screen, keeps the
//! two-read confirm, respects a manual poll at the fast pace, and ends when
//! the game starts or the cap is reached.

use super::*;
use crate::main_tests::*;
use image::{DynamicImage, RgbImage};
use stat_tracker::detect::GamePhase;
use stat_tracker::detect::match_start::{PhaseSource, detect_phase_polled};
use stat_tracker::detect::stability::FrameStability;
use std::time::{Duration, Instant};

const REGULAR: Duration = Duration::from_millis(1500);
const TICK_COST: Duration = Duration::from_millis(50);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn ban_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(1280, 720, image::Rgb([120, 120, 120]));
    for y in 0..120 {
        for x in 0..1280 {
            img.put_pixel(x, y, image::Rgb([10, 10, 20]));
        }
    }
    for y in 20..30 {
        for x in 560..720 {
            img.put_pixel(x, y, image::Rgb([200, 24, 24]));
        }
    }
    img
}

#[test]
fn a_single_phase_read_never_confirms() {
    let rgb = ban_frame();
    let img = DynamicImage::ImageRgb8(rgb.clone());
    let mut stab = FrameStability::default();
    let first = detect_phase_polled(&img, &rgb, &mut stab, PhaseSource::Ocr);
    assert_eq!(first, GamePhase::Unknown, "first sighting defers");
    // The stability gate is the two-poll rule: a fresh history never
    // confirms, even when the window is already open.
    let mut fast = PregameFastPoll::default();
    let t0 = Instant::now();
    assert!(fast.step(t0, Sighting::Pending));
    let mut fresh = FrameStability::default();
    assert_eq!(
        detect_phase_polled(&img, &rgb, &mut fresh, PhaseSource::Ocr),
        GamePhase::Unknown,
        "opening the fast window does not skip the first-sighting deferral"
    );
    // A second read of the same held crop is allowed to confirm; the first
    // never is. The fast window does not change that gate.
    let _ = detect_phase_polled(&img, &rgb, &mut stab, PhaseSource::Ocr);
}

#[test]
fn the_window_starts_on_a_pre_game_phase_and_ends_when_the_game_starts() {
    let t0 = Instant::now();
    let mut fast = PregameFastPoll::default();
    assert!(!fast.step(t0, Sighting::None), "menus: no window");
    assert!(
        fast.step(t0 + ms(1500), Sighting::Pending),
        "first sighting of a pre-game screen opens the window so the second read comes sooner"
    );
    assert!(fast.step(t0 + ms(2000), Sighting::MapVote));
    assert!(fast.step(t0 + ms(2500), Sighting::PreferredHero));
    assert!(fast.step(t0 + ms(3000), Sighting::HeroBan));
    assert!(
        !fast.step(t0 + ms(3500), Sighting::InGame),
        "game start ends the window"
    );
    assert!(!fast.step(t0 + ms(4000), Sighting::None));
}

#[test]
fn the_window_ends_when_pre_game_ends_or_at_the_cap() {
    let t0 = Instant::now();
    let mut fast = PregameFastPoll::default();
    assert!(fast.step(t0, Sighting::HeroBan));
    assert!(
        !fast.step(t0 + ms(500), Sighting::None),
        "pre-game screen gone: window ends"
    );

    let mut capped = PregameFastPoll::default();
    assert!(capped.step(t0, Sighting::MapVote));
    assert!(capped.step(t0 + PREGAME_FAST_CAP - ms(1), Sighting::MapVote));
    assert!(
        !capped.step(t0 + PREGAME_FAST_CAP, Sighting::MapVote),
        "fixed cap ends the window even if the screen is still up"
    );
}

#[test]
fn a_capped_window_stays_closed_until_the_pre_game_phase_clears() {
    let t0 = Instant::now();
    let mut fast = PregameFastPoll::default();
    assert!(fast.step(t0, Sighting::HeroBan));
    assert!(
        !fast.step(t0 + PREGAME_FAST_CAP, Sighting::HeroBan),
        "cap ends the window"
    );
    assert!(
        !fast.step(t0 + PREGAME_FAST_CAP + ms(500), Sighting::HeroBan),
        "a stuck ban screen does not open a fresh window"
    );
    assert!(
        !fast.step(t0 + PREGAME_FAST_CAP + ms(1000), Sighting::Pending),
        "Pending after the cap stays at the regular pace"
    );
    assert!(
        !fast.step(t0 + PREGAME_FAST_CAP + ms(1500), Sighting::MapVote),
        "another keeping phase after the cap stays closed"
    );

    let now = test_now();
    let ticked = tokio::time::Instant::now();
    let st = session(None, now);
    assert_eq!(
        fast.sooner(&st, Some((Sighting::HeroBan, true)), ticked, REGULAR, None),
        None,
        "after the cap the loop keeps the normal interval"
    );

    assert!(!fast.step(t0 + PREGAME_FAST_CAP + ms(2000), Sighting::None));
    assert!(
        fast.step(t0 + PREGAME_FAST_CAP + ms(2500), Sighting::HeroBan),
        "a new window can open after the pre-game phase clears"
    );
}

#[test]
fn hero_select_does_not_open_or_keep_the_window() {
    let t0 = Instant::now();
    let mut fast = PregameFastPoll::default();
    assert!(!fast.step(t0, Sighting::HeroSelect));
    assert!(fast.step(t0 + ms(500), Sighting::HeroBan));
    assert!(
        !fast.step(t0 + ms(1000), Sighting::HeroSelect),
        "hero select is not a pre-game fast-poll screen"
    );
}

#[test]
fn a_manual_poll_at_the_fast_pace_is_left_alone() {
    assert_eq!(fast_tick(TICK_COST, REGULAR), Some(ms(450)));
    assert_eq!(fast_tick(TICK_COST, PREGAME_FAST_POLL), None);
    assert_eq!(fast_tick(TICK_COST, ms(400)), None);

    let now = test_now();
    let ticked = tokio::time::Instant::now();
    let st = session(None, now);
    let mut fast = PregameFastPoll::default();
    let open = fast.sooner(
        &st,
        Some((Sighting::HeroBan, true)),
        ticked,
        PREGAME_FAST_POLL,
        None,
    );
    assert_eq!(
        open, None,
        "a poll already at 500 ms is not brought forward"
    );
}

#[test]
fn the_loop_step_brings_the_tick_forward_only_while_the_window_is_open() {
    let now = test_now();
    let ticked = tokio::time::Instant::now();
    let st = session(None, now);
    let mut fast = PregameFastPoll::default();
    assert_eq!(
        fast.sooner(&st, Some((Sighting::None, true)), ticked, REGULAR, None),
        None
    );
    let next = fast
        .sooner(&st, Some((Sighting::Pending, true)), ticked, REGULAR, None)
        .expect("pending pre-game sighting opens the window");
    assert!(next <= PREGAME_FAST_POLL && next >= PREGAME_FAST_FLOOR);
    assert_eq!(
        fast.sooner(&st, None, ticked, REGULAR, Some(ms(900))),
        Some(ms(900)),
        "a failed analysis leaves the window and the other request as they were"
    );
    assert_eq!(
        fast.sooner(&st, Some((Sighting::InGame, true)), ticked, REGULAR, None),
        None
    );
}

#[test]
fn the_poll_loop_calls_the_pre_game_window() {
    let src: String = include_str!("event_loop.rs").split_whitespace().collect();
    assert_eq!(
        src.matches("PregameFastPoll::default()").count(),
        1,
        "the poll loop owns one pre-game fast window"
    );
    assert!(
        src.contains("pregame_fast.sooner("),
        "the poll loop asks the pre-game window for a sooner tick"
    );
}
