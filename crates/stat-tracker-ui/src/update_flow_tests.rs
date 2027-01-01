//! The order of an in-app update's steps, and what the banner offers before,
//! during and after one.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::app::{Message, TrackerApp};
use crate::chrome::texts_of;
use crate::daemon::DaemonVerb;
use crate::restart_prompt::{BinStamp, RestartNeed, RestartWatch, probe_installed};
use crate::settings_update::Msg;
use crate::update::*;
use crate::update_lock::InstallLock;

/// An update whose steps are noted in order, with the banner's step for each.
struct FlowIo {
    gate: UpdateGate,
    data: tempfile::TempDir,
    steps: Mutex<Vec<(&'static str, UpdateStep)>>,
    download: Result<(), String>,
    download_hangs: bool,
    /// A game begins while the release downloads.
    game_begins: bool,
    /// The player stops the tracker while the release downloads.
    player_stops: bool,
    running: Mutex<bool>,
    keep_stopped: Mutex<Option<bool>>,
}

impl FlowIo {
    fn new() -> Self {
        Self {
            gate: UpdateGate::new(),
            data: tempfile::tempdir().unwrap(),
            steps: Mutex::default(),
            download: Ok(()),
            download_hangs: false,
            game_begins: false,
            player_stops: false,
            running: Mutex::new(true),
            keep_stopped: Mutex::default(),
        }
    }

    fn note(&self, what: &'static str) {
        self.steps.lock().unwrap().push((what, self.gate.step()));
    }

    fn game(&self) -> PathBuf {
        self.data.path().join("active_game.json")
    }

    fn steps(&self) -> Vec<(&'static str, UpdateStep)> {
        self.steps.lock().unwrap().clone()
    }

    async fn update(&self) -> (Result<String, String>, Vec<(&'static str, UpdateStep)>) {
        let prefix = tempfile::tempdir().unwrap();
        std::fs::create_dir(prefix.path().join("bin")).unwrap();
        let result = self.update_in(prefix.path()).await;
        (result, self.steps())
    }

    async fn update_in(&self, prefix: &Path) -> Result<String, String> {
        let req = UpdateRunRequest {
            latest: "0.9.0".into(),
            data_dir: self.data.path().to_path_buf(),
            stop_daemon: true,
            service_installed: false,
            package: None,
        };
        let plan = UpdatePlan::Ready {
            prefix: prefix.to_path_buf(),
            tag: release_tag("0.9.0"),
        };
        run_planned_update(&req, plan, self, &self.gate).await
    }
}

impl UpdateIo for FlowIo {
    async fn control_daemon(
        &self,
        _data_dir: &Path,
        verb: DaemonVerb,
        _service_installed: bool,
    ) -> Result<String, String> {
        self.note(match verb {
            DaemonVerb::Stop => "stop",
            _ => "start",
        });
        Ok(String::new())
    }

    async fn pause(&self, _d: Duration) {
        self.note("wait");
        std::fs::remove_file(self.game()).unwrap();
    }

    fn tracker_running(&self, _data_dir: &Path, _at_start: bool) -> bool {
        *self.running.lock().unwrap()
    }

    async fn download(
        &self,
        _url: &str,
        _script: &Path,
        _latest: &str,
        _prefix: &Path,
        _log: &Path,
    ) -> Result<(), String> {
        self.note("download");
        if self.download_hangs {
            std::future::pending::<()>().await;
        }
        if self.game_begins {
            std::fs::write(self.game(), "{}").unwrap();
        }
        if self.player_stops {
            *self.running.lock().unwrap() = false;
        }
        self.download.clone()
    }

    async fn install(
        &self,
        _script: &Path,
        _latest: &str,
        _prefix: &Path,
        _tag: &str,
        _log: &Path,
        keep_stopped: bool,
        _lock: &InstallLock,
    ) -> Result<String, String> {
        self.note("install");
        *self.keep_stopped.lock().unwrap() = Some(keep_stopped);
        Ok("Installed.".into())
    }

    fn install_timeout(&self) -> Duration {
        Duration::from_secs(if self.download_hangs { 1 } else { 60 })
    }
}

use UpdateStep::{Downloading, Installing, Waiting};

#[tokio::test]
async fn the_tracker_stops_only_after_the_download() {
    let (result, steps) = FlowIo::new().update().await;
    result.unwrap();
    assert_eq!(
        steps,
        [
            ("download", Downloading),
            ("stop", Installing),
            ("install", Installing),
            ("start", Installing)
        ]
    );
}

#[tokio::test]
async fn a_failed_download_never_stops_the_tracker() {
    let io = FlowIo {
        download: Err("sha256 mismatch.".into()),
        ..FlowIo::new()
    };
    let (result, steps) = io.update().await;
    assert_eq!(result.unwrap_err(), "sha256 mismatch. Nothing was changed.");
    assert_eq!(steps, [("download", Downloading)]);
}

#[tokio::test]
async fn a_game_that_began_during_the_download_is_saved_first() {
    let io = FlowIo {
        game_begins: true,
        ..FlowIo::new()
    };
    let (result, steps) = io.update().await;
    result.unwrap();
    assert_eq!(
        steps[..3],
        [
            ("download", Downloading),
            ("wait", Waiting),
            ("stop", Installing)
        ]
    );
}

/// Another install holds the folder when the download ends, and a game begins
/// before it lets go.
#[tokio::test]
async fn a_game_that_began_during_another_install_is_saved_first() {
    let io = FlowIo::new();
    let prefix = tempfile::tempdir().unwrap();
    let bin = prefix.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let other = std::fs::File::open(&bin).unwrap();
    other.try_lock().unwrap();
    let other_install = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(io.steps(), [("download", Downloading)]);
        assert_ne!(io.gate.step(), Installing, "the tracker still runs");
        std::fs::write(io.game(), "{}").unwrap();
        drop(other);
    };
    let (result, ()) = tokio::join!(io.update_in(prefix.path()), other_install);
    result.unwrap();
    assert_eq!(
        io.steps()[1..3],
        [("wait", Waiting), ("stop", Installing)],
        "{:?}",
        io.steps()
    );
}

#[tokio::test]
async fn a_download_that_takes_too_long_is_not_called_an_installer() {
    let io = FlowIo {
        download_hangs: true,
        ..FlowIo::new()
    };
    let (result, steps) = io.update().await;
    assert_eq!(
        result.unwrap_err(),
        "The download did not finish within 1 seconds, so it was stopped. Nothing was changed."
    );
    assert_eq!(steps, [("download", Downloading)]);
}

#[tokio::test]
async fn a_tracker_the_player_stopped_during_the_download_stays_stopped() {
    let io = FlowIo {
        player_stops: true,
        ..FlowIo::new()
    };
    let (result, steps) = io.update().await;
    result.unwrap();
    assert_eq!(steps, [("download", Downloading), ("install", Installing)]);
    assert_eq!(*io.keep_stopped.lock().unwrap(), Some(true));
}

/// Only the install may say that the tracker is stopped.
#[test]
fn the_banner_says_what_the_update_does_now() {
    assert!(Waiting.line().contains("tracker keeps running"));
    assert!(Downloading.line().contains("does not stop the tracker"));
    assert!(Installing.line().contains("tracker is stopped"));
    assert_eq!(Waiting.label(), WAITING_FOR_GAME);
}

#[test]
fn a_release_name_holds_only_version_characters() {
    for bad in [
        "0.9.0-rc.1;id",
        "0.9.0-rc.$(id)",
        "0.9.0+$(id)",
        "0.9.0-rc.1/../main",
        "0.9.0-alpha.1`id`",
        "0.9.0-rc.1|sh",
        "0.9.0+",
        "0.9.0-\u{661}",
    ] {
        assert!(parse_semver(bad).is_none(), "{bad}");
        let release = serde_json::json!({ "tag_name": format!("stat-tracker-v{bad}") });
        let found = select_newer_release_on(UpdateChannel::Prerelease, "0.8.0", &[release]);
        assert_eq!(found, None, "{bad}");
        assert_eq!(install_command_for(Some(bad), None), UPDATE_CMD, "{bad}");
    }
    for good in ["0.9.0-rc.1", "0.9.0-alpha-2.x", "0.9.0+build.7"] {
        assert!(parse_semver(good).is_some(), "{good}");
    }
}

fn offer(latest: &str) -> UpdateInfo {
    UpdateInfo {
        latest: latest.into(),
        current: "0.8.0".into(),
        url: String::new(),
        release_bodies: Vec::new(),
    }
}

/// The app on Overview with 0.9.0 on offer.
fn app() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    let _ = app.update(Message::UpdateChecked(Some(offer("0.9.0"))));
    assert!(app.update_banner_visible());
    (dir, app)
}

fn shown(app: &TrackerApp) -> Option<&str> {
    app.update.as_ref().map(|info| info.latest.as_str())
}

/// An update that needed no app restart leaves this app running.
#[test]
fn the_release_after_an_installed_one_can_be_installed_too() {
    for check_now in [false, true] {
        let (_dir, mut app) = app();
        app.update_progress = UpdateProgress::Succeeded("Installed.".into());
        let check = |found| match check_now {
            true => Message::SettingsPage(Msg::UpdatesChecked(Ok(found))),
            false => Message::UpdateRechecked(found),
        };
        app.fixture = None;
        let _ = app.update(check(Some(offer("0.9.0"))));
        assert!(
            matches!(app.update_progress, UpdateProgress::Succeeded(_)),
            "the same release keeps its result"
        );
        let _ = app.update(check(Some(offer("0.9.1"))));
        assert_eq!(app.update_progress, UpdateProgress::Idle);
        let (label, press) = primary_action(&app.update_progress, true, RestartNeed::NotNeeded);
        assert_eq!(label, "Update now");
        assert!(matches!(press, Some(Message::RunUpdate)));
    }
}

#[test]
fn a_check_during_an_install_keeps_the_offer() {
    let (_dir, mut app) = app();
    app.fixture = None;
    app.update_progress = UpdateProgress::Running;
    let _ = app.update(Message::SettingsPage(Msg::CheckUpdates));
    assert!(!app.page_state.update_checking, "Check now does nothing");
    // One that was already on its way.
    for found in [Some(offer("0.9.1")), None] {
        let _ = app.update(Message::SettingsPage(Msg::UpdatesChecked(Ok(found))));
        assert_eq!(shown(&app), Some("0.9.0"));
    }
    assert_eq!(app.update_progress, UpdateProgress::Running);
    let now = std::time::Instant::now();
    assert!(
        update_recheck_due(true, &UpdateProgress::Idle, app.last_update_check, now),
        "checked again once the install ends"
    );
}

const OTHER_BUILD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A watch that saw a terminal install of `version` and "Later".
fn after_later(version: &str) -> RestartWatch {
    let stamp = |ino| BinStamp {
        modified: None,
        dev: 1,
        ino,
        len: 1,
    };
    let mut watch = RestartWatch::new("a".repeat(64), Some(stamp(1)));
    let probe = watch.on_tick(Some(stamp(2)), false).unwrap();
    let lines = format!("{OTHER_BUILD}\nstat-tracker-gui {version}\n");
    watch.on_probe(probe, Ok(lines));
    assert!(watch.prompt_pending());
    watch.later();
    watch
}

#[test]
fn later_does_not_bring_back_the_offer_for_the_installed_version() {
    let (_dir, mut app) = app();
    app.set_restart_watch(after_later("0.9.0"));
    assert!(!app.restart_bar_visible());
    assert!(!app.update_banner_visible(), "0.9.0 is installed");
    let _ = app.update(Message::UpdateChecked(Some(offer("0.9.1"))));
    assert!(app.update_banner_visible(), "0.9.1 is not");

    app.set_restart_watch(after_later("0.8.5"));
    assert!(app.update_banner_visible(), "0.8.5 is older");
}

/// Settings, under Updates, while the old version still runs.
#[test]
fn settings_says_that_an_installed_version_waits_for_a_restart() {
    const WAITS: &str = "Version 0.9.0 is installed. Restart Stat Tracker to use it.";
    let lines = |app: &TrackerApp| {
        let lines = texts_of(crate::settings_cards::updates(app, false));
        let has = |part: &str| lines.iter().any(|line| line.contains(part));
        (has(WAITS), has("is available"), has("Up to date"))
    };
    let (_dir, mut app) = app();
    app.installed_version = Some("0.8.0".into());
    app.page_state.update_checked_at = Some("14:05".into());
    assert_eq!(lines(&app), (false, true, false));
    app.set_restart_watch(after_later("0.9.0"));
    assert_eq!(lines(&app), (true, false, false));
    // Installed by the app itself.
    app.update_progress = UpdateProgress::Succeeded("Installed.".into());
    assert_eq!(lines(&app), (true, false, false));
    app.update_progress = UpdateProgress::Idle;
    // The last check ran before 0.9.0 was out.
    app.update = None;
    assert_eq!(lines(&app), (true, false, false));
    // Another build of the same version.
    app.set_restart_watch(after_later("0.8.0"));
    assert_eq!(lines(&app), (false, false, true));
    app.update = Some(offer("0.9.1"));
    app.set_restart_watch(after_later("0.9.0"));
    assert_eq!(lines(&app), (false, true, false));
}

#[tokio::test]
async fn the_probe_reads_the_installed_version_after_the_build_id() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let gui = |name: &str, id: &str| {
        let path = dir.path().join(name);
        let script = format!(
            "#!/bin/sh\ncase $1 in --build-id) echo {id};; --version) echo stat-tracker-gui 0.9.0;; esac\n"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    assert_eq!(
        probe_installed(gui("new", OTHER_BUILD)).await.unwrap(),
        format!("{OTHER_BUILD}\nstat-tracker-gui 0.9.0\n")
    );
    // A binary that does not know --build-id is not started a second time.
    assert_eq!(
        probe_installed(gui("old", "usage")).await.unwrap(),
        "usage\n"
    );
}
