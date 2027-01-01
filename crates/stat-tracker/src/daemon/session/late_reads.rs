//! What was read for an open game that has no stored row yet
//! ([`LateReads`]). The store puts a rank change and the bans on a game's
//! rows, so with no row they would be lost: a game whose boards all had an
//! unread stat stores its first row only when it closes. They are kept with
//! the open game (and in `active_game.json`) until a row exists.

use crate::*;
use daemon::pregame_dump::{BansRead, PregameDump};
use daemon::rank::RankFeed;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct LateReads {
    /// The rank change. The first one stays, as in the store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rank: Option<stat_tracker::model::RankUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bans: Option<BansRead>,
}

impl LateReads {
    /// Put the reads on the rows of `session_id`. A game with no row, or
    /// with its own reads stored, is left as it is. `true` when rows
    /// changed. A failed write is logged, and the next stored capture or the
    /// close tries again.
    pub(crate) async fn store(&self, store: &storage::LocalStore, session_id: &str) -> bool {
        let mut changed = false;
        if let Some(rank) = &self.rank {
            match store.attach_rank_update(session_id, rank).await {
                Ok(stored) => changed |= stored,
                Err(e) => {
                    tracing::warn!(target: "scuffed_stat_tracker", error = %e, session_id, "rank update kept for the open game not stored");
                }
            }
        }
        if let Some(bans) = &self.bans {
            changed |= bans.store(store, session_id).await;
        }
        if changed {
            tracing::info!(target: "scuffed_stat_tracker", session_id, "stored the rank change or bans kept until the game had a row");
        }
        changed
    }
}

/// Keep the rank update the store had no row for with the open game.
pub(crate) fn keep_unstored_rank(
    feed: &mut RankFeed,
    st: &mut SessionState,
    data_dir: &std::path::Path,
) {
    let Some((session_id, rank)) = feed.take_refused() else {
        return;
    };
    if let Some(g) = st.active_game.as_mut()
        && g.session_id == session_id
        && !g.session_created
        && g.late.rank.is_none()
    {
        tracing::info!(target: "scuffed_stat_tracker", session_id, "rank update kept with the open game until it has a stored row");
        g.late.rank = Some(rank);
        persist_active_game(data_dir, Some(g));
    }
}

/// Read the bans and picks for an open game whose own first board was read
/// but not stored, once, and keep them with it. The held pre-game frames are
/// dropped when the next game's screens come, so this does not wait for the
/// close.
///
/// A board taken over from the game before is no reason to read: the game
/// can have opened seconds ago, and its ban screens are still to come.
pub(crate) async fn keep_unstored_bans(
    dump: Option<&mut PregameDump>,
    st: &mut SessionState,
    data_dir: &std::path::Path,
) {
    let Some(g) = st.active_game.as_mut() else {
        return;
    };
    if g.session_created || g.late.bans.is_some() {
        return;
    }
    // The row this game will store: its time is the game's first record.
    let Some(started) = g.best_guess.as_ref().map(|row| row.played_at.into()) else {
        return;
    };
    g.late.bans = match dump {
        Some(dump) => dump.read_bans_picks_at(&g.session_id, started).await,
        // No saver runs: the reader is off.
        None => Some(BansRead::reader_off()),
    };
    if g.late.bans.is_some() {
        persist_active_game(data_dir, Some(g));
    }
}

#[cfg(test)]
#[path = "tests_late_reads.rs"]
mod tests;
