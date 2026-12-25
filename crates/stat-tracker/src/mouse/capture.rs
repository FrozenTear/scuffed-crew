//! Dedicated passive evdev capture thread. Never grabs a device.

use super::device::{caps_from_device, is_mouse_device};
use super::focus::{FocusSnapshot, MouseFocusSource, evaluate_source, keep_samples};
use super::packet::{PacketOut, PacketState, keep_report};
use super::reader::filter_event;
use super::session::MatchBuffer;
use super::types::{MatchMouseSummary, MouseTelemetryConfig};
use evdev::raw_stream::RawDevice;
use std::os::fd::{AsRawFd, RawFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, UNIX_EPOCH};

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
    MatchDiscarded {
        session_id: String,
    },
    Stop,
}

struct OpenMouse {
    device: RawDevice,
    packet: PacketState,
}

/// Handle for the capture thread. Slice 2 owns daemon wiring.
pub struct MouseCaptureHandle {
    tx: Sender<Cmd>,
    join: Option<JoinHandle<()>>,
    thread_alive: Arc<AtomicBool>,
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
        let join = thread::Builder::new()
            .name("mouse-telemetry".into())
            .spawn(move || {
                capture_loop(config, focus, rx, alive);
            })?;
        Ok(Some(Self {
            tx,
            join: Some(join),
            thread_alive,
        }))
    }

    pub fn match_started(&self, session_id: impl Into<String>, recovered: bool) {
        let _ = self.tx.send(Cmd::MatchStarted {
            session_id: session_id.into(),
            recovered,
        });
    }

    pub fn match_ended(&self, session_id: &str) -> Option<MatchMouseSummary> {
        let (reply, rx) = mpsc::channel();
        if self
            .tx
            .send(Cmd::MatchEnded {
                session_id: session_id.to_string(),
                reply,
            })
            .is_err()
        {
            return None;
        }
        rx.recv().ok().flatten()
    }

    pub fn match_discarded(&self, session_id: &str) {
        let _ = self.tx.send(Cmd::MatchDiscarded {
            session_id: session_id.to_string(),
        });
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
) {
    unsafe {
        libc::nice(THREAD_NICE);
    }
    let mut devices = open_mice(config.device.as_deref());
    let mut match_buf: Option<MatchBuffer> = None;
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
                match_buf = Some(MatchBuffer::new(session_id, recovered));
                match_start_mono = Some(monotonic_secs());
                for mouse in &mut devices {
                    mouse.packet = PacketState::default();
                }
            }
            Ok(Cmd::MatchEnded { session_id, reply }) => {
                let summary = match match_buf.take() {
                    Some(buf) if buf.session_id == session_id => Some(buf.finish()),
                    Some(buf) => {
                        match_buf = Some(buf);
                        None
                    }
                    None => None,
                };
                match_start_mono = None;
                let _ = reply.send(summary);
            }
            Ok(Cmd::MatchDiscarded { session_id }) => {
                if match_buf
                    .as_ref()
                    .is_some_and(|b| b.session_id == session_id)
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

        if last_scan.elapsed() >= HOTPLUG {
            for mouse in &mut devices {
                let _ = drain_device(mouse, false, None, None, None);
            }
            devices = open_mice(config.device.as_deref());
            last_scan = Instant::now();
            if devices.is_empty()
                && let Some(buf) = match_buf.as_mut()
            {
                buf.note_device_lost();
            }
        }

        if last_focus.elapsed() >= FOCUS_PERIOD {
            let now = Instant::now();
            let (_focus, snap) = evaluate_source(focus.as_deref(), now);
            snapshot = snap;
            last_focus = now;
        }

        let keep = keep_samples(snapshot, Instant::now());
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

        let mut lost = false;
        for (i, mouse) in devices.iter_mut().enumerate() {
            if rc > 0 && fds[i].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                lost = true;
                continue;
            }
            if drain_device(
                mouse,
                keep,
                confirmed_since_mono,
                match_start_mono,
                match_buf.as_mut(),
            ) {
                lost = true;
            }
        }
        if lost {
            if let Some(buf) = match_buf.as_mut() {
                buf.note_device_lost();
            }
            devices = open_mice(config.device.as_deref());
        }
        // Unkept events were drained above and discarded.
    }

    if let Some(buf) = match_buf.take() {
        buf.discard();
    }
    alive.store(false, Ordering::SeqCst);
}

fn open_mice(selector: Option<&str>) -> Vec<OpenMouse> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/dev/input") else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("event") {
            continue;
        }
        let path_str = path.to_string_lossy().into_owned();
        if sysfs_rejects_node(name) {
            continue;
        }
        let Ok(device) = RawDevice::open(&path) else {
            continue;
        };
        let caps = caps_from_device(&path_str, &device);
        if !is_mouse_device(&caps, selector) {
            continue;
        }
        if set_nonblocking(device.as_raw_fd()).is_err() {
            continue;
        }
        if set_monotonic_clock(device.as_raw_fd()).is_err() {
            continue;
        }
        out.push(OpenMouse {
            device,
            packet: PacketState::default(),
        });
    }
    out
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

/// Drain one device until the kernel queue is empty. `evdev` 0.13 reads at
/// most 32 events per `fetch_events` call.
fn drain_device(
    mouse: &mut OpenMouse,
    keep: bool,
    confirmed_since_mono: Option<f64>,
    match_start_mono: Option<f64>,
    mut match_buf: Option<&mut MatchBuffer>,
) -> bool {
    loop {
        match mouse.device.fetch_events() {
            Ok(events) => {
                let batch: Vec<_> = events.collect();
                if batch.is_empty() {
                    return false;
                }
                for event in batch {
                    let kept = filter_event(event.event_type().0, event.code(), event.value());
                    match mouse.packet.push(kept) {
                        PacketOut::SynDropped => {
                            if let Some(buf) = match_buf.as_mut() {
                                buf.note_syn_dropped();
                            }
                        }
                        PacketOut::Report { dx, dy } => {
                            let pending_t = event_mono_secs(&event);
                            let keep_this = keep_report(keep, pending_t, confirmed_since_mono);
                            if let (Some(buf), Some(start)) = (match_buf.as_mut(), match_start_mono)
                            {
                                buf.push_delta(pending_t - start, dx, dy, keep_this);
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

/// Skip keyboard and touchpad nodes from sysfs before opening `/dev/input`.
/// Missing sysfs falls through to the post-open capability filter.
fn sysfs_rejects_node(event_name: &str) -> bool {
    let base = format!("/sys/class/input/{event_name}/device");
    let keys = read_sysfs_bits(&format!("{base}/capabilities/key"));
    let rel = read_sysfs_bits(&format!("{base}/capabilities/rel"));
    let abs = read_sysfs_bits(&format!("{base}/capabilities/abs"));
    let props = read_sysfs_bits(&format!("{base}/properties"));
    let (Some(keys), Some(rel), Some(abs), Some(props)) = (keys, rel, abs, props) else {
        return false;
    };
    let has_rel = bit_set(&rel, 0) && bit_set(&rel, 1);
    if !has_rel {
        return true;
    }
    if (16..=25)
        .chain(30..=38)
        .chain(44..=50)
        .any(|b| bit_set(&keys, b))
        || bit_set(&keys, 28)
        || bit_set(&keys, 15)
    {
        return true;
    }
    // ABS_MT_POSITION_X = 0x35, BTN_TOOL_FINGER = 0x145, INPUT_PROP_DIRECT = 1,
    // INPUT_PROP_BUTTONPAD = 2.
    bit_set(&abs, 0x35) || bit_set(&keys, 0x145) || bit_set(&props, 1) || bit_set(&props, 2)
}

fn read_sysfs_bits(path: &str) -> Option<Vec<u64>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut words: Vec<u64> = text
        .split_whitespace()
        .filter_map(|w| u64::from_str_radix(w, 16).ok())
        .collect();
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

fn event_mono_secs(event: &evdev::InputEvent) -> f64 {
    event
        .timestamp()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs_f64()
}
