//! Public summary and config types for opt-in mouse telemetry.

use serde::{Deserialize, Serialize};

/// Schema version written into [`MatchMouseSummary`].
/// Schema 2 stores empty-match medians as missing, not `0.0`.
pub const MATCH_MOUSE_SUMMARY_SCHEMA: u16 = 2;

/// Fixed analysis bin width. 4 ms is 250 Hz.
pub const BIN_MS: u16 = 4;

/// Sampling rate of the 4 ms bins.
pub const FS: f64 = 250.0;

/// Seconds per analysis bin.
pub const DT: f64 = 0.004;

/// Cap on kept bins: 30 minutes at 250 Hz.
pub const MAX_BINS: usize = 30 * 60 * 250;

/// Per-match mouse summary. Raw deltas never leave RAM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchMouseSummary {
    pub schema_version: u16,
    pub session_id: String,
    pub bin_ms: u16,
    /// Time up to the last kept movement, without the time Overwatch was not
    /// in focus. Stops at [`MAX_BINS`].
    pub captured_ms: u64,
    pub quality: MouseQuality,
    pub flick: FlickStats,
    pub tracking: TrackingStats,
}

/// Capture-quality flags for one match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MouseQuality {
    pub syn_dropped: u32,
    pub partial: bool,
    pub focus_unconfirmed_ms: u64,
    pub device_lost: bool,
    /// The match ran past [`MAX_BINS`]. Its first 30 minutes are complete,
    /// so this alone does not make it partial.
    pub buffer_overflow: bool,
}

/// Flick and turn episode stats.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FlickStats {
    pub count: u32,
    pub with_correction: u32,
    pub linked_corrections: u32,
    pub median_primary_sparc: Option<f64>,
    pub median_settle_ms: Option<f64>,
    pub median_straightness: Option<f64>,
    pub median_corr_ratio: Option<f64>,
    pub median_peak_counts_per_s: Option<f64>,
}

/// Tracking-segment stats.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TrackingStats {
    pub segments: u32,
    pub total_ms: u64,
    pub median_sparc: Option<f64>,
    pub lateral_tremor_ratio: Option<f64>,
}

/// Opt-in mouse telemetry. `enabled` defaults to false.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseTelemetryConfig {
    pub enabled: bool,
    pub device: Option<String>,
}

/// Coarse focus class used by the fail-closed gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseFocus {
    Overwatch,
    Other,
    Unknown,
}
