//! The Rank cell of a Competitive game whose rank was not read.
//!
//! A game the queue title names as Competitive (ROLE or OPEN, so the upload
//! sends a `rank` object, [`Game::rank_slot`]) that has no field read on the
//! rank update screen shows "Rank not read" in the Rank cell, in place of the
//! bare "-". The rank screen can be on screen for a second or two, or give
//! no value two reads agree on, and the game is recorded either way: the note
//! only says there is no rank for it. Nothing is stored for it and nothing
//! changes in the upload.
//!
//! Games the readers did not touch (no queue title, a mode that is not
//! Competitive, the rank reader off) keep the plain "-". A game that is
//! still being played, and a game the tracker still has open while the
//! rank settles, also keep "-", because the rank only arrives after the
//! game ends.

use iced::Element;
use iced::widget::text;
use iced::widget::text::Wrapping;

use crate::app::Message;
use crate::games_rank::RankShown;
use crate::model::Game;
use crate::theme::{SIZE_META, TEXT_3};

/// The note, as the site words a missing rank.
pub const NOT_READ: &str = "Rank not read";

/// True for a Competitive game ([`Game::rank_slot`] is set) with no rank
/// screen field the upload keeps and no rank value the cell can show, once
/// that game has ended and the tracker has closed it. A game still being
/// played, or still open while the rank settles, is not a gap yet: the
/// rank only arrives after the game.
pub fn rank_not_read(g: &Game, in_progress: bool) -> bool {
    !in_progress
        && g.rank_slot
            .is_some_and(|slot| slot.queue.is_competitive_slot() && !slot.rank_read)
        && RankShown::from_game(g).is_none()
}

/// Whether the Rank cell should still wait: the Playing card, or the
/// tracker still holding this game open after the result.
pub fn rank_waiting(g: &Game, in_progress: bool, open_session: Option<&str>) -> bool {
    in_progress || crate::model::rank_cell_waiting(&g.session_id, open_session)
}

/// The cell for a game with no rank to show: the note when [`rank_not_read`],
/// else the plain "-".
pub fn empty_cell(g: &Game, in_progress: bool) -> Element<'static, Message> {
    let shown = if rank_not_read(g, in_progress) {
        NOT_READ
    } else {
        "-"
    };
    text(shown)
        .size(SIZE_META)
        .color(TEXT_3)
        .wrapping(Wrapping::None)
        .into()
}

#[cfg(test)]
#[path = "games_rank_gap_tests.rs"]
mod tests;
