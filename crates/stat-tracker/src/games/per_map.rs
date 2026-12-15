//! Per-map records and per-map hero records, shared across tabs: the
//! companion's Map vote page uses them today, and the tracker Maps tab can
//! use them later. Pure functions over game rows, no drawing.
//!
//! - A map's own record needs [`RECORD_MIN`] decided games for a rate (the
//!   Maps tab floor, [`small_sample::RATE_MIN`]).
//! - A hero's record on one map needs [`HERO_MIN`] decided games
//!   (companion-spec.md section 4: the per-map pool is thinner).
//! - Decided is [`small_sample::decided`]: wins, losses and draws. Draws
//!   count toward the floor and sit in the denominator of the rate, so
//!   5-6-1 is 42%, not 45%. Undecided games count in `games` only.
//! - Rates are straight percentages ([`straight_pct`]). The order of heroes
//!   on a map is [`rank_heroes`] alone, so a shrunk rate can replace it in
//!   one place. The high, neutral and low band is [`band`] alone.

use crate::games::aggregate::{Record, hero_key};
use crate::games::model::{Game, Outcome};
use crate::games::small_sample::{self, decided};

/// Decided games a map's own record needs for a rate.
pub const RECORD_MIN: usize = small_sample::RATE_MIN;
/// Decided games a hero needs on one map for a rate.
pub const HERO_MIN: usize = 5;
/// A rate at or above this is high.
pub const HIGH_FROM: i64 = 55;
/// A rate at or below this is low.
pub const LOW_TO: i64 = 45;

/// Where a rate sits: high (55% or more), low (45% or less), or neutral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    High,
    Neutral,
    Low,
}

/// The one band rule for per-map rates.
pub fn band(pct: i64) -> Band {
    if pct >= HIGH_FROM {
        Band::High
    } else if pct <= LOW_TO {
        Band::Low
    } else {
        Band::Neutral
    }
}

/// Wins over decided games (draws included) as a whole percent, halves
/// rounded up, in integers so a band edge never wobbles. `None` with no
/// decided game.
///
/// The Maps tab rounds [`small_sample::rate`] in f32 instead, so on an
/// exact half the two can differ by one point: 21-19 is 53% here and 52%
/// on the Maps tab (42-38 too). None of those up to 2000 decided games
/// crosses a band edge. Moving the Maps tab to this function, when it
/// adopts these records, ends the difference.
pub fn straight_pct(r: &Record) -> Option<i64> {
    let d = decided(r);
    (d > 0).then(|| ((200 * r.wins + d) / (2 * d)) as i64)
}

/// The rate once `r` has `floor` decided games, otherwise `None`.
pub fn rate_from(r: &Record, floor: usize) -> Option<i64> {
    if decided(r) >= floor {
        straight_pct(r)
    } else {
        None
    }
}

/// One hero's games on one map.
#[derive(Debug, Clone, PartialEq)]
pub struct HeroOnMap {
    /// The name the stats group under ([`hero_key`]).
    pub hero: String,
    pub record: Record,
}

impl HeroOnMap {
    /// The rate from [`HERO_MIN`] decided games on this map.
    pub fn rate(&self) -> Option<i64> {
        rate_from(&self.record, HERO_MIN)
    }
}

/// One known map: its record and every hero played on it.
#[derive(Debug, Clone, PartialEq)]
pub struct MapStats {
    /// The catalog display name.
    pub map: String,
    pub record: Record,
    /// In first-seen order; [`rank_heroes`] orders them.
    pub heroes: Vec<HeroOnMap>,
}

impl MapStats {
    fn empty(map: &str) -> Self {
        Self {
            map: map.to_string(),
            record: empty_record(),
            heroes: Vec::new(),
        }
    }

    /// The rate from [`RECORD_MIN`] decided games on this map.
    pub fn rate(&self) -> Option<i64> {
        rate_from(&self.record, RECORD_MIN)
    }
}

fn empty_record() -> Record {
    Record {
        games: 0,
        wins: 0,
        losses: 0,
        draws: 0,
    }
}

fn bump(r: &mut Record, outcome: Outcome) {
    r.games += 1;
    match outcome {
        Outcome::Win => r.wins += 1,
        Outcome::Loss => r.losses += 1,
        Outcome::Draw => r.draws += 1,
        Outcome::Unknown => {}
    }
}

/// The catalog name a stored map counts under, `None` when it is not a
/// known map (the Maps tab rule).
fn known_map(raw: &str) -> Option<&str> {
    let t = raw.trim();
    crate::parse::map_is_known(t).then_some(t)
}

/// Per-map stats for every known map in `games`, in first-seen order.
/// Games with no known map are left out. Heroes the reader could not name
/// are left out of the hero list but count in the map's record.
pub fn map_stats(games: &[&Game]) -> Vec<MapStats> {
    let mut out: Vec<MapStats> = Vec::new();
    for g in games {
        let Some(map) = known_map(&g.map_name) else {
            continue;
        };
        let at = match out.iter().position(|m| m.map == map) {
            Some(i) => i,
            None => {
                out.push(MapStats::empty(map));
                out.len() - 1
            }
        };
        let m = &mut out[at];
        bump(&mut m.record, g.outcome);
        if crate::parse::hero_is_unknown_label(&g.hero) {
            continue;
        }
        let key = hero_key(&g.hero);
        match m.heroes.iter_mut().find(|h| h.hero == key) {
            Some(h) => bump(&mut h.record, g.outcome),
            None => {
                let mut record = empty_record();
                bump(&mut record, g.outcome);
                m.heroes.push(HeroOnMap { hero: key, record });
            }
        }
    }
    out
}

/// The stats for `map` (a catalog name), or empty stats when no game was
/// played there.
pub fn stats_for(all: &[MapStats], map: &str) -> MapStats {
    let map = map.trim();
    all.iter()
        .find(|m| m.map == map)
        .cloned()
        .unwrap_or_else(|| MapStats::empty(map))
}

/// The one ordering of heroes on a map. Heroes with a rate (at least
/// [`HERO_MIN`] decided games here) come first, by rate, then more decided
/// games, then name. Heroes under the floor follow, by more decided games,
/// then name. Swap this function to change the ranking everywhere.
pub fn rank_heroes(heroes: &[HeroOnMap]) -> Vec<&HeroOnMap> {
    let mut out: Vec<&HeroOnMap> = heroes.iter().collect();
    out.sort_by(|a, b| {
        b.rate()
            .is_some()
            .cmp(&a.rate().is_some())
            .then_with(|| b.rate().cmp(&a.rate()))
            .then_with(|| decided(&b.record).cmp(&decided(&a.record)))
            .then_with(|| a.hero.cmp(&b.hero))
    });
    out
}

/// Up to `cap` heroes for a map, in [`rank_heroes`] order. A hero with no
/// decided game on the map is left out: there is nothing to show.
pub fn best_heroes(stats: &MapStats, cap: usize) -> Vec<&HeroOnMap> {
    rank_heroes(&stats.heroes)
        .into_iter()
        .filter(|h| decided(&h.record) > 0)
        .take(cap)
        .collect()
}

#[cfg(test)]
#[path = "tests_per_map.rs"]
mod tests;
