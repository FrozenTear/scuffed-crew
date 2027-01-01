//! The website link of the running tracker, kept in step with `[sync]` in
//! config.toml.
//!
//! The daemon reads its other settings once at start. The website URL and
//! token are different: after Sign out nothing may be sent, and a token
//! saved in the app should work without a restart. So the command tick looks
//! at config.toml and reads it again when the file changed
//! ([`follow_saved_sync`]).
//!
//! Everything in the daemon that talks to the site takes its client from
//! here: the uploads and the training crops through [`SyncLink::uploads`],
//! the reader pack job through [`SyncLink::client`].

use std::path::Path;
use std::sync::Mutex;

use crate::*;

/// Which config.toml this was: inode, size and time of the last write. The
/// app replaces the file on a save, so the inode changes too.
type FileStamp = (u64, u64, i64, i64);

pub(crate) struct SyncLink {
    now: Mutex<Link>,
    live_upload: bool,
}

struct Link {
    client: Option<sync::SyncClient>,
    /// The `[sync]` last read, also when its URL was refused.
    saved: Option<config::SyncConfig>,
    /// The file `saved` was read from. `None` before the first look.
    stamp: Option<FileStamp>,
}

/// What a look at config.toml came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkChange {
    Same,
    /// No usable website and token is saved any more.
    SignedOut,
    /// Another website or token.
    NewPair,
}

impl SyncLink {
    /// `client` is the one opened from `saved` at start. `live_upload` off
    /// keeps every game here and leaves the client to the reader packs.
    pub(crate) fn new(
        client: Option<sync::SyncClient>,
        saved: Option<config::SyncConfig>,
        live_upload: bool,
    ) -> Self {
        log_uploads_off(client.is_some(), live_upload);
        Self {
            now: Mutex::new(Link {
                client,
                saved,
                stamp: None,
            }),
            live_upload,
        }
    }

    /// No website, as for a member with no `[sync]`.
    #[cfg(test)]
    pub(crate) fn off() -> Self {
        Self::new(None, None, true)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Link> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The client while a website is linked, whatever `live_upload` says.
    pub(crate) fn client(&self) -> Option<sync::SyncClient> {
        self.lock().client.clone()
    }

    /// The client to upload with: `None` while signed out or while
    /// `live_upload` is off.
    pub(crate) fn uploads(&self) -> Option<sync::SyncClient> {
        upload_client(self.client(), self.live_upload)
    }

    /// The client for the upload at exit. It looks at config.toml first, so
    /// a Sign out just before the tracker stops counts.
    pub(crate) fn uploads_at_exit(&self) -> Option<sync::SyncClient> {
        if let Ok(path) = config::Config::config_path() {
            self.look(&path);
        }
        self.uploads()
    }

    /// Read `[sync]` again when the file at `path` changed. A file that is
    /// missing or does not parse changes nothing: it does not say that the
    /// member signed out.
    pub(crate) fn look(&self, path: &Path) -> LinkChange {
        let mut link = self.lock();
        let Some(stamp) = file_stamp(path) else {
            return LinkChange::Same;
        };
        if link.stamp == Some(stamp) {
            return LinkChange::Same;
        }
        let saved = match config::Config::read_at(path) {
            Ok(config) => config.with_env_overlay(path).sync,
            Err(e) => {
                tracing::debug!(target: "scuffed_stat_tracker", error = %e, "config.toml changed but could not be read; the website link stays as it is");
                return LinkChange::Same;
            }
        };
        link.stamp = Some(stamp);
        if saved == link.saved {
            return LinkChange::Same;
        }
        link.saved.clone_from(&saved);
        // A paused sync may have taken this pair already (`resume_sync_with`).
        if link.client.as_ref().map(sync::SyncClient::credentials) == saved {
            return LinkChange::Same;
        }
        // A new client, not new credentials in the old one: an upload that is
        // still running must not continue with the new token.
        link.client = open_sync_client(saved.as_ref());
        if link.client.is_some() {
            LinkChange::NewPair
        } else {
            LinkChange::SignedOut
        }
    }
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec()))
}

/// The command tick's look at config.toml. After Sign out nothing more is
/// uploaded, and another token is used at once: a running upload stops, and
/// what it did not finish stays queued. The waiting games then go up with the
/// new token.
pub(crate) fn follow_saved_sync(
    link: &SyncLink,
    config_path: &Path,
    sync_task: &mut Option<tokio::task::JoinHandle<()>>,
    backoff: &Arc<Mutex<sync::SyncBackoff>>,
    store: &storage::LocalStore,
    data_dir: &Path,
) {
    let change = link.look(config_path);
    if change == LinkChange::Same {
        return;
    }
    // The handle stays: the next upload waits until this one is gone.
    if let Some(task) = sync_task.as_ref() {
        task.abort();
    }
    let client = link.uploads();
    // The waits were the old token's. This is the clock a restart would have.
    *backoff.lock().unwrap_or_else(|e| e.into_inner()) = startup_backoff(client.as_ref(), data_dir);
    if change == LinkChange::SignedOut {
        tracing::info!(target: "scuffed_stat_tracker", "signed out in Settings: uploads stopped, games stay on this computer");
        return;
    }
    tracing::info!(target: "scuffed_stat_tracker", "the website URL or token changed in Settings: using the new one");
    if client.is_some() {
        schedule_store_sync(sync_task, backoff, store, client.as_ref(), data_dir, None);
    }
}
