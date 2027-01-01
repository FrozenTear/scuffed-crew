use std::time::{Duration, Instant};

use super::*;
use crate::app::Message;
use crate::daemon::DaemonVerb;
use crate::status_pill::{Item, STAYED_UP, items, refresh_tracker};
use crate::tests_fake_tracker::LiveDaemon;
use crate::uninstall::UninstallDialog;
use crate::update::{GATE_PROCEEDING, UpdateGate, UpdateInfo, test_set_waiting};

/// A live app with the tracker down, an update on offer and the uninstall
/// dialog open.
fn app() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    app.fixture = None;
    app.daemon.pid = None;
    app.daemon.service_installed = true;
    app.update_gate = Box::leak(Box::new(UpdateGate::new()));
    app.update = Some(UpdateInfo {
        latest: "9.9.9".into(),
        current: "0.8.0".into(),
        url: String::new(),
        release_bodies: Vec::new(),
    });
    app.uninstall_dialog = Some(UninstallDialog::Confirm {
        home: dir.path().into(),
        prefix: dir.path().join("prefix"),
        delete_data: false,
        data_dir: dir.path().into(),
        appimage: None,
        fallback: true,
    });
    (dir, app)
}

fn begin(app: &mut TrackerApp, work: Work) {
    match work {
        Work::Tracker => app.daemon_busy = true,
        Work::Store => app.store_job = Some(StoreJob::Delete),
        Work::Uninstall => app.uninstall_busy = true,
        Work::Update => {
            app.update_progress = UpdateProgress::Running;
            assert!(app.update_gate.advance(GATE_PROCEEDING));
        }
    }
}

/// What runs, to compare before and after a press.
fn running(app: &TrackerApp) -> String {
    format!(
        "{} {} {:?} {:?} {:?}",
        app.daemon_busy, app.uninstall_busy, app.store_job, app.update_progress, app.pill.in_flight
    )
}

#[test]
fn one_kind_of_work_holds_back_all_the_others() {
    use Work::{Store, Tracker, Uninstall, Update};
    let presses = [
        (Tracker, Message::Daemon(DaemonVerb::Start)),
        (Tracker, Message::ToggleAutostart),
        (Update, Message::RunUpdate),
        (Store, Message::Vacuum),
        (Store, Message::ClearData),
        (Uninstall, Message::ConfirmUninstall),
    ];
    for work in [Tracker, Update, Store, Uninstall] {
        for (starts, press) in &presses {
            let (_dir, mut app) = app();
            begin(&mut app, work);
            let before = running(&app);
            app.toast = None;
            let task = app.update(press.clone());
            assert_eq!(running(&app), before, "{press:?} during {work:?}");
            assert_eq!(task.units(), 0, "{press:?} during {work:?}");
            if *starts != work {
                assert_eq!(app.toast.as_deref(), Some(work.wait_line()), "{press:?}");
            }
        }
    }
}

/// It may wait an hour for a game, with the tracker recording.
#[test]
fn an_update_that_has_stopped_nothing_leaves_the_tracker_buttons_alone() {
    let (_dir, mut app) = app();
    app.update_progress = UpdateProgress::Running;
    test_set_waiting(app.update_gate);
    let _ = app.update(Message::Daemon(DaemonVerb::Start));
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Start));
    let _ = app.update(Message::DaemonDone(Ok("Tracker started".into())));
    let _ = app.update(Message::Vacuum);
    assert_eq!(app.store_job, None, "a clean-up needs the tracker stopped");
}

#[test]
fn a_delete_frees_the_app_again_when_it_ends() {
    let (_dir, mut app) = app();
    let _ = app.update(Message::ClearData);
    assert_eq!(app.work(), Some(Work::Store));
    let _ = app.update(Message::ClearReady(Err("no".into())));
    assert_eq!(app.work(), None);
}

#[test]
fn the_start_error_goes_when_the_tracker_comes_up_later_and_stays() {
    let (dir, mut app) = app();
    let now = Instant::now();
    let _ = app.update(Message::Daemon(DaemonVerb::Start));
    let _ = app.update(Message::DaemonDone(Err("it stopped".into())));
    refresh_tracker(&mut app, now);
    assert_eq!(items(&app), [Item::Troubleshooting, Item::Retry]);

    // systemd's retries: each tracker is up for one look and dies again.
    for retry in 1..=3 {
        let at = now + STAYED_UP * retry;
        let crashes = LiveDaemon::start(dir.path());
        refresh_tracker(&mut app, at);
        assert_eq!(app.daemon.pid, Some(crashes.pid));
        assert!(app.pill.failure.is_some(), "up once is not enough");
        crashes.stop();
        refresh_tracker(&mut app, at + Duration::from_secs(1));
        assert_eq!(app.daemon.pid, None);
        assert_eq!(items(&app), [Item::Troubleshooting, Item::Retry]);
    }

    let tracker = LiveDaemon::start(dir.path());
    let up = now + STAYED_UP * 4;
    refresh_tracker(&mut app, up);
    refresh_tracker(&mut app, up + STAYED_UP - Duration::from_millis(1));
    assert!(app.pill.failure.is_some());
    refresh_tracker(&mut app, up + STAYED_UP);
    assert_eq!(app.pill.failure, None);
    assert_eq!(items(&app), [Item::Restart, Item::Stop]);

    // A Restart that left the old tracker running still failed.
    let _ = app.update(Message::Daemon(DaemonVerb::Restart));
    let _ = app.update(Message::DaemonDone(Err("it did not stop".into())));
    assert_eq!(app.daemon.pid, Some(tracker.pid));
    refresh_tracker(&mut app, up + STAYED_UP * 9);
    assert!(app.pill.failure.is_some());
}
