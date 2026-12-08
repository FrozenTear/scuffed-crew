//! Tests for the debug lines of turned-down frames, next to
//! `pregame_dump/tick_scores.rs`: the pre-game classifier, the phase skip,
//! the phase pixel gates and the post-game near duplicates. Synthetic
//! frames only.
//!
//! `classify_checked` is never called here: its select title read loads
//! the process's words-v1 reader, which may read the pack folders of this
//! PC. So its "hero-select title read" line has no test; the classifier is
//! driven through `classify_checked_with` with stand-in reads instead.

use super::postgame_dump::EndSeen;
use super::pregame_ban_title::BanCheck;
use super::pregame_dump::*;
use super::tests_loading_stand_ins::{navy_band, two_word_band};
use super::tests_report_kit::Logged;
use crate::*;
use detect::roster_screen::RosterScores;
use image::{DynamicImage, RgbImage};
use stat_tracker::detect::match_start::{PhaseSource, detect_phase_polled_with};
use stat_tracker::frame::stability::FrameStability;
use stat_tracker::shadow::result::phrase::{Phrase, PhraseRead};

const TURNED_DOWN: &str = "pre-game frame turned down";

/// Every check on, as in the ban-results wait with no game running.
fn full_want() -> PregameWant {
    PregameWant {
        loading: true,
        other_frame: true,
        select_title: true,
        ban_title: true,
        roster: true,
        rejected: 0,
    }
}

/// A plain grey frame: no check passes or comes close.
fn plain() -> RgbImage {
    RgbImage::from_pixel(1280, 720, image::Rgb([90, 90, 90]))
}

/// An example score far below the match: no near miss either.
fn low_ban(_: &RgbImage) -> BanCheck {
    BanCheck {
        pass: false,
        shape: None,
        score: Some(0.1),
    }
}

fn no_title(_: &RgbImage) -> bool {
    false
}

/// The kept lines that carry `msg`.
fn lines(log: &Logged, msg: &str) -> Vec<String> {
    log.all().into_iter().filter(|l| l.contains(msg)).collect()
}

/// The reasons line [`TickScores::log_turned_down`] would log for a tick
/// with only the checks of `want`.
fn reasons_of(want: PregameWant, rgb: &RgbImage) -> String {
    let (classified, scores) =
        classify_scored_with(want, &detect::GamePhase::Unknown, rgb, no_title, |_| {
            BanCheck::default()
        });
    scores.reasons(&classified.rejects).to_string()
}

#[test]
fn every_check_a_tick_ran_is_scored_passed_or_not() {
    let (classified, scores) = classify_scored_with(
        full_want(),
        &detect::GamePhase::Unknown,
        &plain(),
        no_title,
        low_ban,
    );
    // No near miss: the rejects stay empty, as before the scores.
    assert_eq!(classified, Seen::Other.into());
    let roster = scores.roster.expect("the roster check ran");
    assert_eq!(roster.header, 0.0);
    assert_eq!(scores.loading_slab, Some(false));
    assert_eq!(scores.select_title, Some(false));
    assert_eq!(scores.ban, Some(low_ban(&plain())));
}

#[test]
fn a_phase_frame_or_a_tick_with_no_check_has_no_scores() {
    let (classified, scores) = classify_scored_with(
        full_want(),
        &detect::GamePhase::HeroBan,
        &plain(),
        no_title,
        low_ban,
    );
    assert_eq!(classified, Seen::Phase(PregamePhase::HeroBan).into());
    assert_eq!(scores, TickScores::default());
    let (classified, scores) = classify_scored_with(
        PregameWant::default(),
        &detect::GamePhase::Unknown,
        &plain(),
        no_title,
        low_ban,
    );
    assert_eq!(classified, Seen::Other.into());
    assert_eq!(scores, TickScores::default());
}

#[test]
fn the_loading_reason_names_the_rule_that_turned_it_down() {
    let want = PregameWant {
        loading: true,
        ..PregameWant::default()
    };
    // A navy slab with no text yet: rule A.
    let fade_in = reasons_of(want, &navy_band(1280, 720));
    assert_eq!(fade_in, "loading: no text at the glyph level (fade-in)");
    // The APPLYING UPDATE band: the text sits elsewhere.
    let update = reasons_of(want, &two_word_band(1280, 720, (0.19, 0.74), Some(false)));
    assert_eq!(update, "loading: text is not where ENTERING GAME sits");
    assert_eq!(reasons_of(want, &plain()), "loading: no dark slab");
    let gate = LoadingReject {
        text: None,
        ban_gate: true,
    };
    assert_eq!(loading_reason(true, Some(gate)), "passes the hero-ban gate");
    assert_eq!(loading_reason(true, None), "passes");
}

#[test]
fn the_roster_and_ban_reasons_name_the_part_that_failed() {
    assert_eq!(
        roster_reason(&RosterScores::default()),
        "header and strips fail"
    );
    // The header passes on the near miss the roster tests use.
    let header_only = RosterScores {
        header: 0.6,
        ..Default::default()
    };
    assert!(header_only.header_passes() && !header_only.strips_pass());
    assert_eq!(roster_reason(&header_only), "strips fail");
    assert_eq!(ban_reason(&low_ban(&plain())), "below the example score");
    assert_eq!(ban_reason(&BanCheck::default()), "no title region");
    let pass = BanCheck {
        pass: true,
        ..BanCheck::default()
    };
    assert_eq!(ban_reason(&pass), "passes");
}

#[test]
fn a_frame_no_check_took_is_logged_at_debug_with_its_scores_and_reason() {
    let log = Logged::at(tracing::Level::DEBUG);
    let classified = log.during(|| {
        classify_checked_with(
            full_want(),
            &detect::GamePhase::Unknown,
            &plain(),
            no_title,
            low_ban,
        )
    });
    assert_eq!(classified, Seen::Other.into());
    let logged = lines(&log, TURNED_DOWN);
    assert_eq!(logged.len(), 1, "{logged:?}");
    let line = &logged[0];
    for part in [
        " DEBUG ",
        "roster_header=0",
        "roster_strips=",
        "loading_slab=false",
        "select_title=false",
        "ban_score=0.1",
        "reason=roster: header and strips fail; loading: no dark slab; \
         select title: none; ban results: below the example score",
    ] {
        assert!(line.contains(part), "{part} missing: {line}");
    }
}

#[test]
fn every_turned_down_frame_is_logged_with_no_rate_limit_or_game_folder() {
    let classify = || {
        classify_checked_with(
            full_want(),
            &detect::GamePhase::Unknown,
            &plain(),
            no_title,
            low_ban,
        )
    };
    let log = Logged::at(tracing::Level::DEBUG);
    log.during(|| {
        for _ in 0..3 {
            classify();
        }
    });
    // The same numbers three times, with no tracker and no game folder:
    // one line each, unlike the rate limited near-miss lines.
    assert_eq!(lines(&log, TURNED_DOWN).len(), 3);
    // Debug only.
    let info = Logged::at(tracing::Level::INFO);
    info.during(classify);
    assert!(lines(&info, TURNED_DOWN).is_empty());
}

#[test]
fn an_accepted_frame_or_no_check_logs_no_turned_down_line() {
    let log = Logged::at(tracing::Level::DEBUG);
    let unknown = detect::GamePhase::Unknown;
    let seen = log.during(|| {
        let pass = |_: &RgbImage| BanCheck {
            pass: true,
            ..BanCheck::default()
        };
        let vote = detect::GamePhase::MapVote { maps: Vec::new() };
        [
            classify_checked_with(full_want(), &vote, &plain(), no_title, low_ban).seen,
            classify_checked_with(full_want(), &unknown, &plain(), |_| true, low_ban).seen,
            classify_checked_with(full_want(), &unknown, &plain(), no_title, pass).seen,
            classify_checked_with(
                PregameWant::default(),
                &unknown,
                &plain(),
                no_title,
                low_ban,
            )
            .seen,
        ]
    });
    assert_eq!(
        seen,
        [
            Seen::Phase(PregamePhase::MapVote),
            Seen::SelectTitle,
            Seen::BanResults,
            Seen::Other,
        ]
    );
    assert!(lines(&log, TURNED_DOWN).is_empty(), "{:?}", log.all());
}

/// Lone hero select reads with no game folder at 0, 1.5 and 3 s.
fn lone_select_reads() {
    let mut run = super::tests_pregame_dump::Run::new();
    for ms in [0, 1_500, 3_000] {
        run.tick(ms, Seen::Phase(PregamePhase::HeroSelect), 1);
    }
}

#[test]
fn a_repeated_phase_frame_skip_is_logged_at_debug_each_time() {
    const WHY: &str = "no open game folder";
    let log = Logged::at(tracing::Level::DEBUG);
    log.during(lone_select_reads);
    let skipped = lines(&log, "pre-game frame skipped");
    let info: Vec<_> = skipped.iter().filter(|l| l.contains(" INFO ")).collect();
    let again: Vec<_> = skipped
        .iter()
        .filter(|l| l.contains(" DEBUG ") && l.contains("pre-game frame skipped again"))
        .collect();
    assert_eq!(info.len(), 1, "{skipped:?}");
    assert_eq!(again.len(), 2, "{skipped:?}");
    assert!(
        skipped
            .iter()
            .all(|l| l.contains(WHY) && l.contains("HeroSelect")),
        "{skipped:?}"
    );
    // At info the skip is still logged once.
    let log = Logged::at(tracing::Level::INFO);
    log.during(lone_select_reads);
    assert_eq!(lines(&log, "pre-game frame skipped").len(), 1);
}

#[test]
fn a_ban_results_frame_no_candidate_took_is_logged_at_debug() {
    const TURNED: &str = "ban-results frame turned down";
    let ban = Seen::Phase(PregamePhase::HeroBan);
    // Half a second after the last ban frame: before the delay.
    let log = Logged::at(tracing::Level::DEBUG);
    log.during(|| {
        let mut run = super::tests_pregame_dump::Run::new();
        run.tick(0, ban, 1);
        run.tick(1_500, ban, 2);
        run.tick(2_000, Seen::BanResults, 3);
        assert!(run.staged.is_empty());
    });
    let turned = lines(&log, TURNED);
    assert_eq!(turned.len(), 1, "{:?}", log.all());
    assert!(turned[0].contains("before BAN_RESULTS_DELAY"), "{turned:?}");
    assert!(turned[0].contains("since_s=0.5"), "{turned:?}");

    // Past the results window with no candidate held.
    let log = Logged::at(tracing::Level::DEBUG);
    log.during(|| {
        let mut run = super::tests_pregame_dump::Run::new();
        run.tick(0, ban, 1);
        run.tick(1_500, ban, 2);
        run.tick(3_000, Seen::Other, 0);
        run.tick(18_500, Seen::BanResults, 3);
    });
    let turned = lines(&log, TURNED);
    assert_eq!(turned.len(), 1, "{:?}", log.all());
    assert!(turned[0].contains("after the results window"), "{turned:?}");
}

fn no_words(_: Phrase, _: &RgbImage) -> Option<PhraseRead> {
    None
}

fn no_ocr(_: &DynamicImage) -> Option<String> {
    None
}

/// The phase read of `rgb` on a fresh stability history, and its log.
fn phase_log(rgb: RgbImage) -> (detect::GamePhase, Logged) {
    let img = DynamicImage::ImageRgb8(rgb.clone());
    let log = Logged::at(tracing::Level::DEBUG);
    let phase = log.during(|| {
        detect_phase_polled_with(
            &img,
            &rgb,
            &mut FrameStability::default(),
            PhaseSource::Ocr,
            true,
            no_words,
            no_ocr,
        )
    });
    (phase, log)
}

#[test]
fn phase_gates_that_all_fail_are_logged_at_debug_with_their_ratios() {
    let (phase, log) = phase_log(RgbImage::from_pixel(640, 360, image::Rgb([90, 90, 90])));
    assert_eq!(phase, detect::GamePhase::Unknown);
    let failed = lines(&log, "phase gates fail");
    assert_eq!(failed.len(), 1, "{:?}", log.all());
    for part in [
        " DEBUG ",
        "navy=",
        "red_ratio=",
        "dark_ratio=",
        "select_dark=",
    ] {
        assert!(failed[0].contains(part), "{part} missing: {}", failed[0]);
    }
}

#[test]
fn a_gate_pass_held_back_by_the_stability_wait_is_logged_at_debug() {
    // A navy top quarter: the vote gate passes.
    let mut vote = RgbImage::from_pixel(640, 360, image::Rgb([90, 90, 90]));
    for y in 0..90 {
        for x in 0..640 {
            vote.put_pixel(x, y, image::Rgb([16, 25, 58]));
        }
    }
    let (phase, log) = phase_log(vote);
    assert_eq!(
        phase,
        detect::GamePhase::Unknown,
        "the first sighting defers"
    );
    let deferred = lines(&log, "top region not stable");
    assert_eq!(deferred.len(), 1, "{:?}", log.all());
    assert!(deferred[0].contains(" DEBUG "), "{}", deferred[0]);
    assert!(deferred[0].contains("navy=1"), "{}", deferred[0]);
    assert!(lines(&log, "phase gates fail").is_empty());
}

#[test]
fn a_near_duplicate_post_game_frame_is_logged_at_debug_with_its_change() {
    use super::tests_postgame_dump::{AFTER, RUNNING, Run, banner, ended, noisy, picture, play};
    let mut run = Run::new();
    run.tick(0, RUNNING, play(0));
    run.tick(1_500, ended(AFTER, EndSeen::Title, true), banner());
    let summary = picture(70, Some((0.1, 0.3)));
    let log = Logged::at(tracing::Level::DEBUG);
    log.during(|| {
        for t in (2_500..=12_000).step_by(1_000) {
            run.tick(
                t,
                ended(AFTER, EndSeen::Accolades, false),
                noisy(&summary, t as u32),
            );
        }
    });
    let skipped = lines(&log, "post-game frame skipped");
    assert!(!skipped.is_empty(), "{:?}", log.all());
    for line in &skipped {
        assert!(line.contains(" DEBUG "), "{line}");
        assert!(line.contains("diff="), "{line}");
        assert!(line.contains("accolades"), "{line}");
    }
    // The saves are unchanged: a still screen is saved again only once
    // the last save is 5 s old.
    let accolades: Vec<f64> = run
        .rec
        .shots
        .iter()
        .filter(|(_, l, _)| *l == "accolades")
        .map(|(t, _, _)| *t)
        .collect();
    assert!(!accolades.is_empty());
    assert!(
        accolades.windows(2).all(|w| w[1] - w[0] >= 5.0),
        "{accolades:?}"
    );
}
