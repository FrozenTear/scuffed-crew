//! Fail-closed Overwatch focus gate for mouse samples.
//!
//! Only a fresh confirmed Overwatch window keeps samples. A missing source,
//! an unreadable or stale read, no window, or any other window drops them.

use super::types::MouseFocus;
use std::time::{Duration, Instant};

/// Window ids that count as Overwatch. Exact match, ASCII case ignored.
pub const OVERWATCH_WINDOW_IDS: &[&str] = &["overwatch.exe", "steam_app_2357570"];

/// A confirmed Overwatch read older than this is stale and drops samples.
pub const FOCUS_FRESHNESS: Duration = Duration::from_millis(250);

/// One focus read from an injectable source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MouseFocusRead {
    /// Focused window ids (app id or WM_CLASS strings).
    Window(Vec<String>),
    /// The source reliably says no window is focused.
    NoWindow,
    /// The focused window could not be read.
    Unreadable,
}

/// Injectable focus source. Tests supply a fake; Slice 2 wires the daemon.
pub trait MouseFocusSource: Send + Sync {
    fn read(&self) -> MouseFocusRead;
}

/// True when `id` names Overwatch.
pub fn matches_overwatch(id: &str) -> bool {
    OVERWATCH_WINDOW_IDS
        .iter()
        .any(|known| id.eq_ignore_ascii_case(known))
}

/// Classify a focus read. Missing source is handled by the caller.
pub fn classify_read(read: &MouseFocusRead) -> MouseFocus {
    match read {
        MouseFocusRead::Window(ids) if ids.iter().any(|id| matches_overwatch(id)) => {
            MouseFocus::Overwatch
        }
        MouseFocusRead::Window(_) | MouseFocusRead::NoWindow => MouseFocus::Other,
        MouseFocusRead::Unreadable => MouseFocus::Unknown,
    }
}

/// Last confirmed Overwatch read, if any.
#[derive(Debug, Clone, Copy)]
pub struct FocusSnapshot {
    pub focus: MouseFocus,
    pub at: Instant,
}

/// Fail-closed keep/drop. Only a fresh Overwatch snapshot keeps samples.
pub fn keep_samples(snapshot: Option<FocusSnapshot>, now: Instant) -> bool {
    matches!(
        snapshot,
        Some(FocusSnapshot {
            focus: MouseFocus::Overwatch,
            at,
        }) if now.saturating_duration_since(at) <= FOCUS_FRESHNESS
    )
}

/// Evaluate one source read at `now`. `None` source is missing.
pub fn evaluate_source(
    source: Option<&dyn MouseFocusSource>,
    now: Instant,
) -> (MouseFocus, Option<FocusSnapshot>) {
    let Some(source) = source else {
        return (MouseFocus::Unknown, None);
    };
    let focus = classify_read(&source.read());
    let snap = FocusSnapshot { focus, at: now };
    (focus, Some(snap))
}

/// Truth-table helper: keep only when the classified focus is a fresh Overwatch.
#[cfg(test)]
pub fn keep_from_parts(source_present: bool, read: Option<&MouseFocusRead>, age: Duration) -> bool {
    if !source_present {
        return false;
    }
    let Some(read) = read else {
        return false;
    };
    classify_read(read) == MouseFocus::Overwatch && age <= FOCUS_FRESHNESS
}
