//! The end of the map vote for the pre-game saves. The vote screen has two
//! titles ([`detect::match_start`]): VOTE FOR A MAP while the vote counts,
//! and SELECTING MAP once it closed and the map is drawn. Both read as the
//! map vote phase, so the saver reads the second one again on each vote
//! frame it keeps ([`vote_read`]: the words-v1 `selecting_map` mask, loaded
//! only with `reader = "new"`) to tell a result frame from a counting one.
//!
//! Three rules, for a game whose vote frames were read:
//!
//! * A result frame ends the count: vote frames after it that are not a
//!   result (a misread of the same screen) are not kept, so
//!   `mapvote_last.png` is the latest result frame, never a counting frame
//!   after it.
//! * A result frame back after a long cover (the Settings menu over the
//!   title, say) in a game with nothing after its vote, within
//!   [`VOTE_RESULT_BACK`] of the vote's last frame, ends that vote. It
//!   opens no new game folder, as a counting frame back that late does (a
//!   requeue's vote).
//! * A vote whose result was never read when the game moves on (the next
//!   screen read, another game folder opened, or the folder closed) is
//!   marked: [`MAPVOTE_INCOMPLETE_NAME`] is written into its game folder,
//!   so `mapvote_last.png`, if any, is known to be from before the end.
//!
//! What is never done: nothing is deleted, the marker goes only into a
//! folder that is already on disk, and a tracker stopped before the game
//! moves on writes no marker. The record is kept with the open game across
//! a restart ([`resume`]), so a restored game's vote is settled as with no
//! restart; a game not restored is never marked. With no `selecting_map`
//! mask (ocr-v1, a version 1 words pack) nothing is read, and the saves
//! are as before. A child module of [`super`].

use super::*;
use stat_tracker::shadow::result::phrase::PhraseRead;

/// The marker a game folder gets when its map vote's end was not seen.
pub(crate) const MAPVOTE_INCOMPLETE_NAME: &str = "mapvote_incomplete.txt";

/// What [`MAPVOTE_INCOMPLETE_NAME`] says.
pub(crate) const MAPVOTE_INCOMPLETE_TEXT: &str = "map vote incomplete: no frame showing its result (SELECTING MAP) was read before the game moved on; mapvote_last.png, if any, is from before the end\n";

/// A result frame at most this long after the vote's last frame, in a game
/// with nothing after its vote, is that vote's end, not a requeue's vote.
/// The whole vote, counting plus the draw, is well under this.
pub(crate) const VOTE_RESULT_BACK: Duration = Duration::from_secs(45);

/// The map vote's state on one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum VoteRead {
    /// Not a vote frame, or no `selecting_map` mask to tell.
    #[default]
    Unread,
    /// The vote is still counting: SELECTING MAP is not sure.
    Open,
    /// The vote closed: SELECTING MAP is sure.
    Result,
}

/// The vote's state on a frame that saw `seen`, from `read` (the words-v1
/// SELECTING MAP read), which runs on vote frames only. Only a sure read
/// is the result; no mask (`None`) is no read at all.
pub(crate) fn vote_read(seen: Seen, read: impl FnOnce() -> Option<PhraseRead>) -> VoteRead {
    if seen != Seen::Phase(PregamePhase::MapVote) {
        return VoteRead::Unread;
    }
    match read() {
        None => VoteRead::Unread,
        Some(r) if r.is_signal() => VoteRead::Result,
        Some(_) => VoteRead::Open,
    }
}

/// One game's vote, from its first kept vote frame until the game moves on.
#[derive(Debug)]
struct VoteEnd {
    folder: String,
    /// A kept vote frame was read (the mask is loaded).
    read: bool,
    /// A kept vote frame showed the result.
    result: bool,
}

/// What a restart keeps of the open game's vote end ([`resume`]): after
/// the restore, a vote frame after the result is still not kept, and a
/// vote whose end was not seen is still marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct VoteKey {
    pub(super) read: bool,
    pub(super) result: bool,
}

/// This tick's vote read, and the open game's vote end.
#[derive(Debug, Default)]
pub(crate) struct VoteTrack {
    /// This tick's read, set by [`PregameTracker::observe_checked`].
    pub(super) tick: VoteRead,
    game: Option<VoteEnd>,
}

impl<F> PregameTracker<F> {
    /// The vote end of the game in `folder`, to keep across a restart.
    pub(super) fn vote_key(&self, folder: &str) -> Option<VoteKey> {
        self.vote
            .game
            .as_ref()
            .filter(|v| v.folder == folder)
            .map(|v| VoteKey {
                read: v.read,
                result: v.result,
            })
    }

    /// Take back the vote end of the game in `folder` from the last run.
    pub(super) fn resume_vote(&mut self, folder: &str, key: Option<VoteKey>) {
        self.vote.game = key.map(|k| VoteEnd {
            folder: folder.to_string(),
            read: k.read,
            result: k.result,
        });
    }
}

impl<F: Clone> PregameTracker<F> {
    /// Whether a vote frame at `now` is the result of the open game's vote,
    /// back after a cover: a sure result read, in a game with nothing after
    /// its vote, whose vote showed no result yet and was last on screen at
    /// most [`VOTE_RESULT_BACK`] ago. Such a frame continues that game.
    pub(super) fn vote_result_back(&self, phase: PregamePhase, now: Instant) -> bool {
        let vote = PregamePhase::MapVote;
        if phase != vote || self.vote.tick != VoteRead::Result {
            return false;
        }
        let Some(g) = self.game_open(now) else {
            return false;
        };
        g.firsts & !vote.bit() == 0
            && g.last_seen[vote.index()]
                .is_some_and(|at| now.saturating_duration_since(at) <= VOTE_RESULT_BACK)
            && self
                .vote
                .game
                .as_ref()
                .is_some_and(|v| v.folder == g.folder && !v.result)
    }

    /// Note a vote frame of the open game (`kept`: the tick handed it over).
    /// True when it comes after the vote's result frame and is no result
    /// itself, so the caller does not keep it. A record of another game's
    /// vote is settled first.
    pub(super) fn vote_frame(
        &mut self,
        phase: PregamePhase,
        kept: bool,
        shots: &mut Vec<PregameOp<F>>,
    ) -> bool {
        if phase != PregamePhase::MapVote || !kept {
            return false;
        }
        let Some(folder) = self.game.as_ref().map(|g| g.folder.clone()) else {
            return false;
        };
        if self.vote.game.as_ref().is_some_and(|v| v.folder != folder) {
            self.settle_vote("another game folder opened", shots);
        }
        let tick = self.vote.tick;
        let v = self.vote.game.get_or_insert(VoteEnd {
            folder,
            read: false,
            result: false,
        });
        match tick {
            VoteRead::Result => {
                v.read = true;
                v.result = true;
                false
            }
            VoteRead::Open => {
                v.read = true;
                v.result
            }
            VoteRead::Unread => v.result,
        }
    }

    /// After each tick: the vote's game moved on when its folder is no
    /// longer the open one, or the hero ban or hero select was read in it.
    /// Its vote is settled then.
    pub(super) fn vote_moved_on(
        &mut self,
        now: Instant,
        seen: Seen,
        shots: &mut Vec<PregameOp<F>>,
    ) {
        let Some(v) = self.vote.game.as_ref() else {
            return;
        };
        let why = if self.game_open(now).map(|g| g.folder.as_str()) != Some(v.folder.as_str()) {
            "its game folder closed"
        } else if matches!(
            seen,
            Seen::Phase(
                PregamePhase::PreferredHero | PregamePhase::HeroBan | PregamePhase::HeroSelect
            )
        ) {
            "the next screen was read"
        } else {
            return;
        };
        self.settle_vote(why, shots);
    }

    /// The vote's game moved on (`why`): a vote whose frames were read and
    /// none showed the result is marked incomplete in its folder
    /// ([`PregameOp::Mark`]). The record is dropped either way.
    fn settle_vote(&mut self, why: &str, shots: &mut Vec<PregameOp<F>>) {
        let Some(v) = self.vote.game.take() else {
            return;
        };
        if v.result {
            tracing::debug!(target: "scuffed_stat_tracker", game = %v.folder, "map vote end seen");
            return;
        }
        if !v.read {
            tracing::debug!(target: "scuffed_stat_tracker", game = %v.folder, "map vote end not checked: no selecting_map mask");
            return;
        }
        tracing::info!(
            target: "scuffed_stat_tracker",
            game = %v.folder,
            session = self.session.as_deref().unwrap_or("none"),
            reason = why,
            "map vote end not seen: incomplete marker queued for the game folder"
        );
        shots.push(PregameOp::Mark {
            folder: v.folder,
            name: MAPVOTE_INCOMPLETE_NAME,
            text: MAPVOTE_INCOMPLETE_TEXT,
        });
    }
}

#[cfg(test)]
#[path = "tests_vote_end.rs"]
mod tests;
