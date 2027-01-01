//! Opt-in, local-only mouse-input telemetry.
//!
//! Capture and summary. Slice 2 wires the daemon, local storage and UI.
//! Capture is Linux-only; other platforms keep the summary types and a
//! probe stub so callers compile.

mod baseline;
mod types;
mod verdict;

#[cfg(target_os = "linux")]
mod bursts;
#[cfg(target_os = "linux")]
mod capture;
#[cfg(target_os = "linux")]
mod device;
#[cfg(target_os = "linux")]
mod devices;
#[cfg(target_os = "linux")]
mod focus;
#[cfg(target_os = "linux")]
mod packet;
#[cfg(target_os = "linux")]
mod reader;
#[cfg(target_os = "linux")]
mod session;
#[cfg(target_os = "linux")]
mod signal;
#[cfg(target_os = "linux")]
mod tremor;

#[cfg(all(test, target_os = "linux"))]
mod redlines_tests;
#[cfg(all(test, target_os = "linux"))]
mod tests_devices;
#[cfg(all(test, target_os = "linux"))]
mod tests_slips;
#[cfg(all(test, target_os = "linux"))]
mod tests_synth;
#[cfg(all(test, target_os = "linux"))]
mod tests_synth_paths;

pub use baseline::{
    BASELINE_MIN, BASELINE_WINDOW, DRIFT_MIN, LOW_BURSTS, MouseBaseline, SessionDrift,
    TimedSummary, baseline_before, baseline_count, baseline_count_before, baseline_from,
    correction_share, good_sample, session_drift, session_good_count, session_sparc,
    session_tremor,
};
#[cfg(target_os = "linux")]
pub use capture::{MouseAccess, MouseCaptureHandle, MouseOpenIssue, probe_mouse_access};
#[cfg(target_os = "linux")]
pub use focus::{
    FOCUS_FRESHNESS, FocusSnapshot, MouseFocusRead, MouseFocusSource, OVERWATCH_WINDOW_IDS,
    classify_read, keep_samples, matches_overwatch,
};
pub use types::{
    BIN_MS, FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MatchMouseSummary, MouseFocus, MouseQuality,
    MouseTelemetryConfig, TrackingStats,
};
pub use verdict::{
    BarPlace, Verdict, bar_place, compare, corrections_words, drift_settle_verdict,
    drift_settle_words, drift_steadiness_words, drift_tremor_verdict, provisional,
    smoothness_words, steadiness_words,
};

/// Why opening mice failed, for logs and the Settings status.
#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MouseOpenIssue {
    PermissionDenied,
    NoMouse,
    Other(String),
}

/// Probe stub: no mouse device is opened off Linux.
#[cfg(not(target_os = "linux"))]
pub fn probe_mouse_access(_selector: Option<&str>) -> Result<String, MouseOpenIssue> {
    Err(MouseOpenIssue::Other(
        "mouse telemetry is available on Linux only".into(),
    ))
}
