//! Tabbed-out pre-game polls: real phase confirm, no text from a dropped
//! frame, and the event-loop branch that skips every save and text read.

use super::focus::{drops_before_unfocused, reading_unfocused_pregame};
use super::pregame_dump::{PregamePhase, PregameTracker, PregameWant, Seen, classify_checked};
use super::pregame_focus::{phase_history_after_unfocused, unfocused_analyze, unfocused_poll_with};
use super::tests_report_kit::Logged;
use crate::main_tests::source_text::fn_source;
use image::{DynamicImage, RgbImage};
use stat_tracker::detect::GamePhase;
use stat_tracker::detect::match_start::{PhaseSource, detect_phase_polled_with, passes_ban_gate};
use stat_tracker::frame::stability::FrameStability;
use stat_tracker::shadow::result::phrase::Phrase;
use std::cell::Cell;
use std::sync::Arc;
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
/// quiet miss line is still there. The same read with the ordinary phase
/// detector does log the text, so an empty capture fails this test.
#[test]
fn a_dropped_tabbed_out_frame_does_not_log_its_text() {
    std::thread::scope(|scope| {
        for _ in 0..20 {
            scope.spawn(|| {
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
                    quiet.contains("hero-ban pixel gate passed but OCR did not confirm"),
                    "quiet miss line missing: {quiet}"
                );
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
            });
        }
    });
}

fn vote_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(640, 360, image::Rgb([90, 90, 90]));
    for y in 0..90 {
        for x in 0..640 {
            img.put_pixel(x, y, image::Rgb([16, 25, 58]));
        }
    }
    img
}

fn select_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(640, 360, image::Rgb([10, 10, 20]));
    for y in 180..360u32 {
        for x in 0..640u32 {
            let c = [
                (x * 7 % 256) as u8,
                (y * 13 % 256) as u8,
                ((x + y) * 5 % 256) as u8,
            ];
            img.put_pixel(x, y, image::Rgb(c));
        }
    }
    img
}

fn phase_of(frame: RgbImage, ocr: fn(&DynamicImage) -> Option<String>) -> GamePhase {
    let img = DynamicImage::ImageRgb8(frame);
    let mut stability = FrameStability::default();
    let mut phase = GamePhase::Unknown;
    for _ in 0..2 {
        let read = unfocused_poll_with(img.clone(), stability, None, |image, rgb, stability| {
            detect_phase_polled_with(image, rgb, stability, PhaseSource::Ocr, true, no_words, ocr)
        });
        phase = read.phase;
        stability = read.stability;
    }
    phase
}

/// The function the event loop calls, twice, for a hero-select frame and a
/// map-vote frame. The second tick confirms, so the thumbnail survived.
#[test]
fn unfocused_poll_confirms_a_select_frame_and_a_vote_frame() {
    let select = phase_of(select_frame(), |_| Some("ASSEMBLE YOUR TEAM".to_string()));
    assert_eq!(select, GamePhase::HeroSelect);
    let vote = phase_of(vote_frame(), |_| Some("VOTE FOR A MAP".to_string()));
    assert!(
        matches!(vote, GamePhase::MapVote { .. }),
        "vote did not confirm: {vote:?}"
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

/// The tuple's save and text fields stay empty. Changing one of them to a
/// real value used to leave every source pin green.
#[test]
fn unfocused_analyze_keeps_the_save_and_text_fields_empty() {
    let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 8, image::Rgb([0, 0, 0])));
    let got = unfocused_analyze(img, FrameStability::default(), None, false);
    assert!(got.0.is_none());
    assert!(got.2.is_none());
    assert!(!got.3);
    assert!(!got.4);
    assert!(got.6.is_none());
    assert!(got.7.is_none());
    assert!(got.8.is_none());
    assert!(!got.9);
    assert!(got.11.is_none());
    assert!(got.12.is_none());
}

/// The closure does nothing before the tabbed-out branch except start the
/// timer, and the branch's only call is `unfocused_analyze`, which only
/// calls `unfocused_poll`.
#[test]
fn the_tabbed_out_poll_branch_only_calls_unfocused_poll() {
    let body = fn_source("run_loop");
    let started = body
        .find("let analyze_started = Instant::now();")
        .expect("the analysis timer");
    let after = &body[started + "let analyze_started = Instant::now();".len()..];
    let branch_at = after
        .find("if unfocused_pregame {")
        .expect("the tabbed-out branch");
    let between = strip_comments(&after[..branch_at]);
    assert!(
        between.trim().is_empty(),
        "work before the branch: {between}"
    );
    let arm = &after[branch_at..];
    let end = arm
        .find("// end tabbed-out pre-game poll")
        .expect("the branch end marker");
    let calls = calls_in(&strip_comments(&arm[..end]));
    assert_eq!(
        calls,
        vec!["unfocused_analyze".to_string()],
        "the branch may only call unfocused_analyze, got {calls:?}"
    );
    let analyze = fn_source("unfocused_analyze");
    let body_at = analyze.find('{').expect("unfocused_analyze body");
    let analyze_calls = calls_in(&strip_comments(&analyze[body_at..]));
    assert_eq!(
        analyze_calls,
        vec!["unfocused_poll".to_string()],
        "unfocused_analyze may only call unfocused_poll, got {analyze_calls:?}"
    );
    let poll = fn_source("unfocused_poll");
    assert!(poll.contains("read_unfocused"));
    assert!(poll.contains("finish_unfocused"));
    let finish = fn_source("finish_unfocused");
    assert!(
        finish.contains("phase_history_after_unfocused"),
        "a dropped tick keeps the phase thumbnail"
    );
    let assigned = body
        .find("st.ocr_stability = if unfocused_pregame {")
        .expect("the loop keeps the tabbed-out history");
    let assign = &body[assigned..assigned + 180];
    assert!(
        assign.contains("phase_history_after_unfocused"),
        "the loop assignment dropped the history: {assign}"
    );
    let reader = fn_source("read_unfocused");
    assert!(reader.contains("detect_phase_polled_quiet"));
    let flat: String = body.split_whitespace().collect();
    assert!(
        flat.contains("capture::scope_pregame_no_shot(unfocused_pregame,capture::poll_grab(backend,capture_output,outcome_only)"),
        "the bypass flag must be what turns the no-screenshot scope on"
    );
}

/// A tabbed-out pre-game screen-share stream frame is classified. Dropping
/// it first would reset the phase thumbnail and flap the pause log.
#[test]
fn a_tabbed_out_pregame_screen_share_stream_frame_is_classified() {
    assert!(
        !drops_before_unfocused(true, true, true),
        "a pre-game screen-share stream frame must reach unfocused_analyze"
    );
    assert!(
        !drops_before_unfocused(true, true, false),
        "a pre-game window-share stream frame must reach unfocused_analyze"
    );
    let loop_src = include_str!("event_loop.rs");
    let gate = loop_src
        .find("if daemon::focus::skip_fallback(captured.stream.is_some())")
        .expect("post-grab gate");
    let analyze = loop_src.find("unfocused_analyze(").expect("classifier");
    assert!(
        gate < analyze,
        "the drop runs before unfocused_analyze, so a true gate never classifies"
    );
    let arm = &loop_src[gate..analyze];
    let pause = arm.find("poll_pause").expect("pause is inside the drop");
    let cont = arm.find("continue").expect("the drop leaves the tick");
    assert!(pause < cont);
    assert!(
        arm[pause..cont].contains("GateDecision::Pause"),
        "only a dropped frame pauses, which is what resets the thumbnail"
    );
    let skip = fn_source("skip_fallback_with");
    let early = skip
        .find("pregame && from_stream")
        .expect("stream frames during the pre-game return before the pause");
    let side = skip
        .find("pauses_non_stream")
        .expect("the pause side effect");
    assert!(
        early < side,
        "publishing a pause would flap the log and is skipped for a stream frame"
    );
    assert!(skip.contains("drops_before_unfocused"));
}

/// A tabbed-out pre-game full-screen fallback still pauses. Outside the
/// pre-game a screen stream pauses and a window stream does not.
#[test]
fn a_tabbed_out_pregame_fallback_frame_still_pauses() {
    assert!(
        drops_before_unfocused(true, false, true),
        "a pre-game fallback frame still pauses"
    );
    assert!(
        drops_before_unfocused(false, true, true),
        "outside the pre-game a screen stream pauses"
    );
    assert!(
        !drops_before_unfocused(false, true, false),
        "outside the pre-game a window stream keeps reading"
    );
    let (decision, unfocused) =
        reading_unfocused_pregame(true, true, super::focus::GateDecision::Read, true);
    assert_eq!(decision, super::focus::GateDecision::Read);
    assert!(
        unfocused,
        "a window share tabbed out during the pre-game is classified, not fully read"
    );
    let (_, focused) =
        reading_unfocused_pregame(true, true, super::focus::GateDecision::Read, false);
    assert!(!focused, "Overwatch focused is a normal read");
}

fn strip_comments(src: &str) -> String {
    let mut out = String::new();
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'/') {
            while chars.next().is_some_and(|n| n != '\n') {}
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

fn calls_in(src: &str) -> Vec<String> {
    let mut calls = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'!' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
            }
            if j < bytes.len()
                && bytes[j] == b'('
                && !matches!(&src[start..i], "return" | "if" | "while" | "for" | "match")
            {
                calls.push(src[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    calls
}

#[test]
fn calls_in_counts_a_macro_invocation() {
    let calls = calls_in("tracing::info!(\"x\");\nfoo(1);\n");
    assert_eq!(calls, vec!["info".to_string(), "foo".to_string()]);
}

fn log_of(level: tracing::Level, f: impl FnOnce()) -> String {
    let logged = Logged::at(level);
    logged.during(f);
    logged.all().join("\n")
}
