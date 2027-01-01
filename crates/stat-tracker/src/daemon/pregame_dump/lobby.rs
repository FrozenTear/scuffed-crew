//! A lobby that ended without a board: cancelled after its ban screen, say.
//! Its session stays open for the next game, and a next game with no map
//! vote and no ban screen (quick play) opens no folder of its own. The
//! bans and the queue title held for the lobby would be stored on that
//! game. So they are dropped when another match shows:
//!
//! * A loading screen that is not the lobby's own. The lobby's own follows
//!   its ban within seconds, so one that starts [`LOBBY_LOADING_GAP`] or
//!   more after it is another match's. The check runs from the ban on, so
//!   a slow load that started in time stays the lobby's, however long it is
//!   up. With no ban seen, the limit is [`PREGAME_GAME_GAP`].
//! * An accepted roster with no game folder open: the roster never shows
//!   in the middle of a match. A saver for the queue title reader alone
//!   looks for no roster.
//!
//! A hero select alone is no sign: it also shows between rounds and on a
//! hero swap. Nor is a loading screen after the game was closed: it may be
//! the player coming back to the same match. Once the game has a board its
//! frames are read, and nothing is held to drop.
//!
//! Not covered: a title kept for a restart ([`queue_held`]) when the lobby
//! is cancelled after the restart, since the new process holds no frames to
//! compare with. A child module of [`super`].

use super::*;

/// A loading screen that starts this long after the hero ban was last seen
/// is another match's. A cover may hide the last [`BAN_BACK`] of the ban,
/// and the results and the roster (about 20 s) come before the loading.
///
/// [`BAN_BACK`]: super::ban_results::BAN_BACK
pub(super) const LOBBY_LOADING_GAP: Duration = Duration::from_secs(75);

/// What tells the lobby's own loading screen from the next match's.
#[derive(Default)]
pub(super) struct LobbyWatch {
    /// The latest of the lobby's own screens that are no phase.
    own_at: Option<Instant>,
    /// When the game was last not running.
    closed_at: Option<Instant>,
}

impl<F: Clone> PregameTracker<F> {
    /// The last phase the lobby's loading screen is measured from, and the
    /// longest it may come after. `None` with no game folder, mid-match, or
    /// when the game closed since.
    fn lobby_from(&self) -> Option<(Instant, Duration)> {
        let g = self.game.as_ref().filter(|_| !self.match_running())?;
        let (from, gap) = match g.last_seen[PregamePhase::HeroBan.index()] {
            Some(ban) => (ban, LOBBY_LOADING_GAP),
            None => (g.last_event, PREGAME_GAME_GAP),
        };
        self.lobby
            .closed_at
            .is_none_or(|closed| closed < from)
            .then_some((from, gap))
    }

    /// Whether `seen` at `now` is another match's loading screen. A screen
    /// of the lobby itself is noted.
    fn another_loading(&mut self, now: Instant, seen: Seen) -> bool {
        if matches!(seen, Seen::Phase(_) | Seen::Other) {
            return false;
        }
        let Some((from, gap)) = self.lobby_from() else {
            return false;
        };
        let from = self.lobby.own_at.map_or(from, |own| own.max(from));
        if now.saturating_duration_since(from) < gap {
            self.lobby.own_at = Some(now);
            return false;
        }
        seen == Seen::Loading
    }

    /// The game is not running at `now`.
    pub(super) fn note_game_closed(&mut self, now: Instant) {
        self.lobby.closed_at = Some(now);
    }
}

impl PregameDump {
    /// `want`, plus the loading check while a reader holds the frames of a
    /// lobby that showed no board yet.
    pub(super) fn with_lobby_loading(&self, want: PregameWant) -> PregameWant {
        PregameWant {
            loading: want.loading
                || (self.holds_reader_frames() && self.tracker.lobby_from().is_some()),
            ..want
        }
    }

    /// End the lobby when `seen` is another match's loading screen.
    pub(super) fn end_lobby_at_loading(&mut self, now: Instant, seen: Seen) {
        if self.tracker.another_loading(now, seen) {
            self.end_lost_lobby("loading screen");
        }
    }

    /// End the lobby when this tick's `shots` stage a roster with no game
    /// folder open ([`PENDING_DIR`]).
    pub(super) fn end_lobby_at_roster(&mut self, shots: &ShotBatch) {
        let roster =
            |op: &PregameOp<_>| matches!(op, PregameOp::Stage(s) if s.folder == PENDING_DIR);
        if shots.iter().any(roster) {
            self.end_lost_lobby("roster");
        }
    }

    /// Drop what the readers hold: another match showed its `screen`. The
    /// title read kept for a restart goes too.
    fn end_lost_lobby(&mut self, screen: &str) {
        if !self.holds_reader_frames() {
            return;
        }
        let session = self.tracker.session.as_deref();
        tracing::info!(
            target: "scuffed_stat_tracker",
            screen,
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
