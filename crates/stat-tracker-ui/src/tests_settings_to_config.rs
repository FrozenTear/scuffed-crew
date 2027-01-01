//! Guard for [`SettingsForm::to_config`]: every [`Config`] key is either one
//! the form owns or one it keeps from the file it saves over.
//!
//! `to_config` ends in `..base.clone()`, so a key added to `Config` is kept
//! from the file by default. That is right for a key the 0.6 page sets
//! through `ConfigEdit`, and wrong for one the form shows: the form would
//! drop the member's edit on save. The destructure below names every field
//! with no `..`, so a new field stops this test from compiling until it is
//! put in one group. A key the form owns also needs its line in `to_config`.

use std::path::PathBuf;

use stat_tracker::config::{
    AutoDetectConfig, CaptureRoute, Config, OcrSetting, ReaderSetting, ShadowRecognizerControl,
    SyncConfig,
};

use crate::settings::SettingsForm;

/// A file with every key off its default, so a key taken from the wrong
/// side shows up as a default value.
fn every_key_set() -> Config {
    Config {
        data_dir: PathBuf::from("/guard/data"),
        capture_output: Some("DP-1".to_string()),
        capture_route: CaptureRoute::Kwin,
        capture_mode: stat_tracker::config::CaptureMode::Window,
        window_fullscreen_fallback: true,
        debug_portal_frames: true,
        screencast_max_fps: Some(2),
        screencast_pause_between_grabs: Some(false),
        player_name: Some("FrozenTear".to_string()),
        sync: Some(SyncConfig {
            server_url: "https://crew.example".to_string(),
            token: "not-a-real-token".to_string(),
        }),
        auto_detect: AutoDetectConfig {
            enabled: false,
            poll_interval_secs: Some(8),
            poll_interval_ms: Some(750),
            cooldown_secs: 30,
        },
        session_window_secs: 900,
        finished_game_close_secs: 240,
        game_process_names: vec!["Overwatch.exe".to_string(), "wine64".to_string()],
        game_window_ids: vec!["steam_app_0".to_string()],
        debug_ocr: true,
        debug_save_pregame_screens: true,
        report_kit_max_games: Some(80),
        report_kit_max_mb: Some(1000),
        ocr_threads: Some(2),
        shadow_recognizer: true,
        update_channel: "prerelease".to_string(),
        setup_completed: true,
        reader_pack_url: Some("https://crew.example/packs/reader.zip".to_string()),
        reader: ReaderSetting::OcrV1,
        ocr: OcrSetting::Off,
        name_reader: false,
        bans_picks_reader: false,
        player_names: vec!["FrozenAlt".to_string()],
        live_upload: false,
        rank_reader: true,
        hud_own_hero_reader: true,
        board_hero_reader: true,
        save_enemy_heroes: true,
        share_stat_pictures: true,
        share_report_pictures: true,
        capture_only_on_screen: false,
        main_account: None,
        playing_on: None,
        mouse_telemetry: true,
        mouse_device: Some("/dev/input/event6".into()),
    }
}

/// The form is loaded from the defaults and saved over [`every_key_set`]:
/// each key the form owns comes out at its default, each key it keeps comes
/// out as the file had it.
#[test]
fn every_config_key_is_owned_by_the_form_or_kept_from_the_file() {
    let defaults = Config::default();
    let file = every_key_set();
    let control = ShadowRecognizerControl {
        file_on: false,
        locked: false,
    };
    let form = SettingsForm::from_config_and_shadow(&defaults, control);
    let Config {
        // Owned by the form: the form's value wins.
        capture_output,
        capture_route,
        player_name,
        sync,
        auto_detect,
        session_window_secs,
        game_process_names,
        debug_ocr,
        shadow_recognizer,
        reader,
        ocr,
        // Not on the form: kept from the file. `update_channel` is kept
        // while its checkbox still shows what it showed at load.
        data_dir,
        debug_portal_frames,
        debug_save_pregame_screens,
        screencast_max_fps,
        screencast_pause_between_grabs,
        capture_mode,
        window_fullscreen_fallback,
        finished_game_close_secs,
        game_window_ids,
        report_kit_max_games,
        report_kit_max_mb,
        ocr_threads,
        update_channel,
        setup_completed,
        reader_pack_url,
        name_reader,
        bans_picks_reader,
        player_names,
        live_upload,
        rank_reader,
        hud_own_hero_reader,
        board_hero_reader,
        save_enemy_heroes,
        share_stat_pictures,
        share_report_pictures,
        capture_only_on_screen,
        main_account,
        playing_on,
        mouse_telemetry,
        mouse_device,
    } = form.to_config(&file);

    assert_eq!(capture_output, defaults.capture_output);
    assert_eq!(capture_route, defaults.capture_route);
    assert_eq!(player_name, defaults.player_name);
    assert_eq!(sync, defaults.sync);
    assert_eq!(auto_detect.enabled, defaults.auto_detect.enabled);
    assert_eq!(
        auto_detect.cooldown_secs,
        defaults.auto_detect.cooldown_secs
    );
    assert_eq!(
        auto_detect.poll_interval_secs, defaults.auto_detect.poll_interval_secs,
        "the form's poll wins"
    );
    assert_eq!(
        auto_detect.poll_interval_ms, file.auto_detect.poll_interval_ms,
        "the millisecond poll is not on the form"
    );
    assert_eq!(session_window_secs, defaults.session_window_secs);
    assert_eq!(game_process_names, defaults.game_process_names);
    assert_eq!(debug_ocr, defaults.debug_ocr);
    assert_eq!(shadow_recognizer, defaults.shadow_recognizer);
    assert_eq!(reader, defaults.reader);
    assert_eq!(ocr, defaults.ocr);

    assert_eq!(data_dir, file.data_dir);
    assert_eq!(debug_portal_frames, file.debug_portal_frames);
    assert_eq!(debug_save_pregame_screens, file.debug_save_pregame_screens);
    assert_eq!(screencast_max_fps, file.screencast_max_fps);
    assert_eq!(
        screencast_pause_between_grabs,
        file.screencast_pause_between_grabs
    );
    assert_eq!(capture_mode, file.capture_mode);
    assert_eq!(window_fullscreen_fallback, file.window_fullscreen_fallback);
    assert_eq!(finished_game_close_secs, file.finished_game_close_secs);
    assert_eq!(game_window_ids, file.game_window_ids);
    assert_eq!(report_kit_max_games, file.report_kit_max_games);
    assert_eq!(report_kit_max_mb, file.report_kit_max_mb);
    assert_eq!(ocr_threads, file.ocr_threads);
    assert_eq!(update_channel, file.update_channel);
    assert_eq!(setup_completed, file.setup_completed);
    assert_eq!(reader_pack_url, file.reader_pack_url);
    assert_eq!(name_reader, file.name_reader);
    assert_eq!(bans_picks_reader, file.bans_picks_reader);
    assert_eq!(player_names, file.player_names);
    assert_eq!(live_upload, file.live_upload);
    assert_eq!(rank_reader, file.rank_reader);
    assert_eq!(hud_own_hero_reader, file.hud_own_hero_reader);
    assert_eq!(board_hero_reader, file.board_hero_reader);
    assert_eq!(save_enemy_heroes, file.save_enemy_heroes);
    assert_eq!(share_stat_pictures, file.share_stat_pictures);
    assert_eq!(share_report_pictures, file.share_report_pictures);
    assert_eq!(capture_only_on_screen, file.capture_only_on_screen);
    assert_eq!(main_account, file.main_account);
    assert_eq!(playing_on, file.playing_on);
    assert_eq!(mouse_telemetry, file.mouse_telemetry);
    assert_eq!(mouse_device, file.mouse_device);
}

/// A form loaded from a file and saved over it keeps that file: the six 0.6
/// keys off their defaults and the other keys with no form field come back
/// as they were, in the value and in the saved text.
#[test]
fn a_form_saved_over_its_own_file_keeps_every_key() {
    let file = every_key_set();
    let control = ShadowRecognizerControl {
        file_on: file.shadow_recognizer,
        locked: false,
    };
    let mut form = SettingsForm::from_config_and_shadow(&file, control);
    assert_eq!(form.to_config(&file), file);

    let text = Config::text_for_save(None, &file).expect("first save");
    let again = Config::text_for_save(Some(&text), &form.to_config(&file)).expect("resave");
    assert_eq!(again, text, "an unchanged form writes the same bytes");

    form.player_name = "FrozenAlt".to_string();
    let edited = Config::text_for_save(Some(&text), &form.to_config(&file)).expect("edit");
    for line in [
        "player_names = [",
        "live_upload = false",
        "rank_reader = true",
        "hud_own_hero_reader = true",
        "board_hero_reader = true",
        "save_enemy_heroes = true",
        "share_stat_pictures = true",
        "share_report_pictures = true",
        "capture_only_on_screen = false",
        "name_reader = false",
        "bans_picks_reader = false",
        "finished_game_close_secs = 240",
        "game_window_ids = [\"steam_app_0\"]",
        "setup_completed = true",
    ] {
        assert!(edited.contains(line), "{line} lost on save:\n{edited}");
    }
    let back = Config::parse_file_contents(&edited).expect("saved text parses");
    let want = Config {
        player_name: Some("FrozenAlt".to_string()),
        ..file.clone()
    };
    assert_eq!(back, want, "only the edited key changed");
}

/// The Troubleshooting switch Save screens around each game writes
/// `debug_save_pregame_screens` both ways, through the saved text, and a
/// form save after it keeps the edit. It is off by default.
#[test]
fn the_pregame_screens_switch_maps_to_its_config_key_both_ways() {
    use crate::settings_model::{AdvancedSection, ConfigEdit};

    let defaults = Config::default();
    assert!(!defaults.debug_save_pregame_screens, "off by default");
    assert!(
        AdvancedSection::Troubleshooting
            .keys()
            .contains(&"debug_save_pregame_screens")
    );

    let mut on = defaults.clone();
    ConfigEdit::SavePregameScreens(true).apply(&mut on);
    assert!(on.debug_save_pregame_screens);
    // The After restart tag follows the key's name, and any name not read
    // by this app only gets it: the name must be the one the switch
    // writes, which the tracker reads at start.
    let key = "debug_save_pregame_screens";
    let written = serde_json::to_value(&on).expect("config as json");
    assert_eq!(written.get(key), Some(&serde_json::Value::Bool(true)));
    assert!(crate::settings_model::needs_restart(key));
    // Tagged After restart: until the tracker restarts, the switch counts
    // as one change waiting.
    assert_eq!(crate::settings_model::changes_waiting(&defaults, &on), 1);
    assert_eq!(crate::settings_model::changes_waiting(&on, &on), 0);
    let text = Config::text_for_save(None, &on).expect("save on");
    assert!(text.contains("debug_save_pregame_screens = true"), "{text}");
    let read = Config::parse_file_contents(&text).expect("parse on");
    assert!(read.debug_save_pregame_screens);
    let control = ShadowRecognizerControl {
        file_on: read.shadow_recognizer,
        locked: false,
    };
    let form = SettingsForm::from_config_and_shadow(&read, control);
    assert!(
        form.to_config(&read).debug_save_pregame_screens,
        "a form save keeps the switch"
    );

    let mut off = read.clone();
    ConfigEdit::SavePregameScreens(false).apply(&mut off);
    assert!(!off.debug_save_pregame_screens);
    let text = Config::text_for_save(Some(&text), &off).expect("save off");
    let read = Config::parse_file_contents(&text).expect("parse off");
    assert!(!read.debug_save_pregame_screens);
    assert_eq!(
        read, defaults,
        "only the switch changed, back to the defaults"
    );
}

/// The switch's label and help say what it saves, where, how much, and that
/// it stays on this PC (UX Spec, PR 582 wording plus the post-game screens).
#[test]
fn the_screens_around_each_game_copy_is_plain() {
    use crate::settings_cards::{PREGAME_SCREENS_HELP, PREGAME_SCREENS_LABEL};

    assert_eq!(PREGAME_SCREENS_LABEL, "Save screens around each game");
    for words in [
        "ban results, roster, hero select and loading screen",
        "loading screen of each game and the screens after it in debug/pregame",
        "keeping the newest 20 games (up to about 4 to 7 GB at 1440p, about 9 to 15 GB at 4K)",
        "other players' names",
        "stay on this PC only",
        "Turning it off keeps the saved pictures.",
        "Leave it off unless someone asked for them.",
    ] {
        assert!(PREGAME_SCREENS_HELP.contains(words), "{words}");
    }
    for copy in [PREGAME_SCREENS_LABEL, PREGAME_SCREENS_HELP] {
        assert!(
            !copy.contains('\u{2014}') && !copy.contains('\u{2013}'),
            "{copy}"
        );
    }
}

/// The Capture and reading switch Read bans and picks writes
/// `bans_picks_reader` both ways, through the saved text. It is on by
/// default and written only when off, and the tracker reads it once at
/// start.
#[test]
fn the_bans_picks_switch_maps_to_its_config_key_both_ways() {
    use crate::settings_model::{AdvancedSection, ConfigEdit};

    let defaults = Config::default();
    assert!(defaults.bans_picks_reader, "on by default");
    assert!(
        AdvancedSection::CaptureReading
            .keys()
            .contains(&"bans_picks_reader")
    );
    assert!(crate::settings_model::needs_restart("bans_picks_reader"));

    let mut off = defaults.clone();
    ConfigEdit::BansPicksReader(false).apply(&mut off);
    assert!(!off.bans_picks_reader);
    assert_eq!(crate::settings_model::changes_waiting(&defaults, &off), 1);
    let text = Config::text_for_save(None, &off).expect("save off");
    assert!(text.contains("bans_picks_reader = false"), "{text}");
    let read = Config::parse_file_contents(&text).expect("parse off");
    assert!(!read.bans_picks_reader);

    let mut on = read.clone();
    ConfigEdit::BansPicksReader(true).apply(&mut on);
    let text = Config::text_for_save(Some(&text), &on).expect("save on");
    assert!(
        !text.contains("bans_picks_reader"),
        "back to the default: {text}"
    );
    let read = Config::parse_file_contents(&text).expect("parse on");
    assert_eq!(read, defaults, "only the switch changed");
}

/// Every reader switch sits under READERS in Capture and reading: Read
/// bans and picks (from Troubleshooting in alpha.2.3, then CAPTURE), Read
/// my rank after Comp games (from Website account) and the extra number
/// reader (from Troubleshooting). Only Capture and reading lists their
/// keys, after every capture key, and Troubleshooting keeps the two debug
/// switches.
#[test]
fn the_reader_keys_sit_together_in_capture_and_reading() {
    use crate::settings_model::AdvancedSection;

    let readers = [
        "reader",
        "ocr",
        "name_reader",
        "bans_picks_reader",
        "rank_reader",
        "hud_own_hero_reader",
        "board_hero_reader",
        "save_enemy_heroes",
        "shadow_recognizer",
    ];
    let keys = AdvancedSection::CaptureReading.keys();
    for key in readers {
        let holders: Vec<AdvancedSection> = AdvancedSection::ALL
            .into_iter()
            .filter(|s| s.keys().contains(&key))
            .collect();
        assert_eq!(holders, [AdvancedSection::CaptureReading], "{key}");
    }
    let first_reader = keys.iter().position(|k| readers.contains(k)).unwrap();
    assert_eq!(
        keys[first_reader..first_reader + readers.len()],
        readers,
        "the reader keys are one block"
    );
    assert!(
        keys[..first_reader].contains(&"capture_only_on_screen"),
        "after the capture keys, the focus gate included"
    );
    assert_eq!(
        AdvancedSection::Troubleshooting.keys(),
        ["debug_ocr", "debug_save_pregame_screens"]
    );
    assert_eq!(
        crate::settings_cards::BANS_PICKS_LABEL,
        "Read bans and picks"
    );
    assert_eq!(
        crate::settings_cards::BANS_PICKS_HELP,
        "Reads the ban and hero select screens to fill in bans and picks. Bans work at 2560x1440 and 1920x1080, picks at 2560x1440 only."
    );
}

/// A config.toml as alpha.2.3 saved it with Read bans and picks turned off
/// (the switch was under Troubleshooting then).
const ALPHA_2_3_READER_OFF: &str = "\
data_dir = \"/home/member/.local/share/scuffed-stat-tracker\"
capture_route = \"auto\"
player_name = \"Member\"
setup_completed = true
bans_picks_reader = false

[auto_detect]
enabled = true
cooldown_secs = 120
";

/// The key name did not change with the move, so an alpha.2.3 file with
/// the reader off still opens with the switch Off (not locked), and a save
/// of another row keeps it off.
#[test]
fn an_alpha_2_3_config_with_the_reader_off_opens_off() {
    use crate::settings_model::ConfigEdit;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, ALPHA_2_3_READER_OFF).expect("seed");
    let file = Config::read_at(&path).expect("an alpha.2.3 file parses");
    assert!(!file.bans_picks_reader);

    let (_app_dir, mut app) = crate::fixtures::test_app();
    // A live app with no variable from outside (the test's OutsideEnv).
    app.fixture = None;
    app.take_saved_file(file.clone(), &path);
    assert_eq!(app.bans_picks_switch(), (false, false), "Off, not locked");

    let mut saved = file.clone();
    ConfigEdit::SavePregameScreens(true).apply(&mut saved);
    let text = Config::text_for_save(Some(ALPHA_2_3_READER_OFF), &saved).expect("save");
    assert!(text.contains("bans_picks_reader = false"), "{text}");
    assert!(
        !Config::parse_file_contents(&text)
            .expect("parse")
            .bans_picks_reader
    );
}

/// STAT_TRACKER_BANS_PICKS_RECOGNIZER=off still wins over the saved key
/// after the move: the row shows Off and locks, whatever the file says.
#[test]
fn the_bans_picks_env_override_still_wins() {
    use crate::settings_env::{BANS_PICKS_ENV, OutsideEnv};

    let (_dir, mut app) = crate::fixtures::test_app();
    app.fixture = None;
    for saved in [true, false] {
        app.saved_config.bans_picks_reader = saved;
        app.outside_env = Some(OutsideEnv {
            vars: vec![(BANS_PICKS_ENV, "off".to_string())],
            ..OutsideEnv::default()
        });
        assert_eq!(app.bans_picks_switch(), (false, true), "saved {saved}");
    }
    assert_eq!(BANS_PICKS_ENV, "STAT_TRACKER_BANS_PICKS_RECOGNIZER");
}
