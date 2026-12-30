//! Extra trust for an own-row read, and the last confident row of the open
//! game.
//!
//! [`super::combine_with_hero`] stays the base rule. This module raises a
//! seed-only match or a weak highlight that the career hero agrees with,
//! when the same game already named that row or the seed match is strong
//! with a clear margin. Disagreements stay suspect. A row trusted only
//! through these rules does not feed seed learning.
//!
//! [`LastConfidentRow`] is the handle PR 2 reuses: the last [`Trust::Sure`]
//! row of the open game, cleared on a new game or a split.

use super::{Highlight, OwnRow, Source, Trust};

/// Seed-only match strong enough to stand without a highlight or career
/// hero, when the lead over the next row is [`SEED_ONLY_SURE_MARGIN`].
pub const SEED_ONLY_SURE_BEST: f32 = 0.92;
/// Lead a seed-only match needs beside [`SEED_ONLY_SURE_BEST`].
pub const SEED_ONLY_SURE_MARGIN: f32 = 0.20;

/// Last [`Trust::Sure`] row of the open game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LastConfidentRow {
    session: String,
    row: Option<usize>,
}

impl LastConfidentRow {
    /// The row, when `session` is the open game.
    pub fn row_for(&self, session: &str) -> Option<usize> {
        (self.session == session).then_some(self.row).flatten()
    }

    /// The stored row, for the open game this tracker already holds.
    pub fn row(&self) -> Option<usize> {
        self.row
    }

    /// Remember a sure row of `session`.
    pub fn observe(&mut self, session: &str, row: usize) {
        self.session = session.to_string();
        self.row = Some(row);
    }

    /// A new game or a split.
    pub fn clear(&mut self) {
        self.session.clear();
        self.row = None;
    }

    /// Keep the row only while `session` stays the open game.
    pub fn open_session(&mut self, session: &str) {
        if self.session != session {
            self.clear();
            self.session = session.to_string();
        }
    }
}

/// Raise a base own-row read when the new continuity or margin rules apply.
///
/// Returns the (possibly promoted) row and whether the promotion used one
/// of the new rules. A new-rule sure row must not feed seed learning.
pub fn promote_own_row(
    own: OwnRow,
    highlight: Option<Highlight>,
    hero: Option<usize>,
    best: f32,
    next: f32,
    last_sure_row: Option<usize>,
) -> (OwnRow, bool) {
    if own.trust == Trust::Sure {
        return (own, false);
    }
    let Some(row) = own.row else {
        return (own, false);
    };
    // Seed alone: no highlight, no career hero. Continuity with the last
    // sure row of this game, or, only when this game has no last sure row
    // yet, a strong match with a clear margin. A strong match on a
    // different row from the last sure row stays suspect.
    if own.source == Source::SeedOnly && highlight.is_none() && hero.is_none() {
        let continuity = last_sure_row == Some(row);
        let strong = last_sure_row.is_none()
            && best >= SEED_ONLY_SURE_BEST
            && (best - next) >= SEED_ONLY_SURE_MARGIN;
        if continuity || strong {
            return (
                OwnRow {
                    row: Some(row),
                    trust: Trust::Sure,
                    source: Source::SeedOnly,
                },
                true,
            );
        }
    }
    // Weak highlight, career hero on that same row, and it is the last
    // sure row of this game.
    if own.source == Source::HighlightOnly
        && let Some(h) = highlight
        && !h.strong()
        && h.row == row
        && hero == Some(row)
        && last_sure_row == Some(row)
    {
        return (
            OwnRow {
                row: Some(row),
                trust: Trust::Sure,
                source: Source::HighlightOnly,
            },
            true,
        );
    }
    (own, false)
}

/// The promoted row is sure only because it matches `last_sure_row`, and
/// the same read without that row would be suspect.
pub fn sure_only_by_continuity(
    base: OwnRow,
    highlight: Option<Highlight>,
    hero: Option<usize>,
    best: f32,
    next: f32,
    last_sure_row: Option<usize>,
) -> bool {
    let (own, _) = promote_own_row(base, highlight, hero, best, next, last_sure_row);
    let (without, _) = promote_own_row(base, highlight, hero, best, next, None);
    own.trust == Trust::Sure && without.suspect()
}
