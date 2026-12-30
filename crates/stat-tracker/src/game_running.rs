//! Gate captures on the game process actually running.
//!
//! The Tab listener is a global evdev hook and the poller screenshots whatever
//! is on screen — without this gate, pressing Tab in a browser (or a warm-colored
//! website hitting the banner detector) can record garbage frames. Scanning
//! /proc/<pid>/comm is cheap (~1ms) and the result is cached for a few seconds
//! so the 4s poller doesn't rescan procfs every tick.

use std::time::{Duration, Instant};

const CACHE_TTL: Duration = Duration::from_secs(5);

/// Kernel truncates /proc/<pid>/comm to 15 bytes (TASK_COMM_LEN - 1), so
/// configured names are compared after the same truncation. Exact match (not
/// prefix) so "Overwatch.exe" does not also match "OverwatchLauncher.exe".
const COMM_LEN: usize = 15;

pub struct GameProcessGate {
    /// Lowercased, comm-truncated process names to look for. Empty = gate disabled.
    targets: Vec<String>,
    cached: Option<(Instant, bool)>,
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
        self.cached
    }

    /// True only when `/proc` was read and no configured game process is
    /// running. An empty name list, or a failed `/proc` read, is not idle:
    /// auto-vacuum must not compact when the game state cannot be confirmed.
    /// Always rescans: a cached "not running" must not hide a game that just
    /// started.
    pub fn confirmed_stopped(&mut self) -> bool {
        if self.targets.is_empty() {
            return false;
        }
        match scan_proc_state(
            std::path::Path::new("/proc"),
            &self.targets,
            &mut self.proc_warned,
        ) {
            Some(false) => {
                self.cached = Some((Instant::now(), false));
                true
            }
            Some(true) => {
                self.cached = Some((Instant::now(), true));
                false
            }
            None => false,
        }
    }

    /// Whether the game process is currently running. Always true when the gate
    /// is disabled. Result is cached for a few seconds.
    pub fn is_running(&mut self) -> bool {
        if self.targets.is_empty() {
            return true;
        }
        if let Some((checked_at, running)) = self.cached
            && checked_at.elapsed() < CACHE_TTL
        {
            return running;
        }

        let running = scan_proc(&self.targets, &mut self.proc_warned);
        let prev = self.cached.map(|(_, r)| r);
        if prev != Some(running) {
            self.log_transition(running);
        }
        self.cached = Some((Instant::now(), running));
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

/// Scan /proc for a process whose comm matches one of `targets`.
/// Fails open: if /proc can't be read at all, captures stay enabled.
fn scan_proc(targets: &[String], warned: &mut bool) -> bool {
    scan_proc_in(std::path::Path::new("/proc"), targets, warned)
}

/// [`scan_proc`] on `proc`. When it cannot be read, the WARN is logged
/// only if `warned` is false, and `warned` is set; a read that works
/// clears `warned`.
fn scan_proc_in(proc: &std::path::Path, targets: &[String], warned: &mut bool) -> bool {
    scan_proc_state(proc, targets, warned).unwrap_or(true)
}

/// `Some(true/false)` when `/proc` was read; `None` when it could not be.
fn scan_proc_state(proc: &std::path::Path, targets: &[String], warned: &mut bool) -> Option<bool> {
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
        let Some(pid) = name.to_str() else { continue };
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
            && comm_matches(comm.trim(), targets)
        {
            return Some(true);
        }
    }
    Some(false)
}

fn comm_matches(comm: &str, targets: &[String]) -> bool {
    targets.contains(&comm.to_lowercase())
}

/// First live process whose `comm` matches `names`, with its start ticks.
/// Empty `names` finds nothing: without a name there is no Overwatch
/// identity to remember.
pub fn find_named_process(names: &[String]) -> Option<(u32, Option<u64>)> {
    if names.is_empty() {
        return None;
    }
    let targets: Vec<String> = names
        .iter()
        .map(|n| n.to_lowercase().chars().take(COMM_LEN).collect())
        .collect();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return None;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_text) = name.to_str() else {
            continue;
        };
        if !pid_text.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = pid_text.parse::<u32>() else {
            continue;
        };
        if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
            && comm_matches(comm.trim(), &targets)
        {
            return Some((pid, crate::proc_id::proc_start_ticks(pid)));
        }
    }
    None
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

    #[test]
    fn empty_names_disables_gate() {
        let mut gate = GameProcessGate::new(&[]);
        assert!(!gate.is_enabled());
        assert!(gate.is_running());
        assert!(
            !gate.confirmed_stopped(),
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
        assert!(scan_proc_in(&missing, &targets, &mut warned), "fails open");
    }

    #[test]
    fn confirmed_stopped_when_no_matching_process() {
        let mut gate = GameProcessGate::new(&["no-such-process-zzz.exe".to_string()]);
        assert!(gate.confirmed_stopped());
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
            if cached.0.elapsed() < CACHE_TTL {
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
            assert!(scan_proc_in(&missing, &targets, &mut warned), "fails open");
            assert!(scan_proc_in(&missing, &targets, &mut warned));
            assert!(scan_proc_in(&missing, &targets, &mut warned));
        });
        assert_eq!(log.matches("cannot read /proc").count(), 1, "{log}");
        assert!(warned);
        // Readable again: the flag clears, so a later failure warns again.
        assert!(!scan_proc_in(
            std::path::Path::new("/proc"),
            &targets,
            &mut warned
        ));
        assert!(!warned);
        let log = capture_log(|| {
            assert!(scan_proc_in(&missing, &targets, &mut warned));
        });
        assert_eq!(log.matches("cannot read /proc").count(), 1, "{log}");
    }
}
