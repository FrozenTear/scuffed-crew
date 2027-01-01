//! Daemon tests: hero_authority. See `mod.rs`.

use super::*;

/// A confident hero on Tab 1, then a 5v5 Tab whose own-row read the
/// career panel contradicts (the authority abstains): the game keeps
/// Tab 1's hero and the second row flags `hero`.
#[tokio::test]
async fn a_disagreeing_5v5_tab_keeps_the_earlier_confident_hero() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let (rows, session) = guard_game(vec![
        guard_tab(Some("zenyatta"), Some("zenyatta")),
        guard_tab(Some("baptiste"), None),
    ])
    .await;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.hero == "Zenyatta"), "{rows:?}");
    assert!(!rows[0].suspect_fields.iter().any(|f| f == "hero"));
    assert!(rows[1].suspect_fields.iter().any(|f| f == "hero"));
    assert_eq!(session.as_deref(), Some("Zenyatta"));
}

/// The first Tab's own-row hero is rejected (the authority abstains, the
/// panel names nothing to confirm it): that row stores Unknown with
/// `hero` flagged, never the rejected read. A later agreeing Tab fills
/// the game's hero in.
#[tokio::test]
async fn a_rejected_first_tab_stores_unknown_and_a_later_agreeing_tab_fills_the_hero() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for first in [Some("baptiste"), None] {
        let (rows, session) = guard_game(vec![
            guard_tab(first, None),
            guard_tab(Some("zenyatta"), Some("zenyatta")),
        ])
        .await;
        assert_eq!(rows.len(), 2, "{first:?}");
        assert_eq!(rows[0].hero, "Unknown", "{first:?}");
        assert!(
            rows[0].suspect_fields.iter().any(|f| f == "hero"),
            "{first:?}"
        );
        assert_eq!(rows[1].hero, "Zenyatta", "{first:?}");
        assert!(
            !rows[1].suspect_fields.iter().any(|f| f == "hero"),
            "{first:?}"
        );
        assert_eq!(session.as_deref(), Some("Zenyatta"), "{first:?}");
    }
}

/// #289 with #288: a confident 5v5 hero on Tab 1, then the tracker
/// restarts and resumes the game from `active_game.json`, then a Tab
/// whose own-row read the career panel contradicts (the authority
/// abstains). The resumed game goes through the same authority merge as
/// a live one: it keeps Tab 1's hero and the new row flags `hero`.
#[tokio::test]
async fn a_resumed_5v5_game_keeps_the_earlier_confident_hero_when_the_next_tab_disagrees() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let mut now = test_now();
    // The local store is on disk and outlives the process, so one store
    // stands in for both runs. The in-memory session state is what a
    // restart loses: it is rebuilt from `active_game.json` below.
    let ctx = o8_ctx(dir.path(), true).await;
    {
        let mut active = game(detect::MatchOutcome::Unknown, None, now);
        active.session_id = "o8".into();
        active.map = Some("Busan".into());
        active.map_source = Some(boundary::MapSource::TopBar);
        active.session_created = false;
        let mut st = session(Some(active), now);
        let (analysis, board) = guard_tab(Some("zenyatta"), Some("zenyatta"));
        *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture { analysis, board });
        let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
        let report = handle_capture(&ctx, req).await.unwrap();
        assert!(report.recorded);
        apply_capture_report(&mut st, &ctx.store, &ctx.data_dir, "o8", Ok(report), now).await;
        assert!(st.active_game.as_ref().unwrap().session_created);
        persist_active_game(dir.path(), st.active_game.as_ref());
    }

    // Restart: the session state comes back from disk only.
    let mut st = startup_session(dir.path());
    let resumed = st
        .active_game
        .as_ref()
        .expect("the same recent game resumes");
    assert_eq!(resumed.session_id, "o8");
    assert_eq!(
        resumed.hero_auth.accepted_hero.as_deref(),
        Some("Zenyatta"),
        "the confident hero survives the restart"
    );
    now = now.max(Instant::now()) + Duration::from_secs(20);
    let (analysis, board) = guard_tab(Some("baptiste"), None);
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture { analysis, board });
    let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
    let report = handle_capture(&ctx, req).await.unwrap();
    assert!(report.recorded);
    assert!(!report.split, "the resumed game must not split");
    apply_capture_report(&mut st, &ctx.store, &ctx.data_dir, "o8", Ok(report), now).await;

    let rows = ctx.store.get_session_snapshots("o8").await.unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|r| r.hero == "Zenyatta"), "{rows:?}");
    assert!(!rows[0].suspect_fields.iter().any(|f| f == "hero"));
    assert!(rows[1].suspect_fields.iter().any(|f| f == "hero"));
    let shown: Vec<String> = rows.iter().map(|m| m.display_hero().to_string()).collect();
    assert!(shown.iter().all(|h| h == "Zenyatta"), "{shown:?}");
}

/// One Tab's icons: the own row (row 0) and the career panel's portrait.
fn icons(row: &str, panel: Option<&str>) -> shadow::TabHeroes {
    let read = |hero: &str| shadow::heroes::HeroRead {
        row: 0,
        class: shadow::heroes::RowClass::Hero,
        hero: Some(hero.into()),
        best: hero.into(),
        score: 0.97,
        lead: 0.4,
        second: "dva".into(),
        suspect: false,
    };
    shadow::TabHeroes {
        team_size: 5,
        read: Some(shadow::heroes::HeroFrameRead {
            board: shadow::heroes::HeroBoard {
                rows: vec![read(row)],
                elapsed_us: 1,
            },
            pack: shadow::heroes::HeroPack::V2,
            pad_px: None,
        }),
        panel: panel.map(|hero| shadow::heroes::PanelRead {
            read: read(hero),
            pack: shadow::heroes::HeroPack::V2,
            box_px: (0, 0, 1, 1),
            rel: (0.03, -0.03, 0.16),
        }),
    }
}

/// Q17: an unsure own row may be a teammate's, so its icon alone names no
/// hero. The career panel still does, and the two can still disagree.
#[test]
fn an_unsure_own_row_does_not_name_the_hero() {
    let hero = |row, panel, unsure| {
        read_own_hero(true, || None, Some(icons(row, panel)), Some(0), unsure).pack_hero
    };
    assert_eq!(hero("mercy", None, false).as_deref(), Some("mercy"));
    assert_eq!(hero("mercy", None, true), None);
    assert_eq!(hero("ana", Some("ana"), true).as_deref(), Some("ana"));
    assert_eq!(hero("mercy", Some("ana"), true), None);
}

/// Q17: the portrait matcher looks at the same unsure row, so its streak
/// must not switch the hero either.
#[tokio::test]
async fn an_unsure_own_row_does_not_switch_the_hero_by_portrait() {
    use detect::own_row::{OwnRow, Source, Trust};
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for (trust, want) in [(Trust::Suspect, None), (Trust::Sure, Some("Mercy"))] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let now = test_now();
        let mut active = game(detect::MatchOutcome::Unknown, None, now);
        active.map = Some("Busan".into());
        active.session_created = false;
        for _ in 0..hero_auth::PORTRAIT_SWITCH_STREAK {
            let (mut analysis, board) = guard_tab(None, None);
            analysis.portrait_hero = Some(("mercy".into(), 0.95));
            analysis.own_row = Some(OwnRow {
                row: Some(0),
                trust,
                source: Source::SeedOnly,
            });
            *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture { analysis, board });
            let req = build_capture_request(&active, false, now);
            active.hero_auth = handle_capture(&ctx, req).await.unwrap().hero_auth;
        }
        assert_eq!(active.hero_auth.accepted_hero.as_deref(), want, "{trust:?}");
    }
}

/// Q17: on an unsure row the hero comes from elsewhere, so the row's
/// portrait is not saved as that hero's reference (`collect_portraits`).
#[tokio::test]
async fn an_unsure_own_row_does_not_seed_a_portrait_reference() {
    use detect::own_row::{OwnRow, Source, Trust};
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for (trust, saved) in [(Trust::Suspect, false), (Trust::Sure, true)] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = DaemonCtx {
            collect_portraits: true,
            ..o8_ctx(dir.path(), true).await
        };
        let now = test_now();
        let mut active = game(detect::MatchOutcome::Unknown, None, now);
        active.map = Some("Busan".into());
        active.session_created = false;
        active.hero_auth.accepted_hero = Some("Mercy".into());
        let (mut analysis, mut board) = guard_tab(None, None);
        analysis.team_size = 6;
        analysis.scoreboard = std::sync::Arc::new(image::DynamicImage::new_rgb8(1600, 900));
        analysis.own_row = Some(OwnRow {
            row: Some(0),
            trust,
            source: Source::SeedOnly,
        });
        board.as_mut().unwrap().team_size = Some(6);
        *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture { analysis, board });
        let req = build_capture_request(&active, false, now);
        handle_capture(&ctx, req).await.unwrap();
        let path = detect::hero_portrait::portrait_reference_path(
            &detect::hero_portrait::portraits_dir(dir.path()),
            "Mercy",
        );
        assert_eq!(path.exists(), saved, "{trust:?}");
    }
}
