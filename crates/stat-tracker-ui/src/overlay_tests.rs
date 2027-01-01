use super::*;
use crate::cli::FixtureKind;
use crate::fixtures;
use crate::model::Game;
use crate::overlay_marks::{
    IndicatorLabels, TONIGHT_PIP, TONIGHT_STRIP_MAX, indicator_labels, page_indicator_dots,
    page_indicator_labels, safe_page_footer_label, tonight_strip_labels,
};
use crate::snapshot::games_from_snapshot;
use chrono::{TimeZone, Utc};

fn sample_games() -> Vec<Game> {
    games_from_snapshot(&fixtures::snapshot(FixtureKind::Sample))
}

fn sample_seasons() -> Vec<Season> {
    serde_json::from_str(fixtures::sample_seasons_json()).unwrap()
}

#[test]
fn visible_only_when_game_live_and_not_session_hidden() {
    assert!(!overlay_visible(&OverlayHold::Auto, false));
    assert!(overlay_visible(&OverlayHold::Auto, true));
    assert!(!overlay_visible(
        &OverlayHold::Hidden("sess-1".into()),
        true
    ));
    assert!(!overlay_visible(
        &OverlayHold::Hidden("sess-1".into()),
        false
    ));
}

#[test]
fn manual_hide_sticks_until_game_ends_then_next_launch_shows() {
    let key = Some("sess-1");
    let hidden = toggle_hold(OverlayHold::Auto, key);
    assert_eq!(hidden, OverlayHold::Hidden("sess-1".into()));
    assert!(!overlay_visible(&hidden, true));

    let still = reconcile_hold(hidden.clone(), key);
    assert_eq!(still, hidden, "do not reopen mid-session");
    assert!(!overlay_visible(&still, true));

    let ended = reconcile_hold(still, None);
    assert_eq!(ended, OverlayHold::Auto);
    assert!(!overlay_visible(&ended, false));

    let next = reconcile_hold(ended, Some("sess-2"));
    assert_eq!(next, OverlayHold::Auto);
    assert!(overlay_visible(&next, true));
}

#[test]
fn hide_before_first_tab_survives_session_id() {
    let hidden = toggle_hold(OverlayHold::Auto, Some("process"));
    let upgraded = reconcile_hold(hidden, Some("sess-tab"));
    assert_eq!(upgraded, OverlayHold::Hidden("sess-tab".into()));
    assert!(!overlay_visible(&upgraded, true));
}

#[test]
fn new_match_while_process_up_keeps_hide() {
    let hold = OverlayHold::Hidden("sess-old".into());
    let next = reconcile_hold(hold, Some("sess-new"));
    assert_eq!(next, OverlayHold::Hidden("sess-new".into()));
    assert!(!overlay_visible(&next, true));
    let menu = reconcile_hold(next, Some("process"));
    assert_eq!(menu, OverlayHold::Hidden("process".into()));
    assert!(!overlay_visible(&menu, true));
}

#[test]
fn unhide_mid_session_and_toggle_without_game() {
    let hidden = OverlayHold::Hidden("sess-1".into());
    assert_eq!(toggle_hold(hidden, Some("sess-1")), OverlayHold::Auto);
    assert_eq!(
        toggle_hold(OverlayHold::Hidden("x".into()), None),
        OverlayHold::Auto
    );
}

#[test]
fn empty_process_names_are_not_running() {
    assert!(!process_is_running(&[]));
    assert!(!process_is_running(&["no-such-process-zzz.exe".into()]));
}

/// The window keeps one gate. A second check with the same names must
/// reuse it: the cache stamp holds and the change is logged once, at
/// debug. A new name list builds a new gate and logs once more.
#[test]
fn repeated_checks_reuse_the_gate_and_log_debug_once() {
    let names = vec!["no-such-process-zzz.exe".to_string()];
    let mut check = ProcessCheck::new(&names);
    let log = capture_log(|| {
        assert!(!check.is_running(&names));
        let cached = check.gate.cached_scan().expect("first scan is cached");
        assert!(!cached.1);
        assert!(!check.is_running(&names));
        // The stamp holds only when the second check surely came inside the
        // gate's 5 s cache (`CACHE_TTL` in the tracker's game_running.rs): a
        // runner stalled past it rescans, as it should.
        if cached.0.elapsed() < std::time::Duration::from_secs(5) {
            assert_eq!(
                check.gate.cached_scan(),
                Some(cached),
                "same names reuse the gate and its cache"
            );
        }
        assert!(!check.is_running(&[]));
        assert!(
            check.gate.cached_scan().is_none(),
            "empty names do not scan"
        );
        let renamed = vec!["also-missing-process-zzz.exe".to_string()];
        assert!(!check.is_running(&renamed));
        let again = check.gate.cached_scan().expect("rebuilt gate scanned");
        assert_ne!(again.0, cached.0, "a new name list rebuilds the gate");
    });
    let lines: Vec<_> = log
        .lines()
        .filter(|line| line.contains("game process"))
        .collect();
    assert_eq!(lines.len(), 2, "one line per gate, not per check: {log}");
    assert!(
        lines
            .iter()
            .all(|line| line.contains("DEBUG") && !line.contains("INFO")),
        "gui check logs at debug: {log}"
    );
}

fn capture_log(f: impl FnOnce()) -> String {
    let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let writer = buf.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || {
            struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
            impl std::io::Write for Buf {
                fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                    self.0.lock().unwrap().extend_from_slice(data);
                    Ok(data.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            Buf(writer.clone())
        })
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .finish();
    // A second dispatcher stays alive so a callsite is not frozen off by
    // a thread that logged with no subscriber. See `Logged::during` in
    // crates/stat-tracker/src/daemon/tests_report_kit.rs.
    static KEEP_TWO: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    KEEP_TWO.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
    tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        f();
    });
    String::from_utf8(buf.lock().unwrap().clone()).unwrap()
}

#[test]
fn fixture_counts_as_game_running() {
    let dir = std::env::temp_dir().join(format!(
        "sst-overlay-fix-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let now = chrono::Utc::now();
    assert!(ProcessCheck::new(&[]).detect(&dir, &[], true, DEFAULT_SESSION_WINDOW_SECS, now));
    assert!(!ProcessCheck::new(&[]).detect(&dir, &[], false, DEFAULT_SESSION_WINDOW_SECS, now));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stale_active_game_json_does_not_open_the_gate() {
    let dir = std::env::temp_dir().join(format!(
        "sst-overlay-ag-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 9, 2, 20, 0, 0).unwrap();
    std::fs::write(
        dir.join("active_game.json"),
        r#"{"session_id":"s1","outcome":"defeat","session_created":false,"last_activity":"2026-09-01T18:00:00Z"}"#,
    )
    .unwrap();
    assert_eq!(active_game_session_id(&dir).as_deref(), Some("s1"));
    assert_eq!(live_active_game_key(&dir, 1800, now), None);
    assert_eq!(
        resolve_live_session_key(&dir, false, 1800, now, false),
        None,
        "no process → not running, file ignored"
    );
    assert_eq!(
        resolve_live_session_key(&dir, false, 1800, now, true).as_deref(),
        Some("process"),
        "process live + decided leftover → process key, not last night's id"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unfinished_recent_active_game_supplies_key_only_while_process_live() {
    let dir = std::env::temp_dir().join(format!(
        "sst-overlay-ag-live-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 9, 2, 20, 0, 0).unwrap();
    std::fs::write(
        dir.join("active_game.json"),
        r#"{"session_id":"sess-tab","outcome":"unknown","last_activity":"2026-09-02T19:55:00Z"}"#,
    )
    .unwrap();
    assert_eq!(
        live_active_game_key(&dir, 1800, now).as_deref(),
        Some("sess-tab")
    );
    assert_eq!(
        live_active_game_key(&dir, 1800, now + chrono::Duration::hours(1)),
        None,
        "last_activity older than session window"
    );
    assert_eq!(
        resolve_live_session_key(&dir, false, 1800, now, false),
        None
    );
    assert_eq!(
        resolve_live_session_key(&dir, false, 1800, now, true).as_deref(),
        Some("sess-tab")
    );
    assert_eq!(
        in_progress_session_id(&dir, 1800, now, true).as_deref(),
        Some("sess-tab")
    );
    assert_eq!(in_progress_session_id(&dir, 1800, now, false), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_decided_open_game_is_still_the_open_session_for_the_rank_cell() {
    let dir = std::env::temp_dir().join(format!(
        "sst-overlay-ag-rank-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 9, 2, 20, 0, 0).unwrap();
    std::fs::write(
        dir.join("active_game.json"),
        r#"{"session_id":"sess-rank","outcome":"victory","last_activity":"2026-09-02T19:55:00Z"}"#,
    )
    .unwrap();
    assert_eq!(
        live_active_game_key(&dir, 1800, now),
        None,
        "Playing ends when the result is stored"
    );
    assert_eq!(
        open_session_id(&dir, 1800, now, true).as_deref(),
        Some("sess-rank"),
        "the rank cell still waits while the tracker holds the game"
    );
    assert_eq!(open_session_id(&dir, 1800, now, false), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_decided_open_game_stays_open_when_last_activity_is_ahead_of_the_snapshot_clock() {
    // A confirmed result writes last_activity at once. The finished-game
    // snapshot waits MUST_SETTLE (3 s), and app.clock only moves when that
    // snapshot changes, so last_activity can be newer than app.clock.
    // open_session_id drops a negative age, so the Rank cell must pass the
    // wall clock (`games_state::now`), not the stale snapshot clock.
    let dir = std::env::temp_dir().join(format!(
        "sst-overlay-ag-rank-lag-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let snapshot_clock = Utc.with_ymd_and_hms(2026, 9, 2, 20, 0, 0).unwrap();
    let last_activity = snapshot_clock + chrono::Duration::seconds(2);
    std::fs::write(
        dir.join("active_game.json"),
        format!(
            r#"{{"session_id":"sess-rank","outcome":"victory","last_activity":"{}"}}"#,
            last_activity.to_rfc3339()
        ),
    )
    .unwrap();
    assert_eq!(
        open_session_id(&dir, 1800, snapshot_clock, true),
        None,
        "a snapshot clock behind last_activity drops the open session"
    );
    assert_eq!(
        open_session_id(&dir, 1800, last_activity, true).as_deref(),
        Some("sess-rank"),
        "the wall clock at last_activity still holds the decided game"
    );
    let reads = include_str!("page_reads.rs");
    assert!(
        reads.contains("crate::games_state::now(app)"),
        "the Rank cell reads the wall clock, not app.clock"
    );
    for (file, source) in [
        ("page_reads.rs", reads),
        ("games_table.rs", include_str!("games_table.rs")),
    ] {
        assert!(
            !source.contains("app.clock"),
            "{file} must not read app.clock"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shell_spec_matches_design_doc() {
    let spec = overlay_shell_spec(412, Some("DP-1"));
    assert_eq!(spec.width, 360);
    assert_eq!(spec.margin, 24);
    assert!(spec.anchor_bottom, "bottom-right, not top-right");
    assert!(spec.anchor_right, "bottom-right, not top-right");
    assert_eq!(spec.exclusive_zone, 0);
    assert!(spec.layer_overlay);
    assert!(spec.keyboard_none);
    assert!(spec.events_transparent);
    assert_eq!(spec.output.as_deref(), Some("DP-1"));
    assert_eq!(overlay_shell_spec(100, Some("  ")).output, None);
    assert_eq!(overlay_shell_spec(100, None).height, 200);
}

#[test]
fn sample_model_has_header_last_game_strip_and_heroes() {
    let games = sample_games();
    let seasons = sample_seasons();
    // Newest game's instant, 22:00 UTC is already 00:00 in Europe/Oslo
    // and drops the Sept 2 evening games off "tonight".
    let clock = games[0].played_at;
    let model = build_model(
        &games,
        &seasons,
        &SeasonSel::Season("season-17".into()),
        clock,
        true,
        true,
    );
    assert_eq!(model.season_label, "Season 17");
    assert_eq!(model.record.wins, 2);
    assert_eq!(model.record.losses, 1);
    assert!(
        model.win_rate_line().contains("67%"),
        "{}",
        model.win_rate_line()
    );
    assert!(
        model.win_rate_line().contains("2-1"),
        "{}",
        model.win_rate_line()
    );
    let last = model.last_game.as_ref().expect("last game");
    assert_eq!(last.map_name, "King's Row");
    assert_eq!(last.hero, "Junker Queen");
    assert_eq!(last.outcome, Outcome::Win);
    assert!(last.has_stat_line());
    assert_eq!(model.tonight_outcomes.len(), 3);
    assert_eq!(
        model.tonight_outcomes,
        vec![Outcome::Win, Outcome::Loss, Outcome::Win]
    );
    assert_eq!(model.top_heroes.len(), 3);
    let names: Vec<&str> = model.top_heroes.iter().map(|h| h.hero.as_str()).collect();
    assert_eq!(names, ["Ana", "Ashe", "Junker Queen"]);
    // Stored 21:14Z; the strip shows it in the machine's zone.
    assert_eq!(games[0].played_at.format("%H:%M").to_string(), "21:14");
    let expected = crate::model::local_hm(games[0].played_at);
    assert_eq!(model.last_tab, format!("Last Tab {expected}"));
    assert_eq!(model.sync_label, "Sync on");
    assert!(content_height(&model) >= 200);
    assert!(content_height(&model) <= 900);
}

#[test]
fn empty_model_copy() {
    let clock = Utc.with_ymd_and_hms(2026, 9, 2, 22, 0, 0).unwrap();
    let model = build_model(&[], &[], &SeasonSel::AllTime, clock, false, false);
    assert_eq!(model.season_label, "All time");
    assert!(model.last_game.is_none());
    assert!(model.tonight_outcomes.is_empty());
    assert!(model.top_heroes.is_empty());
    assert_eq!(model.last_tab, "No Tab yet");
    assert_eq!(model.sync_label, "Sync off");
    assert_eq!(companion_copy(false, false), "Companion waiting for game");
    assert_eq!(companion_copy(false, true), "Companion hidden");
    assert_eq!(companion_copy(true, true), "Companion showing");
    assert_eq!(model.hotkey_hint, None);
    let with_hint = OverlayModel {
        hotkey_hint: Some("Hide or show with Super+Shift+C".into()),
        ..model
    };
    assert!(content_height(&with_hint) > content_height(&empty_without_hint(&clock)));
    let _ = view(&with_hint);
}

fn empty_without_hint(clock: &DateTime<Utc>) -> OverlayModel {
    build_model(&[], &[], &SeasonSel::AllTime, *clock, false, false)
}

#[test]
fn overlay_view_builds_for_empty_and_sample() {
    let games = sample_games();
    let clock = games[0].played_at;
    let empty = build_model(&[], &[], &SeasonSel::AllTime, clock, false, false);
    let _ = view(&empty);
    let mut unreadable = empty.clone();
    unreadable.list_unreadable = true;
    // The view draws the warning card and leaves the heroes block out.
    assert!(unreadable.last_game.is_none());
    assert_eq!(
        super::empty_card(unreadable.list_unreadable).0,
        crate::snapshot_notice::GAMES_LIST_WARNING
    );
    assert!(super::heroes_hidden(
        &unreadable.top_heroes,
        unreadable.list_unreadable
    ));
    let _ = view(&unreadable);
    let sample = build_model(
        &games,
        &sample_seasons(),
        &SeasonSel::Season("season-17".into()),
        clock,
        true,
        true,
    );
    let _ = view(&sample);
}

#[test]
fn tonight_squares_carry_a_letter() {
    assert_eq!(outcome_letter(Outcome::Win), "W");
    assert_eq!(outcome_letter(Outcome::Loss), "L");
    assert_eq!(outcome_letter(Outcome::Draw), "D");
    assert_eq!(outcome_letter(Outcome::Unknown), "");
    let games = sample_games();
    let model = build_model(
        &games,
        &sample_seasons(),
        &SeasonSel::AllTime,
        games[0].played_at,
        true,
        true,
    );
    let _ = view(&model);
    // tonight_strip_labels is what the view is given for the strip.
    assert_eq!(
        tonight_strip_labels(&model.tonight_outcomes),
        vec!["W".to_string(), "L".to_string(), "W".to_string()],
    );
    assert!(page_indicator_labels(&model.pages).contains(&TONIGHT_PIP));
}

#[test]
fn tonight_strip_shows_newest_13_and_plus_n() {
    // Newest first: W, D, then 13 L. Taking the oldest 13 would be
    // all L, so the first two labels would not be W and D.
    let mut outcomes = vec![Outcome::Win, Outcome::Draw];
    outcomes.extend(vec![Outcome::Loss; 13]);
    let labels = tonight_strip_labels(&outcomes);
    assert_eq!(&labels[..2], ["W", "D"]);
    assert_eq!(labels[TONIGHT_STRIP_MAX], "+2");
    let mut model = build_model(
        &sample_games(),
        &sample_seasons(),
        &SeasonSel::AllTime,
        sample_games()[0].played_at,
        true,
        true,
    );
    model.tonight_outcomes = outcomes;
    let _ = view(&model);
    assert_eq!(tonight_strip_labels(&[Outcome::Win; 13]).len(), 13);
}

#[test]
fn every_page_and_the_hold_build_a_view() {
    let games = sample_games();
    let clock = games[0].played_at;
    let tonight = build_model(
        &games,
        &sample_seasons(),
        &SeasonSel::AllTime,
        clock,
        true,
        true,
    );
    let tonight_h = content_height(&tonight);
    let _ = view(&tonight);
    assert_eq!(
        page_indicator_labels(&tonight.pages),
        vec![TONIGHT_PIP, "Tonight"]
    );
    assert_eq!(
        page_indicator_dots(&tonight.pages),
        vec![true, false, false, false]
    );
    for page in [Page::MapVote, Page::BansAndPicks, Page::Matchup, Page::Tip] {
        let model = OverlayModel {
            pages: PageState {
                page,
                ..PageState::default()
            },
            ..tonight.clone()
        };
        let _ = view(&model);
        let labels = page_indicator_labels(&model.pages);
        if page == Page::Tip {
            assert_eq!(labels, vec!["Tip"], "{page:?}");
        } else {
            assert!(labels.contains(&TONIGHT_PIP), "{page:?}");
            assert!(labels.contains(&page.name()), "{page:?}");
        }
        // Four dots with this page's lit, and none on Tip.
        let dots = match page {
            Page::MapVote => vec![false, true, false, false],
            Page::BansAndPicks => vec![false, false, true, false],
            Page::Matchup => vec![false, false, false, true],
            _ => vec![],
        };
        assert_eq!(page_indicator_dots(&model.pages), dots, "{page:?}");
        if page == Page::BansAndPicks {
            // Filled Bans and picks draws its own body, not a stub.
            let filled = OverlayModel {
                bans_picks: crate::overlay_bans::build_page(
                    &games,
                    Some("Circuit Royal"),
                    true,
                    false,
                ),
                ..model.clone()
            };
            assert!(
                crate::overlay_bans::body_height(&filled.bans_picks) > 18,
                "Bans and picks is a filled page"
            );
            let _ = view(&filled);
        } else if page == Page::Matchup {
            let filled = OverlayModel {
                matchup: crate::overlay_matchup::build_page(
                    &games,
                    Some("Circuit Royal"),
                    Some("Widowmaker"),
                    true,
                ),
                ..model.clone()
            };
            assert!(
                crate::overlay_matchup::body_height(&filled.matchup) > 18,
                "Matchup is a filled page"
            );
            let _ = view(&filled);
        } else {
            // Map vote and Tip stay shorter than Tonight here.
            assert!(content_height(&model) < tonight_h, "{page:?}");
        }
    }
    let held = OverlayModel {
        pages: overlay_pages::safe_page(PageState::default()),
        ..tonight.clone()
    };
    let _ = view(&held);
    assert_eq!(
        page_indicator_labels(&held.pages),
        vec![TONIGHT_PIP, "Tonight", overlay_pages::HELD_TAG]
    );
    assert_eq!(
        indicator_labels(&held.pages),
        IndicatorLabels {
            pip: Some(TONIGHT_PIP),
            name: "Tonight",
            tag: Some(overlay_pages::HELD_TAG),
        }
    );
    assert_eq!(
        page_indicator_dots(&held.pages),
        vec![true, false, false, false]
    );
    assert_eq!(
        safe_page_footer_label(&held.pages, overlay_pages::DEFAULT_SAFE_BIND).as_deref(),
        Some("Safe page with Super+Shift+G")
    );
    assert_eq!(
        safe_page_footer_label(&tonight.pages, overlay_pages::DEFAULT_SAFE_BIND),
        None
    );
}

#[test]
fn an_unreadable_list_uses_warn_and_an_empty_list_stays_quiet() {
    let (copy, ink) = super::empty_card(true);
    assert_eq!(copy, crate::snapshot_notice::GAMES_LIST_WARNING);
    assert_eq!(ink, crate::theme::WARN);
    let (copy, ink) = super::empty_card(false);
    assert_eq!(
        copy,
        "No games yet tonight. Press Tab in-game to capture the scoreboard."
    );
    assert_eq!(ink, crate::theme::TEXT_3);
}

/// The Top heroes block is left out only for an empty hero list from an
/// unreadable games list (#1080 nit 4, #1145 nit 26).
#[test]
fn the_heroes_block_hides_only_for_an_unreadable_empty_list() {
    assert!(super::heroes_hidden(&[], true));
    assert!(!super::heroes_hidden(&[], false));
    let games = sample_games();
    let model = build_model(
        &games,
        &sample_seasons(),
        &SeasonSel::AllTime,
        games[0].played_at,
        true,
        true,
    );
    assert!(!model.top_heroes.is_empty());
    assert!(!super::heroes_hidden(&model.top_heroes, true));
    assert!(!super::heroes_hidden(&model.top_heroes, false));
}

#[test]
fn tonight_heroes_survive_utc_offsets() {
    use chrono::FixedOffset;
    let games = sample_games();
    let clock = games[0].played_at;
    for hours in [-12, -5, 0, 2, 9, 12] {
        let tz = FixedOffset::east_opt(hours * 3600).unwrap();
        let today = clock.with_timezone(&tz).date_naive();
        let tonight: Vec<Game> = games
            .iter()
            .filter(|g| g.played_at.with_timezone(&tz).date_naive() == today)
            .cloned()
            .collect();
        assert_eq!(tonight.len(), 3, "offset {hours}h tonight count");
        let stats = crate::aggregate::aggregate(&tonight, None, None);
        assert_eq!(
            stats.heroes.len(),
            3,
            "offset {hours}h heroes (aggregation is not TZ-dated)"
        );
    }
}

#[test]
fn ellipsize_caps_one_line() {
    assert_eq!(ellipsize("King's Row", 28), "King's Row");
    assert_eq!(ellipsize("abcdefghij", 8), "abcdefg…");
}
