//! Whether a Tab can reach the tracker, and when the scanner looks again.
//! No device is opened: the registry is filled by hand.

use super::*;

/// A registry that collects what it reports.
fn keyboards() -> (Registry, Arc<Mutex<Vec<KeyboardHealth>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let keyboards = Keyboards::new(move |health| sink.lock().unwrap().push(health));
    (keyboards, seen)
}

fn plug(keyboards: &Registry, path: &str, grabbed: bool) {
    let name = path.to_string();
    keyboards
        .lock()
        .insert(path.into(), KeyboardState { name, grabbed });
}

#[test]
fn a_program_that_holds_every_keyboard_is_reported_until_one_is_free() {
    use KeyboardHealth::*;
    let (keyboards, seen) = keyboards();
    plug(&keyboards, "event3", false);
    plug(&keyboards, "event4", false);
    keyboards.report_health();
    assert_eq!(
        *seen.lock().unwrap(),
        [Readable],
        "the first is always sent"
    );
    plug(&keyboards, "event3", true);
    keyboards.report_health();
    assert_eq!(seen.lock().unwrap().len(), 1, "one keyboard still works");
    plug(&keyboards, "event4", true);
    keyboards.report_health();
    keyboards.report_health();
    assert_eq!(*seen.lock().unwrap(), [Readable, AllGrabbed], "once");
    // The hotkey tool's own virtual keyboard shows up.
    plug(&keyboards, "event9", false);
    keyboards.report_health();
    assert_eq!(*seen.lock().unwrap(), [Readable, AllGrabbed, Readable]);
}

#[test]
fn losing_the_last_keyboard_is_reported_and_asks_for_a_scan() {
    use KeyboardHealth::*;
    let (keyboards, seen) = keyboards();
    plug(&keyboards, "event3", false);
    plug(&keyboards, "event4", false);
    keyboards.report_health();
    keyboards.reader_gone(std::path::Path::new("event3"));
    assert_eq!(*seen.lock().unwrap(), [Readable]);
    assert!(keyboards.reader_ended.load(Ordering::Acquire));
    keyboards.reader_gone(std::path::Path::new("event4"));
    assert_eq!(*seen.lock().unwrap(), [Readable, NoneLeft]);
    plug(&keyboards, "event4", false);
    keyboards.report_health();
    assert_eq!(*seen.lock().unwrap(), [Readable, NoneLeft, Readable]);
}

/// The keyboard came back under the same path before its old reader had
/// ended: that scan skipped it, and nothing in `/dev/input` changes again.
#[test]
fn a_reader_that_ends_after_the_scan_brings_the_next_scan_forward() {
    let t0 = Instant::now();
    let at = |secs| t0 + Duration::from_secs(secs);
    let mtime = |secs| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
    let mut clock = ScanClock {
        mtime: mtime(1),
        last_scan: t0,
        once_more: false,
    };
    assert!(!clock.due(mtime(1), false, at(3)), "nothing changed");
    assert!(clock.due(mtime(2), false, at(6)), "unplugged and back");
    assert!(
        clock.due(mtime(2), false, at(9)),
        "one more, for a node that could not be opened yet"
    );
    assert!(!clock.due(mtime(2), false, at(12)));
    assert!(clock.due(mtime(2), true, at(15)), "the old reader ended");
    assert!(clock.due(mtime(2), false, at(18)));
    assert!(!clock.due(mtime(2), false, at(21)));
    assert!(!clock.due(mtime(2), false, at(77)));
    assert!(clock.due(mtime(2), false, at(78)), "the slow full scan");
    assert!(!clock.due(mtime(2), false, at(81)));
}

/// The parts above are used where they matter. Checked in the source: real
/// devices are needed to run those tasks.
#[test]
fn the_reader_and_the_scanner_use_them() {
    let text: String = include_str!("input.rs").split_whitespace().collect();
    let between = |from: &str, to: &str| {
        let start = text.find(from).expect(from);
        let len = text[start..].find(to).expect(to);
        text[start..start + len].to_string()
    };
    let reader = between("asyncfnrun_device(", "structScanClock");
    let recheck = &reader[reader.find("_=recheck.tick()=>{").expect("the recheck")..];
    assert!(recheck.contains("ifchanged{"), "{recheck}");
    assert!(recheck.contains("registry.report_health();"), "{recheck}");
    assert!(
        recheck.contains("}registry.reader_gone(&path);}"),
        "the reader's last step: {recheck}"
    );
    let scanner = between("asyncfnhotplug_scanner(", "#[cfg(test)]");
    assert!(
        scanner.contains(
            "letreader_ended=registry.reader_ended.swap(false,Ordering::AcqRel);\
             if!clock.due(mtime(),reader_ended,Instant::now()){continue;}"
        ),
        "{scanner}"
    );
    assert!(
        scanner.ends_with("registry.report_health();}}"),
        "after every scan: {scanner}"
    );
}
