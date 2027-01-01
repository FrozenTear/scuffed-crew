//! A confident queue title read kept across a restart.
//!
//! The reader holds pre-game frames in memory and reads them when the game
//! is first recorded. A stop during pre-game (systemd, 10 Dec) drops those
//! frames, and the new process then stores an unsure title. On a clean stop,
//! if frames are still held, they are read here and the accepted title is
//! written to [`HELD_READ_FILE`] under the data dir. The next process uses
//! that read when it held no frames of its own for the same session.
//!
//! The file is local. It is not uploaded. A write goes to a temporary file
//! and is renamed into place. A missing, stale, or unreadable file is
//! ignored, and the game is still recorded with the usual warning.

use super::*;
use crate::daemon::bans_picks::{GAME_WINDOW_MINUTES, frames_fit};
use crate::daemon::queue_title::confident;
use chrono::{DateTime, Duration, Utc};
use stat_tracker::shadow::queue_title::Field;
use std::path::{Path, PathBuf};

/// The held read, next to `active_game.json` and `pregame_open_game.json`.
pub(super) const HELD_READ_FILE: &str = "queue_title_held.json";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct HeldRead {
    session_id: String,
    value: String,
    confidence: f32,
    read_at: DateTime<Utc>,
}

/// `{data_dir}` for a pre-game root (`{data_dir}/debug/pregame`).
pub(super) fn data_dir(pregame_root: &Path) -> Option<PathBuf> {
    Some(pregame_root.parent()?.parent()?.to_path_buf())
}

impl PregameDump {
    /// Read the frames still held and keep a confident title for the next
    /// process. Nothing held, no session, or no confident read leaves no
    /// file, and neither does a read that takes longer than `within`. A
    /// failed write is logged and does not fail the stop.
    pub(super) async fn persist_held_queue_read(&mut self, within: std::time::Duration) {
        let Some(dir) = data_dir(&self.root) else {
            return;
        };
        let Some(feed) = self.queue.as_mut() else {
            return;
        };
        if !feed.holds_frames() {
            return;
        }
        let Some(session_id) = feed
            .held_for()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        else {
            tracing::info!(target: "scuffed_stat_tracker", "queue title: held frames have no session, not kept for a restart");
            return;
        };
        let Ok(read) = tokio::time::timeout(within, feed.read_now()).await else {
            tracing::info!(target: "scuffed_stat_tracker", session = %session_id, "queue title: held frames not read in time, not kept for a restart");
            return;
        };
        let Some(value) = confident(&read) else {
            tracing::info!(target: "scuffed_stat_tracker", session = %session_id, "queue title: held frames had no confident title, not kept for a restart");
            return;
        };
        let held = HeldRead {
            session_id,
            value: value.to_string(),
            confidence: read.confidence,
            read_at: Utc::now(),
        };
        let path = dir.join(HELD_READ_FILE);
        match write_atomic(&path, &held) {
            Ok(()) => {
                tracing::info!(target: "scuffed_stat_tracker", session = %held.session_id, queue = %held.value, "queue title: held read kept for a restart");
            }
            Err(e) => {
                tracing::debug!(target: "scuffed_stat_tracker", error = %e, "queue title: held read not kept");
            }
        }
    }
}

/// The title kept for `session_id`, when it still belongs to a game that
/// started at `started`. `None` when there is nothing to use. A file that
/// is older than the game window, or that does not parse, is removed.
pub(super) fn recover(
    root: &Path,
    session_id: &str,
    started: DateTime<Utc>,
) -> Option<Field<String>> {
    let dir = data_dir(root)?;
    let path = dir.join(HELD_READ_FILE);
    let held = read_held(&path)?;
    let now = Utc::now();
    if too_old(held.read_at, now) {
        let _ = std::fs::remove_file(&path);
        tracing::info!(target: "scuffed_stat_tracker", session = %held.session_id, "queue title: held read was too old, dropped");
        return None;
    }
    if held.session_id != session_id || !frames_fit(Some(held.read_at), started) {
        return None;
    }
    let field = Field {
        value: Some(held.value),
        confidence: held.confidence,
        bbox: None,
    };
    let value = confident(&field)?.to_string();
    Some(Field {
        value: Some(value),
        confidence: field.confidence.clamp(0.0, 1.0),
        bbox: None,
    })
}

/// Remove the held read when it belongs to `session_id`. A read for another
/// session stays. A missing file is fine.
pub(super) fn clear_session(root: &Path, session_id: &str) {
    let Some(dir) = data_dir(root) else {
        return;
    };
    let path = dir.join(HELD_READ_FILE);
    let Some(held) = read_held(&path) else {
        return;
    };
    if held.session_id == session_id {
        let _ = std::fs::remove_file(&path);
    }
}

fn read_held(path: &Path) -> Option<HeldRead> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::debug!(target: "scuffed_stat_tracker", error = %e, "queue title: held read not read, ignored");
            return None;
        }
    };
    match serde_json::from_slice::<HeldRead>(&bytes) {
        Ok(held) => Some(held),
        Err(e) => {
            tracing::debug!(target: "scuffed_stat_tracker", error = %e, "queue title: held read unreadable, dropped");
            let _ = std::fs::remove_file(path);
            None
        }
    }
}

fn too_old(read_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now.signed_duration_since(read_at) > Duration::minutes(GAME_WINDOW_MINUTES)
}

fn write_atomic(path: &Path, held: &HeldRead) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(held)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}
