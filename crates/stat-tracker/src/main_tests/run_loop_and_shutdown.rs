//! Daemon tests: run_loop_and_shutdown. See `mod.rs`.

use super::*;

/// P1c. A start that the pid guard is going to refuse must not reach
/// the site or the pack files first, and the reader pack job must be
/// started for every signed-in daemon. The crash marker stays where it was:
/// after the guard and after the vacuum exit.
#[test]
fn startup_takes_the_pid_guard_before_the_site_and_always_starts_the_pack_keeper() {
    // `run` is in src/daemon/lifecycle.rs since 0.6 S6: found by name, and
    // startup runs from the umask to the end of `run`. The pack-wait
    // helpers `run` calls come after it, as they did in main.rs, so each
    // needle is still counted once across them too.
    let run = fn_source("run");
    let begin = run
        .find("    lock_down_umask();\n")
        .expect("startup begins");
    let body = [
        &run[begin..],
        fn_source("reload_names_after_install"),
        fn_source("stopped_while_waiting"),
        fn_source("keep_waiting_for_packs"),
        fn_source("reader_packs_arrive"),
    ]
    .join("\n");
    let body = body.as_str();
    let at = |needle: &str| {
        assert_eq!(body.matches(needle).count(), 1, "{needle} once in startup");
        body.find(needle).expect("counted above")
    };
    // The call of the run loop, without its arguments: another lane
    // adds one.
    const RUN_LOOP: &str = "let result = run_loop(";
    let guard = at("acquire_pid_guard(&config.data_dir)?");
    // Before anything reads the pause: an old 403 would stop uploads for good.
    let drop_old = at("sync::drop_unnamed_auth_pause(&config.data_dir);");
    assert!(drop_old < at("open_sync_client(") && drop_old < at("sync::auth_pause_reason("));
    for later in [
        "sync::drop_unnamed_auth_pause(",
        "open_sync_client(",
        "auth_pause_status(",
        "site_name::Fetch::new(",
        "maybe_vacuum(",
        "marker::start_run(",
        "startup_maintenance(",
        "open_store(",
        "packs::PackKeeper::new(",
        RUN_LOOP,
    ] {
        assert!(guard < at(later), "{later} must come after the pid guard");
    }
    // The run loop is awaited in place, whatever arguments it takes.
    let run_loop = at(RUN_LOOP);
    let call = body[run_loop..].split(';').next().expect("a statement");
    assert!(call.ends_with(".await"), "{call}");
    // The sync task's store clone is settled before either store close
    // (a stop, and the update restart).
    let settle = at("finish_or_abort_sync(");
    let closes: Vec<_> = body.match_indices("close_store_before_exit(ctx)").collect();
    assert_eq!(
        closes.len(),
        2,
        "a close for a stop and one for the restart"
    );
    assert!(closes.iter().all(|(i, _)| settle < *i));
    // The update restart runs after its close, from `run`, not the loop.
    let restart = at("restart_after_close(&data_dir, &path)");
    assert!(closes[0].0 < restart);
    // The shared restart also runs for a lost store, so `run` says why.
    assert!(at("binary on disk was replaced; restarting") < restart);
    assert!(!fn_source("run_loop").contains("restart_for_replaced_binary("));
    assert!(at("maybe_vacuum(") < at("marker::start_run("));
    // S5-CAP-8: perf.log starts after the guard and the vacuum exit.
    assert!(guard < at("perf_log::init("));
    assert!(at("maybe_vacuum(") < at("perf_log::init("));
    // P9: nothing waits for the site before the store is open. The name and
    // the packs are asked for on tasks of their own after that.
    for site_call in [
        "sync_on_startup(",
        "fetch_daemon_config(",
        "site_name::ask(",
    ] {
        assert!(!body.contains(site_call), "{site_call} in startup");
    }
    let store = at("open_store(");
    let name = at("site_name::Fetch::new(");
    assert!(store < name && name < at("tokio::spawn(fetch.run());"));
    // The keeper does not depend on whether sync is paused.
    let keeper = at("packs::PackKeeper::new(");
    let paused = at("auth_pause_status(");
    assert!(
        body[paused..keeper].contains("\n        }\n"),
        "the keeper must be made outside the paused branch: {}",
        &body[paused..keeper]
    );
    let spawn = at(
        "    if let Some(extras) = extra_packs {\n        tokio::spawn(extras.run_from_start());\n",
    );
    assert!(store < spawn);
    assert!(keeper < spawn && spawn < run_loop);
}

/// Deleting the command-tick call, or the upload inside the timer, fails
/// this test even if a lookalike helper is left behind.
#[test]
fn daemon_loop_runs_the_quiet_close_timer_and_its_sync() {
    // Bound the slice to `run_loop` itself, by name. The night harness and
    // this test both mention the same names elsewhere; an unbounded search
    // would match those and stay green after the timer was deleted.
    // (`analyze_frame`, which used to end the slice, is in
    // src/daemon/tab/vision.rs since 0.6 S3.)
    let run_loop = fn_source("run_loop");
    let call = run_loop
        .find("close_quiet_session_and_sync(")
        .expect("the command tick must call the quiet-close timer");
    let window = &run_loop[call..call + 800];
    assert!(
        window.contains("schedule_store_sync("),
        "the command tick must schedule the upload instead of awaiting it"
    );
    assert!(
        !window.contains("finish_sync_on_shutdown("),
        "the command tick must not await the shutdown upload"
    );
    // In src/daemon/session/transitions.rs since 0.6 S7: found by name.
    let fn_body = fn_source("close_quiet_session_and_sync");
    assert!(
        fn_body.contains("sync_now().await"),
        "deleting the sync call inside the quiet-close timer must fail"
    );
    assert!(
        fn_body.contains("persist_active_game(data_dir, None)"),
        "a restart must see the session already closed"
    );
    assert!(
        run_loop.contains("begin_daemon_session("),
        "startup must drop a stale skeleton and schedule its upload"
    );
    let startup = run_loop.find("begin_daemon_session(").expect("startup");
    let loop_at = run_loop.find("loop {").expect("daemon loop");
    assert!(
        startup < loop_at,
        "startup sync is scheduled before the loop"
    );
    // Bounded by name: the next async fn, which used to end the slice,
    // is in src/daemon/tab/plan.rs since 0.6 S5.
    let restore_body = fn_source("recover_or_sync_active_game");
    assert!(
        restore_body.contains("startup_session(data_dir)"),
        "startup sync must restore through startup_session"
    );
    // In src/daemon/session/suspend.rs: every arm that can save the game
    // calls it (`tests_suspend.rs`).
    let suspend_body = fn_source("reset_if_suspended");
    let suspend = suspend_body
        .find("suspend/clock-jump detected")
        .expect("suspend check");
    let after_suspend = &suspend_body[suspend..];
    let adopt_at = after_suspend
        .find("adopt_startup_session(")
        .expect("suspend must adopt the session begin_daemon_session restored");
    assert!(
        after_suspend[..adopt_at].contains("begin_daemon_session("),
        "a stale skeleton dropped on resume must be scheduled for sync"
    );
    assert!(
        !after_suspend[..adopt_at].contains("finish_sync_on_shutdown("),
        "resume must not await the upload"
    );
    // The log lines carry the bin's pinned target since `run_loop` moved to
    // src/daemon/event_loop.rs (0.6 S11), so the needles name it too.
    let ctrl_c = run_loop
        .find("tracing::info!(target: \"scuffed_stat_tracker\", \"shutting down\")")
        .expect("ctrl-c shutdown");
    let sigterm = run_loop
        .find(
            "tracing::info!(target: \"scuffed_stat_tracker\", \"SIGTERM received, shutting down\")",
        )
        .expect("sigterm shutdown");
    assert!(ctrl_c < sigterm, "ctrl-c is registered before sigterm");
    assert!(
        run_loop[ctrl_c..sigterm].contains("shutdown_from_signal("),
        "Ctrl+C must close the session through shutdown_from_signal"
    );
    assert!(
        run_loop[sigterm..].contains("shutdown_from_signal("),
        "SIGTERM must close the session through shutdown_from_signal"
    );
    // In src/daemon/shutdown.rs since 0.6 S7: found by name.
    let shutdown_body = fn_source("shutdown_from_signal");
    assert!(
        shutdown_body.contains("close_session_on_shutdown("),
        "each signal handler closes the session before the final upload"
    );
    // In src/daemon/session/active_game.rs since 0.6 S8: found by name.
    let startup_body = fn_source("begin_daemon_session");
    assert!(
        startup_body.contains("dropped.clone()"),
        "a stale skeleton on the next start must settle that session's unknown rows"
    );
    assert!(
        run_loop.contains("schedule_settled_unknown("),
        "the command tick must settle the session a boundary just closed"
    );
    assert!(
        run_loop.contains("apply_queued_commands("),
        "the command tick must run the extracted command body"
    );
    // In src/daemon/sync_sched.rs since 0.6 S2: found by name, wherever it lives.
    let settle_body = fn_source("schedule_settled_unknown");
    assert!(
        settle_body.contains("settle_closed_unknown.take()"),
        "the command tick must consume the closed session id"
    );
    assert!(
        settle_body.contains("schedule_store_sync("),
        "the command tick must schedule the settle"
    );
    // Bounded by name: `begin_daemon_session`, which used to end the
    // slice, is in src/daemon/session/active_game.rs since 0.6 S8.
    let commands_body = fn_source("apply_queued_commands");
    let set_at = commands_body
        .find("StoreCommand::SetOutcome {")
        .expect("SetOutcome arm");
    assert!(
        commands_body[set_at..].contains("schedule_store_sync("),
        "a SetOutcome on the open session must schedule the next sync"
    );
    let biased = run_loop.find("biased;").expect("biased select");
    assert!(
        biased < ctrl_c,
        "shutdown is the first arm, so a ready signal beats a ready poll"
    );
    let poll_tick = run_loop.find("poll_timer.tick()").expect("poll arm");
    assert!(sigterm < poll_tick, "the signal arms stay above the poll");
    assert_eq!(
        run_loop.matches("tokio::task::spawn_blocking(").count(),
        1,
        "the poll analysis is the only blocking task in the loop"
    );
    let blocking = run_loop
        .find("tokio::task::spawn_blocking(")
        .expect("poll analysis");
    // rc.6: the poll's grab and read are also raced against the next
    // Tab key event (`stop_for_shutdown_or_key`).
    let wrap = run_loop[..blocking]
        .rfind("stop_for_shutdown_or_key(")
        .expect("analysis is raced against shutdown");
    assert!(
        run_loop[wrap + "stop_for_shutdown_or_key(".len()..blocking]
            .trim()
            .is_empty(),
        "spawn_blocking OCR is the future passed to stop_for_shutdown_or_key"
    );
    assert_eq!(
        run_loop.matches("stop_for_shutdown_or_key(").count(),
        2,
        "only the capture grab and the OCR are raced against shutdown"
    );
    let tick_at = run_loop.find("apply_poll_tick(").expect("poll write");
    let write_at = run_loop[..tick_at]
        .rfind("finish_within_shutdown(")
        .expect("the poll write keeps the shutdown deadline");
    let bound = tick_at
        + run_loop[tick_at..]
            .find("shutdown_time_left")
            .expect("the poll write is bounded by the shared deadline");
    assert!(
        !run_loop[write_at..bound].contains("stop_for_shutdown"),
        "a started poll write is not dropped when the signal wins"
    );
}

/// rc.6: a Tab used to wait behind the poll's grab and OCR (the poll ran
/// up to ~0.8 s inside the loop), so it was stamped and served late. A
/// press now drops the running poll, and the keyboard arm gets it next.
#[tokio::test]
async fn a_tab_press_preempts_a_running_poll_and_is_not_lost() {
    let t0 = Instant::now();
    let press = detect::TabKey { down: true, at: t0 };
    let mut keys = ScriptedKeys([press].into_iter().collect());
    let mut tabs = stat_tracker::tab_retry::TabKeys::default();
    let mut pending = None;
    let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let started = std::time::Instant::now();
    let raced = stop_for_shutdown_or_key(
        slow_poll(std::sync::Arc::clone(&finished)),
        std::future::pending::<()>(),
        stat_tracker::tab_retry::next_press(&mut keys, &mut tabs),
        &mut pending,
    )
    .await;
    assert!(matches!(raced, PollRace::Preempted));
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert!(!finished.load(std::sync::atomic::Ordering::SeqCst));

    // The press the poll kept is what the keyboard arm takes next,
    // before any new event.
    let next = pending_or_next(&mut pending, async { panic!("not read") }).await;
    assert_eq!(next.unwrap(), press);
    assert!(pending.is_none());
}

/// The run loop's two halves of the bridge: the poll arm keeps the
/// bridge a preempting press took (not dropped at once), and the
/// keyboard arm takes it at its top, before the match, so a keyboard
/// error drops it too and a press holds it until its own hold exists.
#[test]
fn the_run_loop_keeps_the_preempt_bridge_until_the_keyboard_arm() {
    // Bounded by name: `analyze_frame`, which used to end the slice, is in
    // src/daemon/tab/vision.rs since 0.6 S3.
    let run_loop = fn_source("run_loop");
    // Keyboard arm.
    let arm = run_loop
        .find(concat!("result = pending_or_next(", "&mut pending_key"))
        .expect("keyboard arm");
    let arm_text = &run_loop[arm..];
    let take = arm_text
        .find(concat!("let bridge = ", "preempt_stream_hold.take();"))
        .expect("the keyboard arm takes the bridge");
    let matched = arm_text.find(concat!("match ", "result {")).expect("match");
    assert!(
        take < matched,
        "taken before the match, so Err drops it too"
    );
    let ok_arm = &arm_text[matched..];
    let start = ok_arm
        .find(concat!("capture::", "stream_key_hold(press)"))
        .expect("the press's own hold");
    let dropped = ok_arm
        .find(concat!("drop(", "bridge);"))
        .expect("bridge dropped");
    assert!(
        start < dropped,
        "the bridge outlives the press's own hold start"
    );
    // Poll arm: the bridge a preempting press took is kept.
    let preempted = run_loop
        .find(concat!("PollRace::", "Preempted => {"))
        .expect("preempted branch");
    let branch = &run_loop[preempted..];
    let branch = &branch[..branch.find(concat!("conti", "nue;")).expect("continue")];
    assert!(
        branch.contains(concat!("preempt_stream_hold = ", "bridge.take();")),
        "the preempted poll hands its bridge to the keyboard arm"
    );
    // Poll arm: its key future is the bridge-taking one.
    let poll = run_loop
        .find(concat!("capture::poll_", "grab(backend"))
        .expect("the poll grab");
    let race = &run_loop[poll..];
    let race = &race[..race
        .find(concat!("&mut pending", "_key,"))
        .expect("race end")];
    let wrap = race
        .find(concat!("with_bridge_hold", "("))
        .expect("the poll's key future takes the bridge");
    let wrapped = &race[wrap..];
    assert!(wrapped.contains(concat!("tab_retry::next_press", "(&mut kbd, &mut tabs)")));
    assert!(wrapped.contains(concat!("&mut ", "bridge,")));
    assert!(wrapped.contains(concat!("capture::stream_", "bridge_hold,")));
}

/// `KeyboardInput` keeps its quiet reopen deadline in a field. That only
/// survives the live `select!` cancelling `wait_tab` every turn if
/// `run_loop` builds one `kbd` before the loop and every keyboard race
/// borrows it. A `kbd` rebuilt each turn would restart the 30 s wait (the
/// QA bug on the PR that added the deadline).
#[test]
fn the_run_loop_builds_one_keyboard_input_outside_the_loop() {
    let run_loop = fn_source("run_loop");
    let build = concat!("let mut kbd = ", "match open_keyboard_or_shutdown(");
    assert_eq!(run_loop.matches(build).count(), 1, "kbd is built once");
    assert_eq!(
        run_loop
            .matches(concat!("open_keyboard_", "or_shutdown("))
            .count(),
        1,
        "no second keyboard open in run_loop"
    );
    assert_eq!(
        run_loop.matches(concat!("KeyboardInput::", "new(")).count(),
        0,
        "no KeyboardInput built inside run_loop"
    );
    assert_eq!(run_loop.matches(concat!("let mut ", "kbd")).count(), 1);
    let built = run_loop.find(build).expect("kbd built");
    let looped = run_loop
        .find(concat!("\n    loop ", "{"))
        .expect("the run loop");
    assert!(built < looped, "kbd is built before the loop");
    let after = &run_loop[looped..];
    assert!(after.contains(concat!("kbd.", "wait_tab()")));
    assert_eq!(
        after
            .matches(concat!("tab_retry::next_press", "(&mut kbd, &mut tabs)"))
            .count(),
        2,
        "both poll races borrow the same kbd"
    );
}

/// The pause decision (which can wait seconds for KWin's version) runs
/// next to the backend probe, not before it.
#[test]
fn the_pause_decision_runs_alongside_the_backend_probe() {
    let src = daemon_source();
    assert!(fn_source("run").contains(concat!("tokio::", "join!(")));
    let join = src.find(concat!("tokio::", "join!(")).expect("join");
    let call = &src[join..];
    let call = &call[..call.find(");").expect("join end")];
    assert!(call.contains(concat!("capture::decide_", "stream_pause(")));
    assert!(call.contains(concat!("capture::detect_", "backend()")));
    assert_eq!(
        src.matches(concat!("capture::decide_", "stream_pause("))
            .count(),
        1,
        "decided once, inside the join"
    );
}

/// The bridge hold exists before the preempted poll's grab is dropped,
/// so the stream never pauses between the poll and the press.
#[tokio::test]
async fn a_preempting_press_takes_its_bridge_before_the_poll_is_dropped() {
    struct DropLog(std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>);
    impl Drop for DropLog {
        fn drop(&mut self) {
            self.0.lock().unwrap().push("poll dropped");
        }
    }
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let press = detect::TabKey {
        down: true,
        at: Instant::now(),
    };
    let mut keys = ScriptedKeys([press].into_iter().collect());
    let mut tabs = stat_tracker::tab_retry::TabKeys::default();
    let mut pending = None;
    let mut bridge = None;
    let guard = DropLog(std::sync::Arc::clone(&log));
    let raced = stop_for_shutdown_or_key(
        async move {
            let _guard = guard;
            std::future::pending::<()>().await
        },
        std::future::pending::<()>(),
        with_bridge_hold(
            stat_tracker::tab_retry::next_press(&mut keys, &mut tabs),
            &mut bridge,
            || log.lock().unwrap().push("bridge"),
        ),
        &mut pending,
    )
    .await;
    assert!(matches!(raced, PollRace::Preempted));
    assert!(bridge.is_some());
    assert_eq!(*log.lock().unwrap(), vec!["bridge", "poll dropped"]);
    // A keyboard error takes no bridge.
    let mut none: Option<()> = None;
    let err: Result<(), &str> =
        with_bridge_hold(async { Err("keyboard lost") }, &mut none, || ()).await;
    assert!(err.is_err() && none.is_none());
}

/// The press's stream hold ends with the retry sequence, before the
/// result is analysed.
#[tokio::test]
async fn the_tab_stream_hold_ends_when_the_retries_end() {
    // No stream is registered in this process: the hold is inert, but
    // it still sits in the task until it is ended.
    let hold = capture::stream_key_hold(Instant::now());
    capture::with_tab_stream_hold(hold, async {
        assert_eq!(then_end_tab_hold(async { 7 }).await, 7);
        assert!(
            !capture::end_tab_stream_hold(),
            "then_end_tab_hold already ended it"
        );
    })
    .await;
    // Not before: the hold is still there while the retries run.
    let hold = capture::stream_key_hold(Instant::now());
    capture::with_tab_stream_hold(hold, async {
        assert!(
            then_end_tab_hold(async { capture::end_tab_stream_hold() }).await,
            "the retries still had the hold"
        );
    })
    .await;
}

/// A release must not drop the poll: during the end-reel wake that poll
/// is the outcome look in the ~3 s VICTORY window, right when a player
/// who held Tab lets go. The release still reaches the capture.
#[tokio::test]
async fn a_tab_release_does_not_preempt_the_poll() {
    let t0 = Instant::now();
    let mut keys = ScriptedKeys(
        [detect::TabKey {
            down: false,
            at: t0 + std::time::Duration::from_millis(400),
        }]
        .into_iter()
        .collect(),
    );
    let mut tabs = stat_tracker::tab_retry::TabKeys::default();
    let flight = stat_tracker::tab_retry::TabFlight::new(t0);
    tabs.started(Arc::clone(&flight));
    let mut pending = None;
    let raced = stop_for_shutdown_or_key(
        async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            "read"
        },
        std::future::pending::<()>(),
        stat_tracker::tab_retry::next_press(&mut keys, &mut tabs),
        &mut pending,
    )
    .await;
    assert!(matches!(raced, PollRace::Done("read")));
    assert!(pending.is_none());
    assert_eq!(
        flight.released_at(),
        Some(t0 + std::time::Duration::from_millis(400))
    );
}

#[tokio::test]
async fn finished_poll_work_beats_a_ready_key_and_shutdown_beats_both() {
    let press = detect::TabKey {
        down: true,
        at: Instant::now(),
    };
    let mut keys = ScriptedKeys([press].into_iter().collect());
    let mut tabs = stat_tracker::tab_retry::TabKeys::default();
    let mut pending = None;
    let raced = stop_for_shutdown_or_key(
        async { "read" },
        std::future::pending::<()>(),
        stat_tracker::tab_retry::next_press(&mut keys, &mut tabs),
        &mut pending,
    )
    .await;
    assert!(matches!(raced, PollRace::Done("read")));
    assert!(pending.is_none());
    assert_eq!(keys.0.len(), 1, "the press waits in the channel");
    let mut pending = None;
    let raced =
        stop_for_shutdown_or_key(async { "read" }, async {}, async { "tab" }, &mut pending).await;
    assert!(matches!(raced, PollRace::Shutdown));
}

/// A poll analysis that would run for half a minute must lose to shutdown
/// well inside the shared 5 second deadline. The shutdown future is
/// injected so this test does not set the process-wide shutdown clock.
#[tokio::test]
async fn a_slow_poll_analysis_yields_to_shutdown_within_the_deadline() {
    let waiter = std::sync::Arc::new(tokio::sync::Notify::new());
    let flag = std::sync::Arc::clone(&waiter);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        flag.notify_one();
    });
    let started = std::time::Instant::now();
    let raced = stop_for_shutdown(
        async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            "row"
        },
        waiter.notified(),
    )
    .await;
    assert!(raced.is_err(), "shutdown must discard the slow analysis");
    let elapsed = started.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "shutdown took {elapsed:?}, inside the 5s deadline"
    );
    assert_eq!(
        stop_for_shutdown(async { "row" }, std::future::pending::<()>())
            .await
            .expect("work finishes when shutdown never arrives"),
        "row"
    );
    assert!(
        stop_for_shutdown(async { "row" }, async {}).await.is_err(),
        "when both are ready, shutdown is polled first"
    );
}

/// Capture and OCR stay on the immediate race. Neither writes a row, so
/// dropping them when the signal wins is safe. The shutdown future is
/// injected so this test does not set the process-wide shutdown clock.
#[tokio::test]
async fn a_slow_capture_and_ocr_are_cut_off_promptly() {
    for label in ["capture", "ocr"] {
        let began = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let began_run = std::sync::Arc::clone(&began);
        let finished_run = std::sync::Arc::clone(&finished);
        let raced = stop_for_shutdown(
            async move {
                began_run.store(true, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                finished_run.store(true, std::sync::atomic::Ordering::SeqCst);
                label
            },
            async {},
        )
        .await;
        assert!(raced.is_err(), "{label} must be cut off when shutdown wins");
        assert!(
            !began.load(std::sync::atomic::Ordering::SeqCst),
            "{label} must not start when shutdown is already waiting"
        );
        assert!(
            !finished.load(std::sync::atomic::Ordering::SeqCst),
            "{label} must not finish"
        );

        let finished_late = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = std::sync::Arc::clone(&finished_late);
        let waiter = std::sync::Arc::new(tokio::sync::Notify::new());
        let wake = std::sync::Arc::clone(&waiter);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            wake.notify_one();
        });
        let started = std::time::Instant::now();
        let raced = stop_for_shutdown(
            async move {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            },
            waiter.notified(),
        )
        .await;
        assert!(raced.is_err(), "{label} in flight must be dropped");
        assert!(!finished_late.load(std::sync::atomic::Ordering::SeqCst));
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "{label} took {elapsed:?}, inside the 5s deadline"
        );
    }
}

/// The signal lands after `retire_active_game` has taken the game out of
/// memory and before the sealed outcome is stored. The write is not
/// dropped, so the outcome is still in the store. The shutdown future is
/// injected so this test does not set the process-wide shutdown clock.
#[tokio::test]
async fn a_shutdown_during_retire_still_persists_the_sealed_outcome() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(test_match("sess-shutdown-seal", "unknown"))
        .await
        .unwrap();
    let mut sealed = game(detect::MatchOutcome::Unknown, None, Instant::now());
    sealed.session_id = "sess-shutdown-seal".into();
    sealed.session_created = true;
    sealed.result_mark = Some(ResultMark {
        outcome: detect::MatchOutcome::Defeat,
        confirmed: false,
        seen_at: Instant::now() - Duration::from_secs(20),
    });
    let mut st = session(Some(sealed), Instant::now());

    let entered = std::sync::Arc::new(tokio::sync::Notify::new());
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    let shutdown = std::sync::Arc::new(tokio::sync::Notify::new());
    let entered_w = std::sync::Arc::clone(&entered);
    let release_w = std::sync::Arc::clone(&release);
    let shutdown_w = std::sync::Arc::clone(&shutdown);
    tokio::spawn(async move {
        entered_w.notified().await;
        shutdown_w.notify_one();
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        release_w.notify_one();
    });

    let started = Instant::now();
    let finished = finish_within_shutdown(
        retire_after_pause(
            &mut st,
            &store,
            dir.path(),
            Some(detect::MatchOutcome::Defeat),
            "test: shutdown mid-write",
            async move {
                entered.notify_one();
                release.notified().await;
            },
        ),
        shutdown.notified(),
        || Duration::from_secs(2),
    )
    .await;
    assert!(
        finished.is_ok(),
        "the seal write must finish inside the deadline"
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "the seal write took {elapsed:?}"
    );
    assert!(
        st.active_game.is_none(),
        "the game left memory before the store call"
    );
    let snaps = store
        .get_session_snapshots("sess-shutdown-seal")
        .await
        .unwrap();
    assert_eq!(snaps[0].outcome, "defeat");
}

/// The sole owner's close finishes: the store opens again at once, with no
/// retry, and the row is there.
#[tokio::test]
async fn close_store_within_closes_a_sole_owner() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = std::sync::Arc::new(o8_ctx(dir.path(), false).await);
    ctx.store
        .insert_match(test_match("s1", "victory"))
        .await
        .unwrap();
    assert_eq!(
        close_store_within(
            ctx,
            &daemon::snapshot_writer::SnapshotWriter::new(),
            Duration::from_secs(5)
        )
        .await,
        StoreClose::Closed
    );
    let reopened = storage::LocalStore::open(dir.path())
        .await
        .expect("open on the first try");
    assert_eq!(reopened.match_count().await.unwrap(), 1);
}

/// A task that still holds the context: no close starts and no wait runs.
#[tokio::test]
async fn close_store_within_leaves_a_shared_context_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = std::sync::Arc::new(o8_ctx(dir.path(), false).await);
    let held = std::sync::Arc::clone(&ctx);
    let started = std::time::Instant::now();
    assert_eq!(
        close_store_within(
            ctx,
            &daemon::snapshot_writer::SnapshotWriter::new(),
            Duration::from_secs(5)
        )
        .await,
        StoreClose::Shared
    );
    assert!(started.elapsed() < Duration::from_secs(1), "no wait");
    assert!(
        !storage::wait_for_engine_close(dir.path(), Duration::ZERO).await,
        "the store is still open"
    );
    drop(held);
}

/// A store clone outside the context (a sync task's) keeps SurrealKV open:
/// the wait runs out and says so.
#[tokio::test]
async fn close_store_within_runs_out_while_a_store_clone_lives() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = std::sync::Arc::new(o8_ctx(dir.path(), false).await);
    let clone = ctx.store.clone();
    assert_eq!(
        close_store_within(
            ctx,
            &daemon::snapshot_writer::SnapshotWriter::new(),
            Duration::from_millis(50)
        )
        .await,
        StoreClose::NotClosed
    );
    drop(clone);
    assert!(storage::wait_for_engine_close(dir.path(), Duration::from_secs(5)).await);
}

/// 559 should-fix 2: the update restart lets go of the run marker and the
/// pid file before its exec, and puts back only the marker when every exec
/// failed. It never writes the pid file back: `_pid_guard` removes it when
/// `run` returns, so a restore did nothing. A failed exec of the new binary
/// starts this one again (`replace::reexec_or_restart_self`), so a tracker
/// outside systemd keeps tracking.
#[test]
fn the_restart_after_close_hands_off_and_leaves_the_pid_file_alone() {
    let body = fn_source("restart_after_close");
    let at = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing from restart_after_close"))
    };
    let exec = at("restart_for_replaced_binary(");
    assert!(at("release_run_marker(") < exec);
    assert!(at("release_own_pid_file(") < exec);
    assert!(exec < at("restore_run_marker("));
    assert!(!body.contains("restore_own_pid_file"));
    // The restarted binary waits out the backoff and takes its name back.
    assert!(fn_source("run_loop").contains("replace::EXEC_FAILED_ENV"));
    assert!(fn_source("main").contains("replace::name_after_self_restart();"));
}

/// A compact stuck in its snapshot must not eat the shutdown deadline.
/// Stages still run, and the live store stays readable.
#[tokio::test]
async fn a_slow_idle_compact_does_not_consume_the_shutdown_budget() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(unfinished_row("slow-compact"))
        .await
        .unwrap();
    let abort = store.compact_abort();
    let compact_store = store.clone();
    let started_compact = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = started_compact.clone();
    store.set_compact_task(tokio::spawn(async move {
        let _ = storage::idle_vacuum::compact_open_store_with(
            &compact_store,
            &abort,
            || {
                flag.store(true, std::sync::atomic::Ordering::Release);
                async {
                    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                }
            },
            || async {},
        )
        .await;
    }));
    let wait_until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !started_compact.load(std::sync::atomic::Ordering::Acquire) {
        assert!(
            std::time::Instant::now() < wait_until,
            "compact never entered the snapshot"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(
        store.get_all_matches().await.is_ok(),
        "the store stays usable while a compact is in its snapshot"
    );

    let now = test_now();
    let mut st = session(None, now);
    let started = std::time::Instant::now();
    let stopped = shutdown_from_signal(
        &mut st,
        &mut None,
        &mut tokio::sync::mpsc::unbounded_channel().1,
        &mut None,
        None,
        &std::sync::Mutex::new(sync::SyncBackoff::default()),
        &store,
        dir.path(),
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(stopped, None, "shutdown stages must finish");
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "a slow compact must not consume the shutdown budget: {elapsed:?}"
    );
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].session_id, "slow-compact");
}

/// Shutdown during a swap has no session to save, and finishes inside the
/// deadline with the stored rows intact.
#[tokio::test]
async fn shutdown_during_a_swap_finishes_within_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(unfinished_row("swap-idle"))
        .await
        .unwrap();
    let release = store.hold_swap_for_test();
    let abort = store.compact_abort();
    let compact_store = store.clone();
    store.set_compact_task(tokio::spawn(async move {
        let _ = storage::idle_vacuum::compact_open_store(&compact_store, &abort, || async {}).await;
    }));
    let wait_until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !store.swap_in_progress() {
        assert!(
            std::time::Instant::now() < wait_until,
            "compact never reached the swap"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    let now = test_now();
    let mut st = session(None, now);
    let started = std::time::Instant::now();
    let stopped = shutdown_from_signal(
        &mut st,
        &mut None,
        &mut tokio::sync::mpsc::unbounded_channel().1,
        &mut None,
        None,
        &std::sync::Mutex::new(sync::SyncBackoff::default()),
        &store,
        dir.path(),
    )
    .await;
    assert!(
        store.swap_in_progress(),
        "shutdown must run while the swap is still held open"
    );
    assert_eq!(stopped, None, "shutdown stages must finish");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "shutdown during a swap must finish inside the deadline: {:?}",
        started.elapsed()
    );
    release.notify_one();
    let done = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while store.compact_task_running() {
        assert!(
            std::time::Instant::now() < done,
            "held swap did not finish after release"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].session_id, "swap-idle");
}
