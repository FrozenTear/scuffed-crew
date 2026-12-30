//! Extra answers on a game report: the right value, or roughly when and
//! which map for a missed game. The deployed site accepts only
//! `reason.text` (unknown manifest keys are refused), so these answers
//! ride in that field with the note, under the same 500-character cap
//! and scrubbing.

use stat_tracker::report::GameCategory;

use super::{GameReportCategory, PickedKind, ReportDialog, clamp_note};

/// Longest extra answer, in characters, before the combined note is cut.
pub const ANSWER_MAX_CHARS: usize = 200;

/// Keep an extra answer: drop NULs, then cut to [`ANSWER_MAX_CHARS`].
pub fn clamp_answer(value: &str) -> String {
    value
        .chars()
        .filter(|c| *c != '\0')
        .take(ANSWER_MAX_CHARS)
        .collect()
}

/// `reason.text` the zip carries: extra answers first, then the note.
/// Scrubbing and the 500-character cap run in the report builder.
pub fn composed_reason(d: &ReportDialog) -> String {
    let mut parts = Vec::new();
    match d.picked() {
        Some(PickedKind::Game(GameCategory::MissedGame)) => {
            push_labelled(&mut parts, "When", &d.missed_when);
            push_labelled(&mut parts, "Map", &d.missed_map);
        }
        Some(PickedKind::Game(_)) => {
            push_labelled(&mut parts, "Right value", &d.right_value);
        }
        _ => {}
    }
    let note = d.text.trim();
    if !note.is_empty() {
        parts.push(note.to_string());
    }
    clamp_note(&parts.join("\n"))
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
    use stat_tracker::report::bundle::REASON_TEXT_MAX_CHARS;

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
        let long = "x".repeat(REASON_TEXT_MAX_CHARS + 20);
        d.text = long;
        assert_eq!(composed_reason(&d).chars().count(), REASON_TEXT_MAX_CHARS);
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
