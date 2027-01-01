//! A report's log never says which other program had the focus, and a note
//! is scrubbed before it is cut.

use chrono::{DateTime, Utc};

use super::bundle::{GameCategory, REASON_TEXT_MAX_CHARS, build_game_report, scrub_reason_text};
use super::kit;
use super::scrub::{LogWindow, ScrubContext, scrub_log};
use super::tests::game::{frame, input, reads};

fn scrubbed(rest: &str) -> String {
    let at: DateTime<Utc> = "2026-10-12T08:00:00Z".parse().unwrap();
    let raw = format!("2026-10-12T08:00:00.000000Z  INFO scuffed_stat_tracker: {rest}\n");
    scrub_log(&ScrubContext::default(), &LogWindow::session(at, at), &raw)
}

/// The two lines the focus gate writes about another window.
#[test]
fn another_programs_window_id_stays_out_of_the_log() {
    for said in [
        "focus gate: another window is focused, reads pause",
        "focus gate: pre-game read while another window is focused",
    ] {
        for id in [
            "org.keepassxc.KeePassXC",
            "my bank,My Bank",
            "odd pregame=true secret",
            "steam_app_2357570,secret",
            "",
        ] {
            let out = scrubbed(&format!("{said} window={id} pregame=false"));
            assert!(
                out.ends_with(&format!("{said} window=[other-window] pregame=false\n")),
                "{id}: {out}"
            );
        }
    }
    let out = scrubbed("focus gate: another window is focused window=secret");
    assert!(out.ends_with(" window=[other-window]\n"), "{out}");
}

#[test]
fn overwatch_and_no_window_still_show_in_the_log() {
    for value in [
        "steam_app_2357570",
        "overwatch.exe,Overwatch.exe",
        "none",
        "unknown",
    ] {
        let line = format!("focus gate: Overwatch is focused window={value} pregame=true");
        assert!(scrubbed(&line).ends_with(&format!("{line}\n")), "{value}");
    }
}

/// The cut at 500 characters used to come first in the app: half a token
/// was too short for the scrubber and left the PC.
#[test]
fn a_note_is_scrubbed_before_it_is_cut() {
    let token = "abcdefghijklmnopqrstuvwxyz0123456789";
    // The token starts 11 characters before the limit.
    let note = format!("{}{token} and more", "no ".repeat(163));
    let out = scrub_reason_text(&ScrubContext::default(), &note);
    assert_eq!(out.chars().count(), REASON_TEXT_MAX_CHARS);
    assert!(!out.contains("abc"), "{out}");
    assert!(out.ends_with(" [sync-token"), "{out}");
}

/// The preview says when the end of the note was cut off.
#[test]
fn a_cut_note_is_listed_as_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    kit::record_scoreboard(tmp.path(), "sess-1", &frame(), Some(6), &reads(Some(6))).unwrap();
    let lines = |text: &str| -> Vec<String> {
        let mut inp = input(tmp.path(), GameCategory::WrongStats);
        inp.text = text.to_string();
        let zip = build_game_report(&inp).unwrap();
        zip.left_out.iter().map(|l| l.preview_line()).collect()
    };
    assert_eq!(
        lines(&"no ".repeat(200)),
        ["End of the note left out: over 500 characters."]
    );
    // Long as typed, short once scrubbed: nothing is lost.
    assert!(lines(&"abcdefghij".repeat(60)).is_empty());
}
