//! Fake live `scuffed-stat-tracker` process for tests.
//!
//! Built with rustc so the stand-in does not depend on the system
//! coreutils: a copy of uutils `sleep` named after the tracker dispatches
//! on the exec path, prints "unknown program" and exits 1.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A process whose `/proc/<pid>/exe` basename is `path`'s file name.
/// Same rustc stand-in as `stat_tracker::report::marker` tests.
pub(crate) fn write_fake_tracker(path: &Path) {
    let src = path.with_extension("rs");
    std::fs::write(&src, "fn main() { loop { std::thread::park(); } }\n").unwrap();
    let out = std::process::Command::new("rustc")
        .args(["--edition", "2024", "-o"])
        .arg(path)
        .arg(&src)
        .output()
        .unwrap_or_else(|e| panic!("rustc {}: {e}", path.display()));
    assert!(
        out.status.success(),
        "rustc {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Spawn `bin`. The retry is only a spawn guard: another test thread's
/// fork can still hold the file's write fd until its own exec, which
/// fails this exec with ETXTBSY ("Text file busy").
pub(crate) fn spawn_retrying_busy(bin: &Path) -> std::process::Child {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match std::process::Command::new(bin)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
        {
            Ok(child) => return child,
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => panic!("spawn {}: {e}", bin.display()),
        }
    }
}

fn standin_bin() -> PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!(
            "scuffed-stat-tracker-ui-standin-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join(stat_tracker::proc_id::DAEMON_BIN);
        write_fake_tracker(&bin);
        bin
    })
    .clone()
}

/// Live stand-in whose pid is written to `daemon.pid`. Drop kills and
/// reaps the child.
pub(crate) struct LiveDaemon {
    child: std::process::Child,
    pub(crate) pid: u32,
}

impl LiveDaemon {
    pub(crate) fn start(dir: &Path) -> Self {
        let mut child = spawn_retrying_busy(&standin_bin());
        let pid = child.id();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !stat_tracker::proc_id::pid_is_live_tracker(pid) {
            if std::time::Instant::now() >= deadline {
                let waited = child.try_wait();
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "the fake tracker never showed as live: /proc exe {:?}, try_wait {:?}",
                    stat_tracker::proc_id::proc_exe(pid),
                    waited,
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
        std::fs::write(
            dir.join("daemon.pid"),
            stat_tracker::proc_id::format_pid_record(pid, Some(ticks)),
        )
        .unwrap();
        Self { child, pid }
    }

    pub(crate) fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LiveDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
