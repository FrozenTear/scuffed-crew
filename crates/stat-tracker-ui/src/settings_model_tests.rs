use super::*;

#[test]
fn two_columns_from_1100() {
    assert_eq!(columns_for(0.0), 1);
    assert_eq!(columns_for(760.0), 1);
    assert_eq!(columns_for(1099.9), 1);
    assert_eq!(columns_for(1100.0), 2);
    assert_eq!(columns_for(3000.0), 2);
    assert_eq!(columns_for(f32::NAN), 1);
    assert_eq!(columns_for(f32::INFINITY), 1);
}

#[test]
fn the_page_is_capped_in_both_modes() {
    assert_eq!(page_width(976.0), SINGLE_COLUMN_MAX);
    assert_eq!(page_width(700.0), 700.0);
    assert_eq!(page_width(1200.0), 1200.0);
    assert_eq!(page_width(3400.0), PAGE_MAX);
    assert_eq!(PAGE_MAX, 1544.0);
    assert_eq!(page_width(f32::NAN), 0.0);
}

#[test]
fn sections_follow_the_spec_order() {
    let everyday: Vec<_> = EverydaySection::ALL.iter().map(|s| s.title()).collect();
    assert_eq!(
        everyday,
        [
            "Player and sessions",
            "Companion",
            "Website account",
            "Updates"
        ]
    );
    let advanced: Vec<_> = AdvancedSection::ALL.iter().map(|s| s.title()).collect();
    assert_eq!(
        advanced,
        [
            "Capture and reading",
            "Tracker service",
            "Stored data",
            "Website connection",
            "Troubleshooting"
        ]
    );
}

#[test]
fn rows_with_a_tracker_key_are_tagged_after_restart() {
    for section in AdvancedSection::ALL {
        assert_eq!(
            section.after_restart(),
            section != AdvancedSection::StoredData,
            "{section:?}"
        );
    }
    assert!(!needs_restart("session_window_secs"));
    assert!(!needs_restart("update_channel"));
    assert!(needs_restart("player_name"));
    assert!(needs_restart("auto_detect"));
}

#[test]
fn every_listed_key_is_a_config_key() {
    let mut config = Config::default();
    config.screencast_max_fps = Some(3);
    config.screencast_pause_between_grabs = Some(false);
    config.ocr_threads = Some(2);
    config.name_reader = false;
    config.shadow_recognizer = true;
    config.bans_picks_reader = false;
    config.sync = Some(stat_tracker::config::SyncConfig {
        server_url: "https://example.org".into(),
        token: "t".into(),
    });
    config.capture_output = Some("DP-3".into());
    config.capture_route = CaptureRoute::Screencast;
    config.capture_mode = CaptureMode::Window;
    config.window_fullscreen_fallback = true;
    config.reader_pack_url = Some("https://example.org/packs".into());
    config.update_channel = "prerelease".into();
    config.setup_completed = true;
    config.debug_ocr = true;
    config.debug_save_pregame_screens = true;
    config.reader = stat_tracker::config::ReaderSetting::OcrV1;
    config.ocr = stat_tracker::config::OcrSetting::Off;
    config.share_report_pictures = true;
    config.capture_only_on_screen = false;
    config.mouse_telemetry = true;
    config.rank_reader = true;
    config.hud_own_hero_reader = true;
    config.board_hero_reader = true;
    config.save_enemy_heroes = true;
    // Keys left out while they hold their default are set above.
    let serde_json::Value::Object(map) = serde_json::to_value(&config).unwrap() else {
        panic!("config is a table");
    };
    let all = AdvancedSection::ALL
        .iter()
        .flat_map(|s| s.keys().iter())
        .chain(APP_ONLY_KEYS.iter());
    for key in all {
        assert!(map.contains_key(*key), "{key}");
    }
}

#[test]
fn advanced_rows_start_closed_and_fold_independently() {
    let mut open = AdvancedOpen::default();
    assert!(!open.any_open());
    open.toggle(AdvancedSection::CaptureReading);
    open.toggle(AdvancedSection::StoredData);
    assert!(open.is_open(AdvancedSection::CaptureReading));
    assert!(open.is_open(AdvancedSection::StoredData));
    assert!(!open.is_open(AdvancedSection::TrackerService));
    open.toggle(AdvancedSection::CaptureReading);
    open.toggle(AdvancedSection::StoredData);
    assert!(!open.any_open());
}

#[test]
fn reader_choice_round_trips_through_the_switches() {
    for choice in ReaderChoice::ALL {
        assert_eq!(
            ReaderChoice::from_switches(choice.new_reader(), choice.classic_ocr()),
            choice
        );
    }
    assert_eq!(
        ReaderChoice::from_switches(false, false),
        ReaderChoice::NewOnly
    );
}

fn values() -> AdvancedValues {
    AdvancedValues {
        route: "Automatic",
        monitor: "DP-3".into(),
        reader: ReaderChoice::NewWithOcrBackup,
        autostart: true,
        auto_detect: true,
        poll_ms: 1500,
        cooldown_secs: 120,
        games: Some(857),
        store_bytes: Some(38_240_000),
        sync_host: Some("ow.example.no".into()),
        debug_images: false,
        pregame_screens: false,
        compare_frames: None,
        extra_reader: false,
        report_pictures: false,
        window: false,
    }
}

/// Only the upload switch (PR 560) stays hidden and inert. Report
/// pictures is in its summary again; extra names count as waiting (the
/// Tab reader reads them at start); keys nothing reads count as none,
/// and "öster" after "Öster" is no change.
#[test]
fn summaries_and_counts_follow_what_is_shown_and_read() {
    assert_eq!(HIDDEN_KEYS, ["live_upload"]);
    let mut v = values();
    v.report_pictures = true;
    assert!(
        AdvancedSection::CaptureReading
            .summary(&v)
            .ends_with(", report pictures on")
    );
    let running = Config::default();
    let mut saved = running.clone();
    (saved.live_upload, saved.share_report_pictures) = (false, true);
    saved.share_stat_pictures = true;
    assert_eq!(changes_waiting(&running, &saved), 0);
    saved.rank_reader = true;
    assert_eq!(changes_waiting(&running, &saved), 1, "read at start");
    saved.rank_reader = false;
    saved.player_names = vec!["Alt".into()];
    assert_eq!(changes_waiting(&running, &saved), 1);
    let mut main = running.clone();
    main.player_name = Some("Öster".into());
    let mut same = main.clone();
    same.player_names = vec!["öster".into()];
    assert_eq!(changes_waiting(&main, &same), 0, "one name");
    assert!(needs_restart("player_names") && needs_restart("rank_reader"));
    assert!(!needs_restart("share_stat_pictures"));
    assert!(AdvancedSection::CaptureReading.after_restart());
}

#[test]
fn advanced_summaries_name_only_what_the_rows_hold() {
    let mut v = values();
    assert_eq!(
        AdvancedSection::CaptureReading.summary(&v),
        "Automatic capture on DP-3, new reader with OCR backup, extra number reader off, report pictures off"
    );
    assert_eq!(
        AdvancedSection::TrackerService.summary(&v),
        "Starts on login, watches for match start and end, checks every 1.5 s, waits 120 s after a match"
    );
    assert_eq!(
        AdvancedSection::StoredData.summary(&v),
        "857 games on this computer, 38.2 MB. Compact, Delete"
    );
    v.games = None;
    assert_eq!(
        AdvancedSection::StoredData.summary(&v),
        "Can't read the game list, 38.2 MB. Compact, Delete"
    );
    v.store_bytes = None;
    assert_eq!(
        AdvancedSection::StoredData.summary(&v),
        "Can't read the game list. Compact, Delete"
    );
    assert_eq!(
        AdvancedSection::WebsiteConnection.summary(&v),
        "Uploads to ow.example.no. Manual server and token, has its own Apply"
    );
    assert!(!AdvancedSection::Troubleshooting.summary(&v).contains("KDE"));
    assert!(
        !AdvancedSection::Troubleshooting
            .summary(&v)
            .contains("number reader")
    );
    assert!(
        AdvancedSection::Troubleshooting
            .summary(&v)
            .starts_with("Debug images off, screens around each game off, ")
    );
    v.pregame_screens = true;
    assert!(
        AdvancedSection::Troubleshooting
            .summary(&v)
            .contains("screens around each game on")
    );
    v.auto_detect = false;
    v.compare_frames = Some(true);
    v.sync_host = None;
    assert_eq!(
        AdvancedSection::TrackerService.summary(&v),
        "Starts on login, match watching off"
    );
    assert!(
        AdvancedSection::Troubleshooting
            .summary(&v)
            .contains("KDE compare frames on")
    );
    assert!(
        AdvancedSection::WebsiteConnection
            .summary(&v)
            .starts_with("Uploads off")
    );
}

#[test]
fn durations_read_naturally() {
    assert_eq!(duration_line(4000), "4 s");
    assert_eq!(duration_line(1500), "1.5 s");
    assert_eq!(duration_line(1250), "1.25 s");
    assert_eq!(duration_line(80), "80 ms");
}

#[test]
fn host_comes_out_of_the_address() {
    assert_eq!(url_host("https://ow.example.no/"), "ow.example.no");
    assert_eq!(url_host("http://127.0.0.1:3030/api"), "127.0.0.1:3030");
    assert_eq!(url_host("crew.example"), "crew.example");
}

#[test]
fn session_window_keeps_any_stored_value_and_lists_zero() {
    let opts = session_window_options(Some(1800));
    assert_eq!(opts.len(), SESSION_WINDOW_PRESETS.len());
    assert_eq!(SessionWindow(1800).to_string(), "30 min");
    assert_eq!(SessionWindow(10_800).to_string(), "3 hours");
    let odd = session_window_options(Some(2700));
    assert!(odd.contains(&SessionWindow(2700)));
    assert!(odd.windows(2).all(|w| w[0].0 < w[1].0));
    let zero = session_window_options(Some(0));
    assert_eq!(zero[0], SessionWindow(0));
    assert_eq!(SessionWindow(0).to_string(), "Off");
}

#[test]
fn chips_round_trip_the_comma_text() {
    assert_eq!(
        parse_process_names("Overwatch.exe, ow.exe"),
        ["Overwatch.exe", "ow.exe"]
    );
    assert_eq!(without_chip("Overwatch.exe, ow.exe", 0), "ow.exe");
    assert_eq!(without_chip("Overwatch.exe", 5), "Overwatch.exe");
    assert_eq!(with_chip("Overwatch.exe", "overwatch.EXE"), "Overwatch.exe");
    assert_eq!(with_chip("", "  "), "");
    assert_eq!(with_chip("", " , ,"), "");
}

#[test]
fn a_draft_with_commas_adds_each_name_once() {
    assert_eq!(
        with_chip("Overwatch.exe", "foo, Overwatch.exe"),
        "Overwatch.exe, foo"
    );
    assert_eq!(with_chip("", "a.exe, A.EXE\nb.exe"), "a.exe, b.exe");
    let added = with_chip("Overwatch.exe", "foo, overwatch.EXE");
    assert_eq!(parse_process_names(&added), ["Overwatch.exe", "foo"]);
}

#[test]
fn a_name_chip_drops_the_battle_tag() {
    assert_eq!(name_chip("FrozenTear#2112").as_deref(), Some("FrozenTear"));
    assert_eq!(name_chip(" FrozenTear ").as_deref(), Some("FrozenTear"));
    assert_eq!(name_chip("A#B").as_deref(), Some("A#B"));
    assert_eq!(name_chip("#1234"), None);
    assert_eq!(name_chip("  "), None);
    assert_eq!(name_chip("Ab#1234"), None, "too short to match");
    assert_eq!(name_chip("Öst").as_deref(), Some("Öst"));
}

#[test]
fn process_names_split_comma_and_newline() {
    assert_eq!(
        parse_process_names("Overwatch.exe\nwine\n"),
        vec!["Overwatch.exe", "wine"]
    );
    assert!(parse_process_names("  ,  \n").is_empty());
}

#[test]
fn changes_waiting_counts_tracker_settings_only() {
    let base = Config::default();
    assert_eq!(changes_waiting(&base, &base), 0);
    let mut now = base.clone();
    now.auto_detect.cooldown_secs += 1;
    assert_eq!(changes_waiting(&base, &now), 1);
    now.game_process_names.push("ow2.exe".into());
    assert_eq!(changes_waiting(&base, &now), 2);
    // Only this app reads these.
    let mut app_only = base.clone();
    app_only.update_channel = "alpha".into();
    app_only.session_window_secs = 10_800;
    app_only.reader_pack_url = Some("https://example.org".into());
    app_only.setup_completed = !base.setup_completed;
    assert_eq!(changes_waiting(&base, &app_only), 0);
}

#[test]
fn one_reader_pick_is_one_change() {
    let base = Config::default();
    for choice in ReaderChoice::ALL {
        let mut now = base.clone();
        now.reader = if choice.new_reader() {
            stat_tracker::config::ReaderSetting::New
        } else {
            stat_tracker::config::ReaderSetting::OcrV1
        };
        now.ocr = if choice.classic_ocr() {
            stat_tracker::config::OcrSetting::On
        } else {
            stat_tracker::config::OcrSetting::Off
        };
        let want = usize::from(choice != ReaderChoice::of(&base));
        assert_eq!(changes_waiting(&base, &now), want, "{choice:?}");
    }
}

#[test]
fn values_the_form_normalises_are_not_changes() {
    let hand = Config {
        capture_output: Some(String::new()),
        sync: Some(stat_tracker::config::SyncConfig {
            server_url: "http://crew.example".into(),
            token: "t".into(),
        }),
        ..Config::default()
    };
    let saved = as_form_would_save(&hand);
    assert_eq!(changes_waiting(&hand, &saved), 0);
}

#[test]
fn changes_waiting_words_split_the_count() {
    assert_eq!(
        changes_waiting_words(1),
        ("1".to_string(), " change waiting")
    );
    assert_eq!(
        changes_waiting_words(3),
        ("3".to_string(), " changes waiting")
    );
}

#[test]
fn config_edits_store_defaults_as_missing() {
    let mut c = Config::default();
    ConfigEdit::FrameRate(Some(3)).apply(&mut c);
    assert_eq!(c.screencast_max_fps, Some(3));
    ConfigEdit::FrameRate(Some(SCREENCAST_MAX_FPS_DEFAULT)).apply(&mut c);
    assert_eq!(c.screencast_max_fps, None);
    ConfigEdit::FrameRate(Some(9)).apply(&mut c);
    assert_eq!(c.screencast_max_fps, Some(SCREENCAST_MAX_FPS_MAX));
    ConfigEdit::FrameRate(None).apply(&mut c);
    assert_eq!(c.screencast_max_fps, None);

    ConfigEdit::PauseBetweenGrabs(false).apply(&mut c);
    assert_eq!(c.screencast_pause_between_grabs, Some(false));
    ConfigEdit::PauseBetweenGrabs(true).apply(&mut c);
    assert_eq!(c.screencast_pause_between_grabs, None);
    c.screencast_pause_between_grabs = Some(true);
    ConfigEdit::PauseBetweenGrabs(true).apply(&mut c);
    assert_eq!(c.screencast_pause_between_grabs, Some(true));

    ConfigEdit::NameReader(false).apply(&mut c);
    assert!(!c.name_reader);
    ConfigEdit::OcrWorkers(Some(12)).apply(&mut c);
    assert_eq!(c.ocr_threads, Some(OCR_WORKERS_MAX));
    ConfigEdit::OcrWorkers(None).apply(&mut c);
    assert_eq!(c.ocr_threads, None);
}

#[test]
fn frame_rates_and_workers_list_every_choice() {
    let rates: Vec<String> = frame_rate_options().iter().map(|r| r.to_string()).collect();
    assert_eq!(rates.len(), 5);
    assert_eq!(
        rates[(SCREENCAST_MAX_FPS_DEFAULT - 1) as usize],
        format!("{SCREENCAST_MAX_FPS_DEFAULT} fps (default)")
    );
    assert_eq!(rates[0], "1 fps");
    let workers = ocr_worker_options();
    assert_eq!(workers.len(), 9);
    assert_eq!(workers[0].to_string(), "Auto");
    assert_eq!(workers[8].to_string(), "8");
}

#[test]
fn pause_switch_follows_the_override() {
    let niri = auto_pause("niri", None);
    assert_eq!(niri, AutoPause::On);
    assert_eq!(
        pause_row(PauseOverride::Auto, niri),
        PauseRow {
            on: true,
            locked: false,
            can_toggle: true,
            note: None,
            pauses: true,
        }
    );
    assert!(!pause_row(PauseOverride::ConfigOff, niri).on);
    assert!(pause_row(PauseOverride::ConfigOff, niri).can_toggle);
    assert!(pause_row(PauseOverride::EnvOn, niri).locked);
    assert!(pause_row(PauseOverride::EnvOn, niri).pauses);
    assert!(!pause_row(PauseOverride::EnvOff, niri).on);
    assert!(!pause_row(PauseOverride::EnvOff, niri).can_toggle);
}

/// Automatic does not pause on GNOME, Plasma 5 or wlroots desktops, so
/// the switch does not claim it does there.
#[test]
fn automatic_pause_shows_what_this_desktop_gets() {
    for (desktop, version) in [
        ("GNOME", None),
        ("ubuntu:GNOME", None),
        ("KDE", Some("5")),
        ("sway", None),
    ] {
        let row = pause_row(PauseOverride::Auto, auto_pause(desktop, version));
        assert!(!row.on && !row.pauses && !row.can_toggle, "{desktop}");
        assert!(
            row.note.is_some_and(|n| n.starts_with("Off on")),
            "{desktop}"
        );
    }
    let plasma6 = pause_row(PauseOverride::Auto, auto_pause("KDE", Some("6")));
    assert!(plasma6.on && !plasma6.pauses, "unknown is not claimed");
    assert!(plasma6.note.is_some_and(|n| n.contains("KWin 6.1")));
    assert!(matches!(auto_pause("", None), AutoPause::Unknown(_)));
}

#[test]
fn only_a_value_the_tracker_takes_locks_ocr_workers() {
    assert_eq!(ocr_env_lock(None), None);
    assert_eq!(ocr_env_lock(Some("")), None);
    assert_eq!(ocr_env_lock(Some("0")), None);
    assert_eq!(ocr_env_lock(Some("abc")), None);
    assert_eq!(ocr_env_lock(Some(" 3")), None);
    assert_eq!(ocr_env_lock(Some("3")), Some(3));
    assert_eq!(
        ocr_workers_help(4, true),
        "About 23 MB each. Auto uses 4 on this computer."
    );
    assert_eq!(ocr_workers_help(2, false), "About 23 MB each.");
}

#[test]
fn auto_monitor_follows_the_tracker_rule() {
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        auto_monitor_label(&names(&["eDP-1", "DP-3"])),
        "Auto (DP-3)"
    );
    assert_eq!(auto_monitor_label(&names(&["eDP-1"])), "Auto (eDP-1)");
    assert_eq!(auto_monitor_label(&names(&["DP-1", "DP-3"])), "Auto");
    assert_eq!(auto_monitor_label(&[]), "Auto");
    assert_eq!(
        monitor_phrase("", &names(&["eDP-1", "HDMI-A-1"])),
        "HDMI-A-1"
    );
    assert_eq!(monitor_phrase(" DP-2 ", &[]), "DP-2");
    assert_eq!(monitor_phrase("", &[]), "the Auto monitor");
}

#[test]
fn stream_rows_apply_only_where_the_stream_runs() {
    assert!(stream_rows_apply(
        "KDE",
        SessionKind::Wayland,
        CaptureRoute::Auto,
        None
    ));
    assert!(stream_rows_apply(
        "GNOME",
        SessionKind::Wayland,
        CaptureRoute::Auto,
        None
    ));
    assert!(!stream_rows_apply(
        "niri",
        SessionKind::Wayland,
        CaptureRoute::Auto,
        None
    ));
    assert!(stream_rows_apply(
        "niri",
        SessionKind::Wayland,
        CaptureRoute::Screencast,
        None
    ));
    assert!(!stream_rows_apply(
        "KDE",
        SessionKind::Wayland,
        CaptureRoute::Screenshot,
        None
    ));
    assert!(!stream_rows_apply(
        "KDE",
        SessionKind::Wayland,
        CaptureRoute::Kwin,
        None
    ));
    assert!(!stream_rows_apply(
        "KDE",
        SessionKind::X11,
        CaptureRoute::Screencast,
        None
    ));
    assert!(
        !stream_rows_apply(
            "niri",
            SessionKind::Wayland,
            CaptureRoute::Screencast,
            Some("wayshot")
        ),
        "STAT_TRACKER_CAPTURE wins over the saved route"
    );
    assert!(stream_rows_apply(
        "niri",
        SessionKind::Wayland,
        CaptureRoute::Screenshot,
        Some("screencast")
    ));
    assert!(
        stream_rows_apply("KDE", SessionKind::Wayland, CaptureRoute::Screencast, None),
        "the saved route is what the tracker uses after a restart"
    );
    assert!(!stream_rows_apply(
        "KDE",
        SessionKind::Wayland,
        CaptureRoute::Screenshot,
        None
    ));
}

#[test]
fn the_strip_never_shows_the_ui_crate_version() {
    assert_eq!(strip_version(Some("0.6.0")), "0.6.0");
    let fallback = strip_version(None);
    assert_eq!(fallback, crate::update::daemon_package_version());
    assert_ne!(fallback, env!("CARGO_PKG_VERSION"));
    assert_eq!(strip_version(Some("  ")), fallback);
}

#[test]
fn changed_dots_compare_with_a_fresh_install() {
    let base = Config::default();
    for row in [
        DefaultRow::SessionWindow,
        DefaultRow::CaptureMethod,
        DefaultRow::Monitor,
        DefaultRow::GameProcesses,
        DefaultRow::PauseBetweenGrabs,
        DefaultRow::FrameRate,
        DefaultRow::Reader,
        DefaultRow::NameReader,
        DefaultRow::OcrWorkers,
    ] {
        assert!(!differs_from_default(&base, row), "{row:?}");
    }
    let mut c = base.clone();
    c.session_window_secs = 10_800;
    c.capture_output = Some("DP-3".into());
    c.screencast_max_fps = Some(3);
    c.ocr_threads = Some(2);
    assert!(differs_from_default(&c, DefaultRow::SessionWindow));
    assert!(differs_from_default(&c, DefaultRow::Monitor));
    assert!(differs_from_default(&c, DefaultRow::FrameRate));
    assert!(differs_from_default(&c, DefaultRow::OcrWorkers));
    assert!(!differs_from_default(&c, DefaultRow::NameReader));
}

#[test]
fn copy_has_no_plan_codes() {
    let mut all: Vec<String> = Vec::new();
    all.extend(EverydaySection::ALL.iter().map(|s| s.title().to_string()));
    for s in AdvancedSection::ALL {
        all.push(s.title().into());
        all.push(s.summary(&values()));
    }
    all.extend(ReaderChoice::ALL.iter().map(|c| c.label().to_string()));
    for line in all {
        assert!(!line.contains("S11"), "{line}");
    }
}

/// A Sign out or another token reaches the running tracker by itself. The
/// first sign-in still waits for a restart, for the reader packs.
#[test]
fn only_the_first_sign_in_waits_for_a_restart() {
    let signed_in = |token: &str| Config {
        sync: Some(stat_tracker::config::SyncConfig::new(
            "https://crew.example",
            token,
        )),
        ..Config::default()
    };
    let out = Config::default();
    for (running, saved, waiting) in [
        (signed_in("a"), out.clone(), 0),
        (signed_in("a"), signed_in("b"), 0),
        (out, signed_in("a"), 1),
    ] {
        assert_eq!(changes_waiting(&running, &saved), waiting);
        let keys = crate::settings_bar::waiting_keys_between(&running, &saved);
        assert_eq!(keys.len(), waiting, "{keys:?}");
    }
}
