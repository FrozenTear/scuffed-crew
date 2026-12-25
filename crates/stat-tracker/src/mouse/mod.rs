//! Opt-in, local-only mouse-input telemetry (Slice 1).
//!
//! Standalone capture and summary. Daemon, storage, UI, upload, export and
//! overlay wiring belong to Slice 2.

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

pub use capture::MouseCaptureHandle;
pub use focus::{
    FOCUS_FRESHNESS, FocusSnapshot, MouseFocusRead, MouseFocusSource, OVERWATCH_WINDOW_IDS,
    classify_read, keep_samples, matches_overwatch,
};
pub use types::{
    BIN_MS, FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MatchMouseSummary, MouseFocus, MouseQuality,
    MouseTelemetryConfig, TrackingStats,
};
