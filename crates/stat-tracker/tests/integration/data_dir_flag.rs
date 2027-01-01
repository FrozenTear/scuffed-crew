//! `--data-dir` on the real daemon binary. Every run has an empty HOME and
//! XDG dirs in a temp directory, no display and no sync token.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(60);

/// A config.toml that names the folder `configured`, beside the folder
/// `other`.
struct Setup {
    root: tempfile::TempDir,
    configured: PathBuf,
    other: PathBuf,
}

/// A run and the file its output goes to.
struct Run {
    daemon: common::Daemon,
    log: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let [configured, other] = ["configured", "other"].map(|name| root.path().join(name));
        let config = root.path().join("config/scuffed-stat-tracker");
        for dir in [&configured, &other, &config, &root.path().join("home")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(
            config.join("config.toml"),
            format!("data_dir = \"{}\"\n", configured.display()),
        )
        .unwrap();
        Self {
            root,
            configured,
            other,
        }
    }

    fn start(&self, name: &str, args: &[&str]) -> Run {
        let root = self.root.path();
        let log = root.join(format!("{name}.out"));
        let out = std::fs::File::create(&log).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_scuffed-stat-tracker"));
        cmd.args(args)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::from(out.try_clone().unwrap()))
            .stderr(Stdio::from(out));
        Run {
            daemon: common::spawn_daemon(cmd),
            log,
        }
    }

    fn on_other(&self) -> [&str; 2] {
        ["--data-dir", self.other.to_str().unwrap()]
    }
}

impl Run {
    fn output(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Wait until the signal handlers are in place, so SIGTERM is a clean
    /// stop.
    fn ready(self) -> Self {
        let start = Instant::now();
        while !self.output().contains("signal handlers ready") {
            assert!(start.elapsed() < LIMIT, "not ready:\n{}", self.output());
            std::thread::sleep(Duration::from_millis(50));
        }
        self
    }

    /// Whether it ended well, and its output.
    fn finish(mut self) -> (bool, String) {
        let start = Instant::now();
        loop {
            if let Some(status) = self.daemon.child.try_wait().unwrap() {
                return (status.success(), self.output());
            }
            assert!(start.elapsed() < LIMIT, "still runs:\n{}", self.output());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(self) -> (bool, String) {
        // SAFETY: plain kill(2) on the child this test spawned.
        let sent = unsafe { libc::kill(self.daemon.child.id() as i32, libc::SIGTERM) };
        assert_eq!(sent, 0);
        self.finish()
    }
}

fn pid_in(dir: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(dir.join("daemon.pid")).ok()?;
    text.lines().next()?.parse().ok()
}

/// `--vacuum` ends by itself, and it makes the store in the folder it uses.
#[test]
fn the_argument_wins_over_config_toml() {
    let setup = Setup::new();
    let [flag, other] = setup.on_other();
    let (ok, out) = setup.start("vacuum", &["--vacuum", flag, other]).finish();
    assert!(ok, "{out}");
    assert!(setup.other.join("stats.surrealkv").exists(), "{out}");
    assert!(!setup.configured.join("stats.surrealkv").exists(), "{out}");
}

/// Two trackers on two folders would save and upload each game twice.
#[test]
fn a_tracker_on_another_folder_does_not_run_beside_the_configured_one() {
    let setup = Setup::new();
    let first = setup.start("configured", &[]).ready();
    let (ok, out) = setup.start("other", &setup.on_other()).finish();
    assert!(!ok, "{out}");
    let refused = format!(
        "A tracker already runs on {}. Stop it first.",
        setup.configured.display()
    );
    assert!(out.contains(&refused), "{out}");
    assert_eq!(pid_in(&setup.configured), Some(first.daemon.child.id()));
    assert_eq!(pid_in(&setup.other), None);
    let (ok, out) = first.stop();
    assert!(ok, "{out}");

    // The other way round.
    let first = setup.start("other-first", &setup.on_other()).ready();
    let pid = Some(first.daemon.child.id());
    assert_eq!(
        (pid_in(&setup.configured), pid_in(&setup.other)),
        (pid, pid)
    );
    let (ok, out) = setup.start("configured-second", &[]).finish();
    assert!(!ok, "{out}");
    assert!(out.contains("another daemon is already running"), "{out}");
    let (ok, out) = first.stop();
    assert!(ok, "{out}");
    assert_eq!(pid_in(&setup.configured), None, "{out}");
    assert_eq!(pid_in(&setup.other), None, "{out}");
}
