//! Opt-in, local-only mouse-input telemetry.
//!
//! Capture and summary. Slice 2 wires the daemon, local storage and UI.

mod baseline;
mod bursts;
mod capture;
mod device;
mod focus;
mod packet;
mod reader;
mod session;
mod signal;
mod tremor;
mod types;

#[cfg(test)]
mod redlines_tests;
#[cfg(test)]
mod tests_synth;
#[cfg(test)]
mod tests_synth_paths;

pub use baseline::{
    BASELINE_MIN, BASELINE_WINDOW, DRIFT_MIN, LOW_BURSTS, MouseBaseline, SessionDrift,
    TimedSummary, baseline_count, baseline_from, good_sample, session_drift, session_good_count,
    session_sparc,
};
pub use capture::{MouseCaptureHandle, MouseOpenIssue, probe_mouse_access};
pub use focus::{
    FOCUS_FRESHNESS, FocusSnapshot, MouseFocusRead, MouseFocusSource, OVERWATCH_WINDOW_IDS,
    classify_read, keep_samples, matches_overwatch,
};
pub use types::{
    BIN_MS, FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MatchMouseSummary, MouseFocus, MouseQuality,
    MouseTelemetryConfig, TrackingStats,
};
