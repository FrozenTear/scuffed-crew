//! The saver's tie to the bans and picks reader: the read when a game is
//! first recorded.

use super::trail::{self, ReaderResult};
use super::*;
use stat_tracker::model::BansPicksStatus;

/// What one game's bans and picks read gave: why they are as they are, and
/// the result when there is one.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BansRead {
    pub(crate) status: BansPicksStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) stored: Option<String>,
}

impl BansRead {
    pub(crate) fn reader_off() -> Self {
        Self::only(BansPicksStatus::ReaderOff)
    }

    fn only(status: BansPicksStatus) -> Self {
        Self {
            status,
            stored: None,
        }
    }

    /// Put the read on the game's rows. `true` when rows changed. A failure
    /// is logged: the game is recorded either way.
    pub(crate) async fn store(&self, store: &crate::storage::LocalStore, session_id: &str) -> bool {
        let mut changed = false;
        match store
            .attach_bans_picks_status(session_id, &self.status)
            .await
        {
            Ok(stored) => changed |= stored,
            Err(e) => {
                tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: status not stored");
            }
        }
        if let Some(json) = &self.stored {
            match store.attach_bans_picks(session_id, json).await {
                Ok(stored) => changed |= stored,
                Err(e) => {
                    tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: result not stored");
                }
            }
        }
        changed
    }
}

/// Where a game's first record time comes from.
enum GameStart<'a> {
    /// Its first stored row.
    Stored(&'a crate::storage::LocalStore),
    /// A board of a game with no stored row yet.
    At(chrono::DateTime<chrono::Utc>),
}

/// Why a game has no bans and picks when none of its pre-game screens were
/// held for the reader.
const NO_SCREENS_WHY: &str = "no pre-game screens were seen for this game";

impl PregameDump {
    /// Log the pre-game summary for `session_id`, once per game
    /// ([`trail::PregameTrail::finish`]), and append it to the local
    /// summary file. A failed write is a warn line only.
    fn summarize(&mut self, session_id: &str, reader: &ReaderResult) {
        if let Some(summary) = self.trail.finish(session_id, reader) {
            trail::log_summary(session_id, &summary);
            if let Some(file) = self.summary_log.as_deref() {
                trail::write_summary(file, session_id, &summary);
            }
        }
    }

    /// A game was just recorded as `session_id` (its first or a later
    /// capture): when the frames held for the reader are this game's, read
    /// them, put the result on the game and publish the status sentence.
    /// Nothing here can fail the capture: an error is logged and the game
    /// keeps an empty result.
    pub(crate) async fn attach_bans_picks(
        &mut self,
        store: &crate::storage::LocalStore,
        session_id: &str,
    ) {
        if let Some(read) = self
            .read_bans_picks(session_id, GameStart::Stored(store))
            .await
        {
            read.store(store, session_id).await;
        }
    }

    /// [`Self::attach_bans_picks`] for an open game with no stored row yet
    /// (its first board was at `started`): the caller keeps the read.
    pub(crate) async fn read_bans_picks_at(
        &mut self,
        session_id: &str,
        started: chrono::DateTime<chrono::Utc>,
    ) -> Option<BansRead> {
        self.read_bans_picks(session_id, GameStart::At(started))
            .await
    }

    /// The game's read, once per game. `None` when there is nothing (more)
    /// to put on it.
    async fn read_bans_picks(
        &mut self,
        session_id: &str,
        start: GameStart<'_>,
    ) -> Option<BansRead> {
        let Some(feed) = self.bans.as_mut() else {
            // A saver for the queue title reader alone writes no pre-game
            // summary, as no saver did before it.
            if !self.queue_only {
                self.summarize(session_id, &ReaderResult::Off);
            }
            return Some(BansRead::reader_off());
        };
        // A later capture of a game already read has nothing more to say.
        if feed.was_read_for(session_id) {
            return None;
        }
        if !feed.has_frames() {
            feed.publish_not_read(NO_SCREENS_WHY);
            // Told once per game: a later capture of it returns above.
            feed.mark_read_for(session_id);
            self.summarize(
                session_id,
                &ReaderResult::NoFrames("no pre-game frames held for the reader"),
            );
            return Some(BansRead::only(BansPicksStatus::NoFrames));
        }
        let started = match start {
            GameStart::At(at) => Ok(Some(at)),
            GameStart::Stored(store) => store.session_started(session_id).await,
        };
        let started = match started {
            Ok(Some(at)) => at,
            Ok(None) => {
                tracing::info!(target: "scuffed_stat_tracker", session = session_id, "bans and picks: no game start stored, frames not read");
                self.summarize(
                    session_id,
                    &ReaderResult::NoFrames("no game start stored, frames not read"),
                );
                return None;
            }
            Err(e) => {
                tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: game start not read, nothing attached");
                self.summarize(
                    session_id,
                    &ReaderResult::NoFrames("game start could not be read, frames not read"),
                );
                return None;
            }
        };
        if !feed.fits(started) {
            feed.publish_not_read(NO_SCREENS_WHY);
            // Told once per game, as above. The held frames stay for the
            // game they belong to.
            feed.mark_read_for(session_id);
            self.summarize(
                session_id,
                &ReaderResult::NoFrames(
                    "the frames held are not this game's (game start does not fit)",
                ),
            );
            return Some(BansRead::only(BansPicksStatus::NoFrames));
        }
        let outcome = feed.read_now().await;
        feed.mark_read_for(session_id);
        tracing::info!(target: "scuffed_stat_tracker", session = session_id, status = ?outcome.status, "bans and picks: frames read");
        self.summarize(session_id, &ReaderResult::Status(outcome.status.clone()));
        if outcome.stored.is_none() {
            tracing::info!(target: "scuffed_stat_tracker", notice = %outcome.notice, "bans and picks not read, the game is recorded without them");
        }
        Some(BansRead {
            status: outcome.status,
            stored: outcome.stored,
        })
    }
}
