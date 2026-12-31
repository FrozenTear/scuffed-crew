use super::*;

#[test]
fn sync_url_https_is_allowed() {
    assert!(validate_sync_server_url("https://crew.example").is_ok());
    assert!(validate_sync_server_url("https://crew.example/stats").is_ok());
    assert!(validate_sync_server_url("HTTPS://Crew.Example:443").is_ok());
    assert!(validate_sync_server_url("  https://crew.example  ").is_ok());
}

#[test]
fn sync_url_http_non_loopback_is_rejected() {
    for raw in [
        "http://crew.example",
        "http://crew.example:8080/api",
        "http://10.0.0.5",
        "http://192.168.1.1:3030",
        "http://203.0.113.10",
        "http://[2001:db8::1]",
        "http://0.0.0.0",
        "http://127.0.0.1.evil.example",
        "ftp://localhost",
        "ws://localhost",
        "https://",
        "not a url",
        "",
    ] {
        assert!(
            validate_sync_server_url(raw).is_err(),
            "{raw} must not be allowed to carry the token"
        );
    }
    assert_eq!(
        validate_sync_server_url("http://crew.example"),
        Err(SyncUrlReject::HttpsRequired)
    );
    assert_eq!(
        validate_sync_server_url("http://crew.example")
            .unwrap_err()
            .message(),
        SYNC_URL_HTTPS_REQUIRED
    );
    assert_eq!(
        validate_sync_server_url("not a url"),
        Err(SyncUrlReject::Invalid)
    );
}

#[test]
fn sync_url_http_loopback_is_allowed() {
    for raw in [
        "http://localhost",
        "http://localhost:3030",
        "http://LOCALHOST/api",
        "http://127.0.0.1",
        "http://127.0.0.1:3030/api",
        "http://[::1]",
        "http://[::1]:3030",
    ] {
        assert!(
            validate_sync_server_url(raw).is_ok(),
            "{raw} is loopback and must stay available for local dev"
        );
    }
}

#[test]
fn existing_http_config_still_parses() {
    // Fail safe at send time. A stored cleartext URL must still load so
    // the daemon can refuse it without crashing and without dropping the
    // rest of the file.
    let raw = r#"
data_dir = "/tmp/sst-m20"
capture_output = "DP-1"
player_name = "Ada"
session_window_secs = 1800
debug_ocr = false
game_process_names = ["Overwatch.exe"]

[auto_detect]
enabled = true
poll_interval_secs = 4
cooldown_secs = 120

[sync]
server_url = "http://example.com"
token = "secret"
"#;
    let cfg: Config = toml::from_str(raw).expect("existing shape must still parse");
    assert!(
        !cfg.shadow_recognizer,
        "the shadow recognizer is off unless a config asks for it"
    );
    assert_eq!(
        cfg.finished_game_close_secs, FINISHED_GAME_CLOSE_DEFAULT_SECS,
        "an older config file has no quiet-close setting"
    );
    let sync = cfg.sync.expect("sync block");
    assert_eq!(sync.token, "secret");
    assert_eq!(
        validate_sync_server_url(&sync.server_url),
        Err(SyncUrlReject::HttpsRequired)
    );
}

/// The URL a member may have in config.toml or type, and what it means.
const SLASHED: &[(&str, &str)] = &[
    ("https://crew.example", "https://crew.example"),
    ("https://crew.example/", "https://crew.example"),
    ("https://crew.example//", "https://crew.example"),
    (" https://crew.example/ ", "https://crew.example"),
    ("https://crew.example/ /\t", "https://crew.example"),
    ("https://crew.example/sub/", "https://crew.example/sub"),
    ("http://127.0.0.1:3030/", "http://127.0.0.1:3030"),
];

#[test]
fn a_loaded_url_has_no_slash_at_its_end_and_the_file_stays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    for (written, want) in SLASHED {
        let text = format!(
            "# mine\n{}",
            tests::settings_shaped_without_shadow().replace("https://crew.example", written)
        );
        std::fs::write(&path, &text).expect("seed");
        let loaded = Config::read_at(&path).expect("load");
        assert_eq!(
            loaded.sync.as_ref().expect("sync").server_url,
            *want,
            "{written:?}"
        );
        // Neither a load nor a save that changes nothing rewrites the file.
        loaded.save_at(&path).expect("save");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        // A save of something else leaves the member's line alone too.
        let mut next = loaded.clone();
        next.debug_ocr = true;
        let saved = Config::text_for_save(Some(&text), &next).expect("save");
        assert_eq!(saved, text.replace("debug_ocr = false", "debug_ocr = true"));
    }
}

#[test]
fn every_way_to_store_a_url_drops_the_slash() {
    for (typed, want) in SLASHED {
        let sync = SyncConfig {
            server_url: typed.to_string(),
            token: "tok".to_string(),
        };
        let line = format!("server_url = \"{want}\"\n");

        // Settings, into a new file and into one with a comment to keep.
        let next = Config {
            sync: Some(sync.clone()),
            ..Config::default()
        };
        let existing = "# mine\ndata_dir = \"/tmp/sst-slash\"\n";
        let mut edited = Config::parse_file_contents(existing).expect("parse");
        edited.sync = Some(sync.clone());
        // The setup guide, into a new file, one without sync and one with it.
        let patch = SetupDiskPatch {
            setup_completed: None,
            sync: Some(sync),
        };
        let with_sync = tests::settings_shaped_without_shadow();
        for text in [
            Config::text_for_save(None, &next).expect("new file"),
            Config::text_for_save(Some(existing), &edited).expect("in place"),
            Config::text_for_setup_patch(None, &patch).expect("new file"),
            Config::text_for_setup_patch(Some(existing), &patch).expect("new table"),
            Config::text_for_setup_patch(Some(&with_sync), &patch).expect("in place"),
        ] {
            assert!(text.contains(&line), "{typed:?}\n{text}");
        }
        let in_place = Config::text_for_save(Some(existing), &edited).expect("in place");
        assert!(in_place.starts_with("# mine\n"), "{in_place}");

        // `--server` / `SCUFFED_SERVER`, and the file's URL under `--token`.
        let some = |raw: &str| Some(raw.to_string());
        for (stored, cli) in [(None, some(typed)), (some(typed), None)] {
            let sync = Config::sync_with_cli(None, stored, some("tok"), cli).expect("sync on");
            assert_eq!(sync.server_url, *want, "{typed:?}");
        }
    }
}

#[test]
fn normalizing_does_not_make_a_bad_url_good() {
    for raw in [
        "",
        "  ",
        "/",
        "https://",
        "https:///",
        "http://crew.example/",
    ] {
        assert!(
            validate_sync_server_url(&normalize_server_url(raw)).is_err(),
            "{raw:?}"
        );
    }
}
