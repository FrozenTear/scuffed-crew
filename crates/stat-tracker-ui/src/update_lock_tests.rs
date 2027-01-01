use super::*;
use crate::daemon::DaemonVerb;
use crate::update::{UpdateGate, UpdateIo, UpdatePlan, UpdateRunRequest, run_planned_update};
use std::path::PathBuf;
use std::sync::Mutex;

fn prefix() -> tempfile::TempDir {
    let prefix = tempfile::tempdir().unwrap();
    std::fs::create_dir(prefix.path().join("bin")).unwrap();
    std::fs::write(prefix.path().join("bin/scuffed-stat-tracker"), "old").unwrap();
    prefix
}

fn locked(prefix: &Path) -> bool {
    let bin = File::open(prefix.join("bin")).unwrap();
    matches!(bin.try_lock(), Err(TryLockError::WouldBlock))
}

/// Notes each step and whether the folder was locked then. The install fails.
struct Steps {
    prefix: PathBuf,
    seen: Mutex<Vec<(&'static str, bool)>>,
}

impl Steps {
    fn note(&self, step: &'static str) {
        let locked = locked(&self.prefix);
        self.seen.lock().unwrap().push((step, locked));
    }
}

impl UpdateIo for Steps {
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

    async fn pause(&self, _d: Duration) {}

    async fn download(
        &self,
        _url: &str,
        _script: &Path,
        _latest: &str,
        _prefix: &Path,
        _log: &Path,
    ) -> Result<(), String> {
        self.note("download");
        Ok(())
    }

    async fn install(
        &self,
        _script: &Path,
        _latest: &str,
        prefix: &Path,
        _tag: &str,
        _log: &Path,
        _keep_stopped: bool,
        _lock: &InstallLock,
    ) -> Result<String, String> {
        self.note("install");
        std::fs::write(prefix.join("bin/scuffed-stat-tracker"), "new").unwrap();
        Err("no".into())
    }
}

async fn update(io: &Steps) -> String {
    let req = UpdateRunRequest {
        latest: "0.4.15".into(),
        data_dir: io.prefix.join("no-data"),
        stop_daemon: true,
        service_installed: false,
        package: None,
    };
    let plan = UpdatePlan::Ready {
        prefix: io.prefix.clone(),
        tag: "stat-tracker-v0.4.15".into(),
    };
    run_planned_update(&req, plan, io, &UpdateGate::new())
        .await
        .expect_err("the install fails")
}

#[tokio::test]
async fn an_update_holds_the_lock_until_the_old_files_are_back() {
    let prefix = prefix();
    let io = Steps {
        prefix: prefix.path().to_path_buf(),
        seen: Mutex::default(),
    };
    let err = update(&io).await;
    assert!(err.contains("previous version was put back"), "{err}");
    assert_eq!(
        *io.seen.lock().unwrap(),
        [
            ("download", false),
            ("stop", true),
            ("install", true),
            ("start", true)
        ]
    );
    let live = std::fs::read(prefix.path().join("bin/scuffed-stat-tracker")).unwrap();
    assert_eq!(live, b"old");
}

#[tokio::test]
async fn an_update_leaves_another_install_alone() {
    let prefix = prefix();
    let other = File::open(prefix.path().join("bin")).unwrap();
    other.try_lock().unwrap();
    let io = Steps {
        prefix: prefix.path().to_path_buf(),
        seen: Mutex::default(),
    };
    let err = update(&io).await;
    assert!(err.starts_with("Another install is running"), "{err}");
    assert_eq!(
        *io.seen.lock().unwrap(),
        [("download", true)],
        "the tracker kept running"
    );
}

/// The installer goes on when the app quits, so the lock has to stay too.
#[tokio::test]
async fn the_installer_shares_the_lock_and_keeps_it() {
    let prefix = prefix();
    let lock = InstallLock::take(prefix.path()).await.unwrap();
    let mut cmd = tokio::process::Command::new("bash");
    // The check install.sh makes, then wait for the test to close stdin.
    cmd.arg("-c")
        .arg(format!(
            r#"[[ "/dev/fd/${LOCK_FD_ENV}" -ef "$1" ]] && echo same || echo other; read -r _"#
        ))
        .arg("bash")
        .arg(prefix.path().join("bin"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    lock.share_with(&mut cmd);
    let mut child = cmd.spawn().unwrap();
    let mut line = String::new();
    let mut out = tokio::io::BufReader::new(child.stdout.take().unwrap());
    tokio::io::AsyncBufReadExt::read_line(&mut out, &mut line)
        .await
        .unwrap();
    assert_eq!(line, "same\n");
    drop(lock);
    assert!(
        locked(prefix.path()),
        "the installer has the lock on its own"
    );
    drop(child.stdin.take());
    child.wait().await.unwrap();
}
