//! What each pre-game check measured on one tick, passed or not
//! ([`TickScores`]), and one debug line for every frame no check took
//! ([`TickScores::log_turned_down`]): each check's numbers and why it
//! turned the frame down. Not rate limited and needing no game folder,
//! unlike the near-miss lines of [`super::rejects`].

use super::pregame_ban_title::BanCheck;
use super::*;
use detect::roster_screen::RosterScores;

/// A loading check that passed the dark slab, then failed the text rule
/// ([`detect::loading_screen::TextBox`]: A the glyph samples, B the text
/// width, C the word ratio, and the spinner) or the hero-ban gate. Logged
/// at debug only; never written as a PNG.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LoadingReject {
    /// `None`: fewer glyph samples than rule A needs (no text yet, or a
    /// fade-in too dim for the glyph level).
    pub(crate) text: Option<detect::loading_screen::TextBox>,
    /// The text passed, but the frame passes the hero-ban gate.
    pub(crate) ban_gate: bool,
}

/// The numbers of each check one tick ran, whatever its verdict; `None`
/// for a check that did not run. Copy only, so the classifier fills it
/// with no allocation; the debug line formats it only when debug is on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct TickScores {
    pub(crate) roster: Option<RosterScores>,
    /// The loading slab check.
    pub(crate) loading_slab: Option<bool>,
    /// Why a frame that passed the loading slab was not taken as the
    /// loading screen.
    pub(crate) loading_reject: Option<LoadingReject>,
    /// Whether the hero select's title showed.
    pub(crate) select_title: Option<bool>,
    pub(crate) ban: Option<BanCheck>,
}

impl TickScores {
    /// Why each check that ran turned the frame down, in check order.
    pub(crate) fn reasons(&self) -> TurnedDownReasons<'_> {
        TurnedDownReasons { scores: self }
    }

    /// One debug line for a frame no check took ([`Seen::Other`]), with
    /// each check's numbers and reason; nothing when no check ran.
    pub(crate) fn log_turned_down(&self) {
        if *self == Self::default() {
            return;
        }
        tracing::debug!(
            target: "scuffed_stat_tracker",
            reason = %self.reasons(),
            roster_header = self.roster.map(|r| r.header),
            roster_strips = self.roster.map(|r| r.strips()),
            loading_slab = self.loading_slab,
            loading_text = ?self.loading_reject.and_then(|l| l.text),
            select_title = self.select_title,
            ban_score = self.ban.and_then(|b| b.score),
            ban_bright = self.ban.and_then(|b| b.shape).map(|m| m.bright),
            "pre-game frame turned down"
        );
    }
}

/// Each check that ran as `<check>: <why>`, joined by `; `
/// ([`TickScores::reasons`]). Formatted only when the line is logged.
pub(crate) struct TurnedDownReasons<'a> {
    scores: &'a TickScores,
}

impl std::fmt::Display for TurnedDownReasons<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.scores;
        let parts = [
            s.roster.map(|r| ("roster", roster_reason(&r))),
            s.loading_slab
                .map(|slab| ("loading", loading_reason(slab, s.loading_reject))),
            s.select_title
                .map(|shows| ("select title", if shows { "shows" } else { "none" })),
            s.ban.map(|b| ("ban results", ban_reason(&b))),
        ];
        let mut sep = "";
        for (check, why) in parts.into_iter().flatten() {
            write!(f, "{sep}{check}: {why}")?;
            sep = "; ";
        }
        Ok(())
    }
}

/// Which part of the roster rule ([`RosterScores`]) failed.
pub(crate) fn roster_reason(r: &RosterScores) -> &'static str {
    match (r.header_passes(), r.strips_pass()) {
        (false, false) => "header and strips fail",
        (true, false) => "strips fail",
        (false, true) => "header fails",
        (true, true) => "passes",
    }
}

/// Which loading rule turned the frame down: the dark slab, the text rule
/// ([`LoadingReject::text`]) or the hero-ban gate.
pub(crate) fn loading_reason(slab: bool, text: Option<LoadingReject>) -> &'static str {
    match (slab, text) {
        (false, _) => "no dark slab",
        (true, Some(LoadingReject { ban_gate: true, .. })) => "passes the hero-ban gate",
        (true, Some(LoadingReject { text: None, .. })) => "no text at the glyph level (fade-in)",
        (true, Some(_)) => "text is not where ENTERING GAME sits",
        (true, None) => "passes",
    }
}

/// Why the ban-results title check ([`BanCheck`]) turned the frame down.
pub(crate) fn ban_reason(b: &BanCheck) -> &'static str {
    if b.pass {
        "passes"
    } else if b.score.is_some() {
        "below the example score"
    } else if b.shape.is_some() {
        "fails the shape rule"
    } else {
        "no title region"
    }
}
