//! A stored win or loss names the read that produced it. These tests drive
//! the daemon paths that write the source, and the fail-safe when none did.

use super::*;
use crate::main_tests::*;

fn source_of(rows: &[storage::PersonalMatch]) -> Vec<Option<String>> {
    rows.iter().map(|row| row.outcome_source.clone()).collect()
}

/// A confirmed poll word is stored with the screen that read it.
#[tokio::test]
async fn a_poll_confirm_stores_the_result_word() {
    let mut night = Night::new().await;
    night.begin_on("Busan", "Ana");
    night
        .tab_once(
            night_counters(4, 1, 0, 800, 200, 0),
            "Ana",
            Some(0),
            Some("Busan"),
            NIGHT_CLEAN,
        )
        .await;
    night.word(detect::MatchOutcome::Victory, None).await;
    let sid = night.id();
    let sessions = night.store.get_all_sessions().await.unwrap();
    let session = sessions.iter().find(|s| s.session_id == sid).unwrap();
    assert_eq!(session.final_outcome, "victory");
    assert_eq!(
        session.outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_WORD)
    );
    let rows = night.store.get_session_snapshots(&sid).await.unwrap();
    assert!(rows.iter().all(|row| row.outcome == "victory"));
    assert!(rows.iter().all(|row| {
        row.outcome_source.as_deref() == Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_WORD)
    }));
}

/// A boundary seal stores its own name, the outcome screen, whichever end
/// screen (the rank screen too) read the word it required.
#[tokio::test]
async fn a_seal_stores_the_outcome_screen() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_id = "seal".into();
    store
        .create_session(&storage::MatchSession {
            session_id: "seal".into(),
            hero: "Ana".into(),
            map_name: "Busan".into(),
            role: "Support".into(),
            started_at: SurrealDatetime::from(Utc::now()),
            last_capture_at: SurrealDatetime::from(Utc::now()),
            capture_count: 1,
            final_outcome: "unknown".into(),
            outcome_source: None,
        })
        .await
        .unwrap();
    store.insert_match(unfinished_row("seal")).await.unwrap();
    let mut st = session(Some(g), now);
    retire_active_game(
        &mut st,
        &store,
        dir.path(),
        Some(detect::MatchOutcome::Victory),
        "seal",
    )
    .await;
    let rows = store.get_session_snapshots("seal").await.unwrap();
    assert_eq!(rows[0].outcome, "victory");
    assert_eq!(
        rows[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_OUTCOME_SCREEN)
    );
}

/// A Tab frame's own read is the source stored with that row.
#[tokio::test]
async fn a_tab_frame_stores_its_named_read() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), false).await;
    let now = test_now();
    let mut active = game(detect::MatchOutcome::Unknown, None, now);
    active.session_id = "frame".into();
    active.session_created = false;
    let mut analysis = o8_analysis(Some("ana"), None);
    analysis.frame_outcome = detect::MatchOutcome::Victory;
    analysis.frame_outcome_source = Some(detect::match_end::OutcomeSource::EndTitle);
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
        analysis,
        board: None,
    });
    let req = build_capture_request(&active, true, now);
    let report = handle_capture(&ctx, req).await.unwrap();
    assert_eq!(report.outcome, detect::MatchOutcome::Victory);
    assert_eq!(
        report.outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE)
    );
    let rows = ctx.store.get_session_snapshots("frame").await.unwrap();
    assert_eq!(rows[0].outcome, "victory");
    assert_eq!(
        rows[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE)
    );
}

/// SetOutcome is the member's correction. The stored source is manual.
#[tokio::test]
async fn a_member_set_outcome_stores_manual() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_id = "hand".into();
    store.insert_match(unfinished_row("hand")).await.unwrap();
    store
        .create_session(&storage::MatchSession {
            session_id: "hand".into(),
            hero: "Ana".into(),
            map_name: "Busan".into(),
            role: "Support".into(),
            started_at: SurrealDatetime::from(Utc::now()),
            last_capture_at: SurrealDatetime::from(Utc::now()),
            capture_count: 1,
            final_outcome: "unknown".into(),
            outcome_source: None,
        })
        .await
        .unwrap();
    let mut st = session(Some(g), now);
    storage::queue_command(
        dir.path(),
        &storage::StoreCommand::SetOutcome {
            session_id: "hand".into(),
            outcome: "defeat".into(),
        },
    )
    .unwrap();
    let backoff = std::sync::Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default()));
    let mut sync_task = None;
    apply_queued_commands(
        &mut st,
        &store,
        dir.path(),
        &mut sync_task,
        &backoff,
        None,
        &RunNames::default(),
    )
    .await;
    assert_eq!(
        st.active_game.unwrap().outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_MANUAL)
    );
    let rows = store.get_session_snapshots("hand").await.unwrap();
    assert_eq!(rows[0].outcome, "defeat");
    assert_eq!(
        rows[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_MANUAL)
    );
}

/// A rejected frame that read a result adopts it, and names that read.
#[tokio::test]
async fn a_rejected_frame_adopts_its_named_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_id = "rej".into();
    store.insert_match(unfinished_row("rej")).await.unwrap();
    store
        .create_session(&storage::MatchSession {
            session_id: "rej".into(),
            hero: "Ana".into(),
            map_name: "Busan".into(),
            role: "Support".into(),
            started_at: SurrealDatetime::from(Utc::now()),
            last_capture_at: SurrealDatetime::from(Utc::now()),
            capture_count: 1,
            final_outcome: "unknown".into(),
            outcome_source: None,
        })
        .await
        .unwrap();
    let mut st = session(Some(g), now);
    st.tab_press = Some(now);
    let mut report = rejected_report("rej");
    report.outcome = detect::MatchOutcome::Defeat;
    report.outcome_source = outcome_source_for_report(
        detect::MatchOutcome::Defeat,
        detect::MatchOutcome::Unknown,
        None,
        detect::MatchOutcome::Defeat,
        Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_CROP),
        false,
    );
    apply_capture_report(&mut st, &store, dir.path(), "rej", Ok(report), now).await;
    assert_eq!(
        st.active_game.as_ref().unwrap().outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_CROP)
    );
    let rows = store.get_session_snapshots("rej").await.unwrap();
    assert!(
        rows.iter().all(|row| row.outcome == "defeat"),
        "{:?}",
        source_of(&rows)
    );
    assert!(rows.iter().all(|row| {
        row.outcome_source.as_deref() == Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_CROP)
    }));
}

/// A decided game with no read is stored unread. The row stays.
#[tokio::test]
async fn a_decided_game_with_no_source_is_stored_unread() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), false).await;
    let now = test_now();
    let mut active = game(detect::MatchOutcome::Victory, Some(5), now);
    active.session_id = "bare".into();
    active.session_created = false;
    assert!(active.outcome_source.is_none());
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
        analysis: o8_analysis(Some("ana"), None),
        board: None,
    });
    let req = build_capture_request(&active, true, now);
    let report = handle_capture(&ctx, req).await.unwrap();
    assert_eq!(report.outcome, detect::MatchOutcome::Unknown);
    let rows = ctx.store.get_session_snapshots("bare").await.unwrap();
    assert_eq!(rows.len(), 1, "the game is not dropped");
    assert_eq!(rows[0].outcome, "unknown");
    assert_eq!(
        rows[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_UNREAD)
    );
}

/// append_capture of a decided label with no read marks the session unread.
#[tokio::test]
async fn append_capture_with_no_source_marks_the_session_unread() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .create_session(&storage::MatchSession {
            session_id: "cap".into(),
            hero: "Ana".into(),
            map_name: "Busan".into(),
            role: "Support".into(),
            started_at: SurrealDatetime::from(Utc::now()),
            last_capture_at: SurrealDatetime::from(Utc::now()),
            capture_count: 1,
            final_outcome: "unknown".into(),
            outcome_source: None,
        })
        .await
        .unwrap();
    store
        .append_capture("cap", SurrealDatetime::from(Utc::now()), "victory", None)
        .await
        .unwrap();
    let sessions = store.get_all_sessions().await.unwrap();
    assert_eq!(sessions[0].final_outcome, "unknown");
    assert_eq!(
        sessions[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_UNREAD)
    );
}

/// A new session created with a win and no read is stored unread.
/// A pre-PR skeleton written back keeps the win and leaves the source absent.
#[tokio::test]
async fn create_session_gates_a_missing_read_and_a_skeleton_keeps_its_result() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .create_session(&storage::MatchSession {
            session_id: "new".into(),
            hero: "Ana".into(),
            map_name: "Busan".into(),
            role: "Support".into(),
            started_at: SurrealDatetime::from(Utc::now()),
            last_capture_at: SurrealDatetime::from(Utc::now()),
            capture_count: 0,
            final_outcome: "victory".into(),
            outcome_source: None,
        })
        .await
        .unwrap();
    let created = store.get_all_sessions().await.unwrap();
    assert_eq!(created[0].final_outcome, "unknown");
    assert_eq!(
        created[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_UNREAD)
    );
    store_held_board_kept(
        &store,
        dir.path(),
        "old",
        "Ana",
        "Busan",
        "victory",
        None,
        night_counters(3, 1, 0, 400, 100, 0),
        Utc::now(),
    )
    .await
    .unwrap();
    let rows = store.get_session_snapshots("old").await.unwrap();
    assert_eq!(rows[0].outcome, "victory");
    assert_eq!(rows[0].outcome_source, None);
    assert_eq!(rows[0].display_outcome(), "victory");
}

async fn open_session(store: &storage::LocalStore, sid: &str) {
    store.insert_match(unfinished_row(sid)).await.unwrap();
    store
        .create_session(&storage::MatchSession {
            session_id: sid.into(),
            hero: "Ana".into(),
            map_name: "Busan".into(),
            role: "Support".into(),
            started_at: SurrealDatetime::from(Utc::now()),
            last_capture_at: SurrealDatetime::from(Utc::now()),
            capture_count: 1,
            final_outcome: "unknown".into(),
            outcome_source: None,
        })
        .await
        .unwrap();
}

async fn session_result(store: &storage::LocalStore, sid: &str) -> (String, Option<String>) {
    let sessions = store.get_all_sessions().await.unwrap();
    let session = sessions.iter().find(|s| s.session_id == sid).unwrap();
    (
        session.final_outcome.clone(),
        session.outcome_source.clone(),
    )
}

/// A restored win with no read takes a later confirming poll's read, and a
/// confirmed read of another result is not taken (#1056).
#[tokio::test]
async fn a_confirming_poll_names_a_restored_result_with_no_read() {
    let mut night = Night::new().await;
    night.begin_on("Busan", "Ana");
    night
        .tab_once(
            night_counters(4, 1, 0, 800, 200, 0),
            "Ana",
            Some(0),
            Some("Busan"),
            NIGHT_CLEAN,
        )
        .await;
    let sid = night.id();
    // A pre-PR skeleton: a win with no read, restored after a crash.
    let g = night.st.active_game.as_mut().unwrap();
    g.outcome = detect::MatchOutcome::Victory;
    g.outcome_source = None;
    night.crash_and_restart().await;
    assert!(night.game().keeps_unsourced_result());
    night.word(detect::MatchOutcome::Defeat, None).await;
    assert_eq!(
        night.game().outcome_source,
        None,
        "another result is not taken"
    );
    night.word(detect::MatchOutcome::Victory, None).await;
    let word = Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_WORD.to_string());
    assert_eq!(night.game().outcome, detect::MatchOutcome::Victory);
    assert_eq!(night.game().outcome_source, word);
    assert_eq!(
        session_result(&night.store, &sid).await,
        ("victory".to_string(), word.clone())
    );
    let rows = night.store.get_session_snapshots(&sid).await.unwrap();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| row.outcome == "victory"));
    assert!(rows.iter().all(|row| row.outcome_source == word));
}

/// A restored win with no read takes the read of a later Tab frame that
/// agrees, through the capture and its report (#1056).
#[tokio::test]
async fn a_tab_frame_names_a_restored_result_with_no_read() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), false).await;
    let now = test_now();
    open_session(&ctx.store, "skel").await;
    let mut active = game(detect::MatchOutcome::Victory, Some(5), now);
    active.session_id = "skel".into();
    active.map = Some("Busan".into());
    persist_active_game(dir.path(), Some(&active));
    let active = recover_active_game(dir.path()).expect("a decided game resumes");
    assert!(active.keeps_unsourced_result());
    let mut analysis = o8_analysis(Some("ana"), None);
    analysis.frame_outcome = detect::MatchOutcome::Victory;
    analysis.frame_outcome_source = Some(detect::match_end::OutcomeSource::EndTitle);
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
        analysis,
        board: None,
    });
    let req = build_capture_request(&active, false, now);
    let report = handle_capture(&ctx, req).await.unwrap();
    assert!(report.recorded);
    let mut st = session(Some(active), now);
    apply_capture_report(&mut st, &ctx.store, dir.path(), "skel", Ok(report), now).await;
    let end_title = Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE.to_string());
    assert_eq!(st.active_game.as_ref().unwrap().outcome_source, end_title);
    assert_eq!(
        session_result(&ctx.store, "skel").await,
        ("victory".to_string(), end_title.clone())
    );
    let rows = ctx.store.get_session_snapshots("skel").await.unwrap();
    assert!(rows.iter().all(|row| row.outcome == "victory"));
    assert!(rows.iter().all(|row| row.outcome_source == end_title));
}

/// A dropped Tab row (an untracked map with no open map) reports its
/// frame's result with that frame's read, so the game it lands on names
/// it (#1057).
#[tokio::test]
async fn a_dropped_tab_row_carries_its_named_read() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), false).await;
    let now = test_now();
    let mut active = game(detect::MatchOutcome::Unknown, None, now);
    active.session_id = "drop".into();
    active.session_created = false;
    let mut analysis = o8_analysis(Some("ana"), None);
    analysis.ocr = Ok(ocr::OcrResult {
        raw_text: "Ana\nPractice Range".into(),
        confidence: 80,
    });
    analysis.map_from_panel = None;
    analysis.map_panel_raw = None;
    analysis.frame_outcome = detect::MatchOutcome::Victory;
    analysis.frame_outcome_source = Some(detect::match_end::OutcomeSource::EndTitle);
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
        analysis,
        board: None,
    });
    let req = build_capture_request(&active, true, now);
    let report = handle_capture(&ctx, req).await.unwrap();
    assert!(!report.recorded, "the untracked board is dropped");
    assert!(
        ctx.store
            .get_session_snapshots("drop")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(report.outcome, detect::MatchOutcome::Victory);
    let end_title = Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE.to_string());
    assert_eq!(report.outcome_source, end_title);
    let mut st = session(Some(active), now);
    apply_capture_report(&mut st, &ctx.store, dir.path(), "drop", Ok(report), now).await;
    let g = st.active_game.as_ref().unwrap();
    assert_eq!(g.outcome, detect::MatchOutcome::Victory);
    assert_eq!(g.outcome_source, end_title);
}

/// A rejected frame's win with no read is not adopted: the game goes on
/// with no result and its session is marked unread (#1057).
#[tokio::test]
async fn a_rejected_frame_with_no_read_is_not_adopted() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    open_session(&store, "bare-rej").await;
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_id = "bare-rej".into();
    let mut st = session(Some(g), now);
    st.tab_press = Some(now);
    let mut report = rejected_report("bare-rej");
    report.outcome = detect::MatchOutcome::Victory;
    report.outcome_source = None;
    apply_capture_report(&mut st, &store, dir.path(), "bare-rej", Ok(report), now).await;
    let g = st.active_game.as_ref().expect("the game stays open");
    assert_eq!(g.outcome, detect::MatchOutcome::Unknown);
    assert_eq!(g.outcome_source, None);
    assert!(!g.keeps_unsourced_result());
    assert_eq!(
        session_result(&store, "bare-rej").await,
        (
            "unknown".to_string(),
            Some(stat_tracker::model::OUTCOME_SOURCE_UNREAD.to_string())
        )
    );
    let rows = store.get_session_snapshots("bare-rej").await.unwrap();
    assert_eq!(rows.len(), 1, "the game is not dropped");
    assert_eq!(rows[0].outcome, "unknown");
}

/// A restored win with no read takes the read of a later rejected frame
/// (the rank screen, no board) that agrees, and not one of another result
/// (#1083).
#[tokio::test]
async fn a_rejected_frame_names_a_restored_result_with_no_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    open_session(&store, "skel-rej").await;
    // A pre-PR skeleton: a win with no read, restored after a crash.
    let mut g = game(detect::MatchOutcome::Victory, Some(5), now);
    g.session_id = "skel-rej".into();
    g.outcome_locked = true;
    g.outcome_source = None;
    assert!(g.keeps_unsourced_result());
    let mut st = session(Some(g), now);
    st.tab_press = Some(now);
    let rank = Some(stat_tracker::model::OUTCOME_SOURCE_RANK_SCREEN.to_string());
    let mut report = rejected_report("skel-rej");
    report.outcome = detect::MatchOutcome::Defeat;
    report.outcome_source = rank.clone();
    apply_capture_report(&mut st, &store, dir.path(), "skel-rej", Ok(report), now).await;
    let g = st.active_game.as_ref().unwrap();
    assert_eq!(g.outcome, detect::MatchOutcome::Victory);
    assert_eq!(g.outcome_source, None, "another result is not taken");
    assert_eq!(
        session_result(&store, "skel-rej").await,
        ("unknown".to_string(), None)
    );
    let mut report = rejected_report("skel-rej");
    report.outcome = detect::MatchOutcome::Victory;
    report.outcome_source = rank.clone();
    apply_capture_report(&mut st, &store, dir.path(), "skel-rej", Ok(report), now).await;
    let g = st.active_game.as_ref().unwrap();
    assert_eq!(g.outcome, detect::MatchOutcome::Victory);
    assert_eq!(g.outcome_source, rank);
    assert_eq!(
        session_result(&store, "skel-rej").await,
        ("victory".to_string(), rank.clone())
    );
    let rows = store.get_session_snapshots("skel-rej").await.unwrap();
    assert_eq!(rows.len(), 1, "the game is not dropped");
    assert!(rows.iter().all(|row| row.outcome == "victory"));
    assert!(rows.iter().all(|row| row.outcome_source == rank));
}

/// At shutdown an imported hold of a win with no read is stored unread.
/// Only a restored pre-PR skeleton keeps its win (#1057).
#[tokio::test]
async fn a_shutdown_hold_keeps_a_win_with_no_read_only_for_a_restored_skeleton() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    for (sid, restored, outcome, source) in [
        (
            "this-run",
            false,
            "unknown",
            Some(stat_tracker::model::OUTCOME_SOURCE_UNREAD.to_string()),
        ),
        ("skeleton", true, "victory", None),
    ] {
        let mut g = game(detect::MatchOutcome::Victory, Some(5), now);
        g.session_id = sid.into();
        g.map = Some("Busan".into());
        g.outcome_locked = restored;
        g.deferred = Some(night_counters(3, 1, 0, 400, 100, 0));
        g.deferred_hero = Some("Ana".into());
        g.deferred_imported = true;
        write_imported_hold(&g, &store, dir.path()).await.unwrap();
        let rows = store.get_session_snapshots(sid).await.unwrap();
        assert_eq!(rows.len(), 1, "{sid}: the game is not dropped");
        assert_eq!(rows[0].outcome, outcome, "{sid}");
        assert_eq!(rows[0].outcome_source, source, "{sid}");
    }
}
