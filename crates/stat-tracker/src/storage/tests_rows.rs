//! Tests of the capture write path and stored rows: decided outcomes and
//! fields that must survive a reopen.

use super::tests::{final_outcome, reopen_store, session_row, snap};
use super::*;
use chrono::Utc;

#[test]
fn old_rows_without_edit_fields_deserialize_unchanged() {
    // A pre-feature jsonl line has none of the corrected_*/edited_* keys.
    let line = r#"{"hero":"Genji","map_name":"Hanamura","game_mode":"assault","role":"Damage","outcome":"victory","elims":20,"deaths":4,"assists":6,"damage":8000,"healing":0,"mitigation":0,"played_at":"2026-01-01T00:00:00Z","synced":true,"session_id":"legacy1"}"#;
    let m: PersonalMatch = serde_json::from_str(line).expect("legacy row parses");
    assert!(!m.is_edited());
    assert!(m.edited_fields.is_empty());
    assert_eq!(m.edited_at, None);
    // Display falls back to the OCR value when no correction exists.
    assert_eq!(m.display_elims(), 20);
    assert_eq!(m.display_hero(), "Genji");
    assert_eq!(m.corrected_elims, None);
}

/// MAIN-1: a capture requested before the result was known writes
/// `unknown`. A result decided while it ran stays on the session, and
/// the capture's row takes it.
#[tokio::test]
async fn an_in_flight_unknown_capture_keeps_a_decided_outcome() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store
        .create_session(&session_row("s1", "unknown"))
        .await
        .unwrap();
    let mut early = snap("s1", 3);
    early.outcome = "unknown".into();
    store.insert_match(early).await.unwrap();
    // The end-reel poll decides the game while the Tab capture runs.
    store
        .set_session_outcome(
            "s1",
            "victory",
            Some(crate::model::OUTCOME_SOURCE_END_TITLE),
        )
        .await
        .unwrap();
    let now = SurrealDatetime::from(Utc::now());
    store
        .append_capture("s1", now, "unknown", None)
        .await
        .unwrap();
    assert_eq!(
        final_outcome(&store, "s1").await.as_deref(),
        Some("victory")
    );
    let mut late = snap("s1", 9);
    late.outcome = "unknown".into();
    store.insert_match(late).await.unwrap();
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter().all(|row| row.outcome == "victory"),
        "{:?}",
        rows.iter()
            .map(|r| (r.elims, &r.outcome))
            .collect::<Vec<_>>()
    );
    // A decided capture still writes its result.
    store
        .append_capture(
            "s1",
            now,
            "defeat",
            Some(crate::model::OUTCOME_SOURCE_RESULT_CROP),
        )
        .await
        .unwrap();
    assert_eq!(final_outcome(&store, "s1").await.as_deref(), Some("defeat"));
    // An undecided session leaves an unknown row unknown.
    store
        .create_session(&session_row("s2", "unknown"))
        .await
        .unwrap();
    let mut open = snap("s2", 1);
    open.outcome = "unknown".into();
    store.insert_match(open).await.unwrap();
    store
        .append_capture("s2", now, "unknown", None)
        .await
        .unwrap();
    assert_eq!(
        final_outcome(&store, "s2").await.as_deref(),
        Some("unknown")
    );
    let rows = store.get_session_snapshots("s2").await.unwrap();
    assert_eq!(rows[0].outcome, "unknown");
}

/// A win with no named read is stored as unread. The game row stays.
#[tokio::test]
async fn a_result_with_no_source_is_stored_unread_and_the_game_stays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store
        .create_session(&session_row("s1", "unknown"))
        .await
        .unwrap();
    store.insert_match(snap("s1", 4)).await.unwrap();
    store
        .set_session_outcome("s1", "victory", None)
        .await
        .unwrap();
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows.len(), 1, "the game is not dropped");
    assert_eq!(rows[0].outcome, "unknown");
    assert_eq!(
        rows[0].outcome_source.as_deref(),
        Some(crate::model::OUTCOME_SOURCE_UNREAD)
    );
    assert_eq!(rows[0].display_outcome(), "unknown");
    assert_eq!(
        final_outcome(&store, "s1").await.as_deref(),
        Some("unknown")
    );
    let sessions = store.get_all_sessions().await.unwrap();
    assert_eq!(
        sessions[0].outcome_source.as_deref(),
        Some(crate::model::OUTCOME_SOURCE_UNREAD)
    );
}

/// P12: one insert reads the game's stored rows once, for the carried
/// fields, a member's edit and the hero lists together.
#[tokio::test]
async fn an_insert_reads_the_games_rows_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    let mut first = snap("s1", 4);
    first.team_size = Some(5);
    store.insert_match(first).await.unwrap();
    let edit = MatchEdit {
        map_name: Some("Ilios".into()),
        ..Default::default()
    };
    store.edit_match("s1", &edit).await.unwrap();

    let reads = || store.row_reads.load(std::sync::atomic::Ordering::Relaxed);
    let before = reads();
    store.insert_match(snap("s1", 5)).await.unwrap();
    assert_eq!(reads() - before, 1);

    let rows = store.get_session_snapshots("s1").await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|m| m.team_size == Some(5)));
    assert!(rows.iter().all(|m| m.display_map_name() == "Ilios"));
}

#[tokio::test]
async fn recognizer_and_suspects_survive_reopen_and_an_edit_clears_one_field() {
    let dir = tempfile::tempdir().expect("tempdir");
    let recognizer = crate::model::RECOGNIZER_ID.to_string();
    {
        let store = LocalStore::open(dir.path()).await.unwrap();
        let mut row = snap("kept", 4);
        row.map_name = "Busan".into();
        row.game_mode = "Control".into();
        row.recognizer = recognizer.clone();
        row.suspect_fields = vec!["r3.dmg".into(), "hero".into(), "e".into()];
        store.insert_match(row).await.unwrap();
    }
    let store = reopen_store(dir.path()).await;
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].recognizer, recognizer);
    assert_eq!(
        rows[0].suspect_fields,
        vec!["r3.dmg".to_string(), "hero".into(), "e".into()]
    );
    let body = crate::sync::upload_request(&rows, &[]);
    let json = serde_json::to_string(&body).unwrap();
    assert!(
        !json.contains("r3.dmg"),
        "an upload payload must not contain a dotted name: {json}"
    );
    assert!(json.contains(&format!("\"recognizer\":\"{recognizer}\"")));
    assert!(
        body.matches[0].name_recognizer.is_none(),
        "this row stored no name recognizer"
    );
    assert_eq!(
        body.matches[0].suspect_fields,
        vec!["hero".to_string(), "e".into(), "dmg".into()]
    );
    store
        .edit_match(
            "kept",
            &MatchEdit {
                damage: Some(10),
                ..MatchEdit::default()
            },
        )
        .await
        .unwrap();
    let edited = store.get_all_matches().await.unwrap();
    assert_eq!(edited[0].recognizer, recognizer);
    assert_eq!(
        edited[0].suspect_fields,
        vec!["hero".to_string(), "e".into()]
    );
    let again = crate::sync::upload_request(&edited, &[]);
    let again_json = serde_json::to_string(&again).unwrap();
    assert!(!again_json.contains("r3.dmg"), "{again_json}");
    assert!(!again_json.contains("\"dmg\""));
}

/// The recognizer that found the player's row is stored on the match.
/// A restart and a later snapshot that did not read a name both keep it,
/// and a resend still sends it. A missing value stays omitted.
#[tokio::test]
async fn name_recognizer_survives_restart_and_is_resent() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = LocalStore::open(dir.path()).await.unwrap();
        let mut row = snap("kept", 4);
        row.hero = "Ana".into();
        row.map_name = "Busan".into();
        row.game_mode = "Control".into();
        row.name_recognizer = Some("names-v1".into());
        row.played_at = SurrealDatetime::from(Utc::now() - chrono::Duration::seconds(30));
        store.insert_match(row).await.unwrap();
    }
    let store = reopen_store(dir.path()).await;
    let opened = store.get_all_matches().await.unwrap();
    assert_eq!(opened[0].name_recognizer.as_deref(), Some("names-v1"));
    let first = crate::sync::upload_request(&opened, &[]);
    assert_eq!(
        first.matches[0].name_recognizer.as_deref(),
        Some("names-v1")
    );

    let mut later = snap("kept", 11);
    later.hero = "Ana".into();
    later.map_name = "Busan".into();
    later.game_mode = "Control".into();
    later.name_recognizer = None;
    later.played_at = SurrealDatetime::from(Utc::now());
    store.insert_match(later).await.unwrap();
    let stored = store.get_session_snapshots("kept").await.unwrap();
    assert!(
        stored
            .iter()
            .all(|row| row.name_recognizer.as_deref() == Some("names-v1")),
        "a snapshot with no name read keeps the match recognizer: {stored:?}"
    );
    drop(store);

    let store = reopen_store(dir.path()).await;
    let mut newest_first = store.get_unsynced().await.unwrap();
    newest_first.reverse();
    let games = latest_per_game(newest_first);
    let body = crate::sync::upload_request(&games, &[]);
    assert_eq!(body.matches.len(), 1);
    assert_eq!(body.matches[0].name_recognizer.as_deref(), Some("names-v1"));
    let raw = serde_json::to_string(&body).unwrap();
    assert!(raw.contains("\"name_recognizer\":\"names-v1\""), "{raw}");

    store
        .mark_synced(&SyncClaim::capture(&store.get_all_matches().await.unwrap()))
        .await
        .unwrap();
    store.set_session_map("kept", "Ilios").await.unwrap();
    let mut resent = store.get_unsynced().await.unwrap();
    assert!(!resent.is_empty(), "the map change queues a resend");
    resent.reverse();
    let again = crate::sync::upload_request(&latest_per_game(resent), &[]);
    assert_eq!(again.matches[0].map_name, "Ilios");
    assert_eq!(
        again.matches[0].name_recognizer.as_deref(),
        Some("names-v1"),
        "a resend still sends the stored recognizer"
    );
}

/// #809: `recent_sessions` orders by the newest capture (not the start),
/// newest first, and keeps `limit`.
#[tokio::test]
async fn recent_sessions_are_newest_capture_first_and_limited() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    let now = Utc::now();
    for (id, mins) in [
        ("s30", 30),
        ("s10", 10),
        ("s50", 50),
        ("s20", 20),
        ("s40", 40),
    ] {
        let mut row = session_row(id, "defeat");
        // Started in the opposite order to the last capture.
        row.started_at = SurrealDatetime::from(now - chrono::Duration::minutes(100 - mins));
        row.last_capture_at = SurrealDatetime::from(now - chrono::Duration::minutes(mins));
        store.create_session(&row).await.unwrap();
    }
    let ids = |sessions: Vec<MatchSession>| {
        sessions
            .into_iter()
            .map(|s| s.session_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(store.recent_sessions(3).await.unwrap()),
        ["s10", "s20", "s30"]
    );
    assert_eq!(
        ids(store.recent_sessions(10).await.unwrap()),
        ["s10", "s20", "s30", "s40", "s50"]
    );
}
