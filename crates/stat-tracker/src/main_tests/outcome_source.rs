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

/// A decided game ignores a further word. When that word agrees and the
/// result has no read, the word names it. A member's correction stays manual.
#[tokio::test]
async fn a_confirming_poll_names_a_decided_result_that_had_no_read() {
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
    {
        let g = night.st.active_game.as_mut().unwrap();
        g.record_outcome_at(detect::MatchOutcome::Victory, night.now);
        assert!(g.outcome_source.is_none());
    }
    night.word(detect::MatchOutcome::Victory, None).await;
    assert_eq!(night.id(), sid);
    assert_eq!(
        night.game().outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_WORD)
    );
    let rows = night.store.get_session_snapshots(&sid).await.unwrap();
    assert!(rows.iter().all(|row| {
        row.outcome == "victory"
            && row.outcome_source.as_deref()
                == Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_WORD)
    }));
}

#[tokio::test]
async fn a_member_correction_is_not_renamed_by_a_later_poll() {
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
    night
        .st
        .active_game
        .as_mut()
        .unwrap()
        .record_member_outcome(detect::MatchOutcome::Victory);
    night.word(detect::MatchOutcome::Victory, None).await;
    assert_eq!(
        night.game().outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_MANUAL)
    );
}

/// A finished game whose result has no read takes the source from a later
/// frame that shows the same result.
#[tokio::test]
async fn an_agreeing_frame_names_a_finished_result_that_had_no_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut g = game(detect::MatchOutcome::Victory, Some(5), now);
    g.session_id = "named".into();
    assert!(g.outcome_source.is_none());
    store.insert_match(unfinished_row("named")).await.unwrap();
    store
        .create_session(&storage::MatchSession {
            session_id: "named".into(),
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
    let mut report = rejected_report("named");
    report.recorded = true;
    report.outcome = detect::MatchOutcome::Victory;
    report.outcome_source = Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE.to_string());
    apply_capture_report(&mut st, &store, dir.path(), "named", Ok(report), now).await;
    assert_eq!(
        st.active_game.as_ref().unwrap().outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE)
    );
    let rows = store.get_session_snapshots("named").await.unwrap();
    assert_eq!(rows[0].outcome, "victory");
    assert_eq!(
        rows[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE)
    );
}

/// A dropped row that shows a result but names no read does not become a
/// win. The same drop with a named read is adopted.
#[tokio::test]
async fn a_dropped_row_without_a_read_does_not_become_a_win() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_id = "drop".into();
    let mut st = session(Some(g), now);
    let mut report = rejected_report("drop");
    report.outcome = detect::MatchOutcome::Victory;
    report.outcome_source = None;
    apply_capture_report(&mut st, &store, dir.path(), "drop", Ok(report), now).await;
    assert_eq!(
        st.active_game.as_ref().unwrap().outcome,
        detect::MatchOutcome::Unknown
    );

    let mut report = rejected_report("drop");
    report.outcome = detect::MatchOutcome::Defeat;
    report.outcome_source = Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_CROP.to_string());
    apply_capture_report(&mut st, &store, dir.path(), "drop", Ok(report), now).await;
    let game = st.active_game.as_ref().unwrap();
    assert_eq!(game.outcome, detect::MatchOutcome::Defeat);
    assert_eq!(
        game.outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_RESULT_CROP)
    );
}

/// Shutdown keeps a restored result that has no read, and unreads a result
/// this process recorded without one.
#[tokio::test]
async fn shutdown_keeps_only_a_restored_result_that_has_no_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let counters = night_counters(2, 1, 0, 100, 50, 0);
    let mut fresh = game(detect::MatchOutcome::Victory, Some(5), now);
    fresh.session_id = "fresh".into();
    fresh.deferred = Some(counters);
    fresh.outcome_locked = false;
    write_imported_hold(&fresh, &store, dir.path())
        .await
        .unwrap();
    let rows = store.get_session_snapshots("fresh").await.unwrap();
    assert_eq!(rows[0].outcome, "unknown");
    assert_eq!(
        rows[0].outcome_source.as_deref(),
        Some(stat_tracker::model::OUTCOME_SOURCE_UNREAD)
    );

    let mut restored = game(detect::MatchOutcome::Victory, Some(5), now);
    restored.session_id = "restored".into();
    restored.deferred = Some(counters);
    restored.outcome_locked = true;
    restored.outcome_source = None;
    write_imported_hold(&restored, &store, dir.path())
        .await
        .unwrap();
    let rows = store.get_session_snapshots("restored").await.unwrap();
    assert_eq!(rows[0].outcome, "victory");
    assert_eq!(rows[0].outcome_source, None);
}

/// A capture appended onto a restored win does not mark that session unread.
#[tokio::test]
async fn a_capture_on_a_restored_win_does_not_mark_the_session_unread() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .create_session_kept(&storage::MatchSession {
            session_id: "kept".into(),
            hero: "Ana".into(),
            map_name: "Busan".into(),
            role: "Support".into(),
            started_at: SurrealDatetime::from(Utc::now()),
            last_capture_at: SurrealDatetime::from(Utc::now()),
            capture_count: 1,
            final_outcome: "victory".into(),
            outcome_source: None,
        })
        .await
        .unwrap();
    store
        .append_capture("kept", SurrealDatetime::from(Utc::now()), "victory", None)
        .await
        .unwrap();
    let sessions = store.get_all_sessions().await.unwrap();
    let session = sessions.iter().find(|s| s.session_id == "kept").unwrap();
    assert_eq!(session.final_outcome, "victory");
    assert_eq!(session.outcome_source, None);
}
