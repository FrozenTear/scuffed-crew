//! Tab key input: every keyboard-like evdev device, hotplugged and checked
//! for exclusive grabs, merged into one stream of Tab presses and releases
//! ([`MultiKeyboardStream`], [`TabKey`]). Moved out of `detect` (it reads no
//! screen); `detect` re-exports these at their old paths.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use evdev::{Device, EventSummary, KeyCode};
use tokio::sync::mpsc;

/// How often the hotplug scanner looks for keyboards that appeared after
/// startup. `/dev/input`'s mtime changes whenever a node is added or removed,
/// so each tick is a single `stat` unless something actually changed.
const HOTPLUG_SCAN_INTERVAL: Duration = Duration::from_secs(3);

/// Full rescan cadence even when `/dev/input`'s mtime did not move (belt and
/// braces: devtmpfs mtime is reliable, but a missed edge here costs an evening
/// of captures, see below).
const HOTPLUG_FULL_RESCAN: Duration = Duration::from_secs(60);

/// How often each open device re-probes whether another process holds it
/// exclusively (EVIOCGRAB). Global-hotkey daemons grab at *their* startup,
/// which can be after ours.
const GRAB_RECHECK_INTERVAL: Duration = Duration::from_secs(30);

/// Per-device state shared between the device tasks and the scanner, keyed by
/// `/dev/input/eventN` path.
#[derive(Debug, Clone)]
struct KeyboardState {
    name: String,
    /// Another process holds an exclusive grab: the kernel routes every event
    /// to the grabber only and our reader sees nothing. This is silent — the
    /// stream stays open and healthy, it just never yields a key.
    grabbed: bool,
}

/// Whether a Tab press can reach the tracker at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardHealth {
    /// At least one open keyboard is ours to read.
    Readable,
    /// Another process holds every open keyboard exclusively.
    AllGrabbed,
    /// The last keyboard is gone.
    NoneLeft,
}

/// The open keyboards, shared by the device tasks and the scanner.
struct Keyboards {
    devices: Mutex<HashMap<PathBuf, KeyboardState>>,
    /// The health last given to `on_health`. `None` before the first.
    health: Mutex<Option<KeyboardHealth>>,
    on_health: Box<dyn Fn(KeyboardHealth) + Send + Sync>,
    /// A reader task ended since the last scan: scan again.
    reader_ended: AtomicBool,
}

impl Keyboards {
    fn new(on_health: impl Fn(KeyboardHealth) + Send + Sync + 'static) -> Registry {
        Arc::new(Self {
            devices: Mutex::new(HashMap::new()),
            health: Mutex::new(None),
            on_health: Box::new(on_health),
            reader_ended: AtomicBool::new(false),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, KeyboardState>> {
        self.devices.lock().expect("keyboard registry poisoned")
    }

    /// Work out the health and, when it changed, log it and pass it on. The
    /// first call always passes it on, so an older notice is cleared.
    fn report_health(&self) {
        // Held to the end, so two tasks cannot report out of order.
        let mut last = self.health.lock().expect("keyboard health poisoned");
        let (now, names) = {
            let devices = self.lock();
            let names: Vec<String> = devices.values().map(|s| s.name.clone()).collect();
            let now = if devices.is_empty() {
                KeyboardHealth::NoneLeft
            } else if devices.values().all(|s| s.grabbed) {
                KeyboardHealth::AllGrabbed
            } else {
                KeyboardHealth::Readable
            };
            (now, names)
        };
        let was = last.replace(now);
        if was == Some(now) {
            return;
        }
        match now {
            KeyboardHealth::AllGrabbed => tracing::warn!(
                devices = ?names,
                "EVERY keyboard is grabbed by another process: Tab captures will not fire until the grabber's virtual keyboard appears or the grab is released (gsr-ui: set hotkeys to the no-grab/virtual-devices mode)"
            ),
            KeyboardHealth::NoneLeft => {
                tracing::warn!(
                    "no keyboard left: Tab captures will not fire until one is connected"
                )
            }
            // A healthy start stays quiet.
            KeyboardHealth::Readable if was.is_some() => {
                tracing::info!("a readable keyboard is available again: Tab captures can fire")
            }
            KeyboardHealth::Readable => {}
        }
        (self.on_health)(now);
    }

    /// The reader task of `path` ended. A keyboard plugged back in may have
    /// this path again already, and a scan before this skipped it.
    fn reader_gone(&self, path: &std::path::Path) {
        self.lock().remove(path);
        self.reader_ended.store(true, Ordering::Release);
        self.report_health();
    }
}

type Registry = Arc<Keyboards>;

/// One Tab key event from any keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabKey {
    /// `true` for the key going down, `false` for its release. Auto-repeat
    /// is not sent.
    pub down: bool,
    /// When the key event happened, on the monotonic clock. This is the
    /// kernel's event time, not the time the daemon loop got round to it.
    pub at: Instant,
}

/// The oldest a key event's age can be and still be trusted. The reader
/// task stamps events within milliseconds, so a larger age means the wall
/// clock stepped: that event counts as happening now.
pub const MAX_KEY_EVENT_AGE: Duration = Duration::from_millis(1500);

/// Turn an evdev event time into a monotonic instant.
///
/// evdev stamps events on CLOCK_REALTIME by default. The event's age is
/// `now_real - event_time`, and the instant is `now_mono` minus that age.
/// An event stamped in the future, or older than [`MAX_KEY_EVENT_AGE`],
/// means a wall-clock step and counts as now. (A clamped old age would be
/// the worst value: past the stream deadline, and past the draw wait.)
/// `now_real` and `now_mono` are read together.
pub fn key_event_instant(
    event_time: SystemTime,
    now_real: SystemTime,
    now_mono: Instant,
) -> Instant {
    let age = now_real
        .duration_since(event_time)
        .ok()
        .filter(|age| *age <= MAX_KEY_EVENT_AGE)
        .unwrap_or(Duration::ZERO);
    now_mono.checked_sub(age).unwrap_or(now_mono)
}

/// The Tab event for one key event: a press (value 1) or a release
/// (value 0). Auto-repeat (value 2) and other keys are `None`.
pub fn tab_key_event(
    code: KeyCode,
    value: i32,
    event_time: SystemTime,
    now_real: SystemTime,
    now_mono: Instant,
) -> Option<TabKey> {
    if code != KeyCode::KEY_TAB {
        return None;
    }
    let down = match value {
        1 => true,
        0 => false,
        _ => return None,
    };
    Some(TabKey {
        down,
        at: key_event_instant(event_time, now_real, now_mono),
    })
}

/// Tab presses from every keyboard-like input device, merged into one stream.
///
/// **Why hotplug + grab detection (2026-09-01 zero-games night):** the first
/// version enumerated `/dev/input` once at startup. A global-hotkey daemon
/// (gsr-ui's `gsr-global-hotkeys --all`) started one second after the daemon,
/// grabbed every physical keyboard exclusively and re-emitted keys through a
/// uinput "virtual keyboard" that appeared a second later. The tracker held
/// only the grabbed nodes, received zero events for three hours of play, and
/// nothing above DEBUG level said why. Now: devices that appear later are
/// picked up within seconds, and a grabbed device is logged at WARN so the
/// journal names the cause, and the app is told when no keyboard is left to
/// read ([`KeyboardHealth`]).
pub struct MultiKeyboardStream {
    rx: mpsc::UnboundedReceiver<TabKey>,
}

impl MultiKeyboardStream {
    /// Open every keyboard. `on_health` gets the health of the set now, and
    /// again each time it changes.
    pub fn open(
        on_health: impl Fn(KeyboardHealth) + Send + Sync + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (tx, rx) = mpsc::unbounded_channel();
        let registry = Keyboards::new(on_health);

        let count = scan_and_open(&registry, &tx);
        if count == 0 {
            return Err("no keyboard device found: ensure user is in the 'input' group".into());
        }
        tracing::info!(
            device_count = count,
            "keyboard monitoring active on all devices"
        );
        registry.report_health();

        tokio::spawn(hotplug_scanner(registry, tx));
        Ok(MultiKeyboardStream { rx })
    }

    /// The next Tab press or release, with the time the key event happened.
    pub async fn wait_tab(&mut self) -> Result<TabKey, Box<dyn std::error::Error>> {
        self.rx
            .recv()
            .await
            .ok_or_else(|| -> Box<dyn std::error::Error> {
                "all keyboard devices disconnected".into()
            })
    }
}

/// A device counts as a keyboard when it can type: Tab alone is not enough
/// (consumer-control and system-control interfaces advertise odd key sets).
fn is_keyboard(device: &Device) -> bool {
    device.supported_keys().is_some_and(|keys| {
        keys.contains(KeyCode::KEY_TAB)
            && keys.contains(KeyCode::KEY_A)
            && keys.contains(KeyCode::KEY_ENTER)
    })
}

/// Whether another process holds `device` under an exclusive grab. Probed by
/// briefly taking the grab ourselves: EVIOCGRAB fails with EBUSY when someone
/// else already has it, and our own grab (released immediately, microseconds)
/// is the only way userspace can observe that. Any other error is treated as
/// "not grabbed" so a permissions oddity never produces a false alarm.
fn probe_grabbed(device: &mut Device) -> bool {
    match device.grab() {
        Ok(()) => {
            if let Err(e) = device.ungrab() {
                tracing::warn!(error = %e, "failed to release keyboard grab probe");
            }
            false
        }
        Err(e) => e.kind() == std::io::ErrorKind::ResourceBusy,
    }
}

/// Enumerate `/dev/input`, open every keyboard not already tracked, spawn its
/// reader task. Returns how many devices are open afterwards.
fn scan_and_open(registry: &Registry, tx: &mpsc::UnboundedSender<TabKey>) -> usize {
    let mut devices: Vec<(PathBuf, Device)> = evdev::enumerate().collect();
    devices.sort_by(|a, b| a.0.cmp(&b.0));

    for (path, mut device) in devices {
        if !is_keyboard(&device) {
            continue;
        }
        {
            let mut reg = registry.lock();
            if reg.contains_key(&path) {
                continue;
            }
            let name = device.name().unwrap_or("unknown").to_string();
            let grabbed = probe_grabbed(&mut device);
            tracing::info!(name = %name, path = %path.display(), "listening on keyboard device");
            if grabbed {
                log_grabbed(&name, &path);
            }
            reg.insert(path.clone(), KeyboardState { name, grabbed });
        }
        tokio::spawn(run_device(path, device, registry.clone(), tx.clone()));
    }

    registry.lock().len()
}

fn log_grabbed(name: &str, path: &std::path::Path) {
    tracing::warn!(
        name = %name,
        path = %path.display(),
        "keyboard is exclusively grabbed by another process (global-hotkey daemon such as gsr-ui?): Tab presses on it cannot reach the tracker; its virtual pass-through keyboard will be used if one appears"
    );
}

/// Read one device until it disappears, re-probing the exclusive-grab state
/// periodically so a grab taken after we opened the node is still reported.
async fn run_device(
    path: PathBuf,
    device: Device,
    registry: Registry,
    tx: mpsc::UnboundedSender<TabKey>,
) {
    let name = device.name().unwrap_or("unknown").to_string();
    let mut stream = match device.into_event_stream() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(device = %name, error = %e, "failed to open event stream");
            registry.lock().remove(&path);
            registry.report_health();
            return;
        }
    };
    let mut recheck = tokio::time::interval(GRAB_RECHECK_INTERVAL);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    recheck.tick().await; // first tick fires immediately; the open-time probe covered it
    loop {
        tokio::select! {
            ev = stream.next_event() => match ev {
                Ok(event) => {
                    // Read both clocks together so the event's age converts
                    // cleanly to the monotonic clock the capture uses.
                    let (now_real, now_mono) = (SystemTime::now(), Instant::now());
                    if let EventSummary::Key(_, code, value) = event.destructure()
                        && let Some(key) =
                            tab_key_event(code, value, event.timestamp(), now_real, now_mono)
                        && tx.send(key).is_err()
                    {
                        // This stream was dropped. A new one may be open
                        // already, and its health is the one that counts.
                        return;
                    }
                }
                Err(e) => {
                    tracing::info!(device = %name, error = %e, "keyboard stream ended (unplugged?)");
                    break;
                }
            },
            _ = recheck.tick() => {
                let grabbed = probe_grabbed(stream.device_mut());
                let changed = {
                    let mut reg = registry.lock();
                    match reg.get_mut(&path) {
                        Some(st) if st.grabbed != grabbed => { st.grabbed = grabbed; true }
                        _ => false,
                    }
                };
                if changed {
                    if grabbed {
                        log_grabbed(&name, &path);
                    } else {
                        tracing::info!(device = %name, "keyboard grab released: Tab presses reach the tracker again");
                    }
                    registry.report_health();
                }
            }
        }
    }
    registry.reader_gone(&path);
}

/// When the scanner looks at the devices again.
struct ScanClock {
    /// `/dev/input`'s mtime at the last look.
    mtime: Option<SystemTime>,
    last_scan: Instant,
    /// The set just changed: one more scan, because a new node can be there
    /// before this user may open it.
    once_more: bool,
}

impl ScanClock {
    /// Whether this tick scans. `reader_ended`: a reader task ended since
    /// the last tick.
    fn due(&mut self, mtime: Option<SystemTime>, reader_ended: bool, now: Instant) -> bool {
        let changed = mtime != self.mtime || reader_ended;
        let due = changed
            || self.once_more
            || now.saturating_duration_since(self.last_scan) >= HOTPLUG_FULL_RESCAN;
        if due {
            self.mtime = mtime;
            self.last_scan = now;
            self.once_more = changed;
        }
        due
    }
}

/// Pick up keyboards that appear after startup (USB re-plug, KVM switch, a
/// hotkey daemon's uinput pass-through device). Cheap: a `stat` of
/// `/dev/input` per tick, a full enumerate only when its mtime moved, a
/// reader ended or the slow full-rescan timer fired ([`ScanClock`]). A
/// duplicate Tab event (a physical key
/// echoed by a non-grabbing pass-through device) arrives while the capture
/// of the first is running: it is queued, and dropped when that capture
/// takes its board (the 3 s debounce covers one that comes after). Behind
/// a capture that took no board it runs one more capture.
async fn hotplug_scanner(registry: Registry, tx: mpsc::UnboundedSender<TabKey>) {
    let dir = std::path::Path::new("/dev/input");
    let mtime = || std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    let mut clock = ScanClock {
        mtime: mtime(),
        last_scan: Instant::now(),
        once_more: false,
    };
    let mut ticker = tokio::time::interval(HOTPLUG_SCAN_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let reader_ended = registry.reader_ended.swap(false, Ordering::AcqRel);
        if !clock.due(mtime(), reader_ended, Instant::now()) {
            continue;
        }
        let before = registry.lock().len();
        let after = scan_and_open(&registry, &tx);
        if after != before {
            tracing::info!(device_count = after, "keyboard set changed");
        }
        registry.report_health();
    }
}

#[cfg(test)]
#[path = "tests_input_health.rs"]
mod tests_health;

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-10-21 (rc.5, niri): a Tab that landed while the loop was busy
    /// with a poll was stamped when the loop got to it, not when the key
    /// went down. The press now carries the kernel's event time.
    #[test]
    fn tab_press_is_stamped_with_the_key_event_time() {
        let now_real = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let now_mono = Instant::now() + Duration::from_secs(60);
        let pressed = now_real - Duration::from_millis(823);
        let key = tab_key_event(KeyCode::KEY_TAB, 1, pressed, now_real, now_mono)
            .expect("Tab down is sent");
        assert!(key.down);
        assert_eq!(now_mono - key.at, Duration::from_millis(823));
    }

    #[test]
    fn release_is_sent_and_repeat_and_other_keys_are_not() {
        let now_real = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let now_mono = Instant::now() + Duration::from_secs(60);
        let released = tab_key_event(KeyCode::KEY_TAB, 0, now_real, now_real, now_mono);
        assert_eq!(
            released,
            Some(TabKey {
                down: false,
                at: now_mono
            })
        );
        assert_eq!(
            tab_key_event(KeyCode::KEY_TAB, 2, now_real, now_real, now_mono),
            None
        );
        assert_eq!(
            tab_key_event(KeyCode::KEY_A, 1, now_real, now_real, now_mono),
            None
        );
    }

    #[test]
    fn an_event_age_from_a_clock_step_counts_as_now() {
        let now_real = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let now_mono = Instant::now() + Duration::from_secs(60);
        // Stamped in the future (wall clock stepped back): counts as now.
        let future = now_real + Duration::from_secs(5);
        assert_eq!(key_event_instant(future, now_real, now_mono), now_mono);
        // Far in the past (wall clock stepped forward): now, not a press
        // already past the stream deadline.
        let past = now_real - Duration::from_secs(3600);
        assert_eq!(key_event_instant(past, now_real, now_mono), now_mono);
        let just_over = now_real - MAX_KEY_EVENT_AGE - Duration::from_millis(1);
        assert_eq!(key_event_instant(just_over, now_real, now_mono), now_mono);
        // Up to the bound the age is trusted.
        let at_bound = now_real - MAX_KEY_EVENT_AGE;
        assert_eq!(
            now_mono - key_event_instant(at_bound, now_real, now_mono),
            MAX_KEY_EVENT_AGE
        );
    }
}
