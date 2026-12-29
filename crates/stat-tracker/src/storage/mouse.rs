//! Local-only per-match mouse summaries, keyed by session id.
//!
//! Raw samples never land here. Upload, export, live_snapshot.json and
//! report bundles do not read this folder.

use std::path::{Path, PathBuf};

use serde::{Serialize, de::DeserializeOwned};

/// Folder under the data dir. One JSON file per recorded game.
pub const SUMMARIES_DIR: &str = "mouse-summaries";
/// Daemon status for Settings and the Games readout. No samples.
pub const STATUS_FILE: &str = "mouse_status.json";

/// What Settings and the Games page show about mouse capture.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MouseStatus {
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl MouseStatus {
    pub fn off() -> Self {
        Self {
            state: "off".into(),
            device: None,
            message: None,
        }
    }
}

fn summaries_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(SUMMARIES_DIR)
}

fn summary_path(data_dir: &Path, session_id: &str) -> PathBuf {
    summaries_dir(data_dir).join(format!("{session_id}.json"))
}

fn safe_session_id(session_id: &str) -> bool {
    !session_id.is_empty()
        && session_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Write one match summary. Overwrites the same session id.
pub fn save_mouse_summary<T: Serialize>(
    data_dir: &Path,
    session_id: &str,
    summary: &T,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !safe_session_id(session_id) {
        return Err("refused: mouse summary session id is empty or unsafe".into());
    }
    let dir = summaries_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    crate::fs_mode::tighten_private_dir(&dir);
    let path = summary_path(data_dir, session_id);
    let bytes = serde_json::to_vec_pretty(summary)?;
    std::fs::write(&path, bytes)?;
    crate::fs_mode::tighten_private_file(&path);
    Ok(())
}

/// Load the summary for one session, if it exists.
pub fn load_mouse_summary<T: DeserializeOwned>(data_dir: &Path, session_id: &str) -> Option<T> {
    if !safe_session_id(session_id) {
        return None;
    }
    let bytes = std::fs::read(summary_path(data_dir, session_id)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Drop the summary for one deleted session.
pub fn delete_mouse_summary(data_dir: &Path, session_id: &str) {
    if !safe_session_id(session_id) {
        return;
    }
    let _ = std::fs::remove_file(summary_path(data_dir, session_id));
}

/// Drop every stored mouse summary.
pub fn clear_mouse_summaries(data_dir: &Path) {
    let dir = summaries_dir(data_dir);
    if dir.is_dir() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub fn save_mouse_status(data_dir: &Path, status: &MouseStatus) {
    let path = data_dir.join(STATUS_FILE);
    if let Ok(bytes) = serde_json::to_vec_pretty(status) {
        let _ = std::fs::write(&path, bytes);
        crate::fs_mode::tighten_private_file(&path);
    }
}

pub fn load_mouse_status(data_dir: &Path) -> Option<MouseStatus> {
    let bytes = std::fs::read(data_dir.join(STATUS_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn clear_mouse_status(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join(STATUS_FILE));
}
