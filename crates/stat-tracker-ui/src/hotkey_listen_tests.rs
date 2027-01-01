//! The shortcut listener on fake keyboards: sockets the test writes to.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::hotkey::parse_bind;

struct FakeKeyboard {
    events: UnixStream,
    down: Vec<KeyCode>,
    /// How many events the listener took.
    taken: Arc<AtomicUsize>,
}

impl Keyboard for FakeKeyboard {
    fn fd(&self) -> RawFd {
        self.events.as_raw_fd()
    }

    fn down(&self) -> Vec<KeyCode> {
        self.down.clone()
    }

    fn read(&mut self) -> std::io::Result<Vec<(KeyCode, i32)>> {
        let mut bytes = [0u8; 3];
        self.events.read_exact(&mut bytes)?;
        self.taken.fetch_add(1, Ordering::SeqCst);
        let code = KeyCode(u16::from_le_bytes([bytes[0], bytes[1]]));
        Ok(vec![(code, i32::from(bytes[2]))])
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The test's end of a keyboard. Dropping it unplugs the keyboard.
struct Hand {
    events: UnixStream,
    sent: usize,
    taken: Arc<AtomicUsize>,
}

impl Hand {
    fn key(&mut self, code: KeyCode, value: u8) {
        let [lo, hi] = code.0.to_le_bytes();
        self.events.write_all(&[lo, hi, value]).unwrap();
        self.sent += 1;
    }

    /// Wait until the listener took every event, so keys pressed on another
    /// keyboard from here on come after them.
    fn settle(&self) {
        wait_until("the listener did not take the events", || {
            self.taken.load(Ordering::SeqCst) == self.sent
        });
    }

    /// Unplug the keyboard and wait until the listener dropped it.
    fn unplug(self) {
        let taken = self.taken.clone();
        drop(self);
        wait_until("the listener kept an unplugged keyboard", || {
            Arc::strong_count(&taken) == 1
        });
    }

    fn tap(&mut self, code: KeyCode) {
        self.key(code, 1);
        self.key(code, 0);
    }
}

type Waiting = Arc<Mutex<Vec<(PathBuf, FakeKeyboard)>>>;

struct Rig {
    dir: tempfile::TempDir,
    waiting: Waiting,
    scans: Arc<Mutex<usize>>,
    stop: Option<UnixStream>,
    rx: mpsc::UnboundedReceiver<HotkeyAction>,
    thread: std::thread::JoinHandle<()>,
}

const FAST: Pace = Pace {
    look: Duration::from_millis(10),
    full: Duration::from_secs(3600),
};

fn bind(raw: &str) -> Keybind {
    parse_bind(raw).unwrap()
}

fn binds() -> Vec<(Keybind, HotkeyAction)> {
    vec![
        (bind("Super+Shift+C"), HotkeyAction::Toggle),
        (bind("Super+Shift+N"), HotkeyAction::NextPage),
        (bind("Super+Shift+B"), HotkeyAction::PrevPage),
        (bind("Super+Shift+G"), HotkeyAction::SafePage),
    ]
}

fn keyboard(down: &[KeyCode]) -> (Hand, FakeKeyboard) {
    let (ours, events) = UnixStream::pair().unwrap();
    let taken = Arc::new(AtomicUsize::new(0));
    let hand = Hand {
        events: ours,
        sent: 0,
        taken: taken.clone(),
    };
    let down = down.to_vec();
    (
        hand,
        FakeKeyboard {
            events,
            down,
            taken,
        },
    )
}

impl Rig {
    fn start(pace: Pace, first: Vec<(&str, FakeKeyboard)>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let first = first.into_iter().map(|(p, k)| (PathBuf::from(p), k));
        let waiting: Waiting = Arc::new(Mutex::new(first.collect()));
        let scans = Arc::new(Mutex::new(0));
        let (stop, stopped) = UnixStream::pair().unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let (path, found, count) = (dir.path().to_path_buf(), waiting.clone(), scans.clone());
        let thread = std::thread::spawn(move || {
            listen(&binds(), &stopped, &tx, &path, pace, |known| {
                *count.lock().unwrap() += 1;
                let found = std::mem::take(&mut *found.lock().unwrap());
                assert!(found.iter().all(|(path, _)| !known.contains(path)));
                found
            });
        });
        Self {
            dir,
            waiting,
            scans,
            stop: Some(stop),
            rx,
            thread,
        }
    }

    /// A keyboard appears: its node changes the folder.
    fn plug(&self, path: &str, keyboard: FakeKeyboard) {
        let node = self.dir.path().join(path);
        self.waiting.lock().unwrap().push((path.into(), keyboard));
        std::fs::write(node, b"").unwrap();
        wait_until("the new keyboard was not opened", || {
            self.waiting.lock().unwrap().is_empty()
        });
    }

    fn wait_for_scans(&self, count: usize) {
        wait_until("the devices were not opened", || {
            *self.scans.lock().unwrap() >= count
        });
    }

    fn next(&mut self) -> Option<HotkeyAction> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(action) = self.rx.try_recv() {
                return Some(action);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        None
    }
}

#[test]
fn one_listener_serves_every_bind_while_the_modifiers_stay_down() {
    let (mut hand, kb) = keyboard(&[]);
    let mut rig = Rig::start(PACE, vec![("event1", kb)]);
    hand.key(KeyCode::KEY_LEFTMETA, 1);
    hand.key(KeyCode::KEY_LEFTSHIFT, 1);
    for key in [
        KeyCode::KEY_N,
        KeyCode::KEY_N,
        KeyCode::KEY_B,
        KeyCode::KEY_X,
        KeyCode::KEY_G,
        KeyCode::KEY_C,
    ] {
        hand.tap(key);
    }
    let fired: Vec<_> = (0..5).filter_map(|_| rig.next()).collect();
    assert_eq!(
        fired,
        [
            HotkeyAction::NextPage,
            HotkeyAction::NextPage,
            HotkeyAction::PrevPage,
            HotkeyAction::SafePage,
            HotkeyAction::Toggle,
        ]
    );
}

/// A changed setting starts a new listener. Modifiers that are down then
/// count, though their press was never seen.
#[test]
fn a_listener_that_starts_while_modifiers_are_down_knows_them() {
    let (mut hand, kb) = keyboard(&[
        KeyCode::KEY_LEFTMETA,
        KeyCode::KEY_RIGHTSHIFT,
        KeyCode::KEY_N,
    ]);
    let mut rig = Rig::start(PACE, vec![("event1", kb)]);
    hand.tap(KeyCode::KEY_B);
    assert_eq!(
        rig.next(),
        Some(HotkeyAction::PrevPage),
        "a key that was already down must not fire"
    );
}

#[test]
fn an_unplugged_keyboard_lets_go_of_its_modifiers() {
    let (mut hand, kb) = keyboard(&[]);
    let (mut other, other_kb) = keyboard(&[]);
    let mut rig = Rig::start(FAST, vec![("event1", kb), ("event2", other_kb)]);
    hand.key(KeyCode::KEY_LEFTMETA, 1);
    hand.key(KeyCode::KEY_LEFTSHIFT, 1);
    hand.tap(KeyCode::KEY_N);
    assert_eq!(rig.next(), Some(HotkeyAction::NextPage));
    hand.unplug();

    // The same node comes back with nothing held.
    let (mut hand, kb) = keyboard(&[]);
    rig.plug("event1", kb);
    hand.tap(KeyCode::KEY_N);
    hand.settle();
    other.key(KeyCode::KEY_LEFTMETA, 1);
    other.key(KeyCode::KEY_LEFTSHIFT, 1);
    other.tap(KeyCode::KEY_B);
    assert_eq!(
        rig.next(),
        Some(HotkeyAction::PrevPage),
        "a bare N fired on modifiers of the unplugged keyboard"
    );
    other.key(KeyCode::KEY_LEFTMETA, 0);
    other.key(KeyCode::KEY_LEFTSHIFT, 0);
    other.settle();

    hand.key(KeyCode::KEY_LEFTMETA, 1);
    hand.key(KeyCode::KEY_LEFTSHIFT, 1);
    hand.tap(KeyCode::KEY_G);
    assert_eq!(
        rig.next(),
        Some(HotkeyAction::SafePage),
        "the keyboard that came back must work"
    );
}

#[test]
fn a_modifier_held_on_another_keyboard_survives_an_unplug() {
    let (mut hand, kb) = keyboard(&[]);
    let (mut other, other_kb) = keyboard(&[KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_LEFTMETA]);
    let mut rig = Rig::start(PACE, vec![("event1", kb), ("event2", other_kb)]);
    hand.key(KeyCode::KEY_RIGHTSHIFT, 1);
    other.tap(KeyCode::KEY_N);
    assert_eq!(rig.next(), Some(HotkeyAction::NextPage));
    hand.unplug();
    other.tap(KeyCode::KEY_B);
    assert_eq!(rig.next(), Some(HotkeyAction::PrevPage));
}

/// A key remapper grabs the real keyboard and sends its own keys. The
/// listener starts while the real Alt is down, which is sent as Super. Only
/// the remapper's keyboard ever reports the release.
#[test]
fn a_modifier_on_a_grabbed_keyboard_does_not_block_the_shortcuts() {
    let (_grabbed, real_kb) = keyboard(&[KeyCode::KEY_LEFTALT]);
    let (mut sent, sent_kb) = keyboard(&[KeyCode::KEY_LEFTMETA, KeyCode::KEY_LEFTSHIFT]);
    let mut rig = Rig::start(PACE, vec![("event1", real_kb), ("event2", sent_kb)]);
    sent.key(KeyCode::KEY_LEFTMETA, 0);
    sent.key(KeyCode::KEY_LEFTMETA, 1);
    sent.tap(KeyCode::KEY_N);
    assert_eq!(
        rig.next(),
        Some(HotkeyAction::NextPage),
        "Alt stayed down after its release"
    );
}

#[test]
fn the_devices_are_opened_again_only_when_the_folder_changes() {
    let rig = Rig::start(FAST, Vec::new());
    rig.wait_for_scans(1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(*rig.scans.lock().unwrap(), 1, "nothing changed");

    let (_hand, kb) = keyboard(&[]);
    rig.plug("event1", kb);
    rig.wait_for_scans(3);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        *rig.scans.lock().unwrap(),
        3,
        "one scan for the change, and one more for late permissions"
    );
}

/// Turning the Companion off or changing a bind drops the stream. The
/// thread must end then, not at its next look.
#[test]
fn closing_the_stream_wakes_and_ends_the_thread() {
    let (_hand, kb) = keyboard(&[]);
    let slow = Pace {
        look: Duration::from_secs(3600),
        full: Duration::from_secs(3600),
    };
    let mut rig = Rig::start(slow, vec![("event1", kb)]);
    std::thread::sleep(Duration::from_millis(50));
    assert!(!rig.thread.is_finished());
    drop(rig.stop.take());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !rig.thread.is_finished() {
        assert!(
            Instant::now() < deadline,
            "the listener outlived its stream"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
