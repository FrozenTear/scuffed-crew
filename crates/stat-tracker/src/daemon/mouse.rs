//! Daemon wiring for opt-in mouse telemetry.
//!
//! Starts capture only when `mouse_telemetry` is on. Accumulates while a
//! match is active. Finalizes when the game is retired, and stores only
//! for a real recorded game. A mouse failure never stops recording.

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
    reply: Receiver<Option<stat_tracker::mouse::MatchMouseSummary>>,
}

struct Runtime {
    handle: Option<MouseCaptureHandle>,
    capturing: Option<String>,
    recovered_pending: bool,
    pending: Vec<PendingEnd>,
    data_dir: std::path::PathBuf,
}

impl Runtime {
    fn empty() -> Self {
        Self {
            handle: None,
            capturing: None,
            recovered_pending: false,
            pending: Vec::new(),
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
pub(crate) fn tick(st: &SessionState) {
    with_runtime(|rt| {
        let Some(handle) = rt.handle.as_ref() else {
            return;
        };
        let current = st.active_game.as_ref().map(|g| g.session_id.clone());
        if current != rt.capturing {
            if let Some(prev) = rt.capturing.take() {
                // Retire stores the summary. If the game vanished without
                // retire, drop the buffer.
                if !rt.pending.iter().any(|p| p.session_id == prev) {
                    let _ = handle.match_discarded(&prev);
                }
            }
            if let Some(sid) = current.clone() {
                let recovered = rt.recovered_pending;
                rt.recovered_pending = false;
                if handle.match_started(sid.clone(), recovered) {
                    rt.capturing = Some(sid);
                }
            }
        } else {
            rt.recovered_pending = false;
        }
        finish_ready(rt);
    });
}

/// A game left memory. Finalize capture without blocking the daemon loop.
pub(crate) fn on_retired(session_id: &str, session_created: bool) {
    with_runtime(|rt| {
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
        if let Some(reply) = handle.request_match_end(session_id) {
            rt.pending.push(PendingEnd {
                session_id: session_id.to_string(),
                session_created,
                reply,
            });
        }
        finish_ready(rt);
    });
}

fn finish_ready(rt: &mut Runtime) {
    let mut keep = Vec::new();
    for pending in rt.pending.drain(..) {
        match pending.reply.try_recv() {
            Ok(summary) => {
                if pending.session_created
                    && let Some(summary) = summary
                    && let Err(e) =
                        storage::save_mouse_summary(&rt.data_dir, &pending.session_id, &summary)
                {
                    tracing::warn!(
                        target: "scuffed_stat_tracker",
                        error = %e,
                        "mouse telemetry: could not store the match summary, game recording goes on"
                    );
                }
            }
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
