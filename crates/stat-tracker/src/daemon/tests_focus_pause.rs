//! The alt-tab case: a short focus loss pauses poll reads only. It never
//! ends, resets or splits the game or the session, keeps held state, and
//! is not a missing scoreboard for the game-end logic. Synthetic session
//! state and fake focus reads only.

use super::focus::*;
use super::pregame_dump::{
    Classified, LoadingReject, PregamePhase, PregameWant, RejectLabel, Rejects, Seen,
    keeps_checked, keeps_unfocused_pregame,
};
use super::tests_focus_gate::{FakeSource, window};
use super::tests_pregame_dump::Run;
use crate::main_tests::{game, session, test_now, word_streak};
use crate::*;
use std::time::Duration;

#[test]
fn a_short_alt_tab_pauses_reads_and_resets_nothing_else() {
    let now = test_now();
    let mut active = game(detect::MatchOutcome::Unknown, None, now);
    active.session_id = "alt-tab".into();
    active.gate = Some(GateState::default());
    active.reset_streak = 1;
    let mut st = session(Some(active), now);
    st.word_outcome_streak = Some(word_streak(detect::MatchOutcome::Victory, now));
    st.end_reel_wake_until = Some(now + Duration::from_secs(45));
    st.pending_outcome = Some(PendingOutcome {
        outcome: detect::MatchOutcome::Defeat,
        seen_at: now,
        source: None,
    });
    st.poll_ticks_skipped = 1;
    st.last_tab_capture = Some(now - Duration::from_secs(5));
    st.last_game_open = Some(now - Duration::from_secs(300));
    let before = |g: &ActiveGame| {
        (
            g.session_id.clone(),
            g.last_activity,
            g.opened_at,
            g.outcome,
            g.outcome_recorded_at,
            g.gate,
            g.reset_streak,
            g.pending_boundary,
        )
    };
    let before_game = before(st.active_game.as_ref().unwrap());

    // Overwatch focused, five reads of another window, focused again,
    // through the same gate and pause helper the poll arm uses.
    let mut gate = FocusGate::new(true);
    let mut paused = false;
    let reads = [
        window("overwatch.exe"),
        window("firefox"),
        window("firefox"),
        window("firefox"),
        window("firefox"),
        window("firefox"),
        window("overwatch.exe"),
    ];
    let mut skipped = Vec::new();
    for (i, read) in reads.iter().enumerate() {
        let at = now + Duration::from_millis(1_500 * i as u64);
        // Poll history from before this tick: a stability key seen once.
        st.ocr_stability.repeats("end_title", Some(1));
        let decision = gate.apply(read, at).decision;
        let skip = poll_pause(&mut paused, decision, &mut st);
        skipped.push(skip);
        if i == 1 {
            // The edge into the pause dropped the history.
            assert!(!st.ocr_stability.repeats("end_title", Some(1)));
        }
        if i == 3 {
            // Later pause ticks do not drop it again.
            assert!(st.ocr_stability.repeats("end_title", Some(1)));
        }
    }
    assert_eq!(skipped, [false, true, true, true, true, true, false]);
    assert!(!paused);

    // The game and the session are as they were.
    let after = st.active_game.as_ref().expect("the game is still open");
    // Session id, activity, open time, outcome, held counters, reset
    // streak and pending boundary, all unchanged.
    assert_eq!(before(after), before_game);
    let streak = st.word_outcome_streak.as_ref().expect("word streak kept");
    assert_eq!(
        (streak.outcome, streak.seen_at),
        (detect::MatchOutcome::Victory, now)
    );
    assert_eq!(st.end_reel_wake_until, Some(now + Duration::from_secs(45)));
    assert_eq!(
        st.pending_outcome,
        Some(PendingOutcome {
            outcome: detect::MatchOutcome::Defeat,
            seen_at: now,
            source: None,
        })
    );
    assert_eq!(st.poll_ticks_skipped, 1, "no cadence skip burnt");
    assert_eq!(st.last_tab_capture, Some(now - Duration::from_secs(5)));
    assert_eq!(st.last_game_open, Some(now - Duration::from_secs(300)));

    // No game-end or session timer fires for the pause: no quiet close,
    // and the next Tab joins the same session.
    let later = now + Duration::from_secs(30);
    assert_eq!(
        quiet_close_reason(after, later, Duration::from_secs(90)),
        None
    );
    assert!(!should_start_fresh_session(Some(after), later));
}

#[test]
fn an_unreadable_focus_never_pauses_a_read() {
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut gate = FocusGate::new(true);
    let mut paused = false;
    for i in 0..10 {
        let read = FocusRead::Unreadable("no source".into());
        let decision = gate.apply(&read, now + Duration::from_secs(i)).decision;
        assert!(!poll_pause(&mut paused, decision, &mut st), "tick {i}");
    }
    assert_eq!(gate.status(), FocusGateStatus::Unreadable);
}

/// A Tab past a finished game's grace window whose capture the focus gate
/// skipped (focus lost between the press and the grab) read no board: the
/// finished game stays open, no fresh session is opened.
#[tokio::test]
async fn a_focus_skipped_probe_tab_keeps_the_finished_game() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut finished = game(detect::MatchOutcome::Victory, Some(200), now);
    finished.session_id = "finished".into();
    let mut st = session(Some(finished), now);
    st.tab_probe = Some(TabProbe {
        old_session: "finished".into(),
        fresh_session: "fresh".into(),
        press: now,
    });
    let mut report = crate::main_tests::rejected_report("fresh");
    report.finished_game_tab = Some(boundary::FinishedGameTab::FocusSkipped);
    let sid = settle_tab_probe(
        &mut st,
        &store,
        dir.path(),
        "fresh".into(),
        &Ok(report),
        now,
        || std::future::ready(()),
    )
    .await;
    assert_eq!(sid, "finished");
    let open = st.active_game.as_ref().expect("still open");
    assert_eq!(open.session_id, "finished");
    assert_eq!(open.outcome, detect::MatchOutcome::Victory);
}

/// The event loop's poll step on a real gate with a fake source: a good
/// read of another window skips the read, unreadable keeps reading, and
/// with no gate set up (the opt-out never builds one in tests) reads go
/// on.
#[tokio::test]
async fn the_poll_step_skips_only_on_another_window() {
    use super::tests_focus_gate::FakeSource;
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut paused = false;
    let source = FakeSource::new(window("firefox"));
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    let mut logged = false;
    let mut unfocused = false;
    assert!(
        poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await
    );
    assert!(paused);
    assert!(!unfocused);
    source.set(FocusRead::Unreadable("no answer".into()));
    assert!(
        !poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await
    );
    assert!(!paused);
    source.set(window("overwatch.exe"));
    assert!(
        !poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await
    );
    assert!(
        !poll_skip_with(
            None,
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused
        )
        .await
    );
    let off = FocusGuard::new(false, Some(source.clone()), None);
    source.set(window("firefox"));
    assert!(
        !poll_skip_with(
            Some(&off),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await
    );
}

const SELECT: Seen = Seen::Phase(PregamePhase::HeroSelect);
const VOTE: Seen = Seen::Phase(PregamePhase::MapVote);

/// One poll step: the focus gate, then the pre-game tracker if the poll reads.
#[allow(clippy::too_many_arguments)]
async fn feed(
    guard: Option<&FocusGuard>,
    paused: &mut bool,
    logged: &mut bool,
    st: &mut SessionState,
    run: &mut Run,
    now: Instant,
    ms: u64,
    seen: Seen,
    frame: u32,
    pregame: bool,
) -> bool {
    let mut unfocused = false;
    let skip = poll_skip_with(
        guard,
        paused,
        st,
        now,
        pregame,
        true,
        logged,
        &mut unfocused,
    )
    .await;
    if !skip {
        run.tick(ms, seen, frame);
    }
    unfocused
}

#[tokio::test]
async fn tabbed_out_during_hero_select_keeps_the_last_frame() {
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut paused = false;
    let mut logged = false;
    let source = FakeSource::new(window("overwatch.exe"));
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    let mut run = Run::new();

    // The vote and the first hero-select frame, while Overwatch is in front.
    assert!(
        !feed(
            Some(&guard),
            &mut paused,
            &mut logged,
            &mut st,
            &mut run,
            now,
            0,
            VOTE,
            1,
            true,
        )
        .await
    );
    assert!(
        !feed(
            Some(&guard),
            &mut paused,
            &mut logged,
            &mut st,
            &mut run,
            now,
            1_500,
            SELECT,
            2,
            true,
        )
        .await
    );
    // Tabbed to another app. The pre-game is on, so the later hero-select
    // frame is still read and becomes the last one when the screen ends.
    source.set(window("zen"));
    assert!(
        feed(
            Some(&guard),
            &mut paused,
            &mut logged,
            &mut st,
            &mut run,
            now,
            3_000,
            SELECT,
            3,
            true,
        )
        .await,
        "the read happens while another window is focused"
    );
    assert!(!paused, "the poll is not paused");
    assert!(
        feed(
            Some(&guard),
            &mut paused,
            &mut logged,
            &mut st,
            &mut run,
            now,
            4_500,
            Seen::Other,
            4,
            true,
        )
        .await
    );
    assert!(
        run.names().contains(&("heroselect_last.png", 3)),
        "last hero-select frame kept, got {:?}",
        run.names()
    );
}

#[tokio::test]
async fn a_non_overwatch_frame_during_the_pregame_is_never_kept() {
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut paused = false;
    let mut logged = false;
    let source = FakeSource::new(window("overwatch.exe"));
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    let mut run = Run::new();

    // A pre-game screen first, so a folder is open, then a frame that is
    // not one (another app). The poll reads it and the tracker drops it.
    assert!(
        !feed(
            Some(&guard),
            &mut paused,
            &mut logged,
            &mut st,
            &mut run,
            now,
            0,
            VOTE,
            1,
            true,
        )
        .await
    );
    source.set(window("zen"));
    let unfocused = feed(
        Some(&guard),
        &mut paused,
        &mut logged,
        &mut st,
        &mut run,
        now,
        1_500,
        Seen::Other,
        99,
        true,
    )
    .await;
    assert!(unfocused, "the other app's frame is read, then classified");
    assert!(
        !run.names().iter().any(|(_, frame)| *frame == 99),
        "the other app's frame is not saved, got {:?}",
        run.names()
    );
    // A near miss is a turned-down check, not an Overwatch pre-game screen,
    // so an unfocused pre-game read does not keep it either.
    let want = PregameWant {
        rejected: RejectLabel::Loading.bit(),
        ..PregameWant::default()
    };
    let near_miss = Classified {
        seen: Seen::Other,
        rejects: Rejects {
            loading: Some(LoadingReject {
                text: None,
                ban_gate: false,
            }),
            ..Rejects::default()
        },
        vote: super::pregame_dump::VoteRead::Unread,
        ban_slots: None,
    };
    assert!(
        keeps_checked(want, &near_miss),
        "a focused tick may still keep a near miss for the debug file"
    );
    // A frame classed as Other is dropped, near miss included. A kept
    // ban-results frame can still be written as rejected_roster.png or
    // rejected_loading.png when the debug switch is on: that file is the
    // same Overwatch pre-game frame.
    assert!(!keeps_unfocused_pregame(want, &near_miss));
    assert!(keeps_unfocused_pregame(
        PregameWant::default(),
        &Classified::from(SELECT)
    ));
}

#[tokio::test]
async fn outside_the_pregame_the_gate_still_pauses() {
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut paused = false;
    let mut logged = false;
    let source = FakeSource::new(window("zen"));
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    let run = Run::new();
    let mut unfocused = false;
    assert!(
        poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await
    );
    assert!(paused);
    assert!(!unfocused);
    // The paused tick never reaches the tracker.
    assert!(run.names().is_empty(), "{:?}", run.names());
    // Back on Overwatch, reads go on, in or out of the pre-game.
    source.set(window("overwatch.exe"));
    assert!(
        !poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await
    );
    assert!(!paused);
}

#[tokio::test]
async fn window_none_is_no_focused_window_and_still_pauses() {
    // `window=none` is a good read: the compositor said no window is
    // focused (niri's FocusedWindow null, the overview), or a window is
    // focused and has no id. A read that failed is `window=unknown` and
    // does not pause.
    let overview = super::focus::niri::parse_niri_reply(r#"{"Ok":{"FocusedWindow":null}}"#);
    assert_eq!(overview, FocusRead::NoWindow);
    assert_eq!(window_of(&overview), "none");
    assert_eq!(window_of(&FocusRead::Window(Vec::new())), "none");
    assert_eq!(
        window_of(&FocusRead::Unreadable("niri socket: broken".into())),
        "unknown"
    );
    let now = Instant::now();
    let mut gate = FocusGate::new(true);
    assert_eq!(gate.apply(&overview, now).decision, GateDecision::Pause);
    assert_eq!(
        gate.apply(&FocusRead::Window(Vec::new()), now).decision,
        GateDecision::Pause
    );
    assert_eq!(
        gate.apply(&FocusRead::Unreadable("niri socket: broken".into()), now)
            .decision,
        GateDecision::Read
    );

    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut paused = false;
    let mut logged = false;
    let mut unfocused = false;
    let source = FakeSource::new(FocusRead::NoWindow);
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    assert!(
        poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await,
        "no focused window pauses outside the pre-game"
    );
    assert!(paused);
    assert!(!unfocused);
    source.set(FocusRead::Unreadable("niri socket: broken".into()));
    assert!(
        !poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await,
        "a failed focus read does not pause"
    );
    assert!(!paused);
}

#[tokio::test]
async fn a_screenshot_route_still_pauses_during_the_pregame() {
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut paused = false;
    let mut logged = false;
    let mut unfocused = false;
    let source = FakeSource::new(window("zen"));
    let guard = FocusGuard::new(true, Some(source), None);
    assert!(
        poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            true,
            false,
            &mut logged,
            &mut unfocused,
        )
        .await,
        "Older screenshot pauses, so the portal does not write the other window"
    );
    assert!(paused);
    assert!(!unfocused);
    assert_eq!(
        pregame_poll_decision(GateDecision::Pause, true, true),
        (GateDecision::Read, true),
        "the screencast route is the one that reads"
    );
}

#[tokio::test]
async fn window_none_during_a_screencast_pregame_is_a_read() {
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let mut paused = false;
    let mut logged = false;
    let mut unfocused = false;
    let source = FakeSource::new(FocusRead::NoWindow);
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    assert!(
        !poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            true,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await,
        "window=none during a screencast pre-game is still read and then classified"
    );
    assert!(unfocused);
    source.set(FocusRead::Unreadable("niri socket: broken".into()));
    assert!(
        !poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            false,
            false,
            &mut logged,
            &mut unfocused,
        )
        .await,
        "window=unknown fails open: a failed read keeps recording"
    );
}

#[test]
fn the_pregame_read_line_is_logged_once_per_stretch() {
    std::thread::scope(|scope| {
        for _ in 0..20 {
            scope.spawn(|| {
                let logged = super::tests_report_kit::Logged::at(tracing::Level::INFO);
                logged.during(|| {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    rt.block_on(async {
                        let now = test_now();
                        let mut st =
                            session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
                        let mut paused = false;
                        let mut logged_edge = false;
                        let mut unfocused = false;
                        let source = FakeSource::new(window("zen"));
                        let guard = FocusGuard::new(true, Some(source.clone()), None);
                        for _ in 0..3 {
                            assert!(
                                !poll_skip_with(
                                    Some(&guard),
                                    &mut paused,
                                    &mut st,
                                    now,
                                    true,
                                    true,
                                    &mut logged_edge,
                                    &mut unfocused,
                                )
                                .await
                            );
                        }
                        let lines = logged.all().join("\n");
                        let hits = lines
                            .matches("pre-game read while another window is focused")
                            .count();
                        assert_eq!(hits, 1, "{lines}");
                        source.set(window("overwatch.exe"));
                        let _ = poll_skip_with(
                            Some(&guard),
                            &mut paused,
                            &mut st,
                            now,
                            true,
                            true,
                            &mut logged_edge,
                            &mut unfocused,
                        )
                        .await;
                        assert!(!logged_edge, "focus returning arms the next stretch");
                    });
                });
            });
        }
    });
}

#[tokio::test]
async fn a_tabbed_out_stretch_keeps_the_phase_thumbnail() {
    let now = test_now();
    let mut st = session(Some(game(detect::MatchOutcome::Unknown, None, now)), now);
    let crop = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        32,
        32,
        image::Rgb([20, 30, 40]),
    ));
    assert!(!st.ocr_stability.check("phase_top", &crop));
    assert!(st.ocr_stability.check("phase_top", &crop));
    let source = FakeSource::new(window("zen"));
    let guard = FocusGuard::new(true, Some(source), None);
    let mut paused = false;
    let mut logged = false;
    let mut unfocused = false;
    for _ in 0..4 {
        let skip = poll_skip_with(
            Some(&guard),
            &mut paused,
            &mut st,
            now,
            true,
            true,
            &mut logged,
            &mut unfocused,
        )
        .await;
        assert!(!skip, "a screencast pre-game poll still reads");
        assert!(unfocused);
    }
    assert!(
        st.ocr_stability.check("phase_top", &crop),
        "the phase thumbnail was cleared"
    );
    // The post-grab drop is what resets the thumbnail and logs a pause.
    // A pre-game stream frame does not take that path, so two ticks do not flap.
    assert!(!drops_before_unfocused(true, true, true));
    let logged_lines = super::tests_report_kit::Logged::at(tracing::Level::INFO);
    logged_lines.during(|| {
        for _ in 0..2 {
            if drops_before_unfocused(true, true, true) {
                poll_pause(&mut paused, GateDecision::Pause, &mut st);
            }
        }
    });
    let text = logged_lines.all().join("\n");
    assert!(
        !text.contains("poll paused") && !text.contains("poll resumed"),
        "a pre-game stream frame flapped the pause log: {text}"
    );
    assert!(
        st.ocr_stability.check("phase_top", &crop),
        "a pre-game stream frame reset the phase thumbnail"
    );
    // A fallback frame still pauses, and that pause is what clears the thumbnail.
    assert!(drops_before_unfocused(true, false, true));
    if drops_before_unfocused(true, false, true) {
        poll_pause(&mut paused, GateDecision::Pause, &mut st);
    }
    assert!(
        !st.ocr_stability.check("phase_top", &crop),
        "a pre-game fallback frame must still clear the thumbnail when it pauses"
    );
}

#[test]
fn a_tab_in_another_window_is_info_once_per_stretch_unless_pregame() {
    let stretch = std::sync::atomic::AtomicBool::new(false);
    assert!(
        tab_ignored_is_info_with(false, &stretch),
        "the first press of a stretch is info"
    );
    assert!(
        !tab_ignored_is_info_with(false, &stretch),
        "a later press in that stretch is debug"
    );
    assert!(
        tab_ignored_is_info_with(true, &stretch),
        "pre-game presses stay info"
    );
    assert!(tab_ignored_is_info_with(true, &stretch));
    stretch.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(
        tab_ignored_is_info_with(false, &stretch),
        "focus returning starts a new stretch"
    );
    let skip = crate::main_tests::source_text::fn_source("tab_skip");
    let flat: String = skip.split_whitespace().collect();
    assert!(
        flat.contains("if!pause{TAB_STRETCH_LOGGED.store(false"),
        "the stretch clears only when the Tab check reads"
    );
    let info = crate::main_tests::source_text::fn_source("tab_ignored_is_info");
    assert!(info.contains("in_pregame()"));
    assert!(info.contains("TAB_STRETCH_LOGGED"));
}

#[test]
fn a_screenshot_route_still_logs_the_other_window_during_pregame() {
    let now = test_now();
    let mut gate = FocusGate::new(true);
    let _ = gate.apply(&window("overwatch.exe"), now);
    let applied = gate.apply(&window("zen"), now);
    let logged = super::tests_report_kit::Logged::at(tracing::Level::INFO);
    logged.during(|| {
        log_read(
            FocusGateStatus::Focused,
            &applied,
            &window("zen"),
            true,
            false,
        );
    });
    let text = logged.all().join("\n");
    assert!(
        text.contains("reads pause") && text.contains("zen"),
        "a pausing route names the window: {text}"
    );
    let quiet = super::tests_report_kit::Logged::at(tracing::Level::INFO);
    quiet.during(|| {
        log_read(
            FocusGateStatus::Focused,
            &applied,
            &window("zen"),
            true,
            true,
        );
    });
    let text = quiet.all().join("\n");
    assert!(
        !text.contains("reads pause"),
        "a screencast pre-game poll logs its own line, got {text}"
    );
}
