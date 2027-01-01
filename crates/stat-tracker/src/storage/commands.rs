//! The GUI to daemon command queue: [`StoreCommand`] files in
//! `<data_dir>/commands/`, and [`LocalStore::apply_command`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::LocalStore;
use super::rules::MatchEdit;

/// A store mutation requested by the GUI. SurrealKV is single-process, so
/// while the daemon holds the store the GUI can't write — it queues commands
/// as JSON files in `<data_dir>/commands/`, which the daemon applies within a
/// few seconds (and then refreshes the live snapshot). When no daemon runs,
/// the GUI applies commands directly.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StoreCommand {
    /// Manually set a session's outcome ("victory"/"defeat"/"draw"/"unknown"),
    /// back-filled onto all its snapshots and re-queued for sync.
    SetOutcome { session_id: String, outcome: String },
    /// Remove a session and all its snapshots.
    DeleteSession { session_id: String },
    /// Apply a manual stat correction to a game (see [`MatchEdit`]). The
    /// corrected values overlay the immutable OCR reads and re-queue the game
    /// for sync.
    EditMatch { session_id: String, edit: MatchEdit },
    /// Confirm or dismiss a derived hero segment of a game (HS-1), keyed by
    /// segment index. `action` is [`SEGMENT_CONFIRM`], [`SEGMENT_DISMISS`],
    /// or [`SEGMENT_CLEAR`] to undo either (any other action also clears).
    /// Persists the decision and re-derives the hero timeline.
    ///
    /// [`SEGMENT_CONFIRM`]: super::SEGMENT_CONFIRM
    /// [`SEGMENT_DISMISS`]: super::SEGMENT_DISMISS
    /// [`SEGMENT_CLEAR`]: super::SEGMENT_CLEAR
    // The app's hero timeline queues this from its Confirm, Dismiss and
    // Undo buttons; a `resolve_segment` file dropped into
    // <data_dir>/commands/ is applied the same way.
    ResolveSegment {
        session_id: String,
        segment: u32,
        action: String,
    },
    /// Clear a quarantined upload error and queue the session again.
    RetryUpload { session_id: String },
    /// Clear every quarantined upload and queue those sessions again.
    RetryRejectedUploads,
}

impl StoreCommand {
    /// The one game this command changes, or `None` when it is not about one.
    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::SetOutcome { session_id, .. }
            | Self::DeleteSession { session_id }
            | Self::EditMatch { session_id, .. }
            | Self::ResolveSegment { session_id, .. }
            | Self::RetryUpload { session_id } => Some(session_id),
            Self::RetryRejectedUploads => None,
        }
    }
}

impl LocalStore {
    /// Apply a queued store command (see [`StoreCommand`]). An error means
    /// nothing of it was stored.
    pub async fn apply_command(
        &self,
        cmd: &StoreCommand,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        match cmd {
            StoreCommand::SetOutcome {
                session_id,
                outcome,
            } => {
                let _rev = self.rev_guard_session(session_id);
                // The raw outcome makes the row eligible for the next sync.
                // The overlay marks it edited so the upload carries edited=true.
                self.set_member_outcome(session_id, outcome).await
            }
            StoreCommand::DeleteSession { session_id } => {
                let _rev = self.rev_guard_session(session_id);
                self.delete_session(session_id).await
            }
            StoreCommand::EditMatch { session_id, edit } => {
                let _rev = self.rev_guard_session(session_id);
                self.edit_match(session_id, edit).await
            }
            StoreCommand::ResolveSegment {
                session_id,
                segment,
                action,
            } => {
                let _rev = self.rev_guard_session(session_id);
                self.resolve_hero_segment(session_id, *segment, action)
                    .await
            }
            StoreCommand::RetryUpload { session_id } => {
                let _rev = self.rev_guard_session(session_id);
                self.clear_upload_reject(session_id).await
            }
            // The inner writer names the sessions it touches.
            StoreCommand::RetryRejectedUploads => {
                let _rev = self.rev_guard_dispatch();
                self.clear_rejected_uploads().await
            }
        }
    }
}

/// Reads of a command file that may fail before this process skips it.
pub(super) const READ_TRIES: u32 = 5;

/// A command file this process could not read.
#[derive(Default)]
struct Unread {
    /// Failed reads, [`READ_TRIES`] for a file that is skipped.
    failed: u32,
    /// The game it is about, when the file still says so.
    game: Option<String>,
}

/// The unread files. Memory only: a restart, or another version, tries each
/// file again.
static UNREAD: std::sync::Mutex<BTreeMap<PathBuf, Unread>> = std::sync::Mutex::new(BTreeMap::new());

fn unread() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Unread>> {
    UNREAD.lock().unwrap_or_else(|e| e.into_inner())
}

fn commands_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("commands")
}

/// Queue a command for the daemon to apply (atomic via tmp+rename).
pub fn queue_command(
    data_dir: &Path,
    cmd: &StoreCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = commands_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    crate::fs_mode::tighten_private_dir(data_dir);
    crate::fs_mode::tighten_private_dir(&dir);
    let name = format!(
        "cmd_{}_{}.json",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
        std::process::id()
    );
    let tmp = dir.join(format!("{name}.tmp"));
    let dest = dir.join(&name);
    std::fs::write(&tmp, serde_json::to_vec(cmd)?)?;
    crate::fs_mode::tighten_private_file(&tmp);
    std::fs::rename(&tmp, &dest)?;
    crate::fs_mode::tighten_private_file(&dest);
    Ok(())
}

/// First phase of the command queue: list queued commands with their backing
/// files, oldest first, WITHOUT removing them. The caller applies each command
/// and then calls [`remove_command_file`] — two-phase, so a crash between read
/// and apply retries the command instead of silently losing a manual edit.
///
/// A file that cannot be read or parsed is never removed: it holds an edit.
/// After a read error the commands behind it wait too, as they may change the
/// same game, and the file is tried again up to [`READ_TRIES`] times. A file
/// that does not parse (a command of a later version) is skipped at once.
/// Either way the next start looks at it again, unless a newer command of the
/// same game was done by then ([`remove_command_file`]).
pub fn read_commands(data_dir: &Path) -> Vec<(PathBuf, StoreCommand)> {
    let Ok(entries) = std::fs::read_dir(commands_dir(data_dir)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    let mut unread = unread();
    let mut cmds = Vec::new();
    for f in files {
        let failed = unread.get(&f).map_or(0, |u| u.failed);
        if failed >= READ_TRIES {
            continue;
        }
        let bytes = match std::fs::read(&f) {
            Ok(bytes) => bytes,
            // Removed since the listing: the queue was cleared.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                let gives_up = failed + 1 >= READ_TRIES;
                if failed == 0 || gives_up {
                    tracing::warn!(
                        file = %f.display(),
                        error = %e,
                        gives_up,
                        "could not read a queued command; its file is kept"
                    );
                }
                unread.entry(f).or_default().failed = failed + 1;
                if gives_up {
                    continue;
                }
                break;
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(cmd) => {
                unread.remove(&f);
                cmds.push((f, cmd));
            }
            Err(e) => {
                tracing::warn!(
                    file = %f.display(),
                    error = %e,
                    "this version does not know a queued command; skipped, its file is kept"
                );
                let game = serde_json::from_slice::<serde_json::Value>(&bytes)
                    .ok()
                    .and_then(|c| Some(c.get("session_id")?.as_str()?.to_string()));
                let failed = READ_TRIES;
                unread.insert(f, Unread { failed, game });
            }
        }
    }
    cmds
}

/// Forget the failed reads of the files in `data_dir`, as a restart does.
#[cfg(test)]
pub(super) fn forget_read_failures(data_dir: &Path) {
    unread().retain(|file, _| !file.starts_with(data_dir));
}

/// Second phase of the command queue: drop a command file once its command is
/// done with.
///
/// An older file of the same game that [`read_commands`] skipped leaves the
/// queue first, under the name `<file>.skipped`. Applied at a later start, it
/// would put the member's older choice over this one. A skipped file that
/// does not say its game may be about this one.
pub fn remove_command_file(path: &Path, cmd: &StoreCommand) {
    if let Some(game) = cmd.session_id() {
        unread().retain(|file, skipped| {
            let older = file.parent() == path.parent()
                && file.as_path() < path
                && skipped.failed >= READ_TRIES
                && skipped.game.as_deref().is_none_or(|g| g == game);
            if older {
                set_aside(file);
            }
            !older
        });
    }
    let _ = std::fs::remove_file(path);
}

fn set_aside(file: &Path) {
    let mut name = file.as_os_str().to_owned();
    name.push(".skipped");
    match std::fs::rename(file, &name) {
        Ok(()) => tracing::warn!(
            file = %Path::new(&name).display(),
            "a skipped command is older than one just done for the same game; set aside, its file is kept"
        ),
        Err(e) => tracing::warn!(
            file = %file.display(),
            error = %e,
            "could not set a skipped command aside; the next start may apply it"
        ),
    }
}
