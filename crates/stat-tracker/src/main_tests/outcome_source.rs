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

/// A boundary seal names the outcome screen, which is not the rank screen.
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
    apply_queued_commands(&mut st, &store, dir.path(), &mut sync_task, &backoff, None).await;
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
