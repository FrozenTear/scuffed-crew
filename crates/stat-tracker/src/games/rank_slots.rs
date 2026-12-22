//! Local rank kept per queue and role (#654): a game's rank read is only
//! ever grouped with ranks of the same [`RankSlot`], so a 6v6 role queue
//! rank never stands in for, or replaces, a 5v5 role queue or open queue
//! rank, and a game whose queue could not be read never joins a known
//! queue.
//!
//! Each game keeps its own rank (`PersonalMatch::rank_update`, written once
//! per game); nothing here changes the store. The slot is
//! [`Game::rank_slot`], the same queue and role the upload sends.

use super::model::Game;
use crate::rank_queue::RankSlot;

/// The game has a tier the upload keeps ([`RankSlot::tier_read`]: the
/// tier word or the division) and a slot to file it under. The stored
/// `rank_update` is not looked at: a field the upload drops is no rank
/// here. A read with no tier (a role line, a banner word, change tags or
/// hero SR alone) is left out, so it never hides an older game's real tier.
fn ranked_slot(g: &Game) -> Option<RankSlot> {
    g.rank_slot
        .filter(|s| s.tier_read && s.queue.is_competitive_slot())
}

/// The newest ranked game of each slot ([`RankSlot::same_slot`]: queue and
/// role, or the queue alone for an open queue), newest first. A game with
/// no tier the upload keeps, or no slot (not Competitive evidence, a
/// mode that is not Competitive, or the readers off), is left out. Two
/// games of one slot played at the same time keep the one listed first.
pub fn latest_rank_per_slot(games: &[Game]) -> Vec<&Game> {
    let mut latest: Vec<(RankSlot, &Game)> = Vec::new();
    for g in games {
        let Some(slot) = ranked_slot(g) else {
            continue;
        };
        match latest.iter_mut().find(|(s, _)| s.same_slot(&slot)) {
            Some((_, kept)) if g.played_at > kept.played_at => *kept = g,
            Some(_) => {}
            None => latest.push((slot, g)),
        }
    }
    let mut out: Vec<&Game> = latest.into_iter().map(|(_, g)| g).collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.played_at));
    out
}

#[cfg(test)]
#[path = "tests_rank_slots.rs"]
mod tests;
