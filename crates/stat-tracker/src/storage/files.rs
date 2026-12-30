//! The on-disk files beside the store: the append-only `matches.jsonl` log
//! (a record nothing in the app reads) and the `live_snapshot.json` export
//! the GUI and report bundle read.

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

/// Rewrite `matches.jsonl` rows of one session (atomic tmp+rename): apply
/// `update` to each, or drop them entirely when `update` is `None`. The log is
/// append-only at capture time; this keeps corrections and deletes in step
/// (A5). Nothing in the app reads the log, and every call reads, parses and
/// rewrites the whole file, so call it only for rare corrections, never per
/// capture. Unparseable lines (schema drift) are preserved verbatim.
pub(super) fn rewrite_match_log_session(
    data_dir: &Path,
    session_id: &str,
    update: Option<&dyn Fn(&mut PersonalMatch)>,
) {
    let path = match_log_path(data_dir);
    let Ok(content) = std::fs::read_to_string(&path) else {
        return;
    };
    let mut out = String::with_capacity(content.len());
    let mut changed = false;
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<PersonalMatch>(line) {
            Ok(mut m) if m.session_id == session_id => {
                changed = true;
                if let Some(f) = update {
                    f(&mut m);
                    match serde_json::to_string(&m) {
                        Ok(json) => {
                            out.push_str(&json);
                            out.push('\n');
                        }
                        Err(_) => {
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                }
                // update == None → session deleted, drop the line
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    if !changed {
        return;
    }
    let tmp = path.with_extension("jsonl.tmp");
    if std::fs::write(&tmp, out).is_err() || std::fs::rename(&tmp, &path).is_err() {
        tracing::debug!(session_id, "failed to rewrite match log");
    }
}

pub fn append_match_log(data_dir: &Path, m: &PersonalMatch) {
    use std::io::Write;
    let path = match_log_path(data_dir);
    let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    else {
        return;
    };
    if let Ok(json) = serde_json::to_string(m) {
        let _ = writeln!(f, "{json}");
    }
}

/// Remove the on-disk exports (append-only log + live snapshot). Called by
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

pub fn read_match_log(data_dir: &Path) -> Vec<PersonalMatch> {
    let path = match_log_path(data_dir);
    let Ok(content) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut matches: Vec<PersonalMatch> = content
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    matches.sort_by(|a, b| {
        let da: chrono::DateTime<chrono::Utc> = b.played_at.into();
        let db_time: chrono::DateTime<chrono::Utc> = a.played_at.into();
        da.cmp(&db_time)
    });
    matches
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
