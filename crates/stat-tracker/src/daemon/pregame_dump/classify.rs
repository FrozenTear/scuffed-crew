//! Classifying a polled frame for the pre-game saves ([`Seen`]), with the
//! numbers of each check it turned down ([`Classified`]).

use super::*;

/// Classify a polled frame for the tracker, on the blocking thread, with
/// the process's words-v1 reader for the select title and `examples` for
/// the ban-results title.
#[cfg(test)]
pub(crate) fn classify(
    want: PregameWant,
    phase: &detect::GamePhase,
    rgb: &image::RgbImage,
    examples: &super::pregame_ban_title::BanTitleExamples,
) -> Seen {
    classify_checked(want, phase, rgb, examples).seen
}

/// [`classify`] with the numbers of each check it turned down, and on a
/// map vote frame the vote's state ([`vote_read`]: one more mask read).
/// Each select title read is logged at debug with its score (no text).
pub(crate) fn classify_checked(
    want: PregameWant,
    phase: &detect::GamePhase,
    rgb: &image::RgbImage,
    examples: &super::pregame_ban_title::BanTitleExamples,
) -> Classified {
    use stat_tracker::shadow::result::phrase::Phrase;
    let mut checked = classify_checked_with(
        want,
        phase,
        rgb,
        |rgb| {
            let read = shadow::read_phrase(Phrase::SelectAPreferredHero, rgb);
            tracing::debug!(target: "scuffed_stat_tracker", ?read, "hero-select title read");
            shows_select_title(read)
        },
        |rgb| examples.check(rgb),
    );
    checked.vote = vote_read(checked.seen, || {
        shadow::read_phrase(Phrase::SelectingMap, rgb)
    });
    checked
}

/// [`classify`] with the two title reads as arguments (tests).
///
/// The loading check runs only when `want.loading` and the frame is no
/// phase, and a frame passing the hero-ban pixel gate (a ban screen before
/// its read settles) is never the loading screen. The cheap loading check
/// runs first. The map-vote gate is not used: a vote screen's navy is too
/// bright to pass the loading check's dark bands, so it only turned away a
/// loading screen whose black is tinted navy. The hero-select gate is not
/// used either: its colour spread can pass on the loading screen's glyphs.
#[cfg(test)]
pub(crate) fn classify_with(
    want: PregameWant,
    phase: &detect::GamePhase,
    rgb: &image::RgbImage,
    select_title: impl FnOnce(&image::RgbImage) -> bool,
    ban_title: impl FnOnce(&image::RgbImage) -> bool,
) -> Seen {
    classify_checked_with(want, phase, rgb, select_title, |rgb| {
        super::pregame_ban_title::BanCheck {
            pass: ban_title(rgb),
            ..Default::default()
        }
    })
    .seen
}

/// [`classify_scored_with`], logging a frame no check took at debug with
/// each check's numbers and reason ([`TickScores::log_turned_down`]),
/// every time, game folder or not.
pub(crate) fn classify_checked_with(
    want: PregameWant,
    phase: &detect::GamePhase,
    rgb: &image::RgbImage,
    select_title: impl FnOnce(&image::RgbImage) -> bool,
    ban_title: impl FnOnce(&image::RgbImage) -> super::pregame_ban_title::BanCheck,
) -> Classified {
    let (classified, scores) = classify_scored_with(want, phase, rgb, select_title, ban_title);
    if classified.seen == Seen::Other {
        scores.log_turned_down();
    }
    classified
}

/// [`classify_with`] with the ban-results title's numbers, the numbers
/// of each check it turned down ([`Rejects`]), and what each check it ran
/// measured, passed or not ([`TickScores`]). The roster layout check
/// ([`detect::roster_screen`]) runs first after the phase, only when
/// `want.roster`, so the loading screen, a select title or the ban-results
/// title never shadows it; its rule needs the white team headers and the
/// coloured column edges, which none of those screens has. A frame that
/// passes the ban-results title also carries its ban slots ([`BanSlots`]).
pub(crate) fn classify_scored_with(
    want: PregameWant,
    phase: &detect::GamePhase,
    rgb: &image::RgbImage,
    select_title: impl FnOnce(&image::RgbImage) -> bool,
    ban_title: impl FnOnce(&image::RgbImage) -> super::pregame_ban_title::BanCheck,
) -> (Classified, TickScores) {
    if let Some(p) = PregamePhase::of(phase) {
        return (Seen::Phase(p).into(), TickScores::default());
    }
    let mut scores = TickScores::default();
    let mut rejects = Rejects::default();
    // The roster first, so no other check's pass shadows it (the ban
    // results title rule, say, on the roster's bans).
    if want.roster {
        let roster = detect::roster_screen::scores(rgb);
        scores.roster = Some(roster);
        if roster.is_roster() {
            return (Seen::Roster.into(), scores);
        }
        if roster.near_miss() {
            rejects.roster = Some(roster);
        }
    }
    // [`detect::loading_screen::is_entering_game`], with its numbers kept
    // in `scores` for debug logs when the slab passes and the text fails.
    if want.loading {
        let slab = detect::loading_screen::is_loading_screen(rgb);
        scores.loading_slab = Some(slab);
        if slab {
            let text = detect::loading_screen::text_box(rgb);
            let entering = text.is_some_and(|t| t.is_entering_game_text());
            let ban_gate = entering && detect::match_start::passes_ban_gate(rgb);
            if entering && !ban_gate {
                return (Seen::Loading.into(), scores);
            }
            scores.loading_reject = Some(LoadingReject { text, ban_gate });
        }
    }
    if want.select_title {
        let shows = select_title(rgb);
        scores.select_title = Some(shows);
        if shows {
            return (
                Classified {
                    rejects,
                    ..Seen::SelectTitle.into()
                },
                scores,
            );
        }
    }
    if want.ban_title {
        let check = ban_title(rgb);
        scores.ban = Some(check);
        if check.pass {
            // Only on a pass: a few frames per game.
            let ban_slots = BanSlots::measure(rgb);
            let seen = Classified {
                rejects,
                ban_slots,
                ..Seen::BanResults.into()
            };
            return (seen, scores);
        }
        // A near miss only: a roster or plain frame in the wait is no
        // ban-results candidate.
        rejects.ban_results = Some(check).filter(|c| c.near_miss());
    }
    let seen = Classified {
        rejects,
        ..Seen::Other.into()
    };
    (seen, scores)
}

/// Whether a words-v1 read of SELECT A PREFERRED HERO says the hero select
/// is on the frame. The mask is the pack's own cut of the select title
/// region (Vision's 0.41,0.165,0.565,0.2 at 1440p), so no new reference
/// crops are needed. Conservative on purpose: a suspect read (the title
/// half drawn while the screen slides in) counts too, since a frame that
/// is turned away here costs at most the results frame, while one let
/// through is a select frame saved as the results. No mask loaded (`None`)
/// is no title.
pub(crate) fn shows_select_title(
    read: Option<stat_tracker::shadow::result::phrase::PhraseRead>,
) -> bool {
    use stat_tracker::shadow::result::phrase::PhraseRead;
    matches!(read, Some(PhraseRead::Sure(_) | PhraseRead::Suspect(_)))
}

/// Whether a tick seeing `seen` should hand its frame to the tracker.
pub(crate) fn keeps_frame(want: PregameWant, seen: Seen) -> bool {
    match seen {
        Seen::Phase(_) => true,
        Seen::BanResults => want.other_frame,
        Seen::Roster => want.roster,
        Seen::Loading | Seen::Other | Seen::SelectTitle => false,
    }
}

/// [`keeps_frame`], and a tick that turned down a candidate whose
/// `rejected_<label>.png` may be written now keeps its frame too.
pub(crate) fn keeps_checked(want: PregameWant, c: &Classified) -> bool {
    keeps_frame(want, c.seen) || c.rejects.labels().any(|l| want.rejected & l.bit() != 0)
}

/// An unfocused pre-game read keeps a frame only when the classifier marks
/// an Overwatch pre-game screen. A near miss is not that screen, so it is
/// dropped instead of written as `rejected_<label>.png`.
pub(crate) fn keeps_unfocused_pregame(want: PregameWant, c: &Classified) -> bool {
    keeps_frame(want, c.seen)
}
