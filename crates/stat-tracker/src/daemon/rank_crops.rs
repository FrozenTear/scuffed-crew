//! Background writes of the report kit's rank screen crops.
//!
//! The poll loop offers them on every tick that shows the rank screen. Each
//! file is synced to disk twice, so the write is not done on the loop.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use stat_tracker::report::kit::RankScreenPngs;
use tokio::task::JoinHandle;

use crate::ActiveGame;
use crate::daemon::{rank_crop_session, write_rank_crops};

struct Job {
    data_dir: PathBuf,
    session_id: String,
    pngs: RankScreenPngs,
}

#[derive(Default)]
struct Shared {
    jobs: Mutex<VecDeque<Job>>,
    /// Held for a whole write, so there is one at a time.
    writing: Mutex<()>,
}

/// Writes crops on the blocking pool in the order they were queued: a later
/// tick's crop replaces an earlier one, never the other way round.
#[derive(Default)]
pub(crate) struct RankCropWriter(Arc<Shared>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RankCropWriter {
    /// Queue one tick's crops for the open game. `None` when there is
    /// nothing to write. The handle is for tests.
    pub(crate) fn queue(
        &self,
        data_dir: &Path,
        game: Option<&ActiveGame>,
        pngs: Option<RankScreenPngs>,
    ) -> Option<JoinHandle<()>> {
        let pngs = pngs?;
        let session_id = rank_crop_session(game)?.to_string();
        lock(&self.0.jobs).push_back(Job {
            data_dir: data_dir.to_path_buf(),
            session_id,
            pngs,
        });
        let shared = Arc::clone(&self.0);
        Some(tokio::task::spawn_blocking(move || {
            let _writing = lock(&shared.writing);
            // Whichever task gets here first takes the oldest crops.
            let job = lock(&shared.jobs).pop_front();
            if let Some(job) = job {
                write_rank_crops(&job.data_dir, &job.session_id, &job.pngs);
            }
        }))
    }
}

#[cfg(test)]
#[path = "tests_rank_crops.rs"]
mod tests;
