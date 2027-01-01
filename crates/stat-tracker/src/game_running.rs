//! Gate captures on the game process actually running.
//!
//! The Tab listener is a global evdev hook and the poller screenshots whatever
//! is on screen — without this gate, pressing Tab in a browser (or a warm-colored
//! website hitting the banner detector) can record garbage frames. Scanning
//! /proc/<pid>/comm is cheap (~1ms) and the result is cached for a few seconds
//! so the 4s poller doesn't rescan procfs every tick.
//!
//! The daemon scans on a blocking thread ([`GameProcessGate::running`]) and
//! takes the game's process from that same scan
//! ([`GameProcessGate::process`]).

use std::path::Path;
use std::time::{Duration, Instant};

const CACHE_TTL: Duration = Duration::from_secs(5);

/// Kernel truncates /proc/<pid>/comm to 15 bytes (TASK_COMM_LEN - 1), so
/// configured names are compared after the same truncation. Exact match (not
/// prefix) so "Overwatch.exe" does not also match "OverwatchLauncher.exe".
const COMM_LEN: usize = 15;

/// A process id with its start ticks, `None` when those could not be read.
pub type GameProcess = (u32, Option<u64>);

/// What one `/proc` scan found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scan {
    at: Instant,
    running: bool,
    /// The matching process. `None` with `running` true: `/proc` could not
    /// be read.
    process: Option<GameProcess>,
}

pub struct GameProcessGate {
    /// Lowercased, comm-truncated process names to look for. Empty = gate disabled.
    targets: Vec<String>,
    cached: Option<Scan>,
    /// The desktop app logs the on-change line at debug. The daemon logs it
    /// at info. A fresh gate has no cache, so the line would fire on every
    /// call if the caller built a new gate each time.
    log_debug: bool,
    /// The last /proc read failed and its WARN was logged. The WARN is
    /// logged once until /proc can be read again.
    proc_warned: bool,
}

impl GameProcessGate {
    pub fn new(names: &[String]) -> Self {
        Self::build(names, false)
    }

    /// GUI gate. Same cache and the same on-change words as [`Self::new`], logged
    /// at debug so a default info filter (the desktop app's) stays quiet.
    /// The daemon keeps [`Self::new`], which logs that line at info.
    pub fn for_gui(names: &[String]) -> Self {
        Self::build(names, true)
    }

    fn build(names: &[String], log_debug: bool) -> Self {
        let targets = names
            .iter()
            .map(|n| n.to_lowercase().chars().take(COMM_LEN).collect())
            .collect();
        Self {
            targets,
            cached: None,
            log_debug,
            proc_warned: false,
        }
    }

    pub fn is_enabled(&self) -> bool {
        !self.targets.is_empty()
    }

    /// The scan this gate is holding: when it ran, and whether the process
    /// was running. `None` before the first scan. A later check served from
    /// the cache returns the same value.
    pub fn cached_scan(&self) -> Option<(Instant, bool)> {
        self.cached.map(|scan| (scan.at, scan.running))
    }

    /// True only when `/proc` was read and no configured game process is
    /// running. An empty name list, or a failed `/proc` read, is not idle:
    /// auto-vacuum must not compact when the game state cannot be confirmed.
    /// Always rescans: a cached "not running" must not hide a game that just
    /// started.
    pub async fn confirmed_stopped(&mut self) -> bool {
        if self.targets.is_empty() {
            return false;
        }
        let Some(process) = self.scan().await else {
            return false;
        };
        self.cached = Some(Scan {
            at: Instant::now(),
            running: process.is_some(),
            process,
        });
        process.is_none()
    }

    /// Whether the game process is currently running. Always true when the gate
    /// is disabled. Result is cached for a few seconds. Scans on the calling
    /// thread: the daemon uses [`Self::running`].
    pub fn is_running(&mut self) -> bool {
        if self.targets.is_empty() {
            return true;
        }
        if let Some(scan) = self.fresh_scan() {
            return scan.running;
        }
        let found = scan_proc_state(Path::new("/proc"), &self.targets, &mut self.proc_warned);
        self.keep_scan(found)
    }

    /// [`Self::is_running`] with the scan on a blocking thread.
    pub async fn running(&mut self) -> bool {
        if self.targets.is_empty() {
            return true;
        }
        if let Some(scan) = self.fresh_scan() {
            return scan.running;
        }
        let found = self.scan().await;
        self.keep_scan(found)
    }

    /// The game's process, from the scan [`Self::running`] keeps. Scans again
    /// only when that one is old or its process is gone. `Some((0, None))`
    /// when the gate is disabled: there is no process to tell games apart by.
    /// `None` when no process is found or its start time cannot be read.
    pub async fn process(&mut self) -> Option<GameProcess> {
        if self.targets.is_empty() {
            return Some((0, None));
        }
        if let Some((pid, ticks)) = self.fresh_scan().and_then(|scan| scan.process)
            && process_still(pid, ticks)
        {
            return Some((pid, ticks));
        }
        let found = self.scan().await;
        self.keep_scan(found);
        found.flatten().filter(|(_, ticks)| ticks.is_some())
    }

    fn fresh_scan(&self) -> Option<Scan> {
        self.cached.filter(|scan| scan.at.elapsed() < CACHE_TTL)
    }

    /// One `/proc` scan on a blocking thread ([`scan_proc_state`]).
    async fn scan(&mut self) -> Option<Option<GameProcess>> {
        let targets = self.targets.clone();
        let mut warned = self.proc_warned;
        let scanned = tokio::task::spawn_blocking(move || {
            let found = scan_proc_state(Path::new("/proc"), &targets, &mut warned);
            (found, warned)
        })
        .await;
        let (found, warned) = scanned.ok()?;
        self.proc_warned = warned;
        found
    }

    /// Cache a scan's result and log a change. An unreadable `/proc` counts
    /// as running.
    fn keep_scan(&mut self, found: Option<Option<GameProcess>>) -> bool {
        let running = found.is_none_or(|process| process.is_some());
        if self.cached.map(|scan| scan.running) != Some(running) {
            self.log_transition(running);
        }
        self.cached = Some(Scan {
            at: Instant::now(),
            running,
            process: found.flatten(),
        });
        running
    }

    fn log_transition(&self, running: bool) {
        if self.log_debug && running {
            tracing::debug!("game process detected: captures active");
        } else if self.log_debug {
            tracing::debug!(
                looking_for = ?self.targets,
                "game process not found: captures paused until it starts"
            );
        } else if running {
            tracing::info!("game process detected: captures active");
        } else {
            tracing::info!(
                looking_for = ?self.targets,
                "game process not found: captures paused until it starts"
            );
        }
    }
}

/// The first process in `proc` whose comm matches one of `targets`, with its
/// start ticks: `Some(None)` when there is none, `None` when `proc` could not
/// be read. That WARN is logged only if `warned` is false, and `warned` is
/// set; a read that works clears `warned`.
fn scan_proc_state(
    proc: &Path,
    targets: &[String],
    warned: &mut bool,
) -> Option<Option<GameProcess>> {
    let Ok(entries) = std::fs::read_dir(proc) else {
        if !*warned {
            tracing::warn!("cannot read /proc: game-process gate disabled for this check");
            *warned = true;
        }
        return None;
    };
    *warned = false;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(process_id) else {
            continue;
        };
        if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
            && comm_matches(comm.trim(), targets)
        {
            return Some(Some((pid, crate::proc_id::proc_start_ticks(pid))));
        }
    }
    Some(None)
}

/// The pid a `/proc` entry name stands for. `parse` alone takes a `+`.
fn process_id(name: &str) -> Option<u32> {
    name.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| name.parse().ok())
        .flatten()
}

fn comm_matches(comm: &str, targets: &[String]) -> bool {
    targets.contains(&comm.to_lowercase())
}

/// True when `pid` is still alive and its start ticks match `start_ticks`.
/// A missing start time on either side is not a match.
pub fn process_still(pid: u32, start_ticks: Option<u64>) -> bool {
    let Some(expected) = start_ticks else {
        return false;
    };
    crate::proc_id::proc_start_ticks(pid) == Some(expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failed read counts as running ([`GameProcessGate::keep_scan`]).
    fn fails_open(proc: &Path, targets: &[String], warned: &mut bool) -> bool {
        let found = scan_proc_state(proc, targets, warned);
        GameProcessGate::new(targets).keep_scan(found)
    }

    #[tokio::test]
    async fn empty_names_disables_gate() {
        let mut gate = GameProcessGate::new(&[]);
        assert!(!gate.is_enabled());
        assert!(gate.is_running());
        assert!(
            !gate.confirmed_stopped().await,
            "an empty name list cannot confirm the game is stopped"
        );
    }

    #[test]
    fn confirmed_stopped_is_false_when_proc_cannot_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-proc");
        let targets = vec!["overwatch.exe".to_string()];
        let mut warned = false;
        assert_eq!(scan_proc_state(&missing, &targets, &mut warned), None);
        assert!(fails_open(&missing, &targets, &mut warned), "fails open");
    }

    #[tokio::test]
    async fn confirmed_stopped_when_no_matching_process() {
        let mut gate = GameProcessGate::new(&["no-such-process-zzz.exe".to_string()]);
        assert!(gate.confirmed_stopped().await);
        assert!(!gate.is_running());
    }

    #[test]
    fn finds_own_process() {
        let comm = std::fs::read_to_string("/proc/self/comm")
            .expect("read /proc/self/comm")
            .trim()
            .to_string();
        let mut gate = GameProcessGate::new(&[comm]);
        assert!(gate.is_running());
    }

    /// A process named `name`: a shell started through a link of that name.
    struct Named(std::process::Child);

    impl Named {
        fn start(dir: &Path, name: &str) -> Self {
            use std::os::unix::process::CommandExt as _;
            let link = dir.join(name);
            if !link.exists() {
                std::os::unix::fs::symlink("/bin/sh", &link).unwrap();
            }
            let child = std::process::Command::new(&link)
                .arg0("sh")
                .args(["-c", "read line"])
                .stdin(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            Self(child)
        }
    }

    impl Drop for Named {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The Companion memory asks for the process on every poll tick: it comes
    /// from the scan the running check made, and only a process that is gone
    /// costs another scan.
    #[tokio::test]
    async fn the_process_comes_from_the_running_checks_own_scan() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!("gate{}", std::process::id());
        let mut gate = GameProcessGate::new(std::slice::from_ref(&name));
        assert!(!gate.running().await);
        assert_eq!(gate.process().await, None);

        let first = Named::start(dir.path(), &name);
        gate.cached = None;
        assert!(gate.running().await);
        let scan = gate.cached.expect("scanned");
        let expected = (first.0.id(), crate::proc_id::proc_start_ticks(first.0.id()));
        assert!(expected.1.is_some());
        assert_eq!(gate.process().await, Some(expected));
        if scan.at.elapsed() < CACHE_TTL {
            assert_eq!(gate.cached, Some(scan), "no second scan");
        }

        // The game restarted inside the cache window.
        drop(first);
        let second = Named::start(dir.path(), &name);
        let found = gate.process().await.expect("the new process");
        assert_eq!(found.0, second.0.id());
        drop(second);
        assert_eq!(gate.process().await, None);
        assert!(!gate.running().await);
    }

    #[tokio::test]
    async fn a_disabled_gate_has_no_process_to_name() {
        let mut gate = GameProcessGate::new(&[]);
        assert!(gate.running().await);
        assert_eq!(gate.process().await, Some((0, None)));
    }

    #[test]
    fn missing_process_is_not_running() {
        let mut gate = GameProcessGate::new(&["no-such-process-zzz.exe".to_string()]);
        assert!(!gate.is_running());
    }

    #[test]
    fn comm_matching_is_case_insensitive_and_truncated() {
        // "OverwatchLauncher.exe" truncates to "overwatchlaunch" and must NOT
        // match a target of "Overwatch.exe".
        let gate = GameProcessGate::new(&["Overwatch.exe".to_string()]);
        assert!(comm_matches("Overwatch.exe", &gate.targets));
        assert!(comm_matches("overwatch.exe", &gate.targets));
        assert!(!comm_matches("OverwatchLaunch", &gate.targets));
    }

    /// A second check inside the cache window must not scan again and must
    /// not log again. The daemon gate logs the change at info. The GUI gate
    /// logs the same change at debug.
    #[test]
    fn repeated_checks_keep_the_cache_and_log_once() {
        let names = ["no-such-process-zzz.exe".to_string()];
        // The stamp is checked only when the second check surely came inside
        // [`CACHE_TTL`]: a runner stalled past it rescans, as it should. A
        // rescan that finds the same result logs nothing either way.
        let check_twice = |gate: &mut GameProcessGate, what: &str| {
            assert!(!gate.is_running());
            let cached = gate.cached.expect("the first check scanned");
            assert!(!gate.is_running());
            if cached.at.elapsed() < CACHE_TTL {
                assert_eq!(gate.cached, Some(cached), "{what} gate reused its cache");
            }
        };
        let log = capture_log(|| {
            check_twice(&mut GameProcessGate::new(&names), "daemon");
            check_twice(&mut GameProcessGate::for_gui(&names), "gui");
        });
        let lines: Vec<_> = log
            .lines()
            .filter(|line| line.contains("game process"))
            .collect();
        assert_eq!(lines.len(), 2, "each gate logs the change once: {log}");
        assert_eq!(
            lines.iter().filter(|line| line.contains("INFO")).count(),
            1,
            "daemon line stays at info: {log}"
        );
        assert_eq!(
            lines.iter().filter(|line| line.contains("DEBUG")).count(),
            1,
            "gui line is debug: {log}"
        );
    }

    fn capture_log(f: impl FnOnce()) -> String {
        let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let writer = buf.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || {
                struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
                impl std::io::Write for Buf {
                    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                        self.0.lock().unwrap().extend_from_slice(data);
                        Ok(data.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Ok(())
                    }
                }
                Buf(writer.clone())
            })
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .finish();
        // A second dispatcher stays alive so a callsite is not frozen off by
        // a thread that logged with no subscriber. See `Logged::during` in
        // src/daemon/tests_report_kit.rs.
        static KEEP_TWO: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
        KEEP_TWO
            .get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            f();
        });
        String::from_utf8(buf.lock().unwrap().clone()).unwrap()
    }

    /// When /proc cannot be read, the WARN is logged once, not on every
    /// rescan, until /proc can be read again.
    #[test]
    fn an_unreadable_proc_warns_once_until_it_can_be_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-proc");
        let targets = vec!["overwatch.exe".to_string()];
        let mut warned = false;
        let log = capture_log(|| {
            assert!(fails_open(&missing, &targets, &mut warned), "fails open");
            assert!(fails_open(&missing, &targets, &mut warned));
            assert!(fails_open(&missing, &targets, &mut warned));
        });
        assert_eq!(log.matches("cannot read /proc").count(), 1, "{log}");
        assert!(warned);
        // Readable again: the flag clears, so a later failure warns again.
        assert!(!fails_open(
            std::path::Path::new("/proc"),
            &targets,
            &mut warned
        ));
        assert!(!warned);
        let log = capture_log(|| {
            assert!(fails_open(&missing, &targets, &mut warned));
        });
        assert_eq!(log.matches("cannot read /proc").count(), 1, "{log}");
    }
}
