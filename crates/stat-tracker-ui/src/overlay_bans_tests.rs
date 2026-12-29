use super::*;
use crate::cli::FixtureKind;
use crate::model::{Game, Outcome, Role};
use crate::overlay_map_vote::HeroPill;
use crate::per_map::Band;
use chrono::{TimeZone, Utc};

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

fn page(games: &[Game], map: Option<&str>) -> BansPicksPage {
    build_page(games, map, true, false)
}

#[test]
fn missing_locked_map_shows_muted_copy_and_no_percent() {
    let games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    let p = page(&games, None);
    assert_eq!(p.missing_map.as_deref(), Some(MAP_NOT_READ));
    assert!(p.locked.is_none());
    assert!(p.picks.is_empty());
    assert!(p.hints.is_empty());
    let strings = page_strings(&p);
    assert_eq!(strings, vec![MAP_NOT_READ.to_string()]);
    assert!(!strings.iter().any(|s| s.contains('%')));
    let unknown = page(&games, Some("Atlantis"));
    assert_eq!(unknown.missing_map.as_deref(), Some(MAP_NOT_READ));
}

#[test]
fn locked_map_titles_the_card_and_lists_picks() {
    let mut games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    games.extend(play("a", "Ashe", "Circuit Royal", 7, 5));
    games.extend(play("c", "Cassidy", "Circuit Royal", 11, 9));
    games.extend(play("m", "Mercy", "Circuit Royal", 1, 0));
    let p = page(&games, Some("Circuit Royal"));
    let locked = p.locked.as_ref().expect("locked");
    assert_eq!(locked.name, "Circuit Royal");
    assert_eq!(locked.mode, "Escort");
    let shown: Vec<(String, String, Option<Band>)> = p
        .picks
        .iter()
        .map(|h| (h.name.clone(), h.value.clone(), h.band))
        .collect();
    assert_eq!(
        shown,
        [
            ("Widow".into(), "63% \u{2191}".into(), Some(Band::High)),
            ("Ashe".into(), "58% \u{2191}".into(), Some(Band::High)),
            ("Cassidy".into(), "55% \u{2191}".into(), Some(Band::High)),
        ]
    );
}

#[test]
fn picks_use_map_vote_bands_and_the_floor_of_five() {
    let mut games = play("ana", "Ana", "Havana", 9, 11);
    games.extend(play("kiriko", "Kiriko", "Havana", 6, 7));
    games.extend(play("soj", "Sojourn", "Havana", 2, 1));
    let p = page(&games, Some("Havana"));
    let ana = p.picks.iter().find(|h| h.name == "Ana").unwrap();
    assert_eq!(ana.value, "45% \u{2193}");
    assert_eq!(ana.band, Some(Band::Low));
    let kiriko = p.picks.iter().find(|h| h.name == "Kiriko").unwrap();
    assert_eq!(kiriko.value, "46%");
    assert_eq!(kiriko.band, Some(Band::Neutral));
    let soj = p.picks.iter().find(|h| h.name == "Sojourn").unwrap();
    assert_eq!(soj.value, "3 of 5");
    assert_eq!(soj.band, None);
    assert!(!soj.value.contains('%'));
}

#[test]
fn picks_rank_rated_heroes_then_under_floor() {
    let mut games = play("low", "Ana", "Ilios", 2, 8);
    games.extend(play("high", "Kiriko", "Ilios", 8, 2));
    games.extend(play("mid", "Lucio", "Ilios", 5, 5));
    games.extend(play("few", "Mercy", "Ilios", 2, 1));
    let p = page(&games, Some("Ilios"));
    let names: Vec<&str> = p.picks.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, ["Kiriko", "Lúcio", "Ana"]);
}

#[test]
fn ban_hints_rank_by_rate_and_count_own_and_enemy() {
    let mut games = banned("k-own", "Circuit Royal", "kiriko", "own", 6, 0);
    games.extend(banned("k-en", "Circuit Royal", "kiriko", "enemy", 2, 5));
    games.extend(banned("a", "Circuit Royal", "ana", "enemy", 6, 4));
    games.extend(banned("w", "Circuit Royal", "widowmaker", "own", 5, 5));
    let hints = ban_hints(&decided_games(&games), "Circuit Royal");
    assert_eq!(hints[0].hero, "Kiriko");
    assert_eq!(hints[0].rate, Some(62));
    assert_eq!(hints[0].record, "8-5");
    assert_eq!(hints[0].your_ban, 6);
    assert_eq!(hints[1].hero, "Ana");
    assert_eq!(hints[1].rate, Some(60));
    assert_eq!(hints[1].your_ban, 0);
    assert_eq!(hints[2].hero, "Widowmaker");
    assert_eq!(hints[2].rate, Some(50));
    assert_eq!(hints[2].your_ban, 10);
}

#[test]
fn under_floor_hides_the_percent_and_shows_all_maps() {
    let mut games = banned("cr", "Circuit Royal", "kiriko", "own", 2, 1);
    games.extend(banned("hav", "Havana", "kiriko", "enemy", 6, 4));
    let p = page(&games, Some("Circuit Royal"));
    assert_eq!(p.hints.len(), 1);
    let row = &p.hints[0];
    assert_eq!(row.hero, "Kiriko");
    assert_eq!(row.rate, None);
    assert_eq!(
        row.under_floor.as_deref(),
        Some("Not enough games (3 of 5)")
    );
    assert_eq!(row.all_maps.as_deref(), Some("All maps: 62%"));
    assert_eq!(row.your_ban, 3);
    let strings = page_strings(&p);
    assert!(!strings.iter().any(|s| s == "67%" || s.contains("3 of 5%")));
    assert!(strings.iter().any(|s| s == "Not enough games (3 of 5)"));
}

#[test]
fn all_maps_under_ten_uses_the_small_sample_phrase() {
    let games = banned("cr", "Circuit Royal", "sojourn", "enemy", 1, 1);
    let p = page(&games, Some("Circuit Royal"));
    let row = &p.hints[0];
    assert_eq!(
        row.all_maps.as_deref(),
        Some("All maps: not enough games (2 of 10)")
    );
}

#[test]
fn empty_ban_reads_use_the_spec_line() {
    let games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    let p = page(&games, Some("Circuit Royal"));
    assert!(p.hints.is_empty());
    assert_eq!(p.empty.as_deref(), Some(NO_BANS));
    let off = build_page(&games, Some("Circuit Royal"), false, false);
    assert_eq!(
        off.empty.as_deref(),
        Some(
            "No ban reads on this map yet. The bans and picks reader is off in Settings, Capture and reading."
        )
    );
}

#[test]
fn votes_and_unread_slots_do_not_count() {
    let vote = game(
        "vote",
        "Ana",
        "Circuit Royal",
        Outcome::Win,
        Some(
            r#"{"layout":"plain","bans":[{"value":null,"team":null}],"lobby_ban":null,"picks":[],"ban_vote":["kiriko"],"bans_picks_recognizer":"cv-v1"}"#
                .into(),
        ),
    );
    let p = page(&[vote], Some("Circuit Royal"));
    assert!(p.hints.is_empty());
    assert_eq!(p.empty.as_deref(), Some(NO_BANS));
}

#[test]
fn elsewhere_and_more_maps_mark_this_map() {
    let games = crate::fixtures_companion::sample_games();
    let closed = build_page(&games, Some("Circuit Royal"), true, false);
    assert_eq!(
        closed.elsewhere.as_deref(),
        Some("Elsewhere: Kiriko is highest on Havana.")
    );
    assert_eq!(closed.more_maps_hero.as_deref(), Some("Kiriko"));
    assert!(!page_strings(&closed).iter().any(|s| s == THIS_MAP));
    let open = build_page(&games, Some("Circuit Royal"), true, true);
    let strings = page_strings(&open);
    assert!(strings.iter().any(|s| s == THIS_MAP));
    let this = open.more_maps.iter().find(|m| m.this_map).unwrap();
    assert_eq!(this.map, "Circuit Royal");
    assert_eq!(this.value, "62%");
    let ilios = open.more_maps.iter().find(|m| m.map == "Ilios").unwrap();
    assert_eq!(ilios.value, "Not enough games (3 of 5)");
}

#[test]
fn sample_fixture_page_matches_the_filled_hints() {
    let games = crate::fixtures_companion::sample_games();
    let p = build_page(
        &games,
        Some(crate::fixtures_companion::LOCKED_MAP),
        true,
        false,
    );
    let strings = page_strings(&p);
    assert!(strings.iter().any(|s| s == "Circuit Royal"));
    assert!(strings.iter().any(|s| s == "Escort · map locked"));
    assert!(strings.iter().any(|s| s == "Widow"));
    assert!(strings.iter().any(|s| s == "63% \u{2191}"));
    assert!(strings.iter().any(|s| s == "Kiriko"));
    assert!(strings.iter().any(|s| s == "62%"));
    assert!(strings.iter().any(|s| s == "Your ban 6"));
    assert!(
        strings
            .iter()
            .any(|s| s.contains("not a suggestion of who to ban"))
    );
    assert!(
        !strings
            .iter()
            .any(|s| s.contains("should ban") || s.contains("best ban"))
    );
    let _ = view(&p);
    assert!(body_height(&p) > 200);
}

#[test]
fn live_status_locked_map_is_read_and_unknown_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    let now = chrono::Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    std::fs::write(dir.path().join("daemon.pid"), "7\n").unwrap();
    let write = |maps: &str, seen: i64| {
        std::fs::write(
            stat_tracker::ocr_status::status_path(dir.path()),
            format!(
                r#"{{"pid":7,"companion_stage":{{"kind":"hero_ban","maps":{maps},"since":{seen},"seen":{seen}}}}}"#
            ),
        )
        .unwrap();
    };
    write(r#"["Circuit Royal"]"#, now);
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, now, poll).as_deref(),
        Some("Circuit Royal")
    );
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir.path()),
        format!(
            r#"{{"pid":7,"companion_stage":{{"kind":"hero_select","maps":["Circuit Royal"],"since":{now},"seen":{now}}}}}"#
        ),
    )
    .unwrap();
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, now, poll).as_deref(),
        Some("Circuit Royal"),
        "hero_select carries the locked map the same way as hero_ban"
    );
    write("[]", now);
    assert_eq!(locked_map_name(dir.path(), &pages, None, now, poll), None);
    write(r#"[""]"#, now);
    assert_eq!(locked_map_name(dir.path(), &pages, None, now, poll), None);
    write(r#"["Atlantis"]"#, now);
    assert_eq!(locked_map_name(dir.path(), &pages, None, now, poll), None);
    write(r#"["Circuit Royal","Havana"]"#, now);
    assert_eq!(locked_map_name(dir.path(), &pages, None, now, poll), None);
    let stale = now - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    write(r#"["Circuit Royal"]"#, stale);
    assert_eq!(locked_map_name(dir.path(), &pages, None, now, poll), None);
}

fn tracker_standin() -> std::path::PathBuf {
    use std::sync::OnceLock;
    static BIN: OnceLock<std::path::PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!(
            "scuffed-stat-tracker-standin-ui-bans-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("standin.c");
        let bin = dir.join("scuffed-stat-tracker");
        std::fs::write(
            &src,
            "#include <unistd.h>\nint main(void){for(;;)pause();}\n",
        )
        .unwrap();
        let status = std::process::Command::new("cc")
            .args(["-O2", "-o"])
            .arg(&bin)
            .arg(&src)
            .status()
            .expect("cc");
        assert!(status.success(), "stand-in compile failed");
        bin
    })
    .clone()
}

struct LiveDaemon {
    child: std::process::Child,
}

impl Drop for LiveDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_live_daemon(dir: &std::path::Path) -> LiveDaemon {
    let mut child = std::process::Command::new(tracker_standin())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(
        child.try_wait().unwrap().is_none(),
        "stand-in tracker exited immediately"
    );
    let pid = child.id();
    let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
    std::fs::write(dir.join("daemon.pid"), format!("{pid}\n{ticks}\n")).unwrap();
    LiveDaemon { child }
}

fn write_game_memory(dir: &std::path::Path, locked: &str, updated_at: i64) -> LiveDaemon {
    let pid = std::process::id();
    let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
    let body = serde_json::json!({
        "ow_pid": pid,
        "ow_start_ticks": ticks,
        "vote_maps": ["Havana", "Busan", "Rialto"],
        "locked_map": locked,
        "updated_at": updated_at,
    });
    std::fs::write(
        dir.join(stat_tracker::companion_game::FILE_NAME),
        serde_json::to_vec(&body).unwrap(),
    )
    .unwrap();
    write_live_daemon(dir)
}

#[test]
fn locked_map_stays_after_the_stage_goes_stale_and_through_the_match() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    let now = chrono::Utc::now().timestamp();
    let poll = Duration::from_secs(1);
    let _daemon = write_game_memory(dir.path(), "Circuit Royal", now);
    let pid = std::process::id();
    let stale = now - stat_tracker::companion_stage::seen_current_for_secs(poll) - 1;
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir.path()),
        format!(
            r#"{{"pid":{pid},"companion_stage":{{"kind":"hero_ban","maps":["Circuit Royal"],"since":{stale},"seen":{stale}}}}}"#
        ),
    )
    .unwrap();
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, now, poll).as_deref(),
        Some("Circuit Royal")
    );
    // Daemon restart: new live pid file, leftover lock stage from the old
    // pid. Memory still belongs to this Overwatch game.
    let _daemon_restart = write_live_daemon(dir.path());
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir.path()),
        format!(
            r#"{{"pid":8,"companion_stage":{{"kind":"hero_ban","maps":["Circuit Royal"],"since":{stale},"seen":{stale}}}}}"#
        ),
    )
    .unwrap();
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, now, poll).as_deref(),
        Some("Circuit Royal"),
        "a daemon restart in the same Overwatch game keeps the locked map"
    );
}

#[test]
fn leftover_lock_after_a_missed_match_end_does_not_fill_bans() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    let now = chrono::Utc::now().timestamp();
    let _daemon = write_game_memory(dir.path(), "Circuit Royal", now);
    std::fs::write(
        dir.path().join("active_game.json"),
        r#"{"session_id":"game-a","outcome":"victory"}"#,
    )
    .unwrap();
    let body = std::fs::read(dir.path().join(stat_tracker::companion_game::FILE_NAME)).unwrap();
    let mut game: serde_json::Value = serde_json::from_slice(&body).unwrap();
    game["session_id"] = serde_json::json!("game-a");
    std::fs::write(
        dir.path().join(stat_tracker::companion_game::FILE_NAME),
        serde_json::to_vec(&game).unwrap(),
    )
    .unwrap();
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, now, Duration::from_secs(1)),
        None
    );
}

#[test]
fn a_dead_daemon_pid_does_not_fill_bans_from_memory() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    let now = chrono::Utc::now().timestamp();
    let _daemon = write_game_memory(dir.path(), "Circuit Royal", now);
    std::fs::write(dir.path().join("daemon.pid"), "1\n1\n").unwrap();
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, now, Duration::from_secs(1)),
        None
    );
}

#[test]
fn locked_map_memory_from_another_process_is_unread() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    let now = chrono::Utc::now().timestamp();
    let body = serde_json::json!({
        "ow_pid": 1,
        "ow_start_ticks": 1,
        "locked_map": "Circuit Royal",
        "updated_at": now,
    });
    std::fs::write(
        dir.path().join(stat_tracker::companion_game::FILE_NAME),
        serde_json::to_vec(&body).unwrap(),
    )
    .unwrap();
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, now, Duration::from_secs(1)),
        None
    );
}

#[test]
fn live_companion_bans_page_uses_the_status_locked_map() {
    let dir = tempfile::tempdir().unwrap();
    let now = chrono::Utc::now().timestamp();
    std::fs::write(dir.path().join("daemon.pid"), "7\n").unwrap();
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir.path()),
        format!(
            r#"{{"pid":7,"companion_stage":{{"kind":"hero_ban","maps":["Circuit Royal"],"since":{now},"seen":{now}}}}}"#
        ),
    )
    .unwrap();
    crate::companion_keys::save_page_state(
        dir.path(),
        PageState {
            page: Page::BansAndPicks,
            ..PageState::default()
        },
    )
    .unwrap();
    let cli = crate::cli::Cli {
        data_dir: dir.path().to_path_buf(),
        fixture: None,
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    };
    let mut app = crate::overlay::OverlayApp::load(&cli);
    app.model.pages = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    crate::companion_keys::save_page_state(dir.path(), app.model.pages).unwrap();
    // Live refresh reads games from the snapshot; seed the sample history
    // so the filled card has picks and ban hints for Circuit Royal.
    let games = crate::fixtures_companion::sample_games();
    let hint = crate::overlay::hint_games(&games, None, &[], &crate::model::SeasonSel::AllTime);
    let locked = locked_map_name(
        dir.path(),
        &app.model.pages,
        None,
        now,
        Duration::from_secs(1),
    );
    assert_eq!(locked.as_deref(), Some("Circuit Royal"));
    app.model.bans_picks = build_page(&hint, locked.as_deref(), true, false);
    let page = &app.model.bans_picks;
    let titled = page.locked.as_ref().expect("locked map from live status");
    assert_eq!(titled.name, "Circuit Royal");
    let strings = page_strings(page);
    assert!(strings.iter().any(|s| s == "Circuit Royal"), "{strings:?}");
    assert!(strings.iter().any(|s| s == "Kiriko"), "{strings:?}");
    assert!(!strings.iter().any(|s| s == MAP_NOT_READ), "{strings:?}");

    std::fs::write(
        stat_tracker::ocr_status::status_path(dir.path()),
        format!(
            r#"{{"pid":7,"companion_stage":{{"kind":"hero_ban","maps":[],"since":{now},"seen":{now}}}}}"#
        ),
    )
    .unwrap();
    let unread = locked_map_name(
        dir.path(),
        &app.model.pages,
        None,
        now,
        Duration::from_secs(1),
    );
    assert_eq!(unread, None);
    let closed = build_page(&hint, unread.as_deref(), true, false);
    assert_eq!(closed.missing_map.as_deref(), Some(MAP_NOT_READ));
}

#[test]
fn sample_fixture_locks_circuit_royal_without_a_status_file() {
    let dir = tempfile::tempdir().unwrap();
    let pages = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    assert_eq!(
        locked_map_name(
            dir.path(),
            &pages,
            Some(FixtureKind::Sample),
            0,
            Duration::from_secs(1)
        )
        .as_deref(),
        Some("Circuit Royal")
    );
    assert_eq!(
        locked_map_name(dir.path(), &pages, None, 0, Duration::from_secs(1)),
        None
    );
}

#[test]
fn overall_ban_rate_is_not_used_when_this_map_meets_the_floor() {
    let mut games = banned("cr", "Circuit Royal", "ana", "enemy", 8, 2);
    games.extend(banned("hav", "Havana", "ana", "enemy", 0, 10));
    let p = page(&games, Some("Circuit Royal"));
    assert_eq!(p.hints[0].rate, Some(80));
    assert!(p.hints[0].all_maps.is_none());
}

#[test]
fn sample_companion_opens_the_filled_bans_page() {
    let dir = tempfile::tempdir().unwrap();
    let cli = crate::cli::Cli {
        data_dir: dir.path().to_path_buf(),
        fixture: Some(FixtureKind::Sample),
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    };
    let app = crate::overlay::OverlayApp::load(&cli);
    assert_eq!(app.model.pages.page, Page::BansAndPicks);
    let locked = app.model.bans_picks.locked.as_ref().expect("locked map");
    assert_eq!(locked.name, "Circuit Royal");
    let strings = page_strings(&app.model.bans_picks);
    assert!(strings.iter().any(|s| s == "Kiriko"), "{strings:?}");
    assert!(strings.iter().any(|s| s == "Your ban 6"), "{strings:?}");
    let _ = crate::overlay::view(&app.model);
}

#[test]
fn empty_companion_keeps_the_unread_map_line() {
    let dir = tempfile::tempdir().unwrap();
    let cli = crate::cli::Cli {
        data_dir: dir.path().to_path_buf(),
        fixture: Some(FixtureKind::Empty),
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    };
    let mut app = crate::overlay::OverlayApp::load(&cli);
    assert_eq!(app.model.pages.page, Page::Tonight);
    let stepped = PageState {
        page: Page::BansAndPicks,
        ..PageState::default()
    };
    crate::companion_keys::save_page_state(dir.path(), stepped).unwrap();
    app.refresh();
    assert_eq!(
        app.model.bans_picks.missing_map.as_deref(),
        Some(MAP_NOT_READ)
    );
}

#[test]
fn more_maps_opens_renders_and_next_leaves_the_page() {
    let games = crate::fixtures_companion::sample_games();
    let closed = build_page(&games, Some("Circuit Royal"), true, false);
    assert!(!page_strings(&closed).iter().any(|s| s == THIS_MAP));
    let open = build_page(&games, Some("Circuit Royal"), true, true);
    let strings = page_strings(&open);
    assert!(strings.iter().any(|s| s == MORE_MAPS), "{strings:?}");
    assert!(strings.iter().any(|s| s == THIS_MAP), "{strings:?}");
    assert!(strings.iter().any(|s| s == "Havana"), "{strings:?}");
    let _ = view(&open);
    assert!(body_height(&open) > body_height(&closed));

    let dir = tempfile::tempdir().unwrap();
    let cli = crate::cli::Cli {
        data_dir: dir.path().to_path_buf(),
        fixture: Some(FixtureKind::Sample),
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    };
    let mut app = crate::overlay::OverlayApp::load(&cli);
    assert_eq!(app.model.pages.page, Page::BansAndPicks);
    assert!(!app.model.pages.more_maps_open);
    let opened = crate::overlay_pages::next_page_with_more_maps(app.model.pages, true);
    crate::companion_keys::save_page_state(dir.path(), opened).unwrap();
    app.refresh();
    assert_eq!(app.model.pages.page, Page::BansAndPicks);
    assert!(app.model.pages.more_maps_open);
    assert!(app.model.bans_picks.more_maps_open);
    assert!(
        page_strings(&app.model.bans_picks)
            .iter()
            .any(|s| s == THIS_MAP)
    );
    let _ = crate::overlay::view(&app.model);
    let matchup = crate::overlay_pages::next_page_with_more_maps(app.model.pages, true);
    crate::companion_keys::save_page_state(dir.path(), matchup).unwrap();
    app.refresh();
    assert_eq!(app.model.pages.page, Page::Matchup);
    assert!(!app.model.pages.more_maps_open);
}

#[test]
fn long_map_intros_and_reader_off_empty_budget_wrapped_lines() {
    for map in [
        "Watchpoint: Gibraltar",
        "Watchpoint: Grímsvötn",
        "Wuxing University - Water College",
    ] {
        let intro = hint_intro(map);
        let lines = wrapped_meta_lines(&intro, HINTS_TEXT_W);
        assert!(lines >= 3, "{map}: {intro} wrapped to {lines} lines");
        let games = play("w", "Widowmaker", map, 5, 3);
        let p = page(&games, Some(map));
        assert_eq!(p.hint_intro.as_deref(), Some(intro.as_str()));
        let short = page(&play("c", "Widowmaker", "Ilios", 5, 3), Some("Ilios"));
        assert!(
            body_height(&p) >= body_height(&short) + 18,
            "{map}: long intro must add at least one extra line"
        );
    }
    let games = play("w", "Widowmaker", "Circuit Royal", 5, 3);
    let on = build_page(&games, Some("Circuit Royal"), true, false);
    let off = build_page(&games, Some("Circuit Royal"), false, false);
    let empty = off.empty.as_deref().expect("reader off empty");
    let lines = wrapped_meta_lines(empty, HINTS_TEXT_W);
    assert!(lines >= 2, "{empty} wrapped to {lines} lines");
    assert!(body_height(&off) >= body_height(&on) + 18);
}

#[test]
fn more_maps_keeps_an_under_floor_locked_map_when_five_others_have_rates() {
    let mut games = banned("lock", "Circuit Royal", "kiriko", "own", 2, 1);
    for (i, map) in [
        "Havana",
        "King's Row",
        "Numbani",
        "Dorado",
        "Rialto",
        "Junkertown",
    ]
    .into_iter()
    .enumerate()
    {
        games.extend(banned(&format!("m{i}"), map, "kiriko", "enemy", 4, 1));
    }
    let p = build_page(&games, Some("Circuit Royal"), true, true);
    assert!(p.more_maps.len() <= MORE_MAPS_MAX, "{:?}", p.more_maps);
    let names: Vec<&str> = p.more_maps.iter().map(|m| m.map.as_str()).collect();
    // Six rated maps at the same 80% and 5 decided games sort by name.
    // The top 5 drop Rialto, then the under-floor locked map replaces
    // Numbani, the last of those 5, and the list is ranked again.
    assert_eq!(
        names,
        [
            "Dorado",
            "Havana",
            "Junkertown",
            "King's Row",
            "Circuit Royal"
        ],
        "{:?}",
        p.more_maps
    );
    assert!(
        !names.contains(&"Numbani") && !names.contains(&"Rialto"),
        "{names:?}"
    );
    let this = p
        .more_maps
        .iter()
        .find(|m| m.this_map)
        .expect("locked map stays in More maps");
    assert_eq!(this.map, "Circuit Royal");
    assert_eq!(this.value, "Not enough games (3 of 5)");
    assert!(page_strings(&p).iter().any(|s| s == THIS_MAP));
}

#[test]
fn more_maps_rows_budget_wrapped_long_map_names() {
    let gibraltar = MoreMapRow {
        map: "Watchpoint: Gibraltar".into(),
        value: "Not enough games (3 of 5)".into(),
        this_map: true,
    };
    let wuxing = MoreMapRow {
        map: "Wuxing University - Water College".into(),
        value: "Not enough games (3 of 5)".into(),
        this_map: false,
    };
    assert!(
        more_map_row_height(&gibraltar) > 20,
        "Gibraltar with This map and under-floor copy must wrap"
    );
    assert!(
        more_map_row_height(&wuxing) > META_LINE_H,
        "Wuxing University must wrap even without the tag"
    );
    let short = MoreMapRow {
        map: "Ilios".into(),
        value: "62%".into(),
        this_map: false,
    };
    assert_eq!(more_map_row_height(&short), META_LINE_H);
}

#[test]
fn elsewhere_line_budgets_wrapped_long_map_names() {
    for map in ["Wuxing University - Water College", "Shambali Monastery"] {
        let line = format!("Elsewhere: Kiriko is highest on {map}.");
        let lines = wrapped_meta_lines(&line, HINTS_TEXT_W);
        assert!(lines >= 2, "{line} wrapped to {lines} lines");
        let mut page = BansPicksPage {
            locked: Some(LockedMap {
                name: "Circuit Royal".into(),
                mode: "Escort",
            }),
            hint_intro: Some(hint_intro("Circuit Royal")),
            elsewhere: Some(line),
            missing_map: None,
            ..BansPicksPage::default()
        };
        let tall = body_height(&page);
        page.elsewhere = Some("Elsewhere: Kiriko is highest on Havana.".into());
        let short = body_height(&page);
        assert!(
            tall >= short + 18,
            "{map}: wrapped Elsewhere must add at least one line"
        );
    }
}

#[test]
fn hero_pill_helper_is_the_map_vote_pill() {
    let h = crate::per_map::HeroOnMap {
        hero: "Widowmaker".into(),
        record: crate::aggregate::Record {
            games: 8,
            wins: 5,
            losses: 3,
            draws: 0,
        },
    };
    let pill: HeroPill = overlay_map_vote::hero_pill(&h);
    assert_eq!(pill.name, "Widow");
    assert_eq!(pill.value, "63% \u{2191}");
}
