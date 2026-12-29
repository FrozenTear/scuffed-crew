use super::*;
use crate::cli::FixtureKind;
use crate::model::{Game, Outcome, Role};
use crate::overlay_pages::{Page, PageState};
use chrono::{TimeZone, Utc};
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

struct LiveDaemon {
    child: Child,
    pid: u32,
}

impl LiveDaemon {
    fn start(dir: &Path) -> Self {
        let bin = dir.join("scuffed-stat-tracker");
        std::fs::copy("/usr/bin/sleep", &bin).unwrap();
        let child = Command::new(&bin).arg("60").spawn().unwrap();
        let pid = child.id();
        let ticks = stat_tracker::proc_id::proc_start_ticks(pid);
        std::fs::write(
            dir.join("daemon.pid"),
            stat_tracker::proc_id::format_pid_record(pid, ticks),
        )
        .unwrap();
        Self { child, pid }
    }

    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LiveDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn bans_json(slots: &[(&str, &str)]) -> String {
    let list: Vec<String> = slots
        .iter()
        .map(|(hero, team)| format!(r#"{{"value":"{hero}","confidence":0.9,"team":"{team}"}}"#))
        .collect();
    format!(
        r#"{{"layout":"plain","bans":[{}],"lobby_ban":null,"picks":[],"ban_vote":[],"bans_picks_recognizer":"cv-v1"}}"#,
        list.join(",")
    )
}

fn game(id: &str, hero: &str, map: &str, outcome: Outcome, bans: Option<String>) -> Game {
    Game {
        session_id: id.into(),
        hero: hero.into(),
        map_name: map.into(),
        role: Role::Damage,
        outcome,
        elims: 1,
        deaths: 1,
        assists: 1,
        damage: 1,
        healing: 0,
        mitigation: 0,
        played_at: Utc.with_ymd_and_hms(2026, 10, 1, 18, 0, 0).unwrap(),
        edited: false,
        edited_fields: Vec::new(),
        ocr: crate::model::GameOcr::default(),
        segments: Vec::new(),
        upload_reject: None,
        suspect_fields: Vec::new(),
        synced: false,
        recognizer: String::new(),
        bans_picks: bans,
        bans_picks_status: None,
        queue_title: None,
        rank_update: None,
        rank_slot: None,
        team_size: None,
        match_times: None,
        teammate_heroes: None,
        account: None,
    }
}

fn play(id: &str, hero: &str, map: &str, wins: usize, losses: usize) -> Vec<Game> {
    (0..wins + losses)
        .map(|i| {
            game(
                &format!("{id}-{i}"),
                hero,
                map,
                if i < wins {
                    Outcome::Win
                } else {
                    Outcome::Loss
                },
                None,
            )
        })
        .collect()
}

fn banned(id: &str, map: &str, hero: &str, team: &str, wins: usize, losses: usize) -> Vec<Game> {
    (0..wins + losses)
        .map(|i| {
            game(
                &format!("{id}-{i}"),
                "Mercy",
                map,
                if i < wins {
                    Outcome::Win
                } else {
                    Outcome::Loss
                },
                Some(bans_json(&[(hero, team)])),
            )
        })
        .collect()
}

fn page(games: &[Game], map: Option<&str>, hero: Option<&str>) -> MatchupPage {
    build_page(games, map, hero, true)
}

#[test]
fn filled_page_shows_map_hero_rate_and_ban_hints() {
    let mut games = play("w", "Widowmaker", "Circuit Royal", 12, 7);
    games.extend(banned("k-own", "Circuit Royal", "kiriko", "own", 6, 0));
    games.extend(banned("k-en", "Circuit Royal", "kiriko", "enemy", 2, 5));
    games.extend(banned("a", "Circuit Royal", "ana", "enemy", 6, 4));
    let p = page(&games, Some("Circuit Royal"), Some("Widowmaker"));
    let locked = p.locked.as_ref().expect("locked");
    assert_eq!(locked.name, "Circuit Royal");
    assert_eq!(locked.mode, "Escort");
    let play = p.play.as_ref().expect("play");
    assert_eq!(play.hero, "Widowmaker");
    assert_eq!(play.chip, "Widow");
    assert_eq!(play.record, "12-7");
    assert_eq!(play.rate, Some(63));
    assert_eq!(p.hints[0].hero, "Kiriko");
    assert_eq!(p.hints[0].rate, Some(62));
    assert_eq!(p.hints[0].your_ban, 6);
    let strings = page_strings(&p);
    assert!(strings.iter().any(|s| s == "Circuit Royal"));
    assert!(strings.iter().any(|s| s == "Escort · playing Widowmaker"));
    assert!(strings.iter().any(|s| s == "Widow"));
    assert!(strings.iter().any(|s| s == "63%"));
    assert!(strings.iter().any(|s| s == "Kiriko"));
    assert!(
        strings
            .iter()
            .any(|s| s.contains("not a suggestion of who to ban"))
    );
    let _ = view(&p);
    assert!(body_height(&p) > 80);
}

#[test]
fn under_floor_hides_the_percent_and_shows_all_maps() {
    let mut games = play("cr", "Widowmaker", "Circuit Royal", 2, 1);
    games.extend(play("hav", "Widowmaker", "Havana", 6, 4));
    let p = page(&games, Some("Circuit Royal"), Some("Widowmaker"));
    let play = p.play.as_ref().expect("play");
    assert_eq!(play.rate, None);
    assert_eq!(
        play.under_floor.as_deref(),
        Some("Not enough games (3 of 5)")
    );
    assert_eq!(play.all_maps.as_deref(), Some("All maps: 62%"));
    let strings = page_strings(&p);
    assert!(!strings.iter().any(|s| s.contains("67%") || s == "3 of 5"));
    assert!(strings.iter().any(|s| s == "Not enough games (3 of 5)"));
}

#[test]
fn all_maps_under_ten_uses_the_small_sample_phrase() {
    let games = play("cr", "Sojourn", "Circuit Royal", 1, 1);
    let p = page(&games, Some("Circuit Royal"), Some("Sojourn"));
    let play = p.play.as_ref().expect("play");
    assert_eq!(
        play.all_maps.as_deref(),
        Some("All maps: not enough games (2 of 10)")
    );
}

#[test]
fn unknown_map_or_hero_shows_plain_empty_copy() {
    let games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    let missing_map = page(&games, None, Some("Widowmaker"));
    assert_eq!(missing_map.missing_map.as_deref(), Some(MAP_NOT_READ));
    assert!(missing_map.locked.is_none());
    assert!(missing_map.play.is_none());
    assert_eq!(page_strings(&missing_map), vec![MAP_NOT_READ.to_string()]);
    let unknown_map = page(&games, Some("Atlantis"), Some("Widowmaker"));
    assert_eq!(unknown_map.missing_map.as_deref(), Some(MAP_NOT_READ));

    let no_history = page(&[], Some("Circuit Royal"), None);
    assert_eq!(no_history.missing_hero.as_deref(), Some(HERO_NOT_READ));
    assert!(no_history.play.is_none());
    assert!(no_history.locked.is_some());
    let strings = page_strings(&no_history);
    assert!(strings.iter().any(|s| s == HERO_NOT_READ));
    assert!(!strings.is_empty());
}

#[test]
fn most_played_hero_fills_in_when_the_current_hero_is_unknown() {
    let mut games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    games.extend(play("a", "Ashe", "Circuit Royal", 2, 1));
    let p = page(&games, Some("Circuit Royal"), None);
    let play = p.play.as_ref().expect("most played");
    assert_eq!(play.hero, "Widowmaker");
    assert_eq!(play.rate, Some(63));
}

#[test]
fn hidden_sections_and_roadmap_copy_stay_off_the_card() {
    let games = crate::fixtures_companion::sample_games();
    let p = page(
        &games,
        Some(crate::fixtures_companion::LOCKED_MAP),
        Some(SAMPLE_HERO),
    );
    let strings = page_strings(&p);
    for banned in [
        "Against",
        "teammate",
        "pairing",
        "ship in 0.8",
        "coming soon",
        "placeholder",
        "should ban",
        "best ban",
        "Overwatch 2",
    ] {
        assert!(
            !strings.iter().any(|s| s
                .to_ascii_lowercase()
                .contains(&banned.to_ascii_lowercase())),
            "{banned} in {strings:?}"
        );
    }
    assert!(p.missing_map.is_none());
}

#[test]
fn copy_has_no_dashes_and_never_suggests_a_ban() {
    let src = include_str!("overlay_matchup.rs");
    for (i, line) in src.lines().enumerate() {
        assert!(
            !line.contains('\u{2014}') && !line.contains('\u{2013}'),
            "overlay_matchup.rs:{}: {line}",
            i + 1
        );
        let lower = line.to_ascii_lowercase();
        assert!(
            !lower.contains("should ban") && !lower.contains("best ban"),
            "overlay_matchup.rs:{}: {line}",
            i + 1
        );
    }
    let games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    let p = page(&games, Some("Circuit Royal"), Some("Widowmaker"));
    for s in page_strings(&p) {
        assert!(!s.contains('\u{2014}') && !s.contains('\u{2013}'), "{s}");
        let lower = s.to_ascii_lowercase();
        assert!(
            !lower.contains("should ban") && !lower.contains("best ban"),
            "{s}"
        );
    }
}

#[test]
fn stadium_games_never_count_in_matchup_averages() {
    let mut games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    games.extend(play(
        "stad",
        "Widowmaker",
        "Wuxing University - Water College",
        10,
        0,
    ));
    let p = page(&games, Some("Circuit Royal"), Some("Widowmaker"));
    let play = p.play.as_ref().expect("play");
    assert_eq!(play.record, "5-3");
    assert_eq!(play.rate, Some(63));
}

#[test]
fn ban_hints_reuse_the_bans_page_ranking() {
    let mut games = banned("k-own", "Circuit Royal", "kiriko", "own", 6, 0);
    games.extend(banned("k-en", "Circuit Royal", "kiriko", "enemy", 2, 5));
    games.extend(banned("a", "Circuit Royal", "ana", "enemy", 6, 4));
    let matchup = page(&games, Some("Circuit Royal"), Some("Mercy"));
    let bans = overlay_bans::build_page(&games, Some("Circuit Royal"), true, false);
    assert_eq!(matchup.hints, bans.hints);
    assert_eq!(matchup.hint_intro, bans.hint_intro);
}

fn write_status(dir: &Path, pid: u32, kind: &str, maps: &str, seen: i64) {
    write_status_since(dir, pid, kind, maps, seen, seen);
}

fn write_status_since(dir: &Path, pid: u32, kind: &str, maps: &str, since: i64, seen: i64) {
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir),
        format!(
            r#"{{"pid":{pid},"companion_stage":{{"kind":"{kind}","maps":{maps},"since":{since},"seen":{seen}}}}}"#
        ),
    )
    .unwrap();
}

fn write_active(dir: &Path, map: &str, hero: &str, outcome: &str, last: DateTime<Utc>) {
    write_active_opened(dir, map, hero, outcome, last, last);
}

fn write_active_opened(
    dir: &Path,
    map: &str,
    hero: &str,
    outcome: &str,
    last: DateTime<Utc>,
    opened: DateTime<Utc>,
) {
    let body = serde_json::json!({
        "session_id": "live-1",
        "outcome": outcome,
        "map": map,
        "opened_at": opened.to_rfc3339(),
        "last_activity": last.to_rfc3339(),
        "hero_auth": { "accepted_hero": hero }
    });
    std::fs::write(dir.join("active_game.json"), body.to_string()).unwrap();
}

fn write_lock_session(dir: &Path, pid: u32, session: &str, map: &str) {
    let body = serde_json::json!({
        "pid": pid,
        "session_id": session,
        "map": map
    });
    std::fs::write(dir.join("companion_lock_session.json"), body.to_string()).unwrap();
}

fn write_hud_hero(dir: &Path, pid: u32, session: &str, hero: &str) {
    let body = serde_json::json!({
        "pid": pid,
        "session_id": session,
        "hero": hero
    });
    std::fs::write(dir.join("companion_hud_hero.json"), body.to_string()).unwrap();
}

fn write_open_session(dir: &Path, opened: DateTime<Utc>) {
    let body = serde_json::json!({
        "session_id": "live-1",
        "outcome": "unknown",
        "opened_at": opened.to_rfc3339(),
        "last_activity": opened.to_rfc3339(),
        "awaiting_first_board": true
    });
    std::fs::write(dir.join("active_game.json"), body.to_string()).unwrap();
}

#[test]
fn live_lock_and_in_match_active_game_keep_map_and_hero() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let daemon = LiveDaemon::start(dir.path());
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        ts,
    );
    write_active(dir.path(), "Circuit Royal", "Widowmaker", "unknown", now);
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(map.as_deref(), Some("Circuit Royal"));
    assert_eq!(hero.as_deref(), Some("Widowmaker"));

    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
    );
    write_active(dir.path(), "Havana", "Ana", "unknown", now);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        map.as_deref(),
        Some("Havana"),
        "in-match map comes from the live unfinished game"
    );
    assert_eq!(hero.as_deref(), Some("Ana"));
}

#[test]
fn stale_lock_carries_the_map_until_the_first_tab() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    let opened = DateTime::<Utc>::from_timestamp(stale, 0).unwrap();
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    write_open_session(dir.path(), opened);
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        map.as_deref(),
        Some("Circuit Royal"),
        "the lock map carries into the match before Tab"
    );
    assert_eq!(
        hero, None,
        "hero stays unknown until the live game names it"
    );

    write_active(dir.path(), "Circuit Royal", "Widowmaker", "unknown", now);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(map.as_deref(), Some("Circuit Royal"));
    assert_eq!(
        hero.as_deref(),
        Some("Widowmaker"),
        "hero carries once the live game knows it"
    );
}

#[test]
fn carried_lock_drops_when_the_match_ends() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let ts = Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    write_open_session(
        dir.path(),
        DateTime::<Utc>::from_timestamp(stale, 0).unwrap(),
    );
    write_status(dir.path(), daemon.pid, "match_end", "[]", ts);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!((map, hero), (None, None));
}

#[test]
fn carried_lock_drops_when_a_new_map_vote_starts() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let ts = Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_select",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    write_open_session(
        dir.path(),
        DateTime::<Utc>::from_timestamp(stale, 0).unwrap(),
    );
    write_status(
        dir.path(),
        daemon.pid,
        "map_vote",
        r#"["Havana","Ilios","Busan"]"#,
        ts,
    );
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!((map, hero), (None, None));
}

#[test]
fn carried_lock_drops_when_the_daemon_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let ts = Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    write_open_session(
        dir.path(),
        DateTime::<Utc>::from_timestamp(stale, 0).unwrap(),
    );
    std::fs::write(dir.path().join("daemon.pid"), "8\n").unwrap();
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        (map, hero),
        (None, None),
        "status pid is not the new daemon"
    );
}

#[test]
fn missed_match_end_does_not_carry_a_leftover_lock() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let ts = Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        (map, hero),
        (None, None),
        "a leftover lock with no open session is not this game"
    );
}

#[test]
fn later_game_with_no_pregame_does_not_show_the_previous_map() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    write_active(dir.path(), "Circuit Royal", "Widowmaker", "victory", now);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        (map, hero),
        (None, None),
        "a later game with no new lock does not keep the previous map"
    );
}

#[test]
fn unsealed_live_session_still_shows_without_a_newer_game_signal() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Havana"]"#,
        ts,
        ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1,
    );
    write_active_opened(
        dir.path(),
        "Circuit Royal",
        "Widowmaker",
        "unknown",
        now,
        now - chrono::TimeDelta::hours(2),
    );
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        map.as_deref(),
        Some("Circuit Royal"),
        "without a current vote or a lock bound to another session, the live game still shows"
    );
    assert_eq!(hero.as_deref(), Some("Widowmaker"));
}

#[test]
fn stale_earlier_game_and_dead_daemon_do_not_fill_matchup() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);

    write_active(
        dir.path(),
        "Circuit Royal",
        "Widowmaker",
        "unknown",
        now - chrono::TimeDelta::hours(3),
    );
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!((map, hero), (None, None), "no daemon pid");

    let daemon = LiveDaemon::start(dir.path());
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        ts,
    );
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir.path()),
        format!(
            r#"{{"pid":99,"companion_stage":{{"kind":"hero_ban","maps":["Circuit Royal"],"since":{ts},"seen":{ts}}}}}"#
        ),
    )
    .unwrap();
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!((map, hero), (None, None), "status pid is not the daemon");

    write_status(dir.path(), daemon.pid, "match_end", "[]", ts);
    write_active(dir.path(), "Circuit Royal", "Widowmaker", "victory", now);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!((map, hero), (None, None), "decided game is not live");

    let dead_pid = daemon.pid;
    daemon.stop();
    write_status(dir.path(), dead_pid, "hero_ban", r#"["Circuit Royal"]"#, ts);
    write_open_session(dir.path(), now);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        (map, hero),
        (None, None),
        "a leftover pid file for a dead process is not live"
    );
    assert!(
        dir.path().join("daemon.pid").exists(),
        "Matchup must not delete the pid file"
    );
}

#[test]
fn sample_fixture_pins_circuit_royal_and_widowmaker() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let (map, hero) = live_context(
        dir.path(),
        &pages,
        Some(FixtureKind::Sample),
        0,
        Duration::from_secs(1),
        1800,
    );
    assert_eq!(map.as_deref(), Some("Circuit Royal"));
    assert_eq!(hero.as_deref(), Some("Widowmaker"));
}

#[test]
fn refresh_rebuilds_when_season_files_or_live_inputs_change() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    let first = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
        dir.path(),
        None,
        &pages,
        now,
        poll,
        true,
    );
    crate::seasons::save_ui_state(dir.path(), &crate::model::SeasonSel::AllTime).unwrap();
    let after_season = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
        dir.path(),
        None,
        &pages,
        now,
        poll,
        true,
    );
    assert_ne!(
        first, after_season,
        "ui_state.json season is a refresh input"
    );

    let seasons = vec![scuffed_types::Season {
        id: "s1".into(),
        name: "Season 1".into(),
        starts_at: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        ends_at: Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap(),
        is_current: true,
    }];
    crate::seasons::write_cache(dir.path(), &seasons).unwrap();
    let after_cache = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
        dir.path(),
        None,
        &pages,
        now,
        poll,
        true,
    );
    assert_ne!(after_season, after_cache, "seasons.json is a refresh input");

    let daemon = LiveDaemon::start(dir.path());
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        now,
    );
    let after_stage = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
        dir.path(),
        None,
        &pages,
        now,
        poll,
        true,
    );
    assert_ne!(after_cache, after_stage);

    let later = now + stat_tracker::companion_stage::seen_current_for_secs(poll) + 2;
    let after_stale = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
        dir.path(),
        None,
        &pages,
        later,
        poll,
        true,
    );
    assert_ne!(
        after_stage.stage_current, after_stale.stage_current,
        "a lock that goes stale must rebuild"
    );
}

#[test]
fn lock_more_than_sixty_seconds_after_map_vote_still_shows_map_and_hero() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let daemon = LiveDaemon::start(dir.path());
    let opened = now - chrono::TimeDelta::seconds(90);
    write_status(
        dir.path(),
        daemon.pid,
        "map_vote",
        r#"["Havana","Ilios"]"#,
        opened.timestamp(),
    );
    write_open_session(dir.path(), opened);
    write_status(
        dir.path(),
        daemon.pid,
        "hero_select",
        r#"["Circuit Royal"]"#,
        opened.timestamp() + 20,
    );
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        opened.timestamp() + 40,
    );
    let later = ts;
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_select",
        r#"["Circuit Royal"]"#,
        later,
        later - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1,
    );
    write_active_opened(
        dir.path(),
        "Circuit Royal",
        "Widowmaker",
        "unknown",
        now,
        opened,
    );
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(map.as_deref(), Some("Circuit Royal"));
    assert_eq!(hero.as_deref(), Some("Widowmaker"));
}

#[test]
fn live_game_with_no_lock_stage_shows_tab_map_and_hero() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let _daemon = LiveDaemon::start(dir.path());
    write_active(dir.path(), "Havana", "Ana", "unknown", now);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(map.as_deref(), Some("Havana"));
    assert_eq!(hero.as_deref(), Some("Ana"));
}

#[test]
fn missed_match_end_with_sealed_session_shows_empty() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    write_active(dir.path(), "Circuit Royal", "Widowmaker", "victory", now);
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!((map, hero), (None, None));
}

#[test]
fn later_tab_game_does_not_carry_the_earlier_lock_map() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    let daemon = LiveDaemon::start(dir.path());
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    let body = serde_json::json!({
        "session_id": "live-2",
        "outcome": "unknown",
        "map": "Havana",
        "opened_at": now.to_rfc3339(),
        "last_activity": now.to_rfc3339(),
        "hero_auth": { "accepted_hero": "Ana" }
    });
    std::fs::write(dir.path().join("active_game.json"), body.to_string()).unwrap();
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(map.as_deref(), Some("Havana"));
    assert_eq!(hero.as_deref(), Some("Ana"));
}

#[test]
fn hud_hero_is_used_before_the_tab_hero() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let daemon = LiveDaemon::start(dir.path());
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        ts,
    );
    write_active(dir.path(), "Circuit Royal", "Widowmaker", "unknown", now);
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    write_hud_hero(dir.path(), daemon.pid, "live-1", "ana");
    let (map, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(map.as_deref(), Some("Circuit Royal"));
    assert_eq!(hero.as_deref(), Some("Ana"));
}

#[test]
fn tab_hero_is_used_when_the_hud_hero_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let daemon = LiveDaemon::start(dir.path());
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        ts,
    );
    write_active(dir.path(), "Circuit Royal", "Widowmaker", "unknown", now);
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    let (_, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(hero.as_deref(), Some("Widowmaker"));
}

#[test]
fn hud_hero_does_not_carry_into_the_next_game() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now();
    let ts = now.timestamp();
    let poll = Duration::from_secs(1);
    let daemon = LiveDaemon::start(dir.path());
    write_status(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        ts,
    );
    write_active(dir.path(), "Circuit Royal", "Widowmaker", "unknown", now);
    write_lock_session(dir.path(), daemon.pid, "live-1", "Circuit Royal");
    write_hud_hero(dir.path(), daemon.pid, "live-1", "ana");
    let (_, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(hero.as_deref(), Some("Ana"));

    let body = serde_json::json!({
        "session_id": "live-2",
        "outcome": "unknown",
        "map": "Circuit Royal",
        "opened_at": now.to_rfc3339(),
        "last_activity": now.to_rfc3339(),
        "hero_auth": { "accepted_hero": "Mercy" }
    });
    std::fs::write(dir.path().join("active_game.json"), body.to_string()).unwrap();
    let stale = ts - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    write_status_since(
        dir.path(),
        daemon.pid,
        "hero_ban",
        r#"["Circuit Royal"]"#,
        stale,
        stale,
    );
    let (_, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(
        hero.as_deref(),
        Some("Mercy"),
        "a HUD hero from the previous session is ignored"
    );

    std::fs::remove_file(dir.path().join("companion_hud_hero.json")).unwrap();
    let (_, hero) = live_context(dir.path(), &pages, None, ts, poll, 1800);
    assert_eq!(hero.as_deref(), Some("Mercy"));
}

#[test]
fn hud_hero_file_is_a_matchup_refresh_input() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::Matchup,
        ..PageState::default()
    };
    let now = Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    let daemon = LiveDaemon::start(dir.path());
    let first = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
        dir.path(),
        None,
        &pages,
        now,
        poll,
        true,
    );
    write_hud_hero(dir.path(), daemon.pid, "live-1", "ana");
    let after = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
        dir.path(),
        None,
        &pages,
        now,
        poll,
        true,
    );
    assert_ne!(first, after, "companion_hud_hero.json is a refresh input");
}

#[test]
fn tonight_view_strings_stay_free_of_matchup_hints() {
    let games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    let model = crate::overlay::build_model(
        &games,
        &[],
        &crate::model::SeasonSel::AllTime,
        games[0].played_at,
        false,
        true,
    );
    assert_eq!(model.pages.page, Page::Tonight);
    let _ = crate::overlay::view(&model);
    let tonight = format!(
        "{} {} {}",
        model.season_label,
        model.last_tab,
        model
            .last_game
            .as_ref()
            .map(|g| g.map_name.as_str())
            .unwrap_or("")
    );
    assert!(!tonight.contains("Ban hints"));
    assert!(!tonight.contains("On this map"));
}
