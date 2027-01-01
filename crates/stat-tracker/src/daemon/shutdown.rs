//! Shutting down on a signal: the capture drain, closing the session and
//! the screencast within their stages, and the final upload.

use crate::*;

/// The most the shutdown waits for queued perf.log lines: 500 ms, or less
/// when less of the shutdown deadline is left.
pub(crate) fn shutdown_flush_wait(left: std::time::Duration) -> std::time::Duration {
    left.min(std::time::Duration::from_millis(500))
}

/// Longest shutdown waits for an idle compact after the stages have run.
/// A compact that is still going is detached; `vacuum.swap` recovery covers
/// a swap that was in progress.
pub(crate) const IDLE_COMPACT_SHUTDOWN_WAIT: std::time::Duration =
    std::time::Duration::from_millis(300);

/// Compact wait out of `left` of the shutdown deadline.
pub(crate) fn idle_compact_shutdown_wait(left: std::time::Duration) -> std::time::Duration {
    left.min(IDLE_COMPACT_SHUTDOWN_WAIT)
}

/// Let an in-flight capture task finish before shutdown's final sync, so its
/// snapshot is uploaded and no store write is torn by the runtime dropping it.
pub(crate) async fn drain_capture(task: Option<tokio::task::JoinHandle<()>>) {
    if let Some(t) = task
        && !t.is_finished()
    {
        tracing::info!(target: "scuffed_stat_tracker", "waiting for in-flight capture to finish");
        let _ = t.await;
    }
}

/// Close or keep the open session before the final sync.
///
/// A held board is written onto the current session only when
/// `deferred_imported` is set (it already belongs to this session). A
/// fresh-match hold belongs to the next game: it is not written onto a
/// finished session. That session's decided rows stay the ones that upload.
/// An unfinished game keeps its skeleton so a clean restart resumes it.
/// If the imported write fails, the hold stays on the skeleton. A resume
/// within 20 minutes leaves it pending. A stale start (more than 20
/// minutes, or a clock that moved backwards) archives it with the
/// persisted map and outcome.
pub(crate) async fn close_session_on_shutdown(
    st: &mut SessionState,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
) {
    let imported_write = if let Some(game) = st.active_game.as_ref()
        && game.deferred_imported
        && game.deferred.is_some()
    {
        Some(write_imported_hold(game, store).await)
    } else {
        None
    };
    match imported_write {
        Some(Ok(())) => {
            if let Some(game) = st.active_game.as_mut() {
                clear_imported_hold(game);
                // The hold is the game's first row, so nothing else writes
                // its times when the game is not finished, or at a later
                // stale restart. A finished game's close then finds its
                // times already stored, so this write marks the snapshot.
                // It only marks it: an export here runs before the skeleton
                // and the close are saved, and a deadline hit inside it would
                // leave the hold pending, so the next start stores the board
                // again. The snapshot export stage writes it last.
                if store_match_times(store, game).await {
                    mark_snapshot(&SNAPSHOT_STATE, false);
                }
            }
        }
        Some(Err(e)) => {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, "failed to store a held board on shutdown");
            persist_active_game(data_dir, st.active_game.as_ref());
            return;
        }
        None => {}
    }
    let fresh_hold = carried_deferred(st.active_game.as_ref());
    let finished = st.active_game.as_ref().is_some_and(|game| game.finished());
    if !finished {
        if let Some(game) = st.active_game.as_mut() {
            game.deferred = fresh_hold.as_ref().map(|hold| hold.0);
        }
        persist_active_game(data_dir, st.active_game.as_ref());
        return;
    }
    if let Some(game) = st.active_game.as_mut()
        && fresh_hold.is_some()
    {
        game.deferred = None;
        game.deferred_hero = None;
        game.deferred_at = None;
        game.deferred_recognizer = None;
        game.deferred_imported = false;
    }
    if st.active_game.is_some() {
        retire_active_game(st, store, data_dir, None, SHUTDOWN_CLOSE_REASON).await;
    }
    if fresh_hold.is_some() {
        let mut opened = ActiveGame::open_at(
            format!("{:016x}", rand_id()),
            detect::MatchOutcome::Unknown,
            Vec::new(),
            Instant::now(),
        );
        opened.import_hold(fresh_hold);
        st.active_game = Some(opened);
        persist_active_game(data_dir, st.active_game.as_ref());
    } else {
        persist_active_game(data_dir, None);
    }
}

/// One step of [`shutdown_from_signal`]. The steps run in
/// [`SHUTDOWN_STAGES`] order, and the deadline log names the one running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShutdownStage {
    /// Wait for the in-flight Tab capture and apply its report.
    CaptureDrain,
    /// Close or keep the game, and write the skeleton.
    SessionSave,
    /// Close the screen share, bounded by [`SCREENCAST_CLOSE_TIMEOUT`].
    ScreencastClose,
    /// Stop an in-flight sync after a short grace, else the last upload,
    /// bounded by [`final_upload_budget`].
    FinalUpload,
    /// Write the GUI snapshot.
    SnapshotExport,
}

impl ShutdownStage {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::CaptureDrain => "in-flight capture",
            Self::SessionSave => "session save",
            Self::ScreencastClose => "screencast session",
            Self::FinalUpload => "final upload",
            Self::SnapshotExport => "snapshot export",
        }
    }
}

/// Shutdown order. The game is saved right after the in-flight capture is
/// applied, before the portal close and the upload: those wait on other
/// processes and the network, and must not cost the save its share of the
/// deadline (MAIN-3). The snapshot export reads the store after the upload.
pub(crate) const SHUTDOWN_STAGES: [ShutdownStage; 5] = [
    ShutdownStage::CaptureDrain,
    ShutdownStage::SessionSave,
    ShutdownStage::ScreencastClose,
    ShutdownStage::FinalUpload,
    ShutdownStage::SnapshotExport,
];

/// A portal that does not answer gets this long. The upload keeps the rest.
pub(crate) const SCREENCAST_CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

/// Deadline time the capture drain leaves for the session save. A capture
/// stuck in OCR or a screenshot fallback is abandoned at that point, and the
/// game is saved without its report.
pub(crate) const SESSION_SAVE_RESERVE: std::time::Duration = std::time::Duration::from_millis(1500);

/// Wait for the in-flight capture until only [`SESSION_SAVE_RESERVE`] of
/// `left` remains. Returns false when the capture was abandoned; its task is
/// detached, not aborted, so a store write it has started is not torn.
pub(crate) async fn drain_capture_within(
    task: Option<tokio::task::JoinHandle<()>>,
    left: std::time::Duration,
) -> bool {
    let budget = left.saturating_sub(SESSION_SAVE_RESERVE);
    if tokio::time::timeout(budget, drain_capture(task))
        .await
        .is_ok()
    {
        return true;
    }
    tracing::warn!(
        target: "scuffed_stat_tracker",
        budget_ms = budget.as_millis() as u64,
        "in-flight capture abandoned at shutdown; saving the game without it"
    );
    false
}

/// The deadline log for a shutdown stopped at `SHUTDOWN_STAGES[at]`.
pub(crate) fn shutdown_overrun_at(at: usize) -> String {
    let at = at.min(SHUTDOWN_STAGES.len() - 1);
    let not_reached: Vec<&str> = SHUTDOWN_STAGES[at + 1..]
        .iter()
        .map(|stage| stage.label())
        .collect();
    stat_tracker::replace::shutdown_overrun_line(SHUTDOWN_STAGES[at].label(), &not_reached)
}

/// Apply every capture report already sent. [`drain_capture`] waits for the
/// task; its report is in the channel, and would be lost with it: session
/// splits, the previous game's seal, the gate, a held board, the map and the
/// hero authority (MAIN-2).
pub(crate) async fn apply_landed_capture_reports(
    st: &mut SessionState,
    capture_rx: &mut CaptureReports,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
) {
    while let Ok((sid, result)) = capture_rx.try_recv() {
        // The shutdown sync that follows uploads a game this closes.
        let sid = settle_tab_probe(st, store, data_dir, sid, &result, Instant::now(), || {
            std::future::ready(())
        })
        .await;
        let stored_sid = stored_session(&sid, &result);
        // A stored row marks the snapshot like in the run loop, so the
        // shutdown write includes a final board that landed while stopping.
        if apply_capture_report(st, store, data_dir, &sid, result, Instant::now()).await {
            // The open game's times, as the run loop stores them.
            store_open_game_times(st, store, &stored_sid).await;
            refresh_snapshot_after_capture(st, store, data_dir, &stored_sid).await;
        }
    }
}

pub(crate) async fn close_screencast_on_shutdown() {
    if tokio::time::timeout(SCREENCAST_CLOSE_TIMEOUT, capture::close_if_open())
        .await
        .is_err()
    {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            timeout_ms = SCREENCAST_CLOSE_TIMEOUT.as_millis() as u64,
            "screencast session did not close in time; shutdown goes on"
        );
    }
}

/// Save the game and exit within the shared deadline. Returns the step the
/// deadline stopped, or `None` when every step finished.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn shutdown_from_signal(
    st: &mut SessionState,
    capture_task: &mut Option<tokio::task::JoinHandle<()>>,
    capture_rx: &mut CaptureReports,
    sync_task: &mut Option<tokio::task::JoinHandle<()>>,
    sync_client: Option<&sync::SyncClient>,
    sync_backoff: &std::sync::Mutex<sync::SyncBackoff>,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
) -> Option<ShutdownStage> {
    // Ask the compact to stop now. Pre-swap work only reads the live store;
    // an in-progress swap is serialized by the engine write lock. Do not
    // wait here: the stages below need the shutdown deadline.
    store.abort_idle_compact();
    // Stopped right after a wake, before the run loop saw the sleep: the
    // open game is from before it, and a save now would make it look recent.
    // `active_game.json` has its true times, so it stays as it is and the
    // next start decides, as it does after a crash.
    let slept = slept_since_check(st);
    if let Some(gap) = slept {
        tracing::info!(
            target: "scuffed_stat_tracker",
            gap_secs = gap.as_secs(),
            "stopping right after a sleep: the saved game file is left as it was"
        );
    }
    let at = std::sync::atomic::AtomicUsize::new(0);
    let stopped = tokio::select! {
        _ = async {
            for (i, stage) in SHUTDOWN_STAGES.iter().enumerate() {
                at.store(i, std::sync::atomic::Ordering::Relaxed);
                match stage {
                    ShutdownStage::CaptureDrain => {
                        drain_capture_within(
                            capture_task.take(),
                            stat_tracker::replace::shutdown_time_left(),
                        )
                        .await;
                        // Applying a report saves the game too. A board it
                        // stored is in the store already.
                        if slept.is_none() {
                            apply_landed_capture_reports(st, capture_rx, store, data_dir).await;
                        }
                    }
                    ShutdownStage::SessionSave => {
                        if slept.is_none() {
                            close_session_on_shutdown(st, store, data_dir).await;
                        }
                    }
                    ShutdownStage::ScreencastClose => close_screencast_on_shutdown().await,
                    ShutdownStage::FinalUpload => {
                        // A swap already under way holds the engine until the
                        // live close finishes. Waiting here can pass the
                        // shutdown deadline. Unsynced rows stay queued for
                        // the next start.
                        if store.swap_in_progress() {
                            tracing::info!(
                                target: "scuffed_stat_tracker",
                                "skipping the final upload: a vacuum swap is in progress"
                            );
                        } else {
                            finish_sync_on_shutdown(
                                sync_client,
                                sync_backoff,
                                sync_task,
                                store,
                                data_dir,
                            )
                            .await;
                        }
                    }
                    ShutdownStage::SnapshotExport => {
                        // Same close wait as the final upload. The store stays
                        // authoritative; the next start or GUI refresh rewrites
                        // a snapshot that was still dirty.
                        if store.swap_in_progress() {
                            tracing::info!(
                                target: "scuffed_stat_tracker",
                                "skipping the snapshot export: a vacuum swap is in progress"
                            );
                        } else {
                            flush_snapshot_if_dirty(store, data_dir).await;
                        }
                        // The query server holds a store handle; it ends here, before
                        // the store closes. The app then reads that file.
                        super::query_server::stop(data_dir);
                        // perf.log lines already queued go to disk before the
                        // process ends (the open window is not closed here).
                        // Bounded by what is left of the shutdown deadline,
                        // off the async workers.
                        let wait = shutdown_flush_wait(stat_tracker::replace::shutdown_time_left());
                        let flushed = tokio::task::spawn_blocking(move || {
                            stat_tracker::perf_log::flush(wait)
                        })
                        .await
                        .unwrap_or(false);
                        if !flushed {
                            tracing::debug!(
                                target: "scuffed_stat_tracker",
                                wait_ms = wait.as_millis() as u64,
                                "perf.log lines may be lost: the log thread did not answer in time"
                            );
                        }
                    }
                }
            }
            let wait = idle_compact_shutdown_wait(stat_tracker::replace::shutdown_time_left());
            store.wait_idle_compact(wait).await;
        } => None,
        _ = tokio::time::sleep(stat_tracker::replace::shutdown_time_left()) => {
            // Returning here used to leave the runtime drop waiting on
            // blocking tasks. `main` calls `Runtime::shutdown_timeout` with
            // this same deadline, so those tasks cannot hold the exit.
            // The step is read now, not when shutdown began.
            let stopped = at
                .load(std::sync::atomic::Ordering::Relaxed)
                .min(SHUTDOWN_STAGES.len() - 1);
            tracing::error!(target: "scuffed_stat_tracker", "{}", shutdown_overrun_at(stopped));
            Some(SHUTDOWN_STAGES[stopped])
        }
    };
    daemon::mouse::stop_open(Some(st));
    stopped
}

/// Longest the final upload stage runs, an in-flight sync included. A stop
/// is meant to take under 2 s; a server that holds the upload (bad Wi-Fi,
/// server down) would otherwise take the whole shutdown deadline and leave
/// the store unclosed.
pub(crate) const FINAL_UPLOAD_CAP: std::time::Duration = std::time::Duration::from_secs(1);

/// How long an in-flight sync may still finish at shutdown before it is
/// stopped. One that is about to get its answer keeps it.
pub(crate) const SHUTDOWN_SYNC_GRACE: std::time::Duration = std::time::Duration::from_millis(300);

/// The final upload stage's budget out of `left` of the shutdown deadline:
/// [`STORE_CLOSE_WAIT`] stays with the store's close, and the stage never
/// runs past [`FINAL_UPLOAD_CAP`].
pub(crate) fn final_upload_budget(left: std::time::Duration) -> std::time::Duration {
    left.saturating_sub(STORE_CLOSE_WAIT).min(FINAL_UPLOAD_CAP)
}

pub(crate) async fn finish_sync_on_shutdown(
    client: Option<&sync::SyncClient>,
    backoff: &std::sync::Mutex<sync::SyncBackoff>,
    task: &mut Option<tokio::task::JoinHandle<()>>,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
) {
    let budget = final_upload_budget(stat_tracker::replace::shutdown_time_left());
    settle_sync_on_shutdown(task, budget, || async {
        let outcome = upload_once(client, backoff, store, data_dir, None).await;
        apply_sync_backoff(backoff, outcome);
    })
    .await;
}

/// How [`settle_sync_on_shutdown`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShutdownSync {
    /// The final upload ran to its end.
    Uploaded,
    /// A sync was still in flight after [`SHUTDOWN_SYNC_GRACE`]: it was
    /// stopped and no final upload was tried.
    InFlightStopped,
    /// The final upload did not finish within the budget and was stopped.
    FinalCutOff,
}

/// The final upload stage within `budget`. An in-flight sync gets
/// [`SHUTDOWN_SYNC_GRACE`]; one still running then is aborted instead of
/// waited out, and no final upload follows (it would wait on the same
/// server). Otherwise `final_upload` runs in what is left of `budget`.
///
/// Stopping an upload loses nothing: rows are marked synced and tombstones
/// cleared only after the server's 2xx, so they stay queued for the next
/// start. A chunk the server took but that was not yet marked is sent
/// again, and the server keeps one row per member and session. The task
/// handle stays in `task` until it is aborted, so a deadline that drops
/// this future leaves it for [`finish_or_abort_sync`].
pub(crate) async fn settle_sync_on_shutdown<F, Fut>(
    task: &mut Option<tokio::task::JoinHandle<()>>,
    budget: std::time::Duration,
    final_upload: F,
) -> ShutdownSync
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future,
{
    let started = tokio::time::Instant::now();
    if let Some(inflight) = task.as_mut()
        && !inflight.is_finished()
    {
        let grace = budget.min(SHUTDOWN_SYNC_GRACE);
        if tokio::time::timeout(grace, &mut *inflight).await.is_err() {
            if let Some(inflight) = task.take() {
                inflight.abort();
                let _ = tokio::time::timeout(SYNC_ABORT_JOIN, inflight).await;
            }
            tracing::info!(
                target: "scuffed_stat_tracker",
                grace_ms = grace.as_millis() as u64,
                "in-flight sync stopped at shutdown; its games stay queued for the next start"
            );
            return ShutdownSync::InFlightStopped;
        }
        // Finished within the grace: its handle is spent.
        *task = None;
    }
    let left = budget.saturating_sub(started.elapsed());
    if tokio::time::timeout(left, drain_sync_then(task, final_upload))
        .await
        .is_ok()
    {
        return ShutdownSync::Uploaded;
    }
    tracing::info!(
        target: "scuffed_stat_tracker",
        budget_ms = budget.as_millis() as u64,
        "final upload stopped at shutdown; unsent games go up on the next start"
    );
    ShutdownSync::FinalCutOff
}
