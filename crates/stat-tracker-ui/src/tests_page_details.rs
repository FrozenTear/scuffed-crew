//! The pages agree about one game and one session, and a page left open
//! past midnight moves on with the day.

use chrono::{DateTime, Duration, Local, TimeZone, Utc};
use stat_tracker::model::HeroSegment;

use crate::app::{Message, TrackerApp};
use crate::chrome::texts_of;
use crate::games_detail::main_hero;
use crate::games_detail::tests::{game, seg};
use crate::games_rows::Focus;
use crate::games_table::Msg;
use crate::model::{Game, Outcome};
use crate::overview_main::{is_tonight, session_label, since_line};

/// A game with Tab reads from `start` to `end`.
fn played(id: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Game {
    let mut g = game(id, "Mei", 20, 9000, end);
    g.segments = vec![seg(0, "Mei", 4, true, start, end)];
    g
}

fn local(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Local
        .with_ymd_and_hms(2026, 10, day, h, m, 0)
        .unwrap()
        .with_timezone(&Utc)
}

fn session(newest_first: &[Game]) -> crate::aggregate::SessionGroup {
    let refs: Vec<&Game> = newest_first.iter().collect();
    crate::aggregate::group_by_session_gap(&refs, Duration::hours(3)).remove(0)
}

#[test]
fn an_idle_window_leaves_tonight_when_the_day_is_over() {
    let (_dir, mut app) = crate::fixtures::test_app();
    let at = Utc::now() - Duration::days(3);
    app.games = vec![played("s1", at - Duration::minutes(12), at)];
    // A live window: its clock stands at the last saved game.
    app.fixture = None;
    app.snapshot_mtime = Some(std::time::SystemTime::now());
    app.clock = at;
    let card = texts_of(crate::overview_main::view(&app, Some(&session(&app.games))));
    assert!(!card.contains(&"TONIGHT".to_string()), "{card:?}");
    assert!(
        card.iter().any(|t| t.starts_with("LAST SESSION")),
        "{card:?}"
    );
    let day = at.with_timezone(&Local).format("%b %-d").to_string();
    let bar = texts_of(crate::nav::top_bar(&app, 1900.0));
    assert!(bar.iter().any(|t| t.contains(&day)), "{day}: {bar:?}");
}

/// The classic Overview keeps the evening past midnight, until 05:00.
#[test]
fn the_classic_tonight_shelf_keeps_the_evening_past_midnight() {
    let (_dir, mut app) = crate::fixtures::test_app();
    app.nav_style = crate::nav::NavStyle::ClassicSidebar;
    app.games = vec![played("s1", local(18, 23, 30), local(18, 23, 50))];
    for (now, empty) in [
        (local(19, 0, 5), false),
        (local(19, 4, 59), false),
        (local(19, 5, 0), true),
    ] {
        app.clock = now;
        let page = texts_of(crate::overview::view(&app, 1200.0));
        let said = page.iter().any(|t| t == crate::overview::TONIGHT_EMPTY);
        assert_eq!(said, empty, "{now}: {page:?}");
    }
    // A game after midnight is the evening before's, not the next one's.
    let late = [played("s2", local(19, 0, 10), local(19, 0, 30))];
    let tonight = |now| crate::overview::tonight_games(&late, now).len();
    assert_eq!(tonight(local(18, 23, 0)), 1);
    assert_eq!(tonight(local(19, 20, 0)), 0);
}

#[test]
fn overview_and_games_start_a_session_at_the_same_minute() {
    let games = [
        played("s2", local(18, 20, 30), local(18, 20, 50)),
        played("s1", local(18, 20, 0), local(18, 20, 20)),
    ];
    let refs: Vec<&Game> = games.iter().collect();
    let head = crate::games_sessions::session_head_in(&refs, 2, None, &Local);
    assert!(head.title.ends_with("20:00 to 20:50"), "{}", head.title);
    assert!(head.summary.ends_with("50 min"), "{}", head.summary);
    assert_eq!(since_line(&session(&games)), "Since 20:00 · 50 min");

    // A game that began before 05:00 belongs to the night before, also when
    // its last Tab came later.
    let dawn = session(&[played("s3", local(19, 4, 50), local(19, 5, 10))]);
    assert!(is_tonight(&dawn, local(18, 23, 0)));
    assert_eq!(
        session_label(&dawn, local(25, 12, 0)),
        "Last session · Sunday night"
    );
}

/// Three lone Mercy reads are not confirmed, so they do not outvote Ana's
/// confirmed run in the open panel either.
#[test]
fn the_panel_names_the_hero_its_row_names() {
    let mut row = crate::fixtures_games::snapshot().matches.remove(0);
    row.corrected_hero = None;
    row.edited_fields.clear();
    let run = |hero: &str, minute: i64, snapshots: u32| HeroSegment {
        hero: hero.into(),
        role: "Support".into(),
        first_seen: (local(18, 20, 0) + Duration::minutes(minute)).into(),
        last_seen: (local(18, 20, 0) + Duration::minutes(minute + 1)).into(),
        snapshots,
        confirmed: snapshots > 1,
        resolution: None,
    };
    row.heroes_played = vec![
        run("Mercy", 0, 1),
        run("Ana", 2, 2),
        run("Mercy", 4, 1),
        run("Kiriko", 6, 1),
        run("Mercy", 8, 1),
    ];
    let g = Game::from_match(&row);
    assert_eq!(g.display_hero(), "Ana");
    assert_eq!(main_hero(&g), "Ana");
}

/// Two imported games, with no session id, on the Games tab.
fn imported() -> (tempfile::TempDir, TrackerApp) {
    let dir = tempfile::tempdir().unwrap();
    let mut cli = crate::fixtures::test_cli(dir.path());
    cli.fixture = Some(crate::cli::FixtureKind::Games);
    let mut app = TrackerApp::new(cli).0;
    app.nav_style = crate::nav::NavStyle::TopTabs;
    let at = app.games[0].played_at;
    app.games = vec![
        game("", "Mei", 20, 9000, at),
        game("", "Ana", 10, 4000, at - Duration::minutes(20)),
    ];
    assert!(app.games.iter().all(|g| g.outcome == Outcome::Win));
    (dir, app)
}

/// How many open panels the Games tab draws.
fn open_panels(app: &TrackerApp) -> usize {
    texts_of(crate::games_table::view(app, 1366.0, &[], &[]))
        .iter()
        .filter(|t| *t == "Delete game")
        .count()
}

#[test]
fn opening_one_imported_game_opens_only_that_one() {
    let (_dir, mut app) = imported();
    assert_eq!(open_panels(&app), 0);
    let key = app.games[1].row_key().into_owned();
    let _ = app.update(Message::ToggleGame(key.clone()));
    assert_eq!(open_panels(&app), 1);
    // Another message keeps it open: the key is still a drawn row.
    let _ = app.update(Message::Games(Msg::ToggleFilters));
    assert_eq!(app.expanded.as_deref(), Some(key.as_str()));
    let _ = app.update(Message::ToggleEdit);
    assert!(app.editing);
    assert_eq!(app.edit.elims, "10", "the open game's own numbers");
}

/// The key only names the row: nothing is queued for it.
#[test]
fn deleting_an_imported_game_is_still_refused() {
    let (_dir, mut app) = imported();
    let _ = app.update(Message::ToggleGame(app.games[1].row_key().into_owned()));
    for key in [Msg::DeleteKey, Msg::Tab, Msg::Enter] {
        let _ = app.update(Message::Games(key));
    }
    assert!(crate::commands::queued(&app.data_dir).is_empty());
    assert_eq!(app.games.len(), 2);
    assert_eq!(app.games_tab.focus, Focus::ConfirmDelete);
    let toast = app.toast.clone().unwrap_or_default();
    assert!(toast.contains(crate::commands::NO_SESSION_ID), "{toast}");
}
