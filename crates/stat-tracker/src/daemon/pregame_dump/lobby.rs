//! A lobby that ended without a board: cancelled after its ban screen, say.
//! Its session stays open for the next game, and a next game with no map
//! vote and no ban screen (quick play) opens no folder of its own. The
//! bans and the queue title held for the lobby would be stored on that
//! game. So they are dropped when another match shows: its loading screen,
//! or its hero select.
//!
//! Only more than [`PREGAME_GAME_GAP`] after the lobby's last screen: a
//! lobby's own loading screen and hero select follow within seconds. A
//! hero select counts only when the lobby never showed one after its ban,
//! since the select also shows between rounds and on a hero swap. Once the
//! game has a board its frames are read, and nothing is held to drop. A
//! child module of [`super`].

use super::*;

impl<F: Clone> PregameTracker<F> {
    /// The last game folder's pre-game is over ([`PREGAME_GAME_GAP`]) and
    /// no board was read since.
    fn lobby_quiet(&self, now: Instant) -> bool {
        self.game.is_some() && self.game_open(now).is_none() && !self.match_running()
    }

    /// Whether `seen` at `now` is another match than the last game folder's.
    fn another_match(&self, now: Instant, seen: Seen) -> bool {
        let Some(g) = self.game.as_ref().filter(|_| self.lobby_quiet(now)) else {
            return false;
        };
        match seen {
            Seen::Loading => true,
            // `roster_closed`: a hero select showed, and no ban after it.
            Seen::Phase(PregamePhase::HeroSelect) => !g.roster_closed,
            _ => false,
        }
    }
}

impl PregameDump {
    /// `want`, plus the loading check while a reader holds the frames of a
    /// lobby that went quiet.
    pub(super) fn with_lobby_loading(&self, now: Instant, want: PregameWant) -> PregameWant {
        PregameWant {
            loading: want.loading || (self.tracker.lobby_quiet(now) && self.holds_reader_frames()),
            ..want
        }
    }

    /// Drop what the readers hold when `seen` shows that their lobby ended
    /// without a board, with the title read kept for a restart.
    pub(super) fn end_lost_lobby(&mut self, now: Instant, seen: Seen) {
        if !self.tracker.another_match(now, seen) || !self.holds_reader_frames() {
            return;
        }
        let session = self.tracker.session.as_deref();
        tracing::info!(
            target: "scuffed_stat_tracker",
            screen = ?seen,
            session = session.unwrap_or("none"),
            "pre-game frames dropped: another match started and their lobby never showed a board"
        );
        if let Some(bans) = self.bans.as_mut() {
            bans.drop_frames();
        }
        if let Some(queue) = self.queue.as_mut() {
            queue.drop_frames();
            if let Some(session) = session {
                queue_held::clear_session(&self.root, session);
            }
        }
        self.trail.new_game();
    }
}

#[cfg(test)]
#[path = "tests_lobby.rs"]
mod tests;
