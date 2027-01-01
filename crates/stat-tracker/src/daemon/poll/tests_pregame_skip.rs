//! Pregame phase first: a confirmed Map Vote, Hero Ban, Preferred Hero or
//! Hero Select skips the end-of-match title, outcome and wake scans.
//! Unknown, InGame and Tab-busy outcome-only ticks still run those scans.

use std::cell::Cell;

use image::{DynamicImage, RgbImage};

use crate::{main_tests::*, *};

fn dark_frame() -> (DynamicImage, RgbImage) {
    let rgb = RgbImage::from_pixel(640, 360, image::Rgb([10, 10, 10]));
    (DynamicImage::ImageRgb8(rgb.clone()), rgb)
}

fn defeat_titles() -> detect::match_end::Titles {
    detect::match_end::Titles::Words(shadow::result::ResultRead {
        outcome: Some(shadow::result::Outcome::Defeat),
        source: Some(shadow::result::END_TITLE.to_string()),
        score: 0.9,
        margin: 0.4,
        suspect: false,
    })
}

fn scan_with_phase(
    phase: detect::GamePhase,
    outcome_only: bool,
    titles_ran: &Cell<u32>,
    outcome_ran: &Cell<u32>,
    wake_ran: &Cell<u32>,
) -> daemon::poll::PollScan {
    let (img, rgb) = dark_frame();
    let mut stability = detect::stability::FrameStability::default();
    daemon::poll::scan_poll_tick_with(
        &img,
        &rgb,
        &mut stability,
        true,
        outcome_only,
        false,
        |_, _, _, _| phase.clone(),
        |_, _| {
            titles_ran.set(titles_ran.get() + 1);
            defeat_titles()
        },
        |img, rgb, stability, p4, titles, words| {
            outcome_ran.set(outcome_ran.get() + 1);
            detect::match_end::detect_outcome_signal_polled(img, rgb, stability, p4, titles, words)
        },
        |img, rgb, titles| {
            wake_ran.set(wake_ran.get() + 1);
            detect::match_end::detect_end_reel_with(img, rgb, titles)
        },
    )
}

/// The focused poll reads the pregame phase before the end-title and
/// outcome scans, so a confirmed pregame screen can skip that work.
#[test]
fn the_poll_tick_reads_phase_before_end_title_and_outcome() {
    let wired = fn_source("scan_poll_tick");
    assert!(
        wired.contains("detect::match_start::detect_phase_polled("),
        "scan_poll_tick reads the phase"
    );
    assert!(
        wired.contains("detect::match_end::Titles::for_rgb"),
        "scan_poll_tick reads the end titles"
    );
    assert!(
        wired.contains("detect::match_end::detect_outcome_signal_polled("),
        "scan_poll_tick reads the outcome signal"
    );
    assert!(
        wired.contains("detect::match_end::detect_end_reel_with"),
        "scan_poll_tick reads the end-reel wake"
    );
    let body = fn_source("scan_poll_tick_with");
    let phase = body
        .find("detect_phase(")
        .expect("scan_poll_tick_with reads the phase");
    let titles = body
        .find("read_titles(")
        .expect("scan_poll_tick_with reads the end titles");
    let outcome = body
        .find("read_outcome(")
        .expect("scan_poll_tick_with reads the outcome signal");
    let wake = body
        .find("read_wake(")
        .expect("scan_poll_tick_with reads the end-reel wake");
    assert!(
        phase < titles && phase < outcome && phase < wake,
        "phase must run before end-title, outcome and wake scans"
    );
    assert!(
        fn_source("run_loop").contains("scan_poll_tick("),
        "the poll loop uses scan_poll_tick"
    );
}

#[test]
fn confirmed_pregame_phases_skip_end_of_match_scans() {
    for phase in [
        detect::GamePhase::MapVote { maps: Vec::new() },
        detect::GamePhase::HeroBan,
        detect::GamePhase::PreferredHero,
        detect::GamePhase::HeroSelect,
    ] {
        let titles_ran = Cell::new(0);
        let outcome_ran = Cell::new(0);
        let wake_ran = Cell::new(0);
        let scan = scan_with_phase(phase.clone(), false, &titles_ran, &outcome_ran, &wake_ran);
        assert_eq!(scan.phase, phase);
        assert_eq!(titles_ran.get(), 0, "{phase:?} must skip Titles::for_rgb");
        assert_eq!(
            outcome_ran.get(),
            0,
            "{phase:?} must skip detect_outcome_signal_polled"
        );
        assert_eq!(
            wake_ran.get(),
            0,
            "{phase:?} must skip detect_end_reel_with"
        );
        assert!(scan.signal.is_none());
        assert!(!scan.end_reel);
        assert!(!scan.end_title_seen);
        assert!(!scan.rank_held_back);
    }
}

#[test]
fn unknown_and_in_game_phases_still_run_end_of_match_scans() {
    for phase in [detect::GamePhase::Unknown, detect::GamePhase::InGame] {
        let titles_ran = Cell::new(0);
        let outcome_ran = Cell::new(0);
        let wake_ran = Cell::new(0);
        let scan = scan_with_phase(phase.clone(), false, &titles_ran, &outcome_ran, &wake_ran);
        assert_eq!(scan.phase, phase);
        assert_eq!(titles_ran.get(), 1, "{phase:?} still reads end titles");
        assert_eq!(outcome_ran.get(), 1, "{phase:?} still reads the outcome");
        assert_eq!(wake_ran.get(), 1, "{phase:?} still reads the wake");
        assert!(scan.end_reel, "a sure end title still wakes");
        assert!(scan.end_title_seen);
    }
}

/// Tab cell OCR in flight: the tick is outcome-only. Phase is not read,
/// and the end-of-match scans still run.
#[test]
fn an_outcome_only_tick_still_runs_end_of_match_scans() {
    let titles_ran = Cell::new(0);
    let outcome_ran = Cell::new(0);
    let wake_ran = Cell::new(0);
    let scan = scan_with_phase(
        detect::GamePhase::MapVote { maps: Vec::new() },
        true,
        &titles_ran,
        &outcome_ran,
        &wake_ran,
    );
    assert_eq!(scan.phase, detect::GamePhase::Unknown);
    assert_eq!(titles_ran.get(), 1);
    assert_eq!(outcome_ran.get(), 1);
    assert_eq!(wake_ran.get(), 1);
    assert!(scan.end_reel);
    assert!(scan.end_title_seen);
}

/// A sure end title on a non-pregame tick still wakes on the first poll
/// and becomes the outcome signal on the second, as before the reorder.
#[test]
fn an_end_title_tick_still_wakes_then_signals() {
    let (img, rgb) = dark_frame();
    let mut stability = detect::stability::FrameStability::default();
    let mut ticks = Vec::new();
    for _ in 0..2 {
        let scan = daemon::poll::scan_poll_tick_with(
            &img,
            &rgb,
            &mut stability,
            true,
            false,
            false,
            |_, _, _, _| detect::GamePhase::Unknown,
            |_, _| defeat_titles(),
            detect::match_end::detect_outcome_signal_polled,
            detect::match_end::detect_end_reel_with,
        );
        ticks.push((scan.end_reel, scan.signal.map(|s| s.1), scan.end_title_seen));
    }
    let title = Some(detect::match_end::OutcomeSource::EndTitle);
    assert_eq!(
        ticks,
        vec![(true, None, true), (true, title, true)],
        "end title wake and two-tick signal stay intact"
    );
}

/// First sighting of a phase screen stays Unknown, so end-of-match scans
/// still run. The skip starts only after the phase confirm.
#[test]
fn a_first_phase_sighting_does_not_skip_end_scans() {
    let titles_ran = Cell::new(0);
    let outcome_ran = Cell::new(0);
    let wake_ran = Cell::new(0);
    let scan = scan_with_phase(
        detect::GamePhase::Unknown,
        false,
        &titles_ran,
        &outcome_ran,
        &wake_ran,
    );
    assert_eq!(scan.phase, detect::GamePhase::Unknown);
    assert_eq!(titles_ran.get(), 1);
    assert_eq!(outcome_ran.get(), 1);
    assert_eq!(wake_ran.get(), 1);
}

/// Drive two real phase ticks: the first sighting stays Unknown and still
/// runs end scans; the second confirm skips them.
#[test]
fn two_phase_ticks_confirm_before_skipping_end_scans() {
    let mut rgb = RgbImage::from_pixel(1280, 720, image::Rgb([90, 90, 90]));
    for y in 0..180 {
        for x in 0..1280 {
            rgb.put_pixel(x, y, image::Rgb([16, 25, 58]));
        }
    }
    let img = DynamicImage::ImageRgb8(rgb.clone());
    let mut stability = detect::stability::FrameStability::default();
    let first = daemon::poll::scan_poll_tick(&img, &rgb, &mut stability, true, false, false);
    assert_eq!(first.phase, detect::GamePhase::Unknown);
    let second = daemon::poll::scan_poll_tick(&img, &rgb, &mut stability, true, false, false);
    if matches!(second.phase, detect::GamePhase::MapVote { .. }) {
        assert!(second.signal.is_none());
        assert!(!second.end_reel);
        assert!(!second.end_title_seen);
    }
}

/// The focused and the tabbed-out poll both hand the sure cards of a vote
/// with an unsure card to the session.
#[test]
fn the_poll_loop_hands_over_the_sure_vote_cards() {
    let run = fn_source("run_loop");
    assert!(run.contains("let vote_sure = sure_vote_maps(&phase, use_new_reader, || {"));
    assert!(run.contains("map_vote::sure_map_queries(&rgb)"));
    assert!(run.contains("sure: vote_sure"));
    let unfocused = fn_source("read_unfocused");
    assert!(unfocused.contains("sure_vote_maps(&phase, use_new_reader, || sure_map_queries(rgb))"));
}

#[test]
fn only_a_vote_with_no_names_under_the_new_reader_reads_its_sure_cards() {
    let two = || vec!["oasis".to_string(), "new junk city".to_string()];
    let vote = detect::GamePhase::MapVote { maps: Vec::new() };
    assert_eq!(sure_vote_maps(&vote, true, two), ["Oasis", "New Junk City"]);
    let unread = || -> Vec<String> { panic!("the cards are not read") };
    assert!(sure_vote_maps(&vote, false, unread).is_empty());
    let named = detect::GamePhase::MapVote {
        maps: vec!["OASIS".into(), "BUSAN".into(), "ILIOS".into()],
    };
    assert!(sure_vote_maps(&named, true, unread).is_empty());
    assert!(sure_vote_maps(&detect::GamePhase::HeroBan, true, unread).is_empty());
}
