//! Tabbed-out pre-game polls: real phase confirm, no text from a dropped
//! frame, and the event-loop branch that skips every save and text read.

use super::pregame_dump::{PregamePhase, PregameTracker, PregameWant, Seen, classify_checked};
use super::pregame_focus::phase_history_after_unfocused;
use crate::main_tests::source_text::fn_source;
use image::{DynamicImage, RgbImage};
use stat_tracker::detect::GamePhase;
use stat_tracker::detect::match_start::{PhaseSource, detect_phase_polled_with, passes_ban_gate};
use stat_tracker::frame::stability::FrameStability;
use stat_tracker::shadow::result::phrase::Phrase;
use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn ban_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(320, 180, image::Rgb([8, 8, 16]));
    for y in 0..10 {
        for x in 0..48 {
            img.put_pixel(x, y, image::Rgb([220, 10, 10]));
        }
    }
    img
}

fn ban_ocr(_: &DynamicImage) -> Option<String> {
    Some("BAN HEROES".to_string())
}

fn secret_ocr(_: &DynamicImage) -> Option<String> {
    Some("SECRETWINDOWTEXT".to_string())
}

fn no_words(_: Phrase, _: &RgbImage) -> Option<stat_tracker::shadow::result::phrase::PhraseRead> {
    None
}

/// Two tabbed-out ticks of a hero-ban frame. The phase confirm needs the
/// first tick's thumbnail. Clearing that history (the old poll) leaves the
/// second tick a first sighting, so the ban never confirms and never finishes.
#[test]
fn a_tabbed_out_hero_ban_confirms_on_the_second_tick_and_finishes() {
    let rgb = ban_frame();
    assert!(passes_ban_gate(&rgb), "the stand-in must pass the ban gate");
    let img = DynamicImage::ImageRgb8(rgb.clone());
    let mut stability = FrameStability::default();
    let first = detect_phase_polled_with(
        &img,
        &rgb,
        &mut stability,
        PhaseSource::Ocr,
        true,
        no_words,
        ban_ocr,
    );
    assert_eq!(first, GamePhase::Unknown, "the first sighting defers");
    stability = phase_history_after_unfocused(stability);
    let second = detect_phase_polled_with(
        &img,
        &rgb,
        &mut stability,
        PhaseSource::Ocr,
        true,
        no_words,
        ban_ocr,
    );
    assert_eq!(second, GamePhase::HeroBan, "the second tick confirms");
    let seen = classify_checked(PregameWant::default(), &second, &rgb, &Default::default()).seen;
    assert_eq!(seen, Seen::Phase(PregamePhase::HeroBan));

    let start = Instant::now();
    let mut tracker = PregameTracker::new(Duration::from_millis(1_500));
    let mut games = 0u32;
    let folder = |games: &mut u32| {
        *games += 1;
        format!("game{games}")
    };
    let _ = tracker.observe(start, seen, Some(Arc::new(1u32)), || folder(&mut games));
    let _ = tracker.observe(
        start + Duration::from_millis(1_500),
        seen,
        Some(Arc::new(2u32)),
        || folder(&mut games),
    );
    let done = tracker.observe(
        start + Duration::from_millis(3_000),
        Seen::Other,
        None,
        || folder(&mut games),
    );
    let names: Vec<_> = done
        .iter()
        .filter_map(|op| match op {
            super::pregame_dump::PregameOp::Save(shot) => Some((shot.name, *shot.frame)),
            _ => None,
        })
        .collect();
    assert!(
        names.contains(&("heroban_last.png", 2)),
        "the ban finishes on its last frame, got {names:?}"
    );
}

/// A dropped tabbed-out frame's OCR text is not logged at any level. The
/// same read with the ordinary phase detector does log it, so this test
/// can see a line.
#[test]
fn a_dropped_tabbed_out_frame_does_not_log_its_text() {
    let rgb = ban_frame();
    let img = DynamicImage::ImageRgb8(rgb.clone());
    let mut stability = FrameStability::default();
    let _ = detect_phase_polled_with(
        &img,
        &rgb,
        &mut stability,
        PhaseSource::Ocr,
        true,
        no_words,
        secret_ocr,
    );
    let quiet = log_of(tracing::Level::TRACE, || {
        let _ = detect_phase_polled_with(
            &img,
            &rgb,
            &mut stability,
            PhaseSource::Ocr,
            true,
            no_words,
            secret_ocr,
        );
    });
    assert!(
        !quiet.contains("SECRETWINDOWTEXT"),
        "quiet miss logged the other window: {quiet}"
    );
    let mut fresh = FrameStability::default();
    let _ = detect_phase_polled_with(
        &img,
        &rgb,
        &mut fresh,
        PhaseSource::Ocr,
        false,
        no_words,
        secret_ocr,
    );
    let loud = log_of(tracing::Level::TRACE, || {
        let _ = detect_phase_polled_with(
            &img,
            &rgb,
            &mut fresh,
            PhaseSource::Ocr,
            false,
            no_words,
            secret_ocr,
        );
    });
    assert!(
        loud.contains("SECRETWINDOWTEXT"),
        "the ordinary miss log should name the text, got {loud}"
    );
}

fn counting_ocr(_: &DynamicImage) -> Option<String> {
    OCR_CALLS.with(|calls| calls.set(calls.get() + 1));
    Some("SECRETWINDOWTEXT".to_string())
}

thread_local! {
    static OCR_CALLS: Cell<u32> = const { Cell::new(0) };
}

/// The pixel gates decide before any text read. A frame that fails them
/// never asks for OCR, on the first tick or the second.
#[test]
fn a_frame_that_fails_the_phase_gates_is_not_read_as_text() {
    let black = RgbImage::from_pixel(320, 180, image::Rgb([0, 0, 0]));
    let img = DynamicImage::ImageRgb8(black.clone());
    OCR_CALLS.with(|calls| calls.set(0));
    let mut stability = FrameStability::default();
    for _ in 0..2 {
        let phase = detect_phase_polled_with(
            &img,
            &black,
            &mut stability,
            PhaseSource::Ocr,
            true,
            no_words,
            counting_ocr,
        );
        assert_eq!(phase, GamePhase::Unknown);
        stability = phase_history_after_unfocused(stability);
    }
    assert_eq!(OCR_CALLS.with(Cell::get), 0);
}

/// Each save and text read the focused poll does is absent from the
/// tabbed-out branch. Removing the branch, or putting one of those calls
/// back into it, fails the matching assert.
#[test]
fn the_tabbed_out_poll_branch_skips_each_save_and_text_read() {
    let body = fn_source("run_loop");
    let start = body
        .find("if unfocused_pregame {")
        .expect("the tabbed-out branch");
    let arm = &body[start..];
    let end = arm
        .find("// end tabbed-out pre-game poll")
        .expect("the branch end marker");
    let arm = &arm[..end];
    assert!(arm.contains("unfocused_poll"), "the branch classifies");
    let poll = fn_source("unfocused_poll");
    assert!(poll.contains("read_unfocused"));
    assert!(
        poll.contains("phase_history_after_unfocused"),
        "a dropped tick keeps the phase thumbnail"
    );
    for call in [
        "save_frame_ring",
        "offer_for_tick",
        "detect_outcome_signal_polled",
        "detect_end_reel_with",
        "read_rank_screen",
        "read_accolade_map",
        "tick_result_read",
        "rank_screen_pngs",
    ] {
        assert!(
            !arm.contains(call),
            "{call} runs on a tabbed-out pre-game tick"
        );
    }
    let reader = fn_source("read_unfocused");
    assert!(reader.contains("detect_phase_polled_quiet"));
    for call in [
        "save_frame_ring",
        "offer_for_tick",
        "detect_outcome_signal_polled",
        "detect_end_reel_with",
        "read_rank_screen",
    ] {
        assert!(!reader.contains(call), "{call} is inside read_unfocused");
    }
}

fn log_of(level: tracing::Level, f: impl FnOnce()) -> String {
    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let writer = Arc::clone(&buf);
    let sub = tracing_subscriber::fmt()
        .with_writer(move || {
            struct W(Arc<Mutex<Vec<u8>>>);
            impl std::io::Write for W {
                fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                    self.0.lock().unwrap().extend_from_slice(data);
                    Ok(data.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            W(Arc::clone(&writer))
        })
        .with_ansi(false)
        .with_max_level(level)
        .finish();
    tracing::subscriber::with_default(sub, f);
    String::from_utf8(buf.lock().unwrap().clone()).unwrap()
}
