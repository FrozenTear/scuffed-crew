//! The saver's tie to the bans and picks reader: the read when a game is
//! first recorded.

use super::trail::{self, ReaderResult};
use super::*;
use crate::daemon::bans_picks::BansPicksFeed;
use stat_tracker::model::BansPicksStatus;

/// Put `status` on the game. A failure is logged: the game is recorded
/// either way.
async fn record_status(
    store: &crate::storage::LocalStore,
    session_id: &str,
    status: BansPicksStatus,
) {
    if let Err(e) = store.attach_bans_picks_status(session_id, &status).await {
        tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: status not stored");
    }
}

/// Why a game has no bans and picks when none of its pre-game screens were
/// held for the reader.
const NO_SCREENS_WHY: &str = "no pre-game screens were seen for this game";

/// The held frames are of a game other than `session_id` that closed with
/// no bans and picks status, so it was never read: a lobby that ended
/// without a board. Not when that game was decided already (then its next
/// game's start screen came late, and they are that game's).
async fn held_for_unrecorded_game(
    feed: &BansPicksFeed,
    store: &crate::storage::LocalStore,
    session_id: &str,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let Some(other) = feed
        .held_for()
        .filter(|other| *other != session_id && !feed.was_read_for(other))
    else {
        return Ok(false);
    };
    Ok(matches!(
        store.session_bans_picks(other).await?,
        (None, None)
    ))
}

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
        let Some(feed) = self.bans.as_mut() else {
            record_status(store, session_id, BansPicksStatus::ReaderOff).await;
            // A saver for the queue title reader alone writes no pre-game
            // summary, as no saver did before it.
            if !self.queue_only {
                self.summarize(session_id, &ReaderResult::Off);
            }
            return;
        };
        // A later capture of a game already read has nothing more to say.
        if feed.was_read_for(session_id) {
            return;
        }
        // Nor has one that was read before a restart.
        match store.session_bans_picks(session_id).await {
            Ok((None, _)) => {}
            Ok((Some(_), _)) => {
                feed.mark_read_for(session_id);
                tracing::info!(target: "scuffed_stat_tracker", session = session_id, "bans and picks: the game has them already, not read again");
                return;
            }
            Err(e) => {
                tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: stored result not read, the game is read on its next capture");
                return;
            }
        }
        if !feed.has_frames() {
            feed.publish_not_read(NO_SCREENS_WHY);
            // Told once per game: a later capture of it returns above.
            feed.mark_read_for(session_id);
            record_status(store, session_id, BansPicksStatus::NoFrames).await;
            self.summarize(
                session_id,
                &ReaderResult::NoFrames("no pre-game frames held for the reader"),
            );
            return;
        }
        let started = match store.session_started(session_id).await {
            Ok(Some(at)) => at,
            Ok(None) => {
                tracing::info!(target: "scuffed_stat_tracker", session = session_id, "bans and picks: no game start stored, frames not read");
                self.summarize(
                    session_id,
                    &ReaderResult::NoFrames("no game start stored, frames not read"),
                );
                return;
            }
            Err(e) => {
                tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: game start not read, nothing attached");
                self.summarize(
                    session_id,
                    &ReaderResult::NoFrames("game start could not be read, frames not read"),
                );
                return;
            }
        };
        let not_its = if !feed.fits(started) {
            Some("the frames held are not this game's (game start does not fit)")
        } else {
            match held_for_unrecorded_game(feed, store, session_id).await {
                Ok(false) => None,
                Ok(true) => {
                    feed.drop_frames();
                    Some("the frames held are another game's that was never recorded")
                }
                Err(e) => {
                    tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: the held frames' game not looked up, the game is read on its next capture");
                    return;
                }
            }
        };
        if let Some(why) = not_its {
            feed.publish_not_read(NO_SCREENS_WHY);
            // Told once per game, as above. Frames that do not fit stay for
            // the game they belong to.
            feed.mark_read_for(session_id);
            record_status(store, session_id, BansPicksStatus::NoFrames).await;
            self.summarize(session_id, &ReaderResult::NoFrames(why));
            return;
        }
        let outcome = feed.read_now().await;
        feed.mark_read_for(session_id);
        tracing::info!(target: "scuffed_stat_tracker", session = session_id, status = ?outcome.status, "bans and picks: frames read");
        record_status(store, session_id, outcome.status.clone()).await;
        self.summarize(session_id, &ReaderResult::Status(outcome.status.clone()));
        let Some(json) = outcome.stored else {
            tracing::info!(target: "scuffed_stat_tracker", notice = %outcome.notice, "bans and picks not read, the game is recorded without them");
            return;
        };
        if let Err(e) = store.attach_bans_picks(session_id, &json).await {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, "bans and picks: result not stored");
        }
    }
}

#[cfg(test)]
#[path = "tests_bans_held.rs"]
mod tests;
