//! Dialog state tests for Report a problem.

use super::*;
use chrono::TimeZone;

#[test]
fn include_rank_screen_starts_off_and_reaches_the_build() {
    for d in [
        ReportDialog::new(None, true),
        ReportDialog::new(Some(LogOnlyCategory::Other), false),
        ReportDialog::for_game(Some(GameCategory::WrongStats), true),
        ReportDialog::for_game(None, false),
    ] {
        assert!(!d.rank_included);
    }
    let mut d = ReportDialog::for_game(Some(GameCategory::WrongStats), true);
    let req = |d: &ReportDialog| {
        d.game_build_request(
            Config::default(),
            "s".into(),
            GameCategory::WrongStats,
            CaptureBackend::None,
        )
    };
    assert!(!req(&d).rank_included);
    d.rank_included = true;
    assert!(req(&d).rank_included);
    for copy in [RANK_BOX_LABEL, RANK_BOX_HINT] {
        assert!(
            !copy.contains('\u{2014}') && !copy.contains('\u{2013}'),
            "{copy}"
        );
    }
}

#[test]
fn send_and_save_need_a_current_preview() {
    let zip = Arc::new(ReportZip {
        bytes: vec![1, 2, 3],
        manifest_json: r#"{"game":null,"reason":{"category":"other"}}"#.into(),
        files: Vec::new(),
        log_text: String::new(),
        images: Vec::new(),
        left_out: Vec::new(),
    });
    let mut d = ReportDialog::new(Some(LogOnlyCategory::Other), true);
    assert!(!d.can_send() && !d.can_save());
    d.built = Some(Ok(zip.clone()));
    assert!(d.can_send() && d.can_save());
    d.text_edited_at = Some(Instant::now());
    assert!(!d.can_send() && !d.can_save() && d.zip().is_none());
    d.text_edited_at = None;
    d.building = Some(1);
    assert!(!d.can_send() && !d.can_save());
    d.building = None;
    d.linked = false;
    assert!(!d.can_send() && d.can_save());
    d.linked = true;
    d.send = SendState::Done(SendOutcome::Sent {
        id: "a".into(),
        expires_at: None,
        reports_url: String::new(),
    });
    assert!(!d.can_send() && !d.can_save());
    // A failed send can be retried by hand.
    d.send = SendState::Done(SendOutcome::Failed("x".into()));
    assert!(d.can_send());
    // A new input generation forgets the failure.
    let before = d.generation;
    d.bump();
    assert!(d.generation > before);
    // Generations are process-wide: a reopened dialog's first build never
    // shares a number with a build still in flight from the closed one.
    let closed = ReportDialog::new(Some(LogOnlyCategory::Crash), true).bump();
    let reopened = ReportDialog::new(Some(LogOnlyCategory::Crash), true).bump();
    assert_ne!(closed, reopened);
    assert_eq!(d.send, SendState::Idle);
}

#[test]
fn crash_prompt_follows_the_marker() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(crash_prompt(tmp.path()).is_none());
    let marker = stat_tracker::report::RunMarker {
        pid: 4242,
        started_at: Utc.with_ymd_and_hms(2026, 10, 12, 17, 0, 0).unwrap(),
        last_seen: Utc.with_ymd_and_hms(2026, 10, 12, 18, 0, 0).unwrap(),
    };
    fs::write(
        stat_tracker::report::marker::last_crash_marker_path(tmp.path()),
        marker.format(),
    )
    .unwrap();
    let Some(ReportUi::CrashPrompt { last_seen }) = crash_prompt(tmp.path()) else {
        panic!("expected the crash prompt");
    };
    assert_eq!(last_seen, Some(marker.last_seen));
    stat_tracker::report::marker::dismiss_last_crash(tmp.path()).unwrap();
    assert!(crash_prompt(tmp.path()).is_none());
}

/// 1x1 PNG. `kit::load` accepts it only with a matching `reads.json`.
fn one_pixel_png() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(1, 1, image::Rgb([8, 8, 8]));
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

fn write_checked_kit(dir: &Path, png: &[u8]) {
    use stat_tracker::report::blank::BLANK_TABLE_VERSION;
    use stat_tracker::report::bundle::sha256_hex;
    use stat_tracker::report::kit::{KitRead, KitReads, READS_JSON, SCOREBOARD_PNG};
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(SCOREBOARD_PNG), png).unwrap();
    let mut reads = std::collections::BTreeMap::new();
    reads.insert(
        "hero".into(),
        KitRead {
            value: Some("ana".into()),
            confidence: None,
            ocr_v1: None,
            suspect: false,
        },
    );
    let reads = KitReads {
        captured_at: Utc.with_ymd_and_hms(2026, 10, 13, 1, 0, 0).unwrap(),
        width: 1,
        height: 1,
        team_size: Some(5),
        map: None,
        mode: None,
        result: None,
        recognizer: "cv-v5".into(),
        blank_table: BLANK_TABLE_VERSION,
        scoreboard_sha256: sha256_hex(png),
        reads,
    };
    fs::write(dir.join(READS_JSON), serde_json::to_vec(&reads).unwrap()).unwrap();
}

#[test]
fn a_log_zip_is_never_sent_as_a_game_report() {
    assert_eq!(GameCategory::WrongStats.as_str(), "wrong_stats");
    assert!(GameCategory::MissedGame.allows_missing_kit());
    assert!(!GameCategory::WrongStats.allows_missing_kit());

    let tmp = tempfile::tempdir().unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        ..Default::default()
    };
    let built_at = Utc.with_ymd_and_hms(2026, 10, 13, 1, 0, 0).unwrap();
    let log_input = LogReportInput::from_config(
        &config,
        LogOnlyCategory::Other,
        "the log".into(),
        FALLBACK_RESOLUTION,
        CaptureBackend::None,
        false,
        Vec::new(),
        built_at,
    );
    let log_zip = stat_tracker::report::build_log_report(&log_input).unwrap();
    assert!(!manifest_has_game(&log_zip.manifest_json));

    let log_zip = Arc::new(log_zip);
    let mut dialog = ReportDialog::new(Some(LogOnlyCategory::Other), true);
    dialog.built = Some(Ok(log_zip.clone()));
    assert!(dialog.can_send() && dialog.can_save());
    assert!(dialog.pick_game(GameCategory::WrongStats, Vec::new()));
    dialog.built = Some(Ok(log_zip));
    assert!(!dialog.can_send() && !dialog.can_save());

    // A bare scoreboard file is not a kit. `kit::load` wants the hash.
    let bare = stat_tracker::report::kit::session_dir(tmp.path(), "bare").unwrap();
    fs::create_dir_all(&bare).unwrap();
    fs::write(bare.join("scoreboard.png"), one_pixel_png()).unwrap();
    assert!(!has_kit(tmp.path(), "bare"));
    assert!(!has_kit(tmp.path(), "../bare"));
    assert!(kit_sessions(tmp.path()).is_empty());

    let png = one_pixel_png();
    let session = stat_tracker::report::kit::session_dir(tmp.path(), "s1").unwrap();
    write_checked_kit(&session, &png);
    assert!(has_kit(tmp.path(), "s1"));
    assert_eq!(kit_sessions(tmp.path()), vec!["s1".to_string()]);

    let game_input = GameReportInput::from_config(
        &config,
        "s1",
        GameCategory::WrongStats,
        "the stats".into(),
        CaptureBackend::None,
        false,
        Vec::new(),
        built_at,
    )
    .unwrap();
    assert_eq!(
        game_input.kit.scoreboard_png.as_deref(),
        Some(png.as_slice())
    );
    let game_zip = stat_tracker::report::build_game_report(&game_input).unwrap();
    assert!(manifest_has_game(&game_zip.manifest_json));
    let preview = kit_images_from_zip(&game_zip);
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].path, "crops/scoreboard.png");
    assert_eq!((preview[0].width, preview[0].height), (1, 1));
    let file = game_zip
        .files
        .iter()
        .find(|entry| entry.path == "crops/scoreboard.png")
        .unwrap();
    let image = game_zip
        .images
        .iter()
        .find(|entry| entry.path == "crops/scoreboard.png")
        .unwrap();
    assert_eq!(
        file.sha256,
        stat_tracker::report::bundle::sha256_hex(&image.png)
    );
    assert_eq!(file.sha256, stat_tracker::report::bundle::sha256_hex(&png));

    dialog.built = Some(Ok(Arc::new(game_zip)));
    assert!(dialog.can_send() && dialog.can_save());
    dialog.game_category = None;
    assert!(
        !dialog.can_send() && !dialog.can_save(),
        "a game report with no category picked cannot be sent or saved"
    );
}

/// alpha.10: the stored board's names reach the scrubber of both report
/// kinds.
#[test]
fn report_builds_pass_the_stored_board_names_to_the_scrubber() {
    let tmp = tempfile::tempdir().unwrap();
    let png = one_pixel_png();
    for (sid, names) in [
        ("g1", vec!["QXOther".to_string()]),
        ("g2", vec!["Zed".to_string()]),
    ] {
        let dir = stat_tracker::report::kit::session_dir(tmp.path(), sid).unwrap();
        fs::create_dir_all(&dir).unwrap();
        write_checked_kit(&dir, &png);
        stat_tracker::report::kit::record_names(tmp.path(), sid, &names).unwrap();
    }
    assert_eq!(
        game_scrub_names(tmp.path(), "g1"),
        vec!["QXOther".to_string()]
    );
    let mut all = log_scrub_names(tmp.path());
    all.sort();
    assert_eq!(all, vec!["QXOther".to_string(), "Zed".to_string()]);
}

/// Picking a game kind with a list and no session preselects the newest
/// game, and a kind with no session does not try to build a zip.
#[test]
fn picking_a_game_kind_preselects_the_newest_game() {
    let mut d = ReportDialog::new(None, true);
    assert!(d.pick_game(GameCategory::WrongStats, choices()));
    assert_eq!(d.game_session.as_deref(), Some("s1"));
    assert_eq!(
        d.build_plan(),
        BuildPlan::Game {
            session_id: "s1".into(),
            category: GameCategory::WrongStats,
        }
    );
    let mut empty = ReportDialog::new(None, true);
    assert!(empty.pick_game(GameCategory::WrongStats, Vec::new()));
    assert_eq!(empty.game_session, None);
    assert_eq!(empty.build_plan(), BuildPlan::Nothing);
}

/// alpha.10: a game report opens with no category picked, and Send and
/// Save stay off until the member picks one.
#[test]
fn a_game_report_opens_with_no_category_and_waits_for_one() {
    let d = ReportDialog::for_game(None, true);
    assert!(d.is_game());
    assert_eq!(d.game_category, None);
    assert!(d.needs_game_category());
    assert!(!d.can_send() && !d.can_save());
    let picked = ReportDialog::for_game(Some(GameCategory::WrongHero), true);
    assert!(!picked.needs_game_category());
    assert!(!ReportDialog::new(Some(LogOnlyCategory::Other), true).needs_game_category());
}

/// A game opened from its card has no category, so its pictures are not
/// loaded yet. The dialog must not say the game has no pictures.
#[test]
fn a_game_opened_from_its_card_does_not_claim_no_pictures() {
    let mut d = ReportDialog::for_game(None, true);
    d.game_session = Some("827e7d10be7f0232".into());
    d.kit_loading = Some(1);
    assert_eq!(d.pictures_note(), None, "still loading");
    d.kit_loading = None;
    assert_eq!(
        d.pictures_note(),
        Some("No pictures for this game yet."),
        "looked and found none"
    );
    let built = ReportDialog::for_game(Some(GameCategory::WrongHero), true);
    assert_eq!(
        built.pictures_note(),
        Some("No pictures for this game yet.")
    );
    assert_eq!(
        ReportDialog::new(Some(LogOnlyCategory::Other), true).pictures_note(),
        None
    );
}
/// Data dir with one checked kit (`s1`) for the pick tests.
fn pick_fixture() -> (tempfile::TempDir, Config) {
    let tmp = tempfile::tempdir().unwrap();
    let session = stat_tracker::report::kit::session_dir(tmp.path(), "s1").unwrap();
    write_checked_kit(&session, &one_pixel_png());
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        ..Default::default()
    };
    (tmp, config)
}

/// Build the zip `plan` asks for with the real report builders, the
/// same ones `rebuild_report` runs. `None` when the plan builds nothing.
fn build_for_plan(config: &Config, plan: &BuildPlan) -> Option<Arc<ReportZip>> {
    let built_at = Utc.with_ymd_and_hms(2026, 10, 18, 12, 0, 0).unwrap();
    match plan {
        BuildPlan::Nothing | BuildPlan::LoadKit(_) => None,
        BuildPlan::Log(category) => {
            let input = LogReportInput::from_config(
                config,
                *category,
                String::new(),
                FALLBACK_RESOLUTION,
                CaptureBackend::None,
                false,
                Vec::new(),
                built_at,
            );
            Some(Arc::new(
                stat_tracker::report::build_log_report(&input).unwrap(),
            ))
        }
        BuildPlan::Game {
            session_id,
            category,
        } => {
            let input = GameReportInput::from_config(
                config,
                session_id,
                *category,
                String::new(),
                CaptureBackend::None,
                false,
                Vec::new(),
                built_at,
            )
            .unwrap();
            Some(Arc::new(
                stat_tracker::report::build_game_report(&input).unwrap(),
            ))
        }
    }
}

fn choices() -> Vec<GameChoice> {
    vec![GameChoice {
        session_id: "s1".into(),
        label: "Dorado".into(),
        has_kit: true,
    }]
}

/// Click `kind` the way the dialog does: a game kind also picks the
/// game from the list, except Missed game, which has none.
fn click(d: &mut ReportDialog, kind: PickedKind) {
    match kind {
        PickedKind::Log(category) => {
            d.pick_log(category);
        }
        PickedKind::Game(category) => {
            d.pick_game(category, choices());
            if !category.allows_missing_kit() {
                d.pick_session("s1".into());
            }
        }
    }
}

/// Never two rows at once, and a log kind never carries a game or
/// pictures.
fn assert_one_row(d: &ReportDialog, ctx: &str) {
    let top = PickedKind::ALL[..3]
        .iter()
        .filter(|k| d.is_picked(**k))
        .count();
    let game = PickedKind::ALL[3..]
        .iter()
        .filter(|k| d.is_picked(**k))
        .count();
    assert!(
        top + game <= 1,
        "{ctx}: {top} top and {game} game chips picked"
    );
    if d.category.is_some() {
        assert!(!d.is_game(), "{ctx}: log kind is a game report");
        assert_eq!(d.game_category, None, "{ctx}: log kind kept a game kind");
        assert_eq!(d.game_session, None, "{ctx}: log kind kept a game");
        assert!(d.kit_images.is_empty(), "{ctx}: log kind kept pictures");
    }
}

/// Build what the dialog would build, then check the zip Send would
/// post is exactly the picked kind, with pictures only for a game.
fn assert_sent_kind_is_picked(
    d: &mut ReportDialog,
    config: &Config,
    expected: PickedKind,
    ctx: &str,
) {
    assert_eq!(d.picked(), Some(expected), "{ctx}");
    let zip = build_for_plan(config, &d.build_plan())
        .unwrap_or_else(|| panic!("{ctx}: a picked kind builds a zip"));
    d.built = Some(Ok(zip.clone()));
    assert!(d.can_send() && d.can_save(), "{ctx}: cannot send");
    let sent = d.zip().unwrap();
    assert_eq!(
        manifest_reason_category(&sent.manifest_json).as_deref(),
        Some(expected.as_str()),
        "{ctx}: uploaded kind"
    );
    assert_eq!(
        manifest_has_game(&sent.manifest_json),
        expected.is_game(),
        "{ctx}: game in the upload"
    );
    let label = d.send_label();
    match expected {
        PickedKind::Log(category) => {
            assert!(sent.images.is_empty(), "{ctx}: log kind sent pictures");
            assert!(
                !sent.files.iter().any(|f| f.path.starts_with("crops/")),
                "{ctx}: log kind sent crops"
            );
            assert_eq!(
                label,
                format!("Send {} report (no pictures)", category_label(category)),
                "{ctx}"
            );
        }
        PickedKind::Game(category) => {
            assert_eq!(
                sent.images.is_empty(),
                category.allows_missing_kit(),
                "{ctx}: game pictures"
            );
            let pictures = if category.allows_missing_kit() {
                "no pictures"
            } else {
                "with pictures"
            };
            assert_eq!(
                label,
                format!("Send game report: {} ({pictures})", category.label()),
                "{ctx}"
            );
        }
    }
    assert!(!label.contains('\u{2014}'), "{ctx}: no em dash in {label}");
}

/// The alpha.11 bug: Performance in the top row, then Other under
/// About a game with a game picked. Both chips looked picked and only
/// the game report (with its scoreboard) was sent. Now one row wins,
/// and going back to Performance sends Performance with no pictures.
#[test]
fn performance_then_other_game_sends_only_the_last_pick() {
    let (_tmp, config) = pick_fixture();
    let mut d = ReportDialog::new(None, true);
    click(&mut d, PickedKind::Log(LogOnlyCategory::Performance));
    click(&mut d, PickedKind::Game(GameCategory::Other));
    assert_one_row(&d, "performance then other");
    assert!(!d.is_picked(PickedKind::Log(LogOnlyCategory::Performance)));
    assert!(!d.is_picked(PickedKind::Log(LogOnlyCategory::Other)));
    assert_eq!(d.game_session.as_deref(), Some("s1"));
    assert_sent_kind_is_picked(
        &mut d,
        &config,
        PickedKind::Game(GameCategory::Other),
        "performance then other",
    );
    let game_zip = d.built.clone();

    // Back to Performance: the game, its pictures, and the game zip go.
    d.kit_images = kit_images_from_zip(d.zip().as_ref().unwrap());
    assert!(!d.kit_images.is_empty());
    assert!(d.pick_log(LogOnlyCategory::Performance));
    assert_one_row(&d, "back to performance");
    assert_eq!(d.build_plan(), BuildPlan::Log(LogOnlyCategory::Performance));
    // The game zip from the earlier pick is never sent as Performance.
    d.built = game_zip;
    assert!(!d.can_send() && !d.can_save(), "stale game zip");
    assert_sent_kind_is_picked(
        &mut d,
        &config,
        PickedKind::Log(LogOnlyCategory::Performance),
        "back to performance",
    );
    // A game cannot be picked onto a Performance report.
    assert!(!d.pick_session("s1".into()));
    assert_eq!(d.game_session, None);
}

/// Every start (fresh, crash prompt, each log kind, a game card with
/// and without a kind) and every pair of picks: the uploaded kind is
/// the last pick.
#[test]
fn uploaded_kind_matches_the_picked_kind_for_every_combination() {
    let (_tmp, config) = pick_fixture();
    let mut starts: Vec<(String, ReportDialog)> =
        vec![("fresh".into(), ReportDialog::new(None, true))];
    for category in [
        LogOnlyCategory::Crash,
        LogOnlyCategory::Performance,
        LogOnlyCategory::Other,
    ] {
        starts.push((
            format!("opened on {category:?}"),
            ReportDialog::new(Some(category), true),
        ));
    }
    let mut card = ReportDialog::for_game(None, true);
    card.game_session = Some("s1".into());
    card.game_choices = choices();
    starts.push(("game card".into(), card));
    for category in GameCategory::ALL {
        let mut d = ReportDialog::for_game(Some(category), true);
        if !category.allows_missing_kit() {
            d.game_session = Some("s1".into());
        }
        d.game_choices = choices();
        starts.push((format!("game card on {category:?}"), d));
    }

    let mut checked = 0;
    for (start, dialog) in &starts {
        for first in PickedKind::ALL {
            for second in std::iter::once(None).chain(PickedKind::ALL.map(Some)) {
                let ctx = format!("{start}, then {first:?}, then {second:?}");
                let mut d = dialog.clone();
                click(&mut d, first);
                assert_one_row(&d, &ctx);
                if let Some(second) = second {
                    click(&mut d, second);
                    assert_one_row(&d, &ctx);
                }
                let expected = second.unwrap_or(first);
                assert_sent_kind_is_picked(&mut d, &config, expected, &ctx);
                checked += 1;
            }
        }
    }
    assert_eq!(checked, starts.len() * 10 * 11);
}

/// Crash and Performance never carry a game or pictures, even when the
/// dialog opened on a game with its pictures already shown.
#[test]
fn a_preselected_game_is_cleared_by_crash_or_performance() {
    let (_tmp, config) = pick_fixture();
    for category in [LogOnlyCategory::Crash, LogOnlyCategory::Performance] {
        for opened_on in std::iter::once(None).chain(GameCategory::ALL.map(Some)) {
            let ctx = format!("{category:?} on a card opened with {opened_on:?}");
            let mut d = ReportDialog::for_game(opened_on, true);
            d.game_session = Some("s1".into());
            d.game_choices = choices();
            d.kit_images =
                kit_images_from_report_images(stat_tracker::report::bundle::kit_preview_images(
                    &stat_tracker::report::kit::load(&config.data_dir, "s1"),
                ));
            assert!(!d.kit_images.is_empty(), "{ctx}");
            assert_eq!(d.category, None, "{ctx}: top row starts empty");
            assert!(d.pick_log(category), "{ctx}");
            assert_one_row(&d, &ctx);
            assert_eq!(d.game_session, None, "{ctx}");
            assert!(!d.sends_pictures(), "{ctx}");
            assert_sent_kind_is_picked(&mut d, &config, PickedKind::Log(category), &ctx);
        }
    }
}

/// Reopening Report a problem starts with nothing picked: no chip in
/// either row, nothing built, and Send and Save stay off.
#[test]
fn reopening_starts_with_nothing_picked() {
    let (_tmp, config) = pick_fixture();
    let mut d = ReportDialog::new(None, true);
    click(&mut d, PickedKind::Game(GameCategory::WrongStats));
    assert_sent_kind_is_picked(
        &mut d,
        &config,
        PickedKind::Game(GameCategory::WrongStats),
        "before close",
    );
    // Close drops the dialog; the menu opens a new one with `Open(None)`.
    let reopened = ReportDialog::new(None, true);
    assert_eq!(reopened.picked(), None);
    assert!(PickedKind::ALL.iter().all(|k| !reopened.is_picked(*k)));
    assert_eq!(reopened.game_session, None);
    assert_eq!(reopened.build_plan(), BuildPlan::Nothing);
    assert!(!reopened.can_send() && !reopened.can_save());
    assert_eq!(reopened.send_label(), "Send");
    // A game card opens with the top row empty too.
    let card = ReportDialog::for_game(None, true);
    assert_eq!(card.picked(), None);
    assert_eq!(card.category, None);
}

#[test]
fn send_label_names_the_kind_and_the_pictures() {
    let mut d = ReportDialog::new(Some(LogOnlyCategory::Performance), true);
    assert_eq!(d.send_label(), "Send Performance report (no pictures)");
    d.send = SendState::Done(SendOutcome::Failed("x".into()));
    assert_eq!(
        d.send_label(),
        "Send again: Performance report (no pictures)"
    );
    d.send = SendState::Sending;
    assert_eq!(d.send_label(), "Sending...");
    let mut d = ReportDialog::new(Some(LogOnlyCategory::Crash), true);
    assert_eq!(d.send_label(), "Send Crash report (no pictures)");
    d.pick_game(GameCategory::WrongStats, Vec::new());
    assert_eq!(
        d.send_label(),
        "Send game report: Wrong stats (with pictures)"
    );
    d.pick_game(GameCategory::MissedGame, Vec::new());
    assert_eq!(
        d.send_label(),
        "Send game report: Missed game (no pictures)"
    );
}

/// The note box asks what the member noticed on Crash and Performance
/// reports, and keeps the general hint on every other kind.
#[test]
fn note_hint_follows_the_picked_kind() {
    let d = ReportDialog::new(None, true);
    assert_eq!(d.note_hint(), NOTE_HINT, "nothing picked");
    for kind in PickedKind::ALL {
        let mut d = ReportDialog::new(None, true);
        match kind {
            PickedKind::Log(category) => assert!(d.pick_log(category)),
            PickedKind::Game(category) => assert!(d.pick_game(category, Vec::new())),
        }
        let want = match kind {
            PickedKind::Log(LogOnlyCategory::Crash | LogOnlyCategory::Performance) => LOG_NOTE_HINT,
            _ => NOTE_HINT,
        };
        assert_eq!(d.note_hint(), want, "{kind:?}");
    }
    assert_eq!(
        LOG_NOTE_HINT,
        "What did you notice? Stutter, FPS drops, high CPU, which hero?"
    );
}

#[test]
fn clamp_note_strips_nul_and_caps_at_500_characters() {
    assert_eq!(clamp_note("high\0 CPU\0"), "high CPU");
    assert_eq!(clamp_note(""), "");
    let long = "\u{e9}".repeat(REASON_TEXT_MAX_CHARS + 40);
    let kept = clamp_note(&long);
    assert_eq!(kept.chars().count(), REASON_TEXT_MAX_CHARS);
    assert_eq!(REASON_TEXT_MAX_CHARS, 500);
    // NULs do not count toward the cap.
    let padded = format!("{}{}", "\0".repeat(10), "a".repeat(REASON_TEXT_MAX_CHARS));
    assert_eq!(clamp_note(&padded), "a".repeat(REASON_TEXT_MAX_CHARS));
}

/// A Crash or Performance zip carries the note in `reason.text`, with
/// NULs dropped and at most 500 characters, also when the text reaches
/// the builder without going through the dialog.
#[test]
fn crash_and_performance_notes_go_into_reason_text() {
    let tmp = tempfile::tempdir().unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        ..Default::default()
    };
    let built_at = Utc.with_ymd_and_hms(2026, 10, 18, 12, 0, 0).unwrap();
    let reason = |category: LogOnlyCategory, text: String| {
        let input = LogReportInput::from_config(
            &config,
            category,
            text,
            FALLBACK_RESOLUTION,
            CaptureBackend::None,
            false,
            Vec::new(),
            built_at,
        );
        let zip = stat_tracker::report::build_log_report(&input).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&zip.manifest_json).unwrap();
        assert_eq!(manifest["reason"]["category"], category.as_str());
        manifest["reason"]["text"].as_str().unwrap().to_string()
    };
    for category in [LogOnlyCategory::Crash, LogOnlyCategory::Performance] {
        let typed = "Stutter on Dorado\0, FPS drops as Lifeweaver";
        assert_eq!(
            reason(category, clamp_note(typed)),
            "Stutter on Dorado, FPS drops as Lifeweaver"
        );
        assert_eq!(
            reason(category, typed.to_string()),
            "Stutter on Dorado, FPS drops as Lifeweaver",
            "the builder strips NUL by itself"
        );
        let long = "fps ".repeat(200);
        assert_eq!(
            reason(category, long.clone()).chars().count(),
            REASON_TEXT_MAX_CHARS
        );
        assert_eq!(
            reason(category, clamp_note(&long)).chars().count(),
            REASON_TEXT_MAX_CHARS
        );
        assert_eq!(reason(category, String::new()), "", "the note is optional");
    }
}

/// "Saved to ..." names a file without the edit, so an edit takes it down.
#[test]
fn an_edit_clears_the_saved_line() {
    for edit in [
        ReportMessage::Text("It froze".into()),
        ReportMessage::Training(true),
        ReportMessage::Category(LogOnlyCategory::Performance),
    ] {
        let (_dir, mut app) = crate::fixtures::test_app();
        let mut dialog = ReportDialog::new(Some(LogOnlyCategory::Crash), true);
        dialog.saved = Some(Ok("/tmp/scuffed-report.zip".into()));
        app.report = Some(ReportUi::Dialog(Box::new(dialog)));
        let what = format!("{edit:?}");
        let _ = app.update(Message::Report(edit));
        let Some(ReportUi::Dialog(d)) = &app.report else {
            panic!("the dialog is open")
        };
        assert_eq!(d.saved, None, "{what}");
    }
}
