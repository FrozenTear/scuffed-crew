//! The Companion shortcuts' keyboard listener: one thread for all binds.
//!
//! It sleeps in `poll` until a key event, until the app no longer wants the
//! binds, or until the next look at `/dev/input`. That look is one `stat`:
//! the devices are opened again only when the folder changed, like the
//! tracker's own Tab listener does it (`stat_tracker::input`).

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use evdev::{Device, EventSummary, KeyCode};
use iced::futures::SinkExt;
use iced::futures::stream::BoxStream;
use tokio::sync::mpsc;

use crate::app::Message;
use crate::hotkey::{ComboState, HotkeyAction, Keybind, is_modifier};

const INPUT_DIR: &str = "/dev/input";

/// How often the keyboard folder is looked at, and how often its devices
/// are opened again even when it looks the same.
#[derive(Clone, Copy)]
struct Pace {
    look: Duration,
    full: Duration,
}

const PACE: Pace = Pace {
    look: Duration::from_secs(3),
    full: Duration::from_secs(60),
};

/// The messages of `binds`. Dropping the stream ends the listener thread.
pub(crate) fn listen_stream(binds: &[(Keybind, HotkeyAction)]) -> BoxStream<'static, Message> {
    let binds = binds.to_vec();
    Box::pin(iced::stream::channel(4, async move |mut output| {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let started = UnixStream::pair().and_then(|(stop, stopped)| {
            std::thread::Builder::new()
                .name("companion-hotkey".into())
                .spawn(move || listen(&binds, &stopped, &tx, Path::new(INPUT_DIR), PACE, scan))?;
            Ok(stop)
        });
        // Held until this stream is dropped: the thread wakes when it closes.
        let _stop = match started {
            Ok(stop) => stop,
            Err(e) => {
                tracing::warn!(error = %e, "companion shortcut thread failed to start");
                return;
            }
        };
        while let Some(action) = rx.recv().await {
            if output.send(action.message()).await.is_err() {
                break;
            }
        }
    }))
}

/// One open keyboard.
trait Keyboard {
    fn fd(&self) -> RawFd;
    /// The keys that are down right now.
    fn down(&self) -> Vec<KeyCode>;
    /// The waiting key events. An error means the keyboard is gone.
    fn read(&mut self) -> std::io::Result<Vec<(KeyCode, i32)>>;
}

impl Keyboard for Device {
    fn fd(&self) -> RawFd {
        self.as_raw_fd()
    }

    fn down(&self) -> Vec<KeyCode> {
        self.get_key_state()
            .map(|keys| keys.iter().collect())
            .unwrap_or_default()
    }

    fn read(&mut self) -> std::io::Result<Vec<(KeyCode, i32)>> {
        match self.fetch_events() {
            Ok(events) => Ok(events
                .filter_map(|event| match event.destructure() {
                    EventSummary::Key(_, code, value) => Some((code, value)),
                    _ => None,
                })
                .collect()),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                Ok(Vec::new())
            }
            Err(e) => Err(e),
        }
    }
}

fn is_keyboard(device: &Device) -> bool {
    device.supported_keys().is_some_and(|keys| {
        keys.contains(KeyCode::KEY_TAB)
            && keys.contains(KeyCode::KEY_A)
            && keys.contains(KeyCode::KEY_ENTER)
    })
}

/// Open the keyboards that are not in `known`.
fn scan(known: &HashSet<PathBuf>) -> Vec<(PathBuf, Device)> {
    let mut found = Vec::new();
    for (path, device) in evdev::enumerate() {
        if known.contains(&path) || !is_keyboard(&device) {
            continue;
        }
        if let Err(e) = device.set_nonblocking(true) {
            tracing::debug!(path = %path.display(), error = %e, "companion shortcut: nonblocking failed");
            continue;
        }
        tracing::info!(
            name = %device.name().unwrap_or("unknown"),
            path = %path.display(),
            "companion shortcut listening on keyboard"
        );
        found.push((path, device));
    }
    found
}

/// When to open the input devices again.
struct Rescan {
    pace: Pace,
    next_look: Instant,
    last_full: Option<Instant>,
    mtime: Option<SystemTime>,
    /// The folder changed at the last look. A new device can show up before
    /// its permissions are set, so the next look scans once more.
    again: bool,
}

impl Rescan {
    fn new(pace: Pace) -> Self {
        Self {
            pace,
            next_look: Instant::now(),
            last_full: None,
            mtime: None,
            again: false,
        }
    }

    fn due(&mut self, dir: &Path) -> bool {
        let now = Instant::now();
        if now < self.next_look {
            return false;
        }
        self.next_look = now + self.pace.look;
        let mtime = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
        let changed = self.last_full.is_some() && mtime != self.mtime;
        self.mtime = mtime;
        let again = std::mem::replace(&mut self.again, changed);
        let due = changed
            || again
            || self
                .last_full
                .is_none_or(|last| now.duration_since(last) >= self.pace.full);
        if due {
            self.last_full = Some(now);
        }
        due
    }

    fn wait(&self) -> Duration {
        self.next_look.saturating_duration_since(Instant::now())
    }
}

/// Every bind, and the keys each open keyboard holds down.
struct Shortcuts {
    combos: Vec<(ComboState, HotkeyAction)>,
    /// Modifiers and the binds' own keys. Nothing else is kept.
    watched: HashSet<KeyCode>,
    down: HashMap<PathBuf, HashSet<KeyCode>>,
    /// Keyboards that were opened with modifiers down and have sent nothing
    /// since. A key remapper may have grabbed one, and then its releases
    /// never come.
    silent: HashSet<PathBuf>,
}

impl Shortcuts {
    fn new(binds: &[(Keybind, HotkeyAction)]) -> Self {
        Self {
            combos: binds
                .iter()
                .map(|(bind, action)| (ComboState::new(*bind), *action))
                .collect(),
            watched: binds.iter().map(|(bind, _)| bind.key).collect(),
            down: HashMap::new(),
            silent: HashSet::new(),
        }
    }

    /// The actions one key event fires.
    fn push(&mut self, path: &Path, code: KeyCode, value: i32) -> Vec<HotkeyAction> {
        self.silent.remove(path);
        if !is_modifier(code) && !self.watched.contains(&code) {
            return Vec::new();
        }
        let down = self.down.entry(path.to_path_buf()).or_default();
        if value == 0 {
            down.remove(&code);
            // The remapper's keyboard lets go: stop trusting the keys of one
            // that may be grabbed.
            if is_modifier(code) {
                for path in std::mem::take(&mut self.silent) {
                    self.let_go(&path);
                }
            }
        } else {
            down.insert(code);
        }
        self.feed(code, value)
    }

    fn feed(&mut self, code: KeyCode, value: i32) -> Vec<HotkeyAction> {
        self.combos
            .iter_mut()
            .filter_map(|(combo, action)| combo.push(code, value).then_some(*action))
            .collect()
    }

    /// Take in the modifiers `keyboard` already holds, so a listener that
    /// starts in the middle of a shortcut knows them.
    fn hold_modifiers(&mut self, path: &Path, keyboard: &impl Keyboard) {
        let held = keyboard.down().into_iter().filter(|c| is_modifier(*c));
        for code in held {
            self.push(path, code, 1);
            self.silent.insert(path.to_path_buf());
        }
    }

    /// Release every key of `path`, whose own releases will not come: it was
    /// unplugged, or may be grabbed.
    fn let_go(&mut self, path: &Path) {
        self.silent.remove(path);
        for code in self.down.remove(path).unwrap_or_default() {
            self.feed(code, 0);
        }
        // A modifier held on another keyboard is still held.
        let held: Vec<_> = self.down.values().flatten().copied().collect();
        for code in held.into_iter().filter(|c| is_modifier(*c)) {
            self.feed(code, 1);
        }
    }
}

/// Send each pressed shortcut to `tx` until `stop` closes.
fn listen<K: Keyboard>(
    binds: &[(Keybind, HotkeyAction)],
    stop: &UnixStream,
    tx: &mpsc::UnboundedSender<HotkeyAction>,
    dir: &Path,
    pace: Pace,
    mut scan: impl FnMut(&HashSet<PathBuf>) -> Vec<(PathBuf, K)>,
) {
    let mut shortcuts = Shortcuts::new(binds);
    let mut keyboards: Vec<(PathBuf, K)> = Vec::new();
    let mut rescan = Rescan::new(pace);
    while !tx.is_closed() {
        if rescan.due(dir) {
            let known = keyboards.iter().map(|(path, _)| path.clone()).collect();
            for (path, keyboard) in scan(&known) {
                shortcuts.hold_modifiers(&path, &keyboard);
                keyboards.push((path, keyboard));
            }
        }
        let fds = std::iter::once(stop.as_raw_fd()).chain(keyboards.iter().map(|(_, k)| k.fd()));
        let ready = wait_readable(fds, rescan.wait());
        if ready[0] != 0 {
            return;
        }
        let mut gone = Vec::new();
        for ((path, keyboard), ready) in keyboards.iter_mut().zip(&ready[1..]) {
            if *ready == 0 {
                continue;
            }
            match keyboard.read() {
                Ok(keys) => {
                    for (code, value) in keys {
                        for action in shortcuts.push(path, code, value) {
                            if tx.send(action).is_err() {
                                return;
                            }
                        }
                    }
                    // Hung up: `poll` would return at once from now on.
                    if ready & libc::POLLIN == 0 {
                        gone.push(path.clone());
                    }
                }
                Err(_) => gone.push(path.clone()),
            }
        }
        keyboards.retain(|(path, _)| !gone.contains(path));
        for path in &gone {
            shortcuts.let_go(path);
        }
    }
}

/// What `poll` reports for each of `fds`, 0 for nothing. Waits at most
/// `timeout`.
fn wait_readable(fds: impl Iterator<Item = RawFd>, timeout: Duration) -> Vec<libc::c_short> {
    let mut fds: Vec<libc::pollfd> = fds
        .map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    // Rounded up, so the last millisecond is waited out, not spun through.
    let millis = i32::try_from(timeout.as_millis() + 1).unwrap_or(i32::MAX);
    // SAFETY: `fds` is a live array of `fds.len()` pollfd values, and every
    // descriptor in it is owned by the caller for the whole call.
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, millis) };
    if n < 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() != ErrorKind::Interrupted {
            tracing::debug!(error = %e, "companion shortcut: poll failed");
            std::thread::sleep(Duration::from_secs(1));
        }
        return vec![0; fds.len()];
    }
    fds.iter().map(|fd| fd.revents).collect()
}

#[cfg(test)]
#[path = "hotkey_listen_tests.rs"]
mod tests;
