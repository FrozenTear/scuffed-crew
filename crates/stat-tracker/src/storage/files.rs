//! The on-disk files beside the store: the `live_snapshot.json` export the
//! GUI and report bundle read, and the `matches.jsonl` capture log older
//! versions wrote. Nothing reads or writes that log any more; only deletes
//! touch it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{MatchSession, PersonalMatch};

/// The daemon's live export of the full store, for readers (the GUI) that
/// can't open SurrealKV while the daemon has it locked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    /// All matches, newest first (mirrors `get_all_matches`).
    pub matches: Vec<PersonalMatch>,
    /// All sessions, most recently captured first (mirrors `get_all_sessions`).
    pub sessions: Vec<MatchSession>,
    /// Deleted games whose server delete (tombstone) has not synced yet
    /// (`get_pending_tombstones`). Absent in older snapshots.
    #[serde(default)]
    pub pending_deletes: Vec<String>,
}

pub(super) fn snapshot_path(data_dir: &Path) -> PathBuf {
    data_dir.join("live_snapshot.json")
}

/// Why [`read_snapshot`] did not return a game list.
#[derive(Debug)]
pub enum SnapshotReadError {
    /// `live_snapshot.json` has not been written. A first run, not a failure.
    Missing,
    /// The file is there but could not be read or parsed. The string is the
    /// error to log, including the parser's own message.
    Unreadable(String),
}

impl std::fmt::Display for SnapshotReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("live_snapshot.json is not written yet"),
            Self::Unreadable(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SnapshotReadError {}

/// Read the daemon's live snapshot.
///
/// A missing file is [`SnapshotReadError::Missing`] (first run). A file that
/// cannot be read or parsed is [`SnapshotReadError::Unreadable`]: the parse
/// error is kept, so a caller can tell a damaged list from an empty one.
pub fn read_snapshot(data_dir: &Path) -> Result<Snapshot, SnapshotReadError> {
    let path = snapshot_path(data_dir);
    let content = match std::fs::read(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(SnapshotReadError::Missing);
        }
        Err(error) => {
            return Err(SnapshotReadError::Unreadable(format!(
                "could not read live_snapshot.json: {error}"
            )));
        }
    };
    serde_json::from_slice(&content).map_err(|error| {
        SnapshotReadError::Unreadable(format!("could not parse live_snapshot.json: {error}"))
    })
}

fn match_log_path(data_dir: &Path) -> PathBuf {
    data_dir.join("matches.jsonl")
}

/// Drop a deleted game's lines from a `matches.jsonl` an older version left
/// (atomic tmp+rename), so the delete covers that file too. Works on bytes:
/// one damaged byte must not keep the game in the file. A line that does not
/// parse stays as it is.
pub(super) fn drop_game_from_match_log(data_dir: &Path, session_id: &str) {
    #[derive(Deserialize)]
    struct Line {
        #[serde(default)]
        session_id: String,
    }
    let path = match_log_path(data_dir);
    let content = match std::fs::read(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::warn!(session_id, %error, "deleted game not removed from matches.jsonl");
            return;
        }
    };
    let mut out = Vec::with_capacity(content.len());
    for line in content.split_inclusive(|&byte| byte == b'\n') {
        let text = String::from_utf8_lossy(line);
        if !serde_json::from_str::<Line>(&text).is_ok_and(|l| l.session_id == session_id) {
            out.extend_from_slice(line);
        }
    }
    if out.len() == content.len() {
        return;
    }
    let tmp = path.with_extension("jsonl.tmp");
    if let Err(error) = std::fs::write(&tmp, out).and_then(|()| std::fs::rename(&tmp, &path)) {
        tracing::warn!(session_id, %error, "deleted game not removed from matches.jsonl");
    }
}

/// Remove the live snapshot and an older version's capture log. Called by
/// every clear path — a stale snapshot would resurrect cleared data in the
/// GUI's locked-store view.
pub fn clear_match_log(data_dir: &Path) {
    for path in [match_log_path(data_dir), snapshot_path(data_dir)] {
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

pub fn force_clear_data_dir(data_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let db_path = data_dir.join("stats.surrealkv");
    if db_path.exists() {
        std::fs::remove_dir_all(&db_path)?;
    }
    clear_match_log(data_dir);
    super::clear_mouse_summaries(data_dir);
    super::clear_mouse_status(data_dir);
    super::remove_pre_timeline_backups(data_dir);
    super::maintain::forget_last_vacuum_size(data_dir);
    super::idle_vacuum::clear_vacuum_leftovers(data_dir);
    tracing::info!("force-cleared data directory");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_snapshot(dir: &Path, bytes: &[u8]) {
        std::fs::write(snapshot_path(dir), bytes).unwrap();
    }

    #[test]
    fn a_missing_game_list_is_not_a_read_error() {
        let dir = tempfile::tempdir().unwrap();
        let error = read_snapshot(dir.path()).unwrap_err();
        assert!(matches!(error, SnapshotReadError::Missing), "{error}");
    }

    #[test]
    fn a_truncated_game_list_keeps_the_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut body = String::from("{\"matches\":[");
        for i in 0..120 {
            if i > 0 {
                body.push(',');
            }
            body.push_str(&format!(
                r#"{{"session_id":"s{i}","note":"{}"}}"#,
                "x".repeat(30)
            ));
        }
        body.push_str("]}");
        assert!(
            body.len() > 4000,
            "fixture shorter than the reported truncation"
        );
        write_snapshot(dir.path(), &body.as_bytes()[..4000]);
        match read_snapshot(dir.path()).unwrap_err() {
            SnapshotReadError::Unreadable(message) => {
                assert!(
                    message.contains("could not parse live_snapshot.json"),
                    "parse error dropped: {message}"
                );
            }
            other => panic!("truncated file looked like {other}"),
        }
    }

    #[test]
    fn a_valid_game_list_reads() {
        let dir = tempfile::tempdir().unwrap();
        let snap = Snapshot {
            pending_deletes: vec!["gone".into()],
            ..Snapshot::default()
        };
        write_snapshot(dir.path(), &serde_json::to_vec(&snap).unwrap());
        let read = read_snapshot(dir.path()).expect("valid file");
        assert!(read.matches.is_empty());
        assert_eq!(read.pending_deletes, vec!["gone".to_string()]);
    }
}
