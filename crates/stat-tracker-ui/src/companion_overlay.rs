//! Overlay-owned stage-to-page switch (issue #1376).
//!
//! The `--companion` process ticks every 250 ms. It is the writer of
//! auto-advance and auto-return in `companion_page.json`. The GUI tick
//! still writes key and file-trigger steps, and does not apply the
//! status-file stage, so the two processes do not race or double-apply.

use std::path::Path;
use std::time::Duration;

use crate::companion_keys::{apply_status, load_page_state, save_page_state};
use crate::overlay_pages::PageState;

/// Read the live tracker stage and write the page file when the stage
/// changes the page. Returns the state now on disk.
pub fn apply_stage_on_overlay_tick(
    data_dir: &Path,
    poll: Duration,
    hold_stream_page: bool,
) -> PageState {
    let state = load_page_state(data_dir);
    let now = chrono::Utc::now().timestamp();
    let live_pid = crate::daemon::read_pid(data_dir);
    let next = apply_status(state, data_dir, live_pid, now, poll, hold_stream_page);
    if next != state
        && let Err(e) = save_page_state(data_dir, next)
    {
        tracing::warn!(error = %e, "failed to write companion_page.json");
    }
    next
}
