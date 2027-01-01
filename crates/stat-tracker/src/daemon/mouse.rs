//! Daemon wiring for opt-in mouse telemetry.
//!
//! Starts capture only when `mouse_telemetry` is on. Accumulates while a
//! match is active. Snapshots the summary when the outcome is confirmed,
//! and leaves the match buffer running. Retirement discards any leftover
//! buffer and stores a summary only when none was saved early. Stores only
//! for a real recorded game. A mouse failure never stops recording.

use crate::*;
use stat_tracker::mouse::{
    MouseAccess, MouseCaptureHandle, MouseFocusRead, MouseFocusSource, MouseOpenIssue,
    MouseTelemetryConfig, probe_mouse_access,
};
use std::sync::Mutex;
#[cfg(not(test))]
use std::sync::OnceLock;
use std::sync::mpsc::Receiver;

struct LiveFocus(std::sync::Arc<dyn daemon::focus::FocusSource>);

impl MouseFocusSource for LiveFocus {
    fn read(&self) -> MouseFocusRead {
        match self.0.read() {
            daemon::focus::FocusRead::Window(ids) => MouseFocusRead::Window(ids),
            daemon::focus::FocusRead::NoWindow => MouseFocusRead::NoWindow,
            daemon::focus::FocusRead::Unreadable(_) => MouseFocusRead::Unreadable,
        }
    }
}

struct PendingEnd {
    session_id: String,
    session_created: bool,
    /// Early confirm with no session row yet: keep the summary until the
    /// row exists, instead of dropping it.
    hold_if_unrecorded: bool,
    /// Snapshot taken at outcome confirm. A later full-match save may
    /// replace it. A final summary is never overwritten.
    early: bool,
    reply: Receiver<Option<stat_tracker::mouse::MatchMouseSummary>>,
}

/// On-disk summary plus a marker that this file is an early snapshot.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredSummary {
    #[serde(flatten)]
    summary: stat_tracker::mouse::MatchMouseSummary,
    #[serde(default)]
    early: bool,
}

struct Runtime {
    handle: Option<MouseCaptureHandle>,
    capturing: Option<String>,
    recovered_pending: bool,
    pending: Vec<PendingEnd>,
    /// Session whose outcome was confirmed and snapshotted. The live buffer
    /// keeps running until retirement or a withdrawn outcome.
    finalized: Option<String>,
    /// Summary waiting for the session row after an early confirm.
    held: Option<(String, stat_tracker::mouse::MatchMouseSummary)>,
    data_dir: std::path::PathBuf,
    /// What the status file says about the mouse.
    access: Option<MouseAccess>,
}

impl Runtime {
    fn empty() -> Self {
        Self {
            handle: None,
            capturing: None,
            recovered_pending: false,
            pending: Vec::new(),
            finalized: None,
            held: None,
            data_dir: std::path::PathBuf::new(),
            access: None,
        }
    }
}

/// Production keeps one process-wide runtime. Tests run in parallel, and
/// other daemon tests also reach start, stop, tick and on_retired, so each
/// test thread gets its own runtime.
#[cfg(not(test))]
static RUNTIME: OnceLock<Mutex<Runtime>> = OnceLock::new();

#[cfg(test)]
thread_local! {
    static RUNTIME: Mutex<Runtime> = Mutex::new(Runtime::empty());
}

#[cfg(not(test))]
fn with_runtime<T>(f: impl FnOnce(&mut Runtime) -> T) -> T {
    let runtime = RUNTIME.get_or_init(|| Mutex::new(Runtime::empty()));
    f(&mut runtime.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
fn with_runtime<T>(f: impl FnOnce(&mut Runtime) -> T) -> T {
    RUNTIME.with(|runtime| f(&mut runtime.lock().unwrap_or_else(|e| e.into_inner())))
}

/// Log what the mouse access is and write it for Settings and Games.
fn report_access(data_dir: &std::path::Path, access: &MouseAccess) {
    match access {
        Ok(device) => {
            storage::save_mouse_status(
                data_dir,
                &storage::MouseStatus {
                    state: "ready".into(),
                    device: Some(device.clone()),
                    message: None,
                },
            );
        }
        Err(MouseOpenIssue::PermissionDenied) => {
            tracing::error!(
                target: "scuffed_stat_tracker",
                "mouse telemetry: permission denied on /dev/input"
            );
            storage::save_mouse_status(
                data_dir,
                &storage::MouseStatus {
                    state: "needs_permission".into(),
                    device: None,
                    message: Some(
                        "No read permission on /dev/input/event*. Add your user to the input group or install the udev rule, then restart the tracker.".into(),
                    ),
                },
            );
        }
        Err(MouseOpenIssue::NoMouse) => {
            tracing::error!(target: "scuffed_stat_tracker", "mouse telemetry: no mouse found");
            storage::save_mouse_status(
                data_dir,
                &storage::MouseStatus {
                    state: "no_mouse".into(),
                    device: None,
                    message: Some("No mouse found.".into()),
                },
            );
        }
        Err(MouseOpenIssue::Other(why)) => {
            tracing::error!(
                target: "scuffed_stat_tracker",
                error = %why,
                "mouse telemetry: could not probe a mouse"
            );
            storage::save_mouse_status(
                data_dir,
                &storage::MouseStatus {
                    state: "error".into(),
                    device: None,
                    message: Some(why.clone()),
                },
            );
        }
    }
}

/// Start capture when the config flag is on. Off opens nothing.
pub(crate) fn start(config: &config::Config) {
    let data_dir = config.data_dir.clone();
    if !config.mouse_telemetry {
        storage::save_mouse_status(&data_dir, &storage::MouseStatus::off());
        tracing::info!(
            target: "scuffed_stat_tracker",
            "mouse telemetry off: no mouse device opened"
        );
        return;
    }
    tracing::info!(target: "scuffed_stat_tracker", "mouse telemetry: starting");
    let access = probe_mouse_access(config.mouse_device.as_deref());
    report_access(&data_dir, &access);

    let focus = daemon::focus::live_source_for_mouse(&data_dir).map(|source| {
        std::sync::Arc::new(LiveFocus(source)) as std::sync::Arc<dyn MouseFocusSource>
    });
    if focus.is_none() {
        tracing::error!(
            target: "scuffed_stat_tracker",
            "mouse telemetry: no focus source for this desktop, samples stay off"
        );
    }
    let tel = MouseTelemetryConfig {
        enabled: true,
        device: config.mouse_device.clone(),
    };
    match MouseCaptureHandle::start_with_focus(tel, focus) {
        Ok(Some(handle)) => {
            with_runtime(|rt| {
                rt.handle = Some(handle);
                rt.capturing = None;
                rt.recovered_pending = true;
                rt.pending.clear();
                rt.finalized = None;
                rt.held = None;
                rt.data_dir = data_dir;
                rt.access = Some(access);
            });
        }
        Ok(None) => {}
        Err(e) => {
            tracing::error!(
                target: "scuffed_stat_tracker",
                error = %e,
                "mouse telemetry: capture thread did not start, game recording goes on"
            );
            storage::save_mouse_status(
                &config.data_dir,
                &storage::MouseStatus {
                    state: "error".into(),
                    device: None,
                    message: Some(
                        "Mouse capture did not start. Game recording is unaffected.".into(),
                    ),
                },
            );
        }
    }
}

/// The status file follows the capture thread: a mouse that was unplugged,
/// plugged in or allowed after the start is reported.
fn follow_access(rt: &mut Runtime) {
    let Some(now) = rt.handle.as_ref().and_then(MouseCaptureHandle::access) else {
        return;
    };
    if rt.access.as_ref() != Some(&now) {
        report_access(&rt.data_dir, &now);
        rt.access = Some(now);
    }
}

/// Keep capture in step with the open game. Does not wait on match end.
/// A confirmed outcome snapshots the summary here and leaves the buffer
/// running, so a withdrawn result can keep accumulating.
pub(crate) fn tick(st: &SessionState) {
    with_runtime(|rt| {
        if rt.handle.is_none() {
            return;
        }
        follow_access(rt);
        if let Some(g) = st.active_game.as_ref()
            && !g.finished()
            && rt.finalized.as_deref() == Some(g.session_id.as_str())
        {
            resume_after_withdrawn_outcome(rt, &g.session_id);
        }
        let current = st.active_game.as_ref().map(|g| g.session_id.clone());
        let skip_start = st.active_game.as_ref().is_some_and(|g| g.finished());
        if current != rt.capturing {
            if let Some(prev) = rt.capturing.take() {
                // Retire stores or discards the buffer. If the game vanished
                // without retire, drop the buffer.
                if !rt.pending.iter().any(|p| p.session_id == prev)
                    && let Some(handle) = rt.handle.as_ref()
                {
                    let _ = handle.match_discarded(&prev);
                }
            }
            if skip_start {
                // A restored finished game was seen. Do not carry recovered
                // into the next new game.
                rt.recovered_pending = false;
            } else if let Some(sid) = current.clone() {
                let recovered = rt.recovered_pending;
                rt.recovered_pending = false;
                if rt
                    .handle
                    .as_ref()
                    .is_some_and(|handle| handle.match_started(sid.clone(), recovered))
                {
                    rt.capturing = Some(sid);
                }
            }
        } else {
            rt.recovered_pending = false;
        }
        if let Some(g) = st.active_game.as_ref()
            && g.finished()
            && rt.finalized.as_deref() != Some(g.session_id.as_str())
        {
            snapshot_match(rt, &g.session_id, g.session_created);
        }
        if let Some(g) = st.active_game.as_ref()
            && g.session_created
        {
            mark_session_created(rt, &g.session_id);
        }
        finish_ready(rt);
        if let Some(g) = st.active_game.as_ref()
            && g.session_created
        {
            save_held(rt, &g.session_id);
        }
    });
}

/// A game left memory. Finalize capture without blocking the daemon loop.
/// If the outcome already saved a snapshot, discard the leftover buffer
/// and keep that summary.
pub(crate) fn on_retired(session_id: &str, session_created: bool) {
    with_runtime(|rt| {
        if rt.handle.is_none() {
            return;
        }
        if rt.finalized.as_deref() == Some(session_id) {
            if session_created {
                mark_session_created(rt, session_id);
            }
            finish_ready(rt);
            if session_created {
                save_held(rt, session_id);
            }
            if session_created && summary_saved(rt, session_id) {
                if rt.capturing.as_deref() == Some(session_id) {
                    rt.capturing = None;
                }
                if let Some(handle) = rt.handle.as_ref() {
                    let _ = handle.match_discarded(session_id);
                }
                mark_final(rt, session_id);
                return;
            }
            // The early write failed or never landed. Keep the buffer and
            // take the retirement save.
            rt.finalized = None;
        }
        if rt.capturing.as_deref() == Some(session_id) {
            rt.capturing = None;
        }
        if !session_created {
            if let Some(handle) = rt.handle.as_ref() {
                let _ = handle.match_discarded(session_id);
            }
            storage::delete_mouse_summary(&rt.data_dir, session_id);
            return;
        }
        finalize_match(rt, session_id, true);
        finish_ready(rt);
    });
}

/// After close stores (or does not store) the session row. An early summary
/// held for a missing row is written or dropped here.
pub(crate) fn after_retire(session_id: &str, session_created: bool) {
    with_runtime(|rt| {
        if rt.handle.is_none()
            && rt.held.is_none()
            && rt.finalized.is_none()
            && rt.pending.is_empty()
        {
            return;
        }
        finish_ready(rt);
        if session_created {
            mark_session_created(rt, session_id);
            finish_ready(rt);
            save_held(rt, session_id);
        } else {
            rt.pending.retain(|p| p.session_id != session_id);
            drop_held(rt, session_id);
            if rt.finalized.as_deref() == Some(session_id) {
                storage::delete_mouse_summary(&rt.data_dir, session_id);
            }
        }
        if rt.finalized.as_deref() == Some(session_id) {
            rt.finalized = None;
        }
    });
}

/// Drop an early snapshot when the outcome is cleared. Called from
/// [`unlatch_false_outcome`] and from tick, so a shutdown drain that
/// unlatches after the last tick still removes the file.
pub(crate) fn on_outcome_withdrawn(session_id: &str) {
    with_runtime(|rt| {
        resume_after_withdrawn_outcome(rt, session_id);
    });
}

fn resume_after_withdrawn_outcome(rt: &mut Runtime, session_id: &str) {
    rt.pending.retain(|p| p.session_id != session_id);
    drop_held(rt, session_id);
    storage::delete_mouse_summary(&rt.data_dir, session_id);
    if rt.finalized.as_deref() == Some(session_id) {
        rt.finalized = None;
    }
}

fn snapshot_match(rt: &mut Runtime, session_id: &str, session_created: bool) {
    if rt.pending.iter().any(|p| p.session_id == session_id) {
        return;
    }
    let Some(handle) = rt.handle.as_ref() else {
        return;
    };
    let Some(reply) = handle.request_match_snapshot(session_id) else {
        return;
    };
    rt.finalized = Some(session_id.to_string());
    rt.pending.push(PendingEnd {
        session_id: session_id.to_string(),
        session_created,
        hold_if_unrecorded: true,
        early: true,
        reply,
    });
}

fn finalize_match(rt: &mut Runtime, session_id: &str, session_created: bool) {
    let Some(handle) = rt.handle.as_ref() else {
        return;
    };
    if rt.capturing.as_deref() == Some(session_id) {
        rt.capturing = None;
    }
    if !session_created {
        let _ = handle.match_discarded(session_id);
        storage::delete_mouse_summary(&rt.data_dir, session_id);
        return;
    }
    if rt.pending.iter().any(|p| p.session_id == session_id) {
        return;
    }
    if let Some(reply) = handle.request_match_end(session_id) {
        rt.pending.push(PendingEnd {
            session_id: session_id.to_string(),
            session_created,
            hold_if_unrecorded: false,
            early: false,
            reply,
        });
    }
}

fn mark_session_created(rt: &mut Runtime, session_id: &str) {
    for pending in &mut rt.pending {
        if pending.session_id == session_id {
            pending.session_created = true;
        }
    }
}

fn save_held(rt: &mut Runtime, session_id: &str) {
    let Some((held_id, summary)) = rt.held.take() else {
        return;
    };
    if held_id != session_id {
        rt.held = Some((held_id, summary));
        return;
    }
    store_summary(rt, session_id, &summary, true);
}

fn drop_held(rt: &mut Runtime, session_id: &str) {
    if rt
        .held
        .as_ref()
        .is_some_and(|(held_id, _)| held_id == session_id)
    {
        rt.held = None;
    }
}

fn load_stored(rt: &Runtime, session_id: &str) -> Option<StoredSummary> {
    storage::load_mouse_summary::<StoredSummary>(&rt.data_dir, session_id)
}

fn summary_saved(rt: &Runtime, session_id: &str) -> bool {
    load_stored(rt, session_id).is_some()
}

fn mark_final(rt: &Runtime, session_id: &str) {
    let Some(mut stored) = load_stored(rt, session_id) else {
        return;
    };
    if !stored.early {
        return;
    }
    stored.early = false;
    if let Err(e) = storage::save_mouse_summary(&rt.data_dir, session_id, &stored) {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            error = %e,
            "mouse telemetry: could not mark the match summary final, game recording goes on"
        );
    }
}

fn store_summary(
    rt: &Runtime,
    session_id: &str,
    summary: &stat_tracker::mouse::MatchMouseSummary,
    early: bool,
) {
    if let Some(existing) = load_stored(rt, session_id)
        && (!existing.early || early)
    {
        return;
    }
    let stored = StoredSummary {
        summary: summary.clone(),
        early,
    };
    if let Err(e) = storage::save_mouse_summary(&rt.data_dir, session_id, &stored) {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            error = %e,
            "mouse telemetry: could not store the match summary, game recording goes on"
        );
    }
}

fn finish_ready(rt: &mut Runtime) {
    let mut keep = Vec::new();
    let mut ready = Vec::new();
    for pending in rt.pending.drain(..) {
        match pending.reply.try_recv() {
            Ok(summary) => ready.push((pending, summary)),
            Err(std::sync::mpsc::TryRecvError::Empty) => keep.push(pending),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                tracing::error!(
                    target: "scuffed_stat_tracker",
                    "mouse telemetry: capture thread ended before the match summary arrived"
                );
            }
        }
    }
    rt.pending = keep;
    for (pending, summary) in ready {
        let Some(summary) = summary else {
            continue;
        };
        if pending.session_created {
            store_summary(rt, &pending.session_id, &summary, pending.early);
        } else if pending.hold_if_unrecorded {
            rt.held = Some((pending.session_id, summary));
        }
    }
}

/// Stop the capture thread. A match retired just before stop may still be
/// waiting on its reply: join first, then save whatever arrived.
pub(crate) fn stop() {
    stop_open(None);
}

/// Stop, and if the open game is unfinished, drop any early snapshot so a
/// restart cannot keep a false-outcome file.
pub(crate) fn stop_open(st: Option<&SessionState>) {
    with_runtime(|rt| {
        finish_ready(rt);
        if let Some(handle) = rt.handle.take() {
            handle.stop();
        }
        finish_ready(rt);
        if let Some(g) = st.and_then(|st| st.active_game.as_ref())
            && !g.finished()
        {
            resume_after_withdrawn_outcome(rt, &g.session_id);
        }
        rt.capturing = None;
        rt.pending.clear();
        rt.finalized = None;
        rt.held = None;
    });
}

#[cfg(test)]
pub(crate) fn begin_match_for_test(session_id: &str) {
    with_runtime(|rt| {
        let Some(handle) = rt.handle.as_ref() else {
            return;
        };
        if handle.match_started(session_id.to_string(), false) {
            rt.capturing = Some(session_id.to_string());
        }
    });
}

/// Put an old status in place, as if the mouse had been in use until now.
#[cfg(test)]
pub(crate) fn report_ready_for_test(device: &str) {
    with_runtime(|rt| {
        let access = Ok(device.to_string());
        report_access(&rt.data_dir, &access);
        rt.access = Some(access);
    });
}

#[cfg(test)]
pub(crate) fn thread_started() -> bool {
    with_runtime(|rt| rt.handle.is_some())
}

#[cfg(test)]
pub(crate) fn capturing_id() -> Option<String> {
    with_runtime(|rt| rt.capturing.clone())
}

#[cfg(test)]
pub(crate) fn recovered_pending() -> bool {
    with_runtime(|rt| rt.recovered_pending)
}

#[cfg(test)]
pub(crate) fn held_session() -> Option<String> {
    with_runtime(|rt| rt.held.as_ref().map(|(id, _)| id.clone()))
}
