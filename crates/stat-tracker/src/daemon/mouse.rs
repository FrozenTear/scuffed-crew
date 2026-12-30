//! Daemon wiring for opt-in mouse telemetry.
//!
//! Starts capture only when `mouse_telemetry` is on. Accumulates while a
//! match is active. Finalizes when the outcome is confirmed, or when the
//! game is retired if no outcome arrived, and stores only for a real
//! recorded game. A mouse failure never stops recording.

use crate::*;
use stat_tracker::mouse::{
    MouseCaptureHandle, MouseFocusRead, MouseFocusSource, MouseOpenIssue, MouseTelemetryConfig,
    probe_mouse_access,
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
    reply: Receiver<Option<stat_tracker::mouse::MatchMouseSummary>>,
}

struct Runtime {
    handle: Option<MouseCaptureHandle>,
    capturing: Option<String>,
    recovered_pending: bool,
    pending: Vec<PendingEnd>,
    /// Session whose capture already ended because the outcome was confirmed.
    /// The still-open game must not start a new recording.
    finalized: Option<String>,
    /// Summary waiting for the session row after an early confirm.
    held: Option<(String, stat_tracker::mouse::MatchMouseSummary)>,
    data_dir: std::path::PathBuf,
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
    match probe_mouse_access(config.mouse_device.as_deref()) {
        Ok(device) => {
            storage::save_mouse_status(
                &data_dir,
                &storage::MouseStatus {
                    state: "ready".into(),
                    device: Some(device),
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
                &data_dir,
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
                &data_dir,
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
                &data_dir,
                &storage::MouseStatus {
                    state: "error".into(),
                    device: None,
                    message: Some(why),
                },
            );
        }
    }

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

/// Keep capture in step with the open game. Does not wait on match end.
/// A confirmed outcome ends capture here so the summary is stored before
/// the session is retired.
pub(crate) fn tick(st: &SessionState) {
    with_runtime(|rt| {
        if rt.handle.is_none() {
            return;
        }
        if let Some(g) = st.active_game.as_ref()
            && !g.finished()
            && rt.finalized.as_deref() == Some(g.session_id.as_str())
        {
            resume_after_withdrawn_outcome(rt, &g.session_id);
        }
        let current = st.active_game.as_ref().map(|g| g.session_id.clone());
        let skip_start = st.active_game.as_ref().is_some_and(|g| {
            g.finished() || rt.finalized.as_deref() == Some(g.session_id.as_str())
        });
        if current != rt.capturing {
            if let Some(prev) = rt.capturing.take() {
                // Retire or an early confirm stores the summary. If the game
                // vanished without either, drop the buffer.
                if !rt.pending.iter().any(|p| p.session_id == prev)
                    && rt.finalized.as_deref() != Some(prev.as_str())
                    && let Some(handle) = rt.handle.as_ref()
                {
                    let _ = handle.match_discarded(&prev);
                }
            }
            if let Some(sid) = current.clone()
                && !skip_start
            {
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
            finalize_match(rt, &g.session_id, g.session_created, true);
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
/// If the outcome already ended capture, keep that summary.
pub(crate) fn on_retired(session_id: &str, session_created: bool) {
    with_runtime(|rt| {
        if rt.handle.is_none() {
            return;
        }
        if rt.capturing.as_deref() == Some(session_id) {
            rt.capturing = None;
        }
        if rt.finalized.as_deref() == Some(session_id) {
            if session_created {
                mark_session_created(rt, session_id);
            }
            finish_ready(rt);
            if session_created {
                save_held(rt, session_id);
            }
            return;
        }
        if !session_created {
            if let Some(handle) = rt.handle.as_ref() {
                let _ = handle.match_discarded(session_id);
            }
            storage::delete_mouse_summary(&rt.data_dir, session_id);
            return;
        }
        finalize_match(rt, session_id, true, false);
        finish_ready(rt);
    });
}

/// After close stores (or does not store) the session row. An early summary
/// held for a missing row is written or dropped here.
pub(crate) fn after_retire(session_id: &str, session_created: bool) {
    with_runtime(|rt| {
        if rt.handle.is_none() && rt.held.is_none() && rt.finalized.is_none() {
            return;
        }
        finish_ready(rt);
        if session_created {
            mark_session_created(rt, session_id);
            finish_ready(rt);
            save_held(rt, session_id);
        } else if rt.finalized.as_deref() == Some(session_id) {
            drop_held(rt, session_id);
            storage::delete_mouse_summary(&rt.data_dir, session_id);
        }
        if rt.finalized.as_deref() == Some(session_id) {
            rt.finalized = None;
        }
    });
}

fn resume_after_withdrawn_outcome(rt: &mut Runtime, session_id: &str) {
    rt.pending.retain(|p| p.session_id != session_id);
    drop_held(rt, session_id);
    storage::delete_mouse_summary(&rt.data_dir, session_id);
    rt.finalized = None;
}

fn finalize_match(
    rt: &mut Runtime,
    session_id: &str,
    session_created: bool,
    hold_if_unrecorded: bool,
) {
    let Some(handle) = rt.handle.as_ref() else {
        return;
    };
    if rt.capturing.as_deref() == Some(session_id) {
        rt.capturing = None;
    }
    if hold_if_unrecorded {
        rt.finalized = Some(session_id.to_string());
    }
    if !session_created && !hold_if_unrecorded {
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
            hold_if_unrecorded,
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
    store_summary(rt, session_id, &summary);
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

fn store_summary(rt: &Runtime, session_id: &str, summary: &stat_tracker::mouse::MatchMouseSummary) {
    if storage::load_mouse_summary::<stat_tracker::mouse::MatchMouseSummary>(
        &rt.data_dir,
        session_id,
    )
    .is_some()
    {
        return;
    }
    if let Err(e) = storage::save_mouse_summary(&rt.data_dir, session_id, summary) {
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
            store_summary(rt, &pending.session_id, &summary);
        } else if pending.hold_if_unrecorded {
            rt.held = Some((pending.session_id, summary));
        }
    }
}

/// Stop the capture thread. A match retired just before stop may still be
/// waiting on its reply: join first, then save whatever arrived.
pub(crate) fn stop() {
    with_runtime(|rt| {
        finish_ready(rt);
        if let Some(handle) = rt.handle.take() {
            handle.stop();
        }
        finish_ready(rt);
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

#[cfg(test)]
pub(crate) fn thread_started() -> bool {
    with_runtime(|rt| rt.handle.is_some())
}

#[cfg(test)]
pub(crate) fn capturing_id() -> Option<String> {
    with_runtime(|rt| rt.capturing.clone())
}
