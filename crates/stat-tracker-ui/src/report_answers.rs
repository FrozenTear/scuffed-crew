//! Extra answers on a game report: the right value, or roughly when and
//! which map for a missed game. The deployed site accepts only
//! `reason.text` (unknown manifest keys are refused), so these answers
//! ride in that field with the note, under the same 500-character cap
//! and scrubbing.

use stat_tracker::report::GameCategory;
use stat_tracker::report::bundle::REASON_TEXT_MAX_CHARS;

use super::{GameReportCategory, PickedKind, ReportDialog};

/// `reason.text` the zip carries: extra answers first, then the note.
/// Scrubbing runs in the report builder. The dialog keeps the raw text
/// inside [`REASON_TEXT_MAX_CHARS`] so the note is not cut later.
pub fn composed_reason(d: &ReportDialog) -> String {
    composed_reason_raw(d)
        .chars()
        .take(REASON_TEXT_MAX_CHARS)
        .collect()
}

/// The same composition, before the 500-character safety cut.
pub fn composed_reason_raw(d: &ReportDialog) -> String {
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

/// Characters still free in the shared `reason.text` budget.
pub fn remaining_reason_chars(d: &ReportDialog) -> usize {
    REASON_TEXT_MAX_CHARS.saturating_sub(composed_reason_raw(d).chars().count())
}

/// Keep a typed value only while the composed report text still fits.
pub fn clamp_right_value(d: &ReportDialog, value: &str) -> String {
    fit_field(d, value, |dialog, text| dialog.right_value = text)
}

pub fn clamp_missed_when(d: &ReportDialog, value: &str) -> String {
    fit_field(d, value, |dialog, text| dialog.missed_when = text)
}

pub fn clamp_missed_map(d: &ReportDialog, value: &str) -> String {
    fit_field(d, value, |dialog, text| dialog.missed_map = text)
}

pub fn clamp_note_budget(d: &ReportDialog, value: &str) -> String {
    fit_field(d, value, |dialog, text| dialog.text = text)
}

fn fit_field(d: &ReportDialog, value: &str, set: impl Fn(&mut ReportDialog, String)) -> String {
    let cleaned: String = value.chars().filter(|c| *c != '\0').collect();
    let mut trial = d.clone();
    set(&mut trial, cleaned.clone());
    if composed_reason_raw(&trial).chars().count() <= REASON_TEXT_MAX_CHARS {
        return cleaned;
    }
    let mut kept = String::new();
    for ch in cleaned.chars() {
        let mut next = kept.clone();
        next.push(ch);
        set(&mut trial, next.clone());
        if composed_reason_raw(&trial).chars().count() > REASON_TEXT_MAX_CHARS {
            break;
        }
        kept = next;
    }
    kept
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

    #[test]
    fn the_note_is_not_silently_cut_when_answers_use_the_budget() {
        let mut d = game_dialog();
        d.right_value = "x".repeat(80);
        let room = remaining_reason_chars(&d);
        assert!(room < REASON_TEXT_MAX_CHARS);
        let typed = "n".repeat(REASON_TEXT_MAX_CHARS);
        let kept = clamp_note_budget(&d, &typed);
        d.text = kept.clone();
        // The answers and the note are joined with a newline, so the note
        // gets one character less than the room left before it is typed.
        assert_eq!(kept.chars().count(), room - 1);
        assert_eq!(
            composed_reason_raw(&d).chars().count(),
            REASON_TEXT_MAX_CHARS
        );
        assert!(composed_reason(&d).ends_with(&kept));
        assert_eq!(remaining_reason_chars(&d), 0);
        // A further keystroke is refused, so the note already typed stays.
        assert_eq!(clamp_note_budget(&d, &format!("{kept}z")), kept);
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
