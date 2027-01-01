//! Looking again before the app says "started", or deletes or signals
//! something that may have changed since.

use std::path::{Path, PathBuf};

use super::*;
use crate::tests_fake_tracker::LiveDaemon;

/// A `systemctl` that notes its arguments; `is-active` exits with `active`.
fn systemctl(dir: &Path, active: i32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = dir.join("systemctl");
    let body = format!(
        "#!/bin/sh\necho \"$2\" >> '{}'\n[ \"$2\" = is-active ] && exit {active}\nexit 0\n",
        dir.join("log").display()
    );
    std::fs::write(&bin, body).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

#[tokio::test]
async fn a_unit_that_exits_at_once_is_not_reported_as_started() {
    for (active, expected) in [(0, Ok(())), (3, Err(STOPPED_AT_ONCE.to_string()))] {
        let dir = tempfile::tempdir().unwrap();
        let bin = systemctl(dir.path(), active);
        assert_eq!(start_unit(bin.to_str().unwrap()).await, expected);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("log")).unwrap(),
            "reset-failed\nstart\nis-active\n"
        );
    }
}

#[test]
fn a_pid_file_a_new_tracker_just_wrote_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = pid_file(dir.path());
    std::fs::write(&file, "4294967295\n1\n").unwrap();
    let seen = running_or_clear(dir.path(), |_| {
        std::fs::write(&file, "4242\n7\n").unwrap();
        false
    });
    assert_eq!(seen, None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "4242\n7\n");
    assert_eq!(running_or_clear(dir.path(), |_| false), None);
    assert!(!file.exists(), "a stale one still goes");
}

#[tokio::test]
async fn stop_ends_a_live_tracker() {
    let dir = tempfile::tempdir().unwrap();
    let tracker = LiveDaemon::start(dir.path());
    stop_daemon(dir.path()).await.unwrap();
    assert!(!pid_is_live_tracker(tracker.pid));
}
