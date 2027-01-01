//! Extra answers on a game report: the right value, or roughly when and
//! which map for a missed game. The deployed site accepts only
//! `reason.text` (unknown manifest keys are refused), so these answers
//! ride in that field with the note, under the same 500-character cap
//! and scrubbing. The report builder scrubs the whole text first and cuts
//! it after: a cut here could leave half a token the scrub does not know.

use stat_tracker::report::GameCategory;
use stat_tracker::report::bundle::REASON_TEXT_MAX_CHARS;

use super::{GameReportCategory, PickedKind, ReportDialog};

/// Most characters one box keeps. Far over what a report sends, and low
/// enough that a pasted log does not slow the dialog down.
const BOX_MAX_CHARS: usize = 4_000;

/// What the report builder gets for `reason.text`: extra answers first,
/// then the note. Whole, also over [`REASON_TEXT_MAX_CHARS`].
pub fn composed_reason(d: &ReportDialog) -> String {
    let mut parts = Vec::new();
    match d.picked() {
        Some(PickedKind::Game(GameCategory::MissedGame)) => {
            push_labelled(&mut parts, "When", &d.missed_when);
            push_labelled(&mut parts, "Map", &d.missed_map);
        }
        Some(PickedKind::Game(category)) if asks_right_value(category) => {
            push_labelled(&mut parts, "Right value", &d.right_value);
        }
        _ => {}
    }
    let note = d.text.trim();
    if !note.is_empty() {
        parts.push(note.to_string());
    }
    parts.join("\n")
}

/// Wrong stats, hero, map, mode, and result have a right value. Other
/// and Missed game do not.
pub fn asks_right_value(category: GameCategory) -> bool {
    !matches!(category, GameCategory::MissedGame | GameCategory::Other)
}

/// The count beside the note box: what is left of the limit the answers
/// and the note share, or how far over it they are.
pub fn budget_line(d: &ReportDialog) -> String {
    let used = composed_reason(d).chars().count();
    match used.checked_sub(REASON_TEXT_MAX_CHARS) {
        None | Some(0) => format!(
            "{} of {REASON_TEXT_MAX_CHARS} characters left.",
            REASON_TEXT_MAX_CHARS - used
        ),
        Some(over) => format!(
            "{over} characters over the limit of {REASON_TEXT_MAX_CHARS}. The end is cut off."
        ),
    }
}

/// Put an edit into a box: no NUL, and an edit that would go over
/// [`BOX_MAX_CHARS`] is refused whole. The text already there stays, and no
/// word is cut in half.
pub fn edit_box(kept: &mut String, value: &str) {
    let value: String = value.chars().filter(|c| *c != '\0').collect();
    if value.chars().count() <= BOX_MAX_CHARS {
        *kept = value;
    }
}

fn push_labelled(parts: &mut Vec<String>, label: &str, value: &str) {
    let value = value.trim();
    if !value.is_empty() {
        parts.push(format!("{label}: {value}"));
    }
}

/// True when a game kind that needs a stored game has none picked.
pub fn needs_game_pick(d: &ReportDialog) -> bool {
    matches!(d.picked(), Some(PickedKind::Game(category)) if !category.allows_missing_kit())
        && d.game_session.is_none()
}

/// Newest few games shown before "Show more games".
pub const PICKER_PREVIEW: usize = 3;

/// Games the picker draws: the newest [`PICKER_PREVIEW`], or every listed
/// game after Show more. A selected game past the preview stays listed.
pub fn visible_choices(d: &ReportDialog) -> Vec<&super::GameChoice> {
    if d.show_all_games || d.game_choices.len() <= PICKER_PREVIEW {
        return d.game_choices.iter().collect();
    }
    let mut shown: Vec<&super::GameChoice> = d.game_choices.iter().take(PICKER_PREVIEW).collect();
    if let Some(sid) = d.game_session.as_deref()
        && !shown.iter().any(|c| c.session_id == sid)
        && let Some(choice) = d.game_choices.iter().find(|c| c.session_id == sid)
    {
        shown.push(choice);
    }
    shown
}

/// Copy when the picker has no rows.
pub fn empty_picker_copy(list_unreadable: bool) -> &'static str {
    if list_unreadable {
        "Can't read the game list on this PC."
    } else {
        "No games on this PC yet."
    }
}

/// Ask the player to pick a game, instead of a build error.
pub const PICK_GAME_COPY: &str = "Pick the game this report is about.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{GameChoice, ReportDialog};
    use stat_tracker::report::GameCategory;

    fn game_dialog() -> ReportDialog {
        let mut d = ReportDialog::for_game(Some(GameCategory::WrongStats), true);
        d.game_choices = vec![
            GameChoice {
                session_id: "new".into(),
                label: "Ana".into(),
                has_kit: true,
            },
            GameChoice {
                session_id: "mid".into(),
                label: "Kiriko".into(),
                has_kit: true,
            },
            GameChoice {
                session_id: "old".into(),
                label: "Sigma".into(),
                has_kit: true,
            },
            GameChoice {
                session_id: "older".into(),
                label: "Mei".into(),
                has_kit: true,
            },
        ];
        d
    }

    #[test]
    fn extra_answers_go_into_reason_text_with_the_note() {
        let mut d = game_dialog();
        d.right_value = "Eliminations 21, not 12".into();
        d.text = "What happened?".into();
        assert_eq!(
            composed_reason(&d),
            "Right value: Eliminations 21, not 12\nWhat happened?"
        );
        d.pick_game(GameCategory::MissedGame, Vec::new());
        d.missed_when = "Today, around 21:30".into();
        d.missed_map = "Nepal".into();
        d.text = "Never showed up.".into();
        assert_eq!(
            composed_reason(&d),
            "When: Today, around 21:30\nMap: Nepal\nNever showed up."
        );
    }

    #[test]
    fn other_game_reports_do_not_ask_for_a_right_value() {
        let mut d = game_dialog();
        d.pick_game(GameCategory::Other, Vec::new());
        d.right_value = "Eliminations 21, not 12".into();
        d.text = "Something else.".into();
        assert!(!asks_right_value(GameCategory::Other));
        assert_eq!(composed_reason(&d), "Something else.");
    }

    /// The dialog hands the builder everything that was typed, also over
    /// the limit, and says so. A cut here came before the scrub: half a
    /// token got past it.
    #[test]
    fn text_over_the_limit_goes_to_the_builder_whole_and_is_counted() {
        let token = "abcdefghijklmnopqrstuvwxyz0123456789";
        let mut d = game_dialog();
        d.pick_game(GameCategory::Other, Vec::new());
        edit_box(&mut d.text, &format!("{}{token}", "no ".repeat(163)));
        assert!(composed_reason(&d).ends_with(token));
        assert_eq!(
            budget_line(&d),
            "25 characters over the limit of 500. The end is cut off."
        );
        let sent = stat_tracker::report::bundle::scrub_reason_text(
            &Default::default(),
            &composed_reason(&d),
        );
        assert!(!sent.contains("abc"), "{sent}");

        d.text = "no".into();
        assert_eq!(budget_line(&d), "498 of 500 characters left.");
        d.text = "n".repeat(500);
        assert_eq!(budget_line(&d), "0 of 500 characters left.");
    }

    /// Another kind adds its own answers, which can push the note over.
    #[test]
    fn a_kind_change_that_goes_over_the_limit_says_so() {
        let mut d = game_dialog();
        d.right_value = "x".repeat(80);
        d.pick_game(GameCategory::Other, Vec::new());
        d.text = "n".repeat(500);
        assert_eq!(budget_line(&d), "0 of 500 characters left.");
        d.pick_game(GameCategory::WrongStats, Vec::new());
        assert_eq!(
            budget_line(&d),
            "94 characters over the limit of 500. The end is cut off."
        );
    }

    #[test]
    fn a_huge_paste_keeps_the_text_already_typed_and_nul_is_dropped() {
        let mut kept = String::new();
        edit_box(&mut kept, "high\0 CPU\0");
        assert_eq!(kept, "high CPU");
        let paste = "x".repeat(BOX_MAX_CHARS);
        for over in [format!("{paste}high CPU"), format!("high CPU{paste}")] {
            edit_box(&mut kept, &over);
            assert_eq!(kept, "high CPU");
        }
        // The limit counts characters, without the NULs.
        let full = "\u{e9}".repeat(BOX_MAX_CHARS);
        edit_box(&mut kept, &format!("{full}\0"));
        assert_eq!(kept, full);
    }

    #[test]
    fn picker_shows_the_newest_three_until_show_more() {
        let mut d = game_dialog();
        d.game_session = Some("new".into());
        let ids: Vec<_> = visible_choices(&d)
            .into_iter()
            .map(|c| c.session_id.as_str())
            .collect();
        assert_eq!(ids, ["new", "mid", "old"]);
        d.show_all_games = true;
        assert_eq!(visible_choices(&d).len(), 4);
    }

    #[test]
    fn unreadable_list_does_not_claim_there_are_no_games() {
        assert_eq!(
            empty_picker_copy(true),
            "Can't read the game list on this PC."
        );
        assert_eq!(empty_picker_copy(false), "No games on this PC yet.");
        assert!(!empty_picker_copy(true).contains("No games"));
    }

    #[test]
    fn a_game_kind_without_a_session_asks_for_the_game() {
        let d = ReportDialog::for_game(Some(GameCategory::WrongStats), true);
        assert!(needs_game_pick(&d));
        let missed = ReportDialog::for_game(Some(GameCategory::MissedGame), true);
        assert!(!needs_game_pick(&missed));
    }
}
