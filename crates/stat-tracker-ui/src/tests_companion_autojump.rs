//! Auto-jump to Bans and picks at the lock, auto-return to Tonight at
//! match start and match end, and the fail-safe cases, from the status
//! file through `stage_from_status` / `apply_status` and `on_stage`.

use std::path::Path;

use crate::companion_keys::{apply_status, load_page_state, stage_from_status};
use crate::overlay_pages::{self, Page, PageState, Stage, on_stage};

const PID: u32 = 7;
const NOW: i64 = 10_000;

fn poll() -> std::time::Duration {
    stat_tracker::config::NEW_READER_POLL_INTERVAL
}

/// The first `seen` age that is no longer current.
fn stale_age() -> i64 {
    stat_tracker::companion_stage::seen_current_for_secs(poll()) + 1
}

fn write_raw(dir: &Path, text: &str) {
    std::fs::write(stat_tracker::ocr_status::status_path(dir), text).unwrap();
}

fn write_stage(dir: &Path, kind: &str, maps: &str, since: i64, seen: i64) {
    write_raw(
        dir,
        &format!(
            r#"{{"pid":{PID},"companion_stage":{{"kind":"{kind}","maps":{maps},"since":{since},"seen":{seen}}}}}"#
        ),
    );
}

const THREE: &str = r#"["Busan","Ilios","Lijiang Tower"]"#;
const TWO: &str = r#"["Busan","Ilios"]"#;

fn at(state: PageState, dir: &Path, now: i64, hold: bool) -> PageState {
    apply_status(state, dir, Some(PID), now, poll(), hold)
}

#[test]
fn the_jump_to_bans_and_picks_fires_on_a_locked_map() {
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
    assert_eq!(
        stage_from_status(dir.path(), Some(PID), NOW, poll()),
        Some(Stage::MapLocked { map_read: true })
    );
    let s = at(PageState::default(), dir.path(), NOW, false);
    assert_eq!(s.page, Page::BansAndPicks);
    assert!(!s.in_match);

    // A current hero select is no change: on ocr-v1 it can be the
    // in-match Assemble Your Team screen.
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "hero_select", "[]", NOW, NOW);
    assert_eq!(stage_from_status(dir.path(), Some(PID), NOW, poll()), None);
    assert_eq!(
        at(PageState::default(), dir.path(), NOW, false),
        PageState::default()
    );

    // The default reader: the vote has no names, so the page stays on
    // Tonight through the vote, then the lock jumps.
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "map_vote", "[]", NOW, NOW);
    let s = at(PageState::default(), dir.path(), NOW, false);
    assert_eq!(s.page, Page::Tonight);
    // The preferred-hero select does not jump; the ban does.
    write_stage(dir.path(), "hero_select", "[]", NOW + 20, NOW + 20);
    let s = at(s, dir.path(), NOW + 20, false);
    assert_eq!(s.page, Page::Tonight);
    write_stage(dir.path(), "hero_ban", "[]", NOW + 30, NOW + 30);
    let s = at(s, dir.path(), NOW + 30, false);
    assert_eq!(s.page, Page::BansAndPicks);

    // ocr-v1: the read vote, then the lock.
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "map_vote", THREE, NOW, NOW);
    let s = at(PageState::default(), dir.path(), NOW, false);
    assert_eq!(s.page, Page::MapVote);
    write_stage(dir.path(), "hero_ban", "[]", NOW + 20, NOW + 20);
    let s = at(s, dir.path(), NOW + 20, false);
    assert_eq!(s.page, Page::BansAndPicks);
}

#[test]
fn the_jump_is_suppressed_by_the_hold() {
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
    let s = at(PageState::default(), dir.path(), NOW, true);
    assert_eq!(s.page, Page::Tonight);
    let held = overlay_pages::safe_page(PageState::default());
    let s = at(held, dir.path(), NOW, false);
    assert_eq!(s.page, Page::Tonight);
    assert!(s.held);
}

#[test]
fn bans_and_picks_leaves_for_tonight_once_the_match_starts() {
    for hold in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
        // With the hold off the lock jumps; with it on the player stepped
        // there by key.
        let s = if hold {
            PageState {
                page: Page::BansAndPicks,
                ..at(PageState::default(), dir.path(), NOW, true)
            }
        } else {
            at(PageState::default(), dir.path(), NOW, false)
        };
        assert_eq!(s.page, Page::BansAndPicks, "hold={hold}");
        // Still current one second before the bound: it stays up.
        let still = at(s, dir.path(), NOW + stale_age() - 1, hold);
        assert_eq!(still.page, Page::BansAndPicks, "hold={hold}");
        // The lock screen is gone and nothing known followed: match start.
        assert_eq!(
            stage_from_status(dir.path(), Some(PID), NOW + stale_age(), poll()),
            Some(Stage::MatchStart)
        );
        let s = at(still, dir.path(), NOW + stale_age(), hold);
        assert_eq!(s.page, Page::Tonight, "hold={hold}");
        assert_eq!(s.stage, Stage::MatchStart);
        assert!(s.in_match);
        // Hours later the same stale lock changes nothing more.
        let mut later = s;
        later.page = Page::Matchup;
        assert_eq!(at(later, dir.path(), NOW + 36_000, hold), later);
    }

    // The safe-page hold set during the ban: still Tonight at the start.
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
    let s = at(PageState::default(), dir.path(), NOW, false);
    let held = overlay_pages::safe_page(s);
    let s = at(held, dir.path(), NOW + stale_age(), false);
    assert_eq!(s.page, Page::Tonight);
    assert!(s.held);
    assert!(s.in_match);
}

#[test]
fn in_match_clears_at_match_end_so_the_next_lock_advances_with_no_vote() {
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
    let s = at(PageState::default(), dir.path(), NOW, false);
    assert_eq!(s.page, Page::BansAndPicks);
    let s = at(s, dir.path(), NOW + stale_age(), false);
    assert!(s.in_match);
    assert_eq!(s.page, Page::Tonight);

    // A hero select mid-match (ocr-v1 reads Assemble Your Team) does not
    // put Bans and picks up.
    let mid = NOW + 400;
    write_stage(dir.path(), "hero_select", "[]", mid, mid);
    let s = at(s, dir.path(), mid, false);
    assert_eq!(s.page, Page::Tonight);
    assert!(s.in_match);
    let s = at(s, dir.path(), mid + stale_age(), false);
    assert_eq!(s.page, Page::Tonight);

    // The result is confirmed: the match is over.
    let end = NOW + 900;
    write_stage(dir.path(), "match_end", "[]", end, end);
    assert_eq!(
        stage_from_status(dir.path(), Some(PID), end, poll()),
        Some(Stage::MatchEnd)
    );
    let s = at(s, dir.path(), end, false);
    assert!(!s.in_match);
    assert_eq!(s.page, Page::Tonight);
    // A stale match end is no stage at all.
    assert_eq!(
        stage_from_status(dir.path(), Some(PID), end + stale_age(), poll()),
        None
    );

    // Next game, no vote detected (the vote screen was missed): the ban
    // jumps.
    let next = NOW + 1_200;
    write_stage(dir.path(), "hero_ban", "[]", next, next);
    let s = at(s, dir.path(), next, false);
    assert_eq!(s.page, Page::BansAndPicks);
}

#[test]
fn match_end_returns_a_hint_page_to_tonight() {
    let s = PageState {
        page: Page::Matchup,
        stage: Stage::MatchStart,
        in_match: true,
        ..PageState::default()
    };
    let s = on_stage(s, Stage::MatchEnd, false);
    assert_eq!(s.page, Page::Tonight);
    assert!(!s.in_match);
    // The same stage again does not pull a key-picked page back.
    let keyed = overlay_pages::next_page(s);
    assert_eq!(on_stage(keyed, Stage::MatchEnd, false), keyed);
}

#[test]
fn map_vote_does_not_come_back_when_vote_names_flap() {
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "map_vote", THREE, NOW, NOW);
    let s = at(PageState::default(), dir.path(), NOW, false);
    assert_eq!(s.page, Page::MapVote);
    // The player steps back to Tonight.
    let s = overlay_pages::previous_page(s);
    assert_eq!(s.page, Page::Tonight);
    write_stage(dir.path(), "map_vote", TWO, NOW, NOW + 2);
    let s = at(s, dir.path(), NOW + 2, false);
    assert_eq!(s.page, Page::Tonight);
    assert_eq!(s.stage, Stage::MapVote { maps_read: true });
    write_stage(dir.path(), "map_vote", THREE, NOW, NOW + 4);
    let s = at(s, dir.path(), NOW + 4, false);
    assert_eq!(s.page, Page::Tonight);
    write_stage(dir.path(), "map_vote", "[]", NOW, NOW + 6);
    let s = at(s, dir.path(), NOW + 6, false);
    write_stage(dir.path(), "map_vote", THREE, NOW, NOW + 8);
    let s = at(s, dir.path(), NOW + 8, false);
    assert_eq!(s.page, Page::Tonight);
    // The lock still jumps after the flapping vote.
    write_stage(dir.path(), "hero_ban", "[]", NOW + 20, NOW + 20);
    assert_eq!(at(s, dir.path(), NOW + 20, false).page, Page::BansAndPicks);
}

#[test]
fn an_unreadable_signal_leaves_the_page_and_never_opens_a_hint_page() {
    let pages = [
        Page::Tonight,
        Page::MapVote,
        Page::BansAndPicks,
        Page::Matchup,
    ];
    let lock = Stage::MapLocked { map_read: true };
    let cases: Vec<(&str, String)> = vec![
        ("no stage (old daemon)", format!(r#"{{"pid":{PID}}}"#)),
        ("not json", "{ not json".into()),
        ("empty object", "{}".into()),
        (
            "unknown kind",
            format!(
                r#"{{"pid":{PID},"companion_stage":{{"kind":"round_start","maps":[],"since":{NOW},"seen":{NOW}}}}}"#
            ),
        ),
        (
            "bad shape",
            format!(r#"{{"pid":{PID},"companion_stage":{{"kind":{{"x":1}},"since":"now"}}}}"#),
        ),
        (
            "stale read vote",
            format!(
                r#"{{"pid":{PID},"companion_stage":{{"kind":"map_vote","maps":{THREE},"since":0,"seen":{}}}}}"#,
                NOW - stale_age()
            ),
        ),
        (
            "stale match end",
            format!(
                r#"{{"pid":{PID},"companion_stage":{{"kind":"match_end","maps":[],"since":0,"seen":{}}}}}"#,
                NOW - stale_age()
            ),
        ),
        (
            "lock from the future",
            format!(
                r#"{{"pid":{PID},"companion_stage":{{"kind":"hero_ban","maps":[],"since":0,"seen":{}}}}}"#,
                NOW + 3_600
            ),
        ),
        (
            "other pid",
            format!(
                r#"{{"pid":{},"companion_stage":{{"kind":"hero_ban","maps":[],"since":{NOW},"seen":{NOW}}}}}"#,
                PID + 1
            ),
        ),
    ];
    for (name, text) in &cases {
        let dir = tempfile::tempdir().unwrap();
        write_raw(dir.path(), text);
        assert_eq!(
            stage_from_status(dir.path(), Some(PID), NOW, poll()),
            None,
            "{name}"
        );
        for page in pages {
            for (stage, in_match) in [
                (Stage::None, false),
                (lock, false),
                (Stage::MatchStart, true),
            ] {
                let state = PageState {
                    page,
                    stage,
                    in_match,
                    ..PageState::default()
                };
                assert_eq!(at(state, dir.path(), NOW, false), state, "{name} {page:?}");
            }
        }
    }

    // Missing file, and no live tracker pid with a current lock.
    let dir = tempfile::tempdir().unwrap();
    let start = PageState::default();
    assert_eq!(at(start, dir.path(), NOW, false), start);
    write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
    assert_eq!(
        apply_status(start, dir.path(), None, NOW, poll(), false),
        start
    );
    // A dead tracker (no live pid) with a stale lock: no change either.
    let up = PageState {
        page: Page::BansAndPicks,
        stage: lock,
        ..PageState::default()
    };
    assert_eq!(
        apply_status(up, dir.path(), None, NOW + stale_age(), poll(), false),
        up
    );
}

#[test]
fn a_stale_lock_at_startup_never_opens_a_hint_page() {
    // The GUI starts long after a lock was left in the file: match start,
    // which can only be Tonight.
    let dir = tempfile::tempdir().unwrap();
    write_stage(dir.path(), "hero_select", "[]", NOW - 3_000, NOW - 3_000);
    let s = at(PageState::default(), dir.path(), NOW, false);
    assert_eq!(s.page, Page::Tonight);
    assert_eq!(s.stage, Stage::MatchStart);
}

#[test]
fn a_new_vote_takes_bans_and_picks_back_to_tonight() {
    let up = PageState {
        page: Page::BansAndPicks,
        stage: Stage::MapLocked { map_read: true },
        ..PageState::default()
    };
    let s = on_stage(up, Stage::MapVote { maps_read: false }, false);
    assert_eq!(s.page, Page::Tonight);
    // With the hold on, a read vote cannot advance: still Tonight.
    let s = on_stage(up, Stage::MapVote { maps_read: true }, true);
    assert_eq!(s.page, Page::Tonight);
    let s = on_stage(up, Stage::MapVote { maps_read: true }, false);
    assert_eq!(s.page, Page::MapVote);
}

#[test]
fn the_overlay_tick_writes_the_jump_and_the_return_to_the_page_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("daemon.pid"), format!("{PID}\n")).unwrap();
    let cli = crate::cli::Cli {
        data_dir: dir.path().to_path_buf(),
        fixture: None,
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    };
    let mut overlay = crate::overlay::OverlayApp::load(&cli);
    let now = chrono::Utc::now().timestamp();
    write_stage(dir.path(), "hero_ban", "[]", now, now);
    overlay.refresh();
    assert_eq!(load_page_state(dir.path()).page, Page::BansAndPicks);

    // The lock went stale long ago: the next tick returns to Tonight.
    let old = now - 600;
    write_stage(dir.path(), "hero_ban", "[]", old, old);
    overlay.refresh();
    let state = load_page_state(dir.path());
    assert_eq!(state.page, Page::Tonight);
    assert!(state.in_match);
}

#[test]
fn a_lock_stays_current_for_10_s_on_the_new_reader_and_14_s_on_classic() {
    use stat_tracker::config::{CLASSIC_POLL_INTERVAL, NEW_READER_POLL_INTERVAL};
    for (poll, bound) in [(NEW_READER_POLL_INTERVAL, 10), (CLASSIC_POLL_INTERVAL, 14)] {
        assert_eq!(
            stat_tracker::companion_stage::seen_current_for_secs(poll),
            bound,
            "{poll:?}"
        );
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
        let up = apply_status(
            PageState::default(),
            dir.path(),
            Some(PID),
            NOW,
            poll,
            false,
        );
        assert_eq!(up.page, Page::BansAndPicks, "{poll:?}");
        // Seen `bound` seconds ago: still the lock, so nothing changes.
        let still = apply_status(up, dir.path(), Some(PID), NOW + bound, poll, false);
        assert_eq!(still, up, "{poll:?}");
        // One second more: match start, Tonight.
        assert_eq!(
            stage_from_status(dir.path(), Some(PID), NOW + bound + 1, poll),
            Some(Stage::MatchStart),
            "{poll:?}"
        );
        let s = apply_status(still, dir.path(), Some(PID), NOW + bound + 1, poll, false);
        assert_eq!(s.page, Page::Tonight, "{poll:?}");
        assert!(s.in_match, "{poll:?}");
    }
}

#[test]
fn the_overlay_tick_takes_the_bound_from_the_saved_reader_and_poll() {
    use stat_tracker::config::{CLASSIC_POLL_INTERVAL, NEW_READER_POLL_INTERVAL};
    // A lock last seen 12 s ago (13 s if the clock ticks over): past the
    // 10 s bound of a 1.5 s poll, inside the 14 s bound of a 4 s poll.
    let cases = [
        (
            "new reader, automatic",
            NEW_READER_POLL_INTERVAL,
            Page::Tonight,
        ),
        (
            "ocr-v1, automatic",
            CLASSIC_POLL_INTERVAL,
            Page::BansAndPicks,
        ),
        (
            "new reader, poll_interval_ms 4000",
            std::time::Duration::from_millis(4_000),
            Page::BansAndPicks,
        ),
    ];
    for (name, poll, want) in cases {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("daemon.pid"), format!("{PID}\n")).unwrap();
        let cli = crate::cli::Cli {
            data_dir: dir.path().to_path_buf(),
            fixture: None,
            seasons_url: None,
            companion: true,
            help: false,
            version: false,
            replace: false,
        };
        let mut overlay = crate::overlay::OverlayApp::load(&cli);
        overlay.poll = poll;
        let up = PageState {
            page: Page::BansAndPicks,
            stage: Stage::MapLocked { map_read: true },
            ..PageState::default()
        };
        crate::companion_keys::save_page_state(dir.path(), up).unwrap();
        let seen = chrono::Utc::now().timestamp() - 12;
        write_stage(dir.path(), "hero_ban", "[]", seen, seen);
        overlay.refresh();
        assert_eq!(load_page_state(dir.path()).page, want, "{name}");
    }
}

#[test]
fn a_page_file_with_a_stage_this_build_does_not_know_keeps_the_hold() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("companion_page.json"),
        r#"{"page":"tonight","held":true,"stage":"round_start","in_match":true}"#,
    )
    .unwrap();
    let state = load_page_state(dir.path());
    assert!(state.held);
    assert!(state.in_match);
    assert_eq!(state.page, Page::Tonight);
    assert_eq!(state.stage, Stage::None);
    // An older file with no stage at all loads too.
    std::fs::write(
        dir.path().join("companion_page.json"),
        r#"{"page":"tonight","held":true,"in_match":false}"#,
    )
    .unwrap();
    assert!(load_page_state(dir.path()).held);
    // This build's new stage round-trips.
    let end = PageState {
        stage: Stage::MatchEnd,
        held: true,
        ..PageState::default()
    };
    crate::companion_keys::save_page_state(dir.path(), end).unwrap();
    assert_eq!(load_page_state(dir.path()), end);
}

/// Site review blocker on the auto-jump: on ocr-v1 the in-match hero select
/// (Assemble Your Team) is published as `hero_select`, and `in_match` is
/// false when no lock went stale earlier in the match. A current
/// `hero_select` must never raise Bans and picks.
mod hero_select_never_raises_bans_and_picks {
    use super::*;

    #[test]
    fn quick_play_vote_then_in_match_hero_select() {
        // Quick Play: a map vote, the start-of-match select missed, then a
        // mid-match hero swap on Assemble Your Team, with no stale lock
        // between.
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "map_vote", THREE, NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::MapVote);
        assert!(!s.in_match);
        let mid = NOW + 300;
        write_stage(dir.path(), "hero_select", "[]", mid, mid);
        let s = at(s, dir.path(), mid, false);
        assert_eq!(s.page, Page::MapVote);
        assert!(!s.in_match);
        // The select screen leaves with nothing known after it: match
        // start, Tonight.
        let s = at(s, dir.path(), mid + stale_age(), false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MatchStart);
        // No ban was seen, so the in-match flag stays clear. Tonight is
        // still the page, and a later ban in a game that has one can jump.
        assert!(!s.in_match);
    }

    #[test]
    fn backfill_join_on_the_in_match_hero_select() {
        // Backfill: the player joins a running match on Assemble Your Team.
        // Nothing earlier is in the page state.
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "hero_select", "[]", NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s, PageState::default());
    }

    #[test]
    fn hero_select_after_a_confirmed_match_end() {
        // A confirmed result, then a hero select (ocr-v1 Assemble Your
        // Team) with no stale lock between.
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::BansAndPicks);
        let s = at(s, dir.path(), NOW + stale_age(), false);
        assert!(s.in_match);
        let end = NOW + 900;
        write_stage(dir.path(), "match_end", "[]", end, end);
        let s = at(s, dir.path(), end, false);
        assert_eq!(s.stage, Stage::MatchEnd);
        assert!(!s.in_match);
        assert_eq!(s.page, Page::Tonight);
        let select = end + 60;
        write_stage(dir.path(), "hero_select", "[]", select, select);
        let s = at(s, dir.path(), select, false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MatchEnd);
        assert!(!s.in_match);
        // The select screen leaves with nothing known after it: match
        // start, Tonight. No ban has been applied since match end, so
        // in_match stays clear and the next game's ban can still jump.
        let gone = select + stale_age();
        assert_eq!(
            stage_from_status(dir.path(), Some(PID), gone, poll()),
            Some(Stage::MatchStart)
        );
        let s = at(s, dir.path(), gone, false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MatchStart);
        assert!(!s.in_match);
        let next_ban = gone + 20;
        write_stage(dir.path(), "hero_ban", "[]", next_ban, next_ban);
        let s = at(s, dir.path(), next_ban, false);
        assert_eq!(s.page, Page::BansAndPicks);
        assert!(!s.in_match);
    }

    #[test]
    fn a_real_pre_game_ban_flow_still_jumps() {
        // Competitive pre-game: read vote, preferred-hero select, ban.
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "map_vote", THREE, NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::MapVote);
        write_stage(dir.path(), "hero_select", "[]", NOW + 15, NOW + 15);
        let s = at(s, dir.path(), NOW + 15, false);
        assert_eq!(s.page, Page::MapVote);
        write_stage(dir.path(), "hero_ban", "[]", NOW + 25, NOW + 25);
        let s = at(s, dir.path(), NOW + 25, false);
        assert_eq!(s.page, Page::BansAndPicks);
        assert!(!s.in_match);
        // The final hero select (Assemble Your Team, after the ban) leaves
        // Bans and picks up while it is on screen.
        write_stage(dir.path(), "hero_select", "[]", NOW + 40, NOW + 40);
        let s = at(s, dir.path(), NOW + 40, false);
        assert_eq!(s.page, Page::BansAndPicks);
        // It leaves: match start, Tonight.
        let s = at(s, dir.path(), NOW + 40 + stale_age(), false);
        assert_eq!(s.page, Page::Tonight);
        assert!(s.in_match);
    }

    #[test]
    fn a_preferred_hero_select_that_goes_stale_before_the_ban_still_jumps() {
        // A select to ban gap longer than the bound reads as match start
        // and returns to Tonight, but no ban has been seen yet, so the
        // ban that follows still jumps to Bans and picks (#1202).
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "map_vote", THREE, NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::MapVote);
        let select = NOW + 15;
        write_stage(dir.path(), "hero_select", "[]", select, select);
        let s = at(s, dir.path(), select, false);
        assert_eq!(s.page, Page::MapVote);
        assert!(!s.in_match);
        // The daemon reads no known screen between the select and the ban
        // for longer than the bound: the select goes stale.
        let s = at(s, dir.path(), select + stale_age(), false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MatchStart);
        assert!(!s.in_match);
        // The ban then comes up and jumps.
        let ban = select + stale_age() + 2;
        write_stage(dir.path(), "hero_ban", "[]", ban, ban);
        let s = at(s, dir.path(), ban, false);
        assert_eq!(s.page, Page::BansAndPicks);
        assert_eq!(s.stage, Stage::MapLocked { map_read: true });
        assert!(!s.in_match);
    }

    #[test]
    fn map_vote_then_preferred_hero_then_a_12s_gap_then_the_ban_jumps() {
        // Live pre-game (#1202): map vote, Preferred Hero, then a gap of
        // 12 s or more before the ban. The gap is past the new reader's
        // 10 s bound, so the select goes stale first.
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "map_vote", THREE, NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::MapVote);
        let select = NOW + 7;
        write_stage(dir.path(), "hero_select", "[]", select, select);
        let s = at(s, dir.path(), select, false);
        assert_eq!(s.page, Page::MapVote);
        let gap = 12i64;
        assert!(gap >= stale_age());
        let s = at(s, dir.path(), select + gap, false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MatchStart);
        assert!(!s.in_match);
        let ban = select + gap;
        write_stage(dir.path(), "hero_ban", "[]", ban, ban);
        let s = at(s, dir.path(), ban, false);
        assert_eq!(s.page, Page::BansAndPicks);
        assert!(!s.in_match);
    }

    #[test]
    fn a_stale_hero_ban_returns_to_tonight_and_does_not_rejump() {
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::BansAndPicks);
        assert!(!s.in_match);
        let s = at(s, dir.path(), NOW + stale_age(), false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MatchStart);
        assert!(s.in_match);
        // The same stale ban on a later tick is still match start, which
        // is already applied, so the page stays on Tonight.
        let later = at(s, dir.path(), NOW + stale_age() + 30, false);
        assert_eq!(later, s);
        // A current ban after that real match start does not jump again.
        let mid = NOW + 400;
        write_stage(dir.path(), "hero_ban", "[]", mid, mid);
        let s = at(s, dir.path(), mid, false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MapLocked { map_read: true });
        assert!(s.in_match);
    }

    #[test]
    fn hold_and_keys_still_win_after_a_stale_preferred_hero() {
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "map_vote", THREE, NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        let select = NOW + 15;
        write_stage(dir.path(), "hero_select", "[]", select, select);
        let s = at(s, dir.path(), select, false);
        let s = at(s, dir.path(), select + stale_age(), false);
        assert_eq!(s.page, Page::Tonight);
        assert!(!s.in_match);

        let held = overlay_pages::safe_page(s);
        let ban = select + stale_age() + 2;
        write_stage(dir.path(), "hero_ban", "[]", ban, ban);
        let blocked = at(held, dir.path(), ban, false);
        assert_eq!(blocked.page, Page::Tonight);
        assert!(blocked.held);
        assert_eq!(blocked.stage, Stage::MapLocked { map_read: true });

        // Hold the stream page also keeps Tonight when the ban arrives.
        let held_setting = at(s, dir.path(), ban, true);
        assert_eq!(held_setting.page, Page::Tonight);
        assert!(!held_setting.in_match);

        // Next page lifts the hold; a later ban is a new stage only if
        // the held tick did not already record the lock. After the hold
        // blocked the jump, the lock is already the stage, so the same
        // ban does not pull Bans and picks up. Stepping with next page
        // still works.
        let stepped = overlay_pages::next_page(blocked);
        assert!(!stepped.held);
        assert_eq!(stepped.page, Page::MapVote);
        assert_eq!(at(stepped, dir.path(), ban, false).page, Page::MapVote);
    }

    #[test]
    fn a_mid_match_hero_swap_leaves_a_key_picked_page() {
        // Pins today's behaviour (#1206 nit 16): a current hero select is
        // no stage, and once it goes stale it is the match start already
        // applied, so a page the player stepped to by key mid-match stays.
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), "hero_ban", "[]", NOW, NOW);
        let s = at(PageState::default(), dir.path(), NOW, false);
        assert_eq!(s.page, Page::BansAndPicks);
        let s = at(s, dir.path(), NOW + stale_age(), false);
        assert_eq!(s.page, Page::Tonight);
        assert_eq!(s.stage, Stage::MatchStart);
        // The player steps back to Matchup by key.
        let keyed = overlay_pages::previous_page(s);
        assert_eq!(keyed.page, Page::Matchup);
        // A hero swap on Assemble Your Team: on screen, then gone.
        let swap = NOW + 400;
        write_stage(dir.path(), "hero_select", "[]", swap, swap);
        assert_eq!(at(keyed, dir.path(), swap, false), keyed);
        assert_eq!(
            stage_from_status(dir.path(), Some(PID), swap + stale_age(), poll()),
            Some(Stage::MatchStart)
        );
        assert_eq!(at(keyed, dir.path(), swap + stale_age(), false), keyed);
    }
}

#[test]
fn remembered_maps_do_not_auto_advance_or_leave_tonight() {
    let dir = tempfile::tempdir().unwrap();
    let pid = std::process::id();
    let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
    let now = chrono::Utc::now().timestamp();
    let body = serde_json::json!({
        "ow_pid": pid,
        "ow_start_ticks": ticks,
        "vote_maps": ["Havana", "Busan", "Rialto"],
        "locked_map": "Havana",
        "updated_at": now,
    });
    std::fs::write(
        dir.path().join(stat_tracker::companion_game::FILE_NAME),
        serde_json::to_vec(&body).unwrap(),
    )
    .unwrap();
    let start = PageState::default();
    assert_eq!(start.page, Page::Tonight);
    assert_eq!(
        apply_status(start, dir.path(), Some(PID), now, poll(), false),
        start,
        "remembered maps must not auto-open a hint page"
    );
}
