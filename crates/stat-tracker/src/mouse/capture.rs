//! Dedicated passive evdev capture thread. Never grabs a device.

use super::device::{caps_from_device, is_mouse_device, selector_names};
use super::devices::MatchCapture;
use super::focus::{FocusSnapshot, MouseFocusSource, evaluate_source, keep_samples};
use super::packet::{PacketOut, PacketState, keep_report};
use super::reader::read_event_batch;
use super::types::{MatchMouseSummary, MouseTelemetryConfig};
use evdev::raw_stream::RawDevice;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const POLL_MS: i32 = 1;
const HOTPLUG: Duration = Duration::from_secs(2);
const FOCUS_PERIOD: Duration = Duration::from_millis(1);
const THREAD_NICE: i32 = 10;

/// `_IOW('E', 0xa0, int)` on Linux.
const EVIOCSCLOCKID: libc::c_ulong = 0x4004_45a0;

enum Cmd {
    MatchStarted {
        session_id: String,
        recovered: bool,
    },
    MatchEnded {
        session_id: String,
        reply: Sender<Option<MatchMouseSummary>>,
    },
    MatchSnapshot {
        session_id: String,
        reply: Sender<Option<MatchMouseSummary>>,
    },
    MatchDiscarded {
        session_id: String,
    },
    Stop,
}

struct OpenMouse {
    path: String,
    device: RawDevice,
    packet: PacketState,
    /// The device is gone, even if a new one already has its path.
    dead: bool,
}

/// Why opening mice failed, for logs and the Settings status. Never holds
/// samples or summaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MouseOpenIssue {
    PermissionDenied,
    NoMouse,
    Other(String),
}

/// The mouse in use, or why there is none.
pub type MouseAccess = Result<String, MouseOpenIssue>;

/// The newest access result, shared with the daemon. Empty until the thread
/// has looked once.
type SharedAccess = Arc<Mutex<Option<MouseAccess>>>;

/// Handle for the capture thread. Slice 2 owns daemon wiring.
pub struct MouseCaptureHandle {
    tx: Sender<Cmd>,
    join: Option<JoinHandle<()>>,
    thread_alive: Arc<AtomicBool>,
    access: SharedAccess,
}

impl MouseCaptureHandle {
    /// Start capture. Disabled config launches nothing and returns `Ok(None)`.
    pub fn start(config: MouseTelemetryConfig) -> std::io::Result<Option<Self>> {
        Self::start_with_focus(config, None)
    }

    /// Start with an injectable focus source. A missing source fails closed.
    pub fn start_with_focus(
        config: MouseTelemetryConfig,
        focus: Option<Arc<dyn MouseFocusSource>>,
    ) -> std::io::Result<Option<Self>> {
        if !config.enabled {
            return Ok(None);
        }
        let (tx, rx) = mpsc::channel();
        let thread_alive = Arc::new(AtomicBool::new(true));
        let alive = Arc::clone(&thread_alive);
        let access = SharedAccess::default();
        let thread_access = Arc::clone(&access);
        let join = thread::Builder::new()
            .name("mouse-telemetry".into())
            .spawn(move || {
                capture_loop(config, focus, rx, alive, thread_access);
            })?;
        Ok(Some(Self {
            tx,
            join: Some(join),
            thread_alive,
            access,
        }))
    }

    /// The mouse the thread reads now, or why it has none.
    pub fn access(&self) -> Option<MouseAccess> {
        self.access
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn match_started(&self, session_id: impl Into<String>, recovered: bool) -> bool {
        match self.tx.send(Cmd::MatchStarted {
            session_id: session_id.into(),
            recovered,
        }) {
            Ok(()) => true,
            Err(_) => {
                tracing::error!(
                    target: "scuffed_stat_tracker",
                    "mouse telemetry: match start was not delivered to the capture thread"
                );
                false
            }
        }
    }

    /// Ask the capture thread to finish a match. The caller must not block
    /// the daemon loop on the reply; poll [`Receiver::try_recv`].
    pub fn request_match_end(
        &self,
        session_id: &str,
    ) -> Option<Receiver<Option<MatchMouseSummary>>> {
        let (reply, rx) = mpsc::channel();
        if self
            .tx
            .send(Cmd::MatchEnded {
                session_id: session_id.to_string(),
                reply,
            })
            .is_err()
        {
            tracing::error!(
                target: "scuffed_stat_tracker",
                "mouse telemetry: match end was not delivered to the capture thread"
            );
            return None;
        }
        Some(rx)
    }

    pub fn match_ended(&self, session_id: &str) -> Option<MatchMouseSummary> {
        self.request_match_end(session_id)?.recv().ok().flatten()
    }

    /// Ask the capture thread for a summary of the live match without
    /// ending the buffer. The caller must not block the daemon loop.
    pub fn request_match_snapshot(
        &self,
        session_id: &str,
    ) -> Option<Receiver<Option<MatchMouseSummary>>> {
        let (reply, rx) = mpsc::channel();
        if self
            .tx
            .send(Cmd::MatchSnapshot {
                session_id: session_id.to_string(),
                reply,
            })
            .is_err()
        {
            tracing::error!(
                target: "scuffed_stat_tracker",
                "mouse telemetry: match snapshot was not delivered to the capture thread"
            );
            return None;
        }
        Some(rx)
    }

    pub fn match_discarded(&self, session_id: &str) -> bool {
        match self.tx.send(Cmd::MatchDiscarded {
            session_id: session_id.to_string(),
        }) {
            Ok(()) => true,
            Err(_) => {
                tracing::error!(
                    target: "scuffed_stat_tracker",
                    "mouse telemetry: match discard was not delivered to the capture thread"
                );
                false
            }
        }
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        self.thread_alive.store(false, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub fn thread_alive(&self) -> bool {
        self.thread_alive.load(Ordering::SeqCst)
    }
}

impl Drop for MouseCaptureHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn capture_loop(
    config: MouseTelemetryConfig,
    focus: Option<Arc<dyn MouseFocusSource>>,
    rx: mpsc::Receiver<Cmd>,
    alive: Arc<AtomicBool>,
    access: SharedAccess,
) {
    unsafe {
        libc::nice(THREAD_NICE);
    }
    tracing::info!(target: "scuffed_stat_tracker", "mouse telemetry: capture thread started");
    let (mut devices, issue) = open_mice(config.device.as_deref());
    publish_access(&access, &devices, issue);
    log_open_result(&devices);
    let mut match_buf: Option<MatchCapture> = None;
    let mut match_start_mono: Option<f64> = None;
    let mut snapshot: Option<FocusSnapshot> = None;
    let mut last_focus = Instant::now() - FOCUS_PERIOD;
    let mut last_scan = Instant::now();
    let mut confirmed_since_mono: Option<f64> = None;
    let mut was_keep = false;

    loop {
        match rx.recv_timeout(Duration::from_millis(POLL_MS as u64)) {
            Ok(Cmd::Stop) => break,
            Ok(Cmd::MatchStarted {
                session_id,
                recovered,
            }) => {
                if let Some(prev) = match_buf.take() {
                    prev.discard();
                }
                match_buf = Some(MatchCapture::new(session_id, recovered));
                match_start_mono = Some(monotonic_secs());
                for mouse in &mut devices {
                    mouse.packet = PacketState::default();
                }
            }
            Ok(Cmd::MatchEnded { session_id, reply }) => {
                let _ = reply.send(end_match(
                    &mut match_buf,
                    &mut match_start_mono,
                    &session_id,
                ));
            }
            Ok(Cmd::MatchSnapshot { session_id, reply }) => {
                let summary = match_buf
                    .as_ref()
                    .and_then(|buf| (buf.session_id() == session_id).then(|| buf.snapshot()));
                let _ = reply.send(summary);
            }
            Ok(Cmd::MatchDiscarded { session_id }) => {
                if match_buf
                    .as_ref()
                    .is_some_and(|b| b.session_id() == session_id)
                {
                    if let Some(buf) = match_buf.take() {
                        buf.discard();
                    }
                    match_start_mono = None;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if last_focus.elapsed() >= FOCUS_PERIOD {
            let now = Instant::now();
            let (_focus, snap) = evaluate_source(focus.as_deref(), now);
            snapshot = snap;
            last_focus = now;
        }

        let mut keep = keep_samples(snapshot, Instant::now());
        if keep && !was_keep {
            confirmed_since_mono = Some(monotonic_secs());
        }
        if !keep {
            confirmed_since_mono = None;
        }
        was_keep = keep;
        if let Some(buf) = match_buf.as_mut() {
            buf.tick(monotonic_ns(), keep);
        }

        if last_scan.elapsed() >= HOTPLUG {
            // Keep queued focused samples, and leave unchanged devices open.
            let issue = refresh_mice(
                &mut devices,
                config.device.as_deref(),
                keep,
                confirmed_since_mono,
                match_start_mono,
                match_buf.as_mut(),
            );
            publish_access(&access, &devices, issue);
            last_scan = Instant::now();
            if devices.is_empty()
                && let Some(buf) = match_buf.as_mut()
            {
                buf.note_all_devices_lost();
            }
        }

        if devices.is_empty() {
            continue;
        }

        let mut fds: Vec<libc::pollfd> = devices
            .iter()
            .map(|d| libc::pollfd {
                fd: d.device.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, POLL_MS) };

        // Re-read focus after poll so a report drained now is not kept from
        // a verdict sampled before the wait.
        let now = Instant::now();
        let (_focus, snap) = evaluate_source(focus.as_deref(), now);
        snapshot = snap;
        last_focus = now;
        keep = keep_samples(snapshot, Instant::now());
        if keep && !was_keep {
            confirmed_since_mono = Some(monotonic_secs());
        }
        if !keep {
            confirmed_since_mono = None;
        }
        was_keep = keep;

        let mut lost = false;
        for (i, mouse) in devices.iter_mut().enumerate() {
            let poll_gone =
                rc > 0 && fds[i].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0;
            let gone = poll_gone
                || drain_device(
                    mouse,
                    keep,
                    confirmed_since_mono,
                    match_start_mono,
                    match_buf.as_mut(),
                );
            if gone {
                lost = true;
                mouse.dead = true;
            }
        }
        if lost {
            let issue = refresh_mice(
                &mut devices,
                config.device.as_deref(),
                keep,
                confirmed_since_mono,
                match_start_mono,
                match_buf.as_mut(),
            );
            publish_access(&access, &devices, issue);
            log_open_result(&devices);
        }
        // Unkept events were drained above and discarded.
    }

    if let Some(buf) = match_buf.take() {
        buf.discard();
    }
    alive.store(false, Ordering::SeqCst);
}

/// Finish the match only when it is `session_id`. The end of another game
/// leaves the live one and its start time alone.
pub(super) fn end_match(
    match_buf: &mut Option<MatchCapture>,
    match_start_mono: &mut Option<f64>,
    session_id: &str,
) -> Option<MatchMouseSummary> {
    let buf = match_buf.take_if(|buf| buf.session_id() == session_id)?;
    *match_start_mono = None;
    Some(buf.finish())
}

fn publish_access(access: &SharedAccess, devices: &[OpenMouse], issue: Option<MouseOpenIssue>) {
    let now = match devices.iter().map(|mouse| &mouse.path).min() {
        Some(path) => Ok(path.clone()),
        None => Err(issue.unwrap_or(MouseOpenIssue::NoMouse)),
    };
    *access.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
}

fn open_mice(selector: Option<&str>) -> (Vec<OpenMouse>, Option<MouseOpenIssue>) {
    let mut out = Vec::new();
    let mut issue = None;
    for path_str in list_event_nodes() {
        match open_one_mouse(&path_str, selector) {
            Ok(Some(mouse)) => out.push(mouse),
            Ok(None) => {}
            Err(err) => {
                issue = Some(classify_open_error(&err));
            }
        }
    }
    if out.is_empty() {
        log_open_issue(issue.clone().unwrap_or(MouseOpenIssue::NoMouse));
    }
    (out, issue)
}

fn list_event_nodes() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir("/dev/input") else {
        tracing::error!(
            target: "scuffed_stat_tracker",
            "mouse telemetry: cannot list /dev/input"
        );
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with("event") {
            out.push(path.to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

fn open_one_mouse(path_str: &str, selector: Option<&str>) -> std::io::Result<Option<OpenMouse>> {
    if sysfs_rejects_node(path_str, selector) {
        return Ok(None);
    }
    // `from_fd` only runs ioctls. Capture never asks evdev to buffer events,
    // so event_buf stays empty and later fd reads cannot skip events.
    let device = open_readonly(path_str)?;
    let caps = caps_from_device(path_str, &device);
    if !is_mouse_device(&caps, selector) {
        return Ok(None);
    }
    set_nonblocking(device.as_raw_fd())?;
    set_monotonic_clock(device.as_raw_fd())?;
    tracing::info!(
        target: "scuffed_stat_tracker",
        device = path_str,
        "mouse telemetry: using mouse device"
    );
    Ok(Some(OpenMouse {
        path: path_str.to_string(),
        device,
        packet: PacketState::default(),
        dead: false,
    }))
}

/// Open `/dev/input/event*` read-only. Never asks for write access.
fn open_readonly(path: &str) -> std::io::Result<RawDevice> {
    let c_path = std::ffi::CString::new(path)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "mouse path"))?;
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let owned = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
    RawDevice::from_fd(owned)
}

fn classify_open_error(err: &std::io::Error) -> MouseOpenIssue {
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        MouseOpenIssue::PermissionDenied
    } else {
        MouseOpenIssue::Other(err.to_string())
    }
}

fn log_open_issue(issue: MouseOpenIssue) {
    match issue {
        MouseOpenIssue::PermissionDenied => {
            tracing::error!(
                target: "scuffed_stat_tracker",
                "mouse telemetry: permission denied on /dev/input"
            );
        }
        MouseOpenIssue::NoMouse => {
            tracing::error!(
                target: "scuffed_stat_tracker",
                "mouse telemetry: no mouse found"
            );
        }
        MouseOpenIssue::Other(why) => {
            tracing::error!(
                target: "scuffed_stat_tracker",
                error = %why,
                "mouse telemetry: could not open a mouse"
            );
        }
    }
}

fn log_open_result(devices: &[OpenMouse]) {
    if devices.is_empty() {
        return;
    }
    tracing::info!(
        target: "scuffed_stat_tracker",
        count = devices.len(),
        "mouse telemetry: mice open"
    );
}

fn refresh_mice(
    devices: &mut Vec<OpenMouse>,
    selector: Option<&str>,
    keep: bool,
    confirmed_since_mono: Option<f64>,
    match_start_mono: Option<f64>,
    mut match_buf: Option<&mut MatchCapture>,
) -> Option<MouseOpenIssue> {
    for mouse in devices.iter_mut() {
        mouse.dead |= drain_device(
            mouse,
            keep,
            confirmed_since_mono,
            match_start_mono,
            match_buf.as_deref_mut(),
        );
    }
    let present = list_event_nodes();
    let lost: Vec<String> = devices
        .iter()
        .filter(|mouse| !stays_open(&mouse.path, mouse.dead, &present))
        .map(|mouse| mouse.path.clone())
        .collect();
    if let Some(buf) = match_buf.as_mut() {
        for path in &lost {
            buf.note_device_lost(path);
        }
    }
    devices.retain(|mouse| stays_open(&mouse.path, mouse.dead, &present));
    let mut issue = None;
    for path in present {
        if devices.iter().any(|mouse| mouse.path == path) {
            continue;
        }
        match open_one_mouse(&path, selector) {
            Ok(Some(mouse)) => devices.push(mouse),
            Ok(None) => {}
            Err(err) => issue = Some(classify_open_error(&err)),
        }
    }
    issue
}

/// A dead device never comes back on its old handle, so it is closed even
/// when its path exists again. The same pass then opens the new one.
pub(super) fn stays_open(path: &str, dead: bool, present: &[String]) -> bool {
    !dead && present.iter().any(|p| p == path)
}

/// Probe read access without opening a device. Used while the toggle is
/// off, so Settings can show permission state and still open nothing.
pub fn probe_mouse_access(selector: Option<&str>) -> Result<String, MouseOpenIssue> {
    let mut permission_denied = false;
    for path in list_event_nodes() {
        if sysfs_rejects_node(&path, selector) {
            continue;
        }
        if let Some(sel) = selector
            && !sel.is_empty()
            && sysfs_selected(&path, sel) != Some(true)
        {
            continue;
        }
        let c_path = match std::ffi::CString::new(path.as_str()) {
            Ok(p) => p,
            Err(_) => continue,
        };
        let rc = unsafe { libc::access(c_path.as_ptr(), libc::R_OK) };
        if rc == 0 {
            return Ok(path);
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            permission_denied = true;
        }
    }
    if permission_denied {
        Err(MouseOpenIssue::PermissionDenied)
    } else {
        Err(MouseOpenIssue::NoMouse)
    }
}

fn set_nonblocking(fd: RawFd) -> std::io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let rc = unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
    if rc < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn set_monotonic_clock(fd: RawFd) -> std::io::Result<()> {
    let clock = libc::CLOCK_MONOTONIC;
    let rc = unsafe { libc::ioctl(fd, EVIOCSCLOCKID, &clock) };
    if rc < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn monotonic_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    (ts.tv_sec as u64) * 1_000_000_000 + ts.tv_nsec as u64
}

fn monotonic_secs() -> f64 {
    monotonic_ns() as f64 / 1_000_000_000.0
}

/// Drain one device until the kernel queue is empty. Each read is at most
/// 32 events, then the raw batch is zeroized.
fn drain_device(
    mouse: &mut OpenMouse,
    keep: bool,
    confirmed_since_mono: Option<f64>,
    match_start_mono: Option<f64>,
    mut match_buf: Option<&mut MatchCapture>,
) -> bool {
    loop {
        match read_event_batch(mouse.device.as_raw_fd()) {
            Ok(mut batch) => {
                if batch.kernel_events == 0 {
                    batch.kept.clear();
                    return false;
                }
                for sample in batch.kept.drain(..) {
                    match mouse.packet.push(sample.event) {
                        PacketOut::SynDropped => {
                            if let Some(buf) = match_buf.as_mut() {
                                buf.note_syn_dropped(&mouse.path);
                            }
                        }
                        PacketOut::Report { dx, dy } => {
                            let pending_t = sample.mono_secs;
                            let keep_this = keep_report(keep, pending_t, confirmed_since_mono);
                            if let (Some(buf), Some(start)) = (match_buf.as_mut(), match_start_mono)
                            {
                                buf.push_delta(&mouse.path, pending_t - start, dx, dy, keep_this);
                            }
                        }
                        PacketOut::None => {}
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return false,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return true,
        }
    }
}

fn sysfs_dir(path: &str) -> String {
    let event_name = path.rsplit('/').next().unwrap_or("");
    format!("/sys/class/input/{event_name}/device")
}

/// Does the config name this node? `None` when its path does not match and
/// sysfs cannot tell its name.
fn sysfs_selected(path: &str, sel: &str) -> Option<bool> {
    if selector_names(sel, path, "", None) {
        return Some(true);
    }
    let base = sysfs_dir(path);
    let name = std::fs::read_to_string(format!("{base}/name")).ok()?;
    let phys = std::fs::read_to_string(format!("{base}/phys")).unwrap_or_default();
    let phys = phys.trim_end_matches('\n');
    Some(selector_names(
        sel,
        path,
        name.trim_end_matches('\n'),
        Some(phys),
    ))
}

/// Skip keyboard and touchpad nodes, and nodes the config does not name,
/// from sysfs before opening `/dev/input`.
/// Missing sysfs falls through to the post-open capability filter.
fn sysfs_rejects_node(path: &str, selector: Option<&str>) -> bool {
    let selected = match selector {
        None | Some("") => false,
        Some(sel) => match sysfs_selected(path, sel) {
            Some(false) => return true,
            known => known == Some(true),
        },
    };
    let base = sysfs_dir(path);
    let keys = read_sysfs_bits(&format!("{base}/capabilities/key"));
    let rel = read_sysfs_bits(&format!("{base}/capabilities/rel"));
    let abs = read_sysfs_bits(&format!("{base}/capabilities/abs"));
    let props = read_sysfs_bits(&format!("{base}/properties"));
    let (Some(keys), Some(rel), Some(abs), Some(props)) = (keys, rel, abs, props) else {
        return false;
    };
    sysfs_bits_reject(&keys, &rel, &abs, &props, selected)
}

/// The same rule as [`is_mouse_device`], on sysfs bitmaps.
pub(super) fn sysfs_bits_reject(
    keys: &[u64],
    rel: &[u64],
    abs: &[u64],
    props: &[u64],
    selected: bool,
) -> bool {
    let has_rel = bit_set(rel, 0) && bit_set(rel, 1);
    if !has_rel {
        return true;
    }
    let has_keys = (16..=25)
        .chain(30..=38)
        .chain(44..=50)
        .chain([28, 15])
        .any(|b| bit_set(keys, b));
    if has_keys && !selected {
        return true;
    }
    // ABS_MT_POSITION_X = 0x35, BTN_TOOL_FINGER = 0x145, INPUT_PROP_DIRECT = 1,
    // INPUT_PROP_BUTTONPAD = 2.
    bit_set(abs, 0x35) || bit_set(keys, 0x145) || bit_set(props, 1) || bit_set(props, 2)
}

fn read_sysfs_bits(path: &str) -> Option<Vec<u64>> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_sysfs_bits(&text)
}

/// Parse a sysfs capability bitmap. Any unreadable hex word bails out so
/// later bits keep their positions.
pub(crate) fn parse_sysfs_bits(text: &str) -> Option<Vec<u64>> {
    let mut words = Vec::new();
    for word in text.split_whitespace() {
        words.push(u64::from_str_radix(word, 16).ok()?);
    }
    if words.is_empty() {
        return None;
    }
    words.reverse();
    Some(words)
}

fn bit_set(words: &[u64], bit: u32) -> bool {
    let idx = (bit / 64) as usize;
    let off = bit % 64;
    words.get(idx).is_some_and(|w| w & (1u64 << off) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysfs_hex_words_bail_on_an_unreadable_word() {
        assert_eq!(parse_sysfs_bits("3 1"), Some(vec![1, 3]));
        assert_eq!(parse_sysfs_bits("3 zz 1"), None);
        assert_eq!(parse_sysfs_bits(""), None);
    }
}
