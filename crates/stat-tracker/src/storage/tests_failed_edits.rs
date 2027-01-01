//! A write the database refuses: the edit returns an error, nothing of it is
//! stored, `matches.jsonl` is not touched, and the same edit lands once the
//! cause is gone. The refusal is a real one, an event that throws.

use surrealdb_types::Value;

use super::tests::{mark_current, reopen_store, session_row, snap};
use super::*;

/// Refuse every write to `table` that `when` matches. The game's second row
/// has 6 eliminations, so `$after.elims = 6` fails an edit half way.
async fn refuse(store: &LocalStore, table: &str, when: &str) {
    store
        .write(format!(
            "DEFINE EVENT refuse ON {table} WHEN {when} THEN {{ THROW 'refused by the test' }}"
        ))
        .await
        .expect("define the event");
}

async fn allow(store: &LocalStore, table: &str) {
    store
        .write(format!("REMOVE EVENT refuse ON {table}"))
        .await
        .expect("remove the event");
}

/// Every row of every table, and the log file.
async fn stored(store: &LocalStore) -> (Vec<Value>, String) {
    let mut out = Vec::new();
    for table in [
        "personal_match",
        "match_session",
        "hero_timeline",
        "deleted_session",
        "store_meta",
    ] {
        let mut result = store
            .db()
            .await
            .query(format!("SELECT * FROM {table} ORDER BY id"))
            .await
            .unwrap();
        out.push(result.take(0).unwrap());
    }
    let log = std::fs::read_to_string(store.data_dir.join("matches.jsonl")).unwrap_or_default();
    (out, log)
}

/// Two synced rows of one game, 5 and 6 eliminations, each with suspect
/// names, a session row and a log.
async fn synced_game() -> (tempfile::TempDir, LocalStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    for elims in [5, 6] {
        let mut m = snap("s1", elims);
        m.hero = if elims == 5 { "Ana" } else { "Mercy" }.into();
        m.role = "Support".into();
        m.suspect_fields = vec!["map".into(), "result".into(), "e".into()];
        append_match_log(dir.path(), &m);
        store.insert_match(m).await.unwrap();
    }
    store
        .create_session(&session_row("s1", "victory"))
        .await
        .unwrap();
    mark_current(&store).await;
    (dir, store)
}

/// `$edit` on `$store` fails while `$table` refuses `$when`, changes nothing,
/// and changes something once the table takes writes again.
macro_rules! assert_all_or_nothing {
    ($store:expr, $table:expr, $when:expr, $what:expr, $edit:expr) => {{
        let store = &$store;
        refuse(store, $table, $when).await;
        let before = stored(store).await;
        let failed = $edit.await.map(|_| ()).map_err(|e| e.to_string());
        let message = failed.expect_err(concat!($what, " must fail"));
        assert!(
            message.contains("refused by the test"),
            "{}: no cause in {message:?}",
            $what
        );
        let after = stored(store).await;
        assert_eq!(after.0, before.0, "{}: partly stored", $what);
        assert_eq!(after.1, before.1, "{}: the log took it", $what);
        allow(store, $table).await;
        $edit.await.map_err(|e| e.to_string()).expect($what);
        assert_ne!(
            stored(store).await.0,
            before.0,
            "{}: not stored after",
            $what
        );
    }};
}

const SECOND_ROW: &str = "$event = 'UPDATE' AND $after.elims = 6";

#[tokio::test]
async fn a_refused_edit_stores_nothing() {
    let (_dir, store) = synced_game().await;
    let edit = MatchEdit {
        elims: Some(30),
        map_name: Some("Nepal".into()),
        ..Default::default()
    };
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "edit_match",
        store.edit_match("s1", &edit)
    );
    let rows = store.get_all_matches().await.unwrap();
    assert!(rows.iter().all(|m| m.display_elims() == 30 && !m.synced));

    let (_dir, store) = synced_game().await;
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "set_session_map",
        store.set_session_map("s1", "Busan")
    );
    for m in store.get_all_matches().await.unwrap() {
        assert_eq!((m.map_name.as_str(), m.synced), ("Busan", false));
        assert_eq!(m.suspect_fields, ["result", "e"]);
    }

    let (_dir, store) = synced_game().await;
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "set_session_hero",
        store.set_session_hero("s1", "Kiriko", "Support")
    );

    let (_dir, store) = synced_game().await;
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "set_session_outcome",
        store.set_session_outcome("s1", "defeat", Some(crate::model::OUTCOME_SOURCE_END_TITLE))
    );
    for m in store.get_all_matches().await.unwrap() {
        assert_eq!((m.outcome.as_str(), m.synced), ("defeat", false));
        assert_eq!(m.suspect_fields, ["map", "e"]);
    }
}

/// The result is stored first and the edit overlay after it, in one write:
/// refusing only the overlay must take the result back too.
#[tokio::test]
async fn a_refused_result_of_the_member_stores_nothing() {
    let (_dir, store) = synced_game().await;
    let cmd = StoreCommand::SetOutcome {
        session_id: "s1".into(),
        outcome: "defeat".into(),
    };
    assert_all_or_nothing!(
        store,
        "personal_match",
        "$event = 'UPDATE' AND $after.corrected_outcome = 'defeat'",
        "SetOutcome",
        store.apply_command(&cmd)
    );
    for m in store.get_all_matches().await.unwrap() {
        assert_eq!(
            (m.outcome.as_str(), m.display_outcome()),
            ("defeat", "defeat")
        );
        assert!(m.field_edited("outcome") && !m.synced);
        assert_eq!(m.suspect_fields, ["map", "e"]);
    }
    let session = &store.get_all_sessions().await.unwrap()[0];
    assert_eq!(session.final_outcome, "defeat");
}

#[tokio::test]
async fn a_refused_map_keeps_the_rows_without_a_member_choice_too() {
    let (_dir, store) = synced_game().await;
    // The first row carries the member's own map.
    store
        .write("UPDATE personal_match SET corrected_map_name = 'Nepal', edited_fields = ['map_name'] WHERE elims = 5")
        .await
        .unwrap();
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "set_session_map_keeping_member_choices",
        store.set_session_map_keeping_member_choices("s1", "Busan")
    );
    for m in store.get_all_matches().await.unwrap() {
        let taken = m.elims == 6;
        assert_eq!(m.map_name == "Busan", taken);
        assert_eq!(m.suspect_fields.contains(&"map".to_string()), !taken);
        assert_eq!(m.synced, !taken);
    }
}

/// The hero timeline, before and after the move to one record per game.
#[tokio::test]
async fn a_refused_segment_decision_stores_nothing() {
    for migrated in [false, true] {
        let (_dir, store) = synced_game().await;
        if migrated {
            store.write_timeline_marker().await.unwrap();
            store.set_timeline_migrated(true);
        }
        store.refresh_session_hero_timeline("s1").await.unwrap();
        mark_current(&store).await;
        let hero = |store: &LocalStore| {
            let store = store.clone();
            async move {
                store.get_all_matches().await.unwrap()[0]
                    .display_hero()
                    .to_string()
            }
        };
        let shown = hero(&store).await;
        let dismiss = if shown == "Ana" { 0 } else { 1 };
        // Queueing a row again is the last step of the write.
        assert_all_or_nothing!(
            store,
            "personal_match",
            "$event = 'UPDATE' AND $after.synced = false",
            "resolve_hero_segment",
            store.resolve_hero_segment("s1", dismiss, SEGMENT_DISMISS)
        );
        let rows = store.get_all_matches().await.unwrap();
        assert_ne!(hero(&store).await, shown, "migrated: {migrated}");
        for m in &rows {
            assert!(!m.synced, "migrated: {migrated}");
            assert_eq!(m.segment_resolutions.len(), 1);
        }
        assert_eq!(
            store.get_timeline("s1").await.unwrap().is_some(),
            migrated,
            "the record is only written on a moved store"
        );
    }
}

#[tokio::test]
async fn a_refused_timeline_refresh_stores_nothing() {
    for migrated in [false, true] {
        let (_dir, store) = synced_game().await;
        if migrated {
            store.set_timeline_migrated(true);
        }
        assert_all_or_nothing!(
            store,
            "personal_match",
            "$event = 'UPDATE' AND $after.synced = false",
            "refresh_session_hero_timeline",
            store.refresh_session_hero_timeline("s1")
        );
    }
}

#[tokio::test]
async fn a_refused_queue_write_stores_nothing() {
    let (_dir, store) = synced_game().await;
    store
        .write("UPDATE personal_match SET synced = false")
        .await
        .unwrap();
    let claims = SyncClaim::capture(&store.get_unsynced().await.unwrap());
    assert_eq!(claims.len(), 2);
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "quarantine_upload",
        store.quarantine_upload(&claims, None, "no")
    );
    assert!(store.get_unsynced().await.unwrap().is_empty());
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "clear_upload_reject",
        store.clear_upload_reject("s1")
    );
    store.quarantine_upload(&claims, None, "no").await.unwrap();
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "clear_rejected_uploads",
        store.clear_rejected_uploads()
    );
    // With one row marked and one left, the next sync would send the older
    // snapshot alone.
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "mark_synced",
        store.mark_synced(&claims)
    );
    assert!(
        store
            .get_all_matches()
            .await
            .unwrap()
            .iter()
            .all(|m| m.synced)
    );
}

#[tokio::test]
async fn a_refused_account_move_stores_nothing() {
    let (_dir, store) = synced_game().await;
    store
        .write("UPDATE personal_match SET account = 'PlayerOld'")
        .await
        .unwrap();
    assert_all_or_nothing!(
        store,
        "personal_match",
        SECOND_ROW,
        "move_account_games",
        store.move_account_games("PlayerOld", "PlayerNew")
    );
}

#[tokio::test]
async fn a_refused_session_or_delete_write_is_an_error() {
    let (_dir, store) = synced_game().await;
    let now = SurrealDatetime::from(chrono::Utc::now());
    assert_all_or_nothing!(
        store,
        "match_session",
        "$event = 'UPDATE'",
        "append_capture",
        store.append_capture("s1", now, "unknown", None)
    );
    let row = session_row("s2", "defeat");
    assert_all_or_nothing!(
        store,
        "match_session",
        "$event = 'CREATE'",
        "create_session",
        store.create_session(&row)
    );
    assert_all_or_nothing!(
        store,
        "personal_match",
        "$event = 'CREATE'",
        "insert_match",
        store.insert_match(snap("s2", 7))
    );
    assert_all_or_nothing!(
        store,
        "deleted_session",
        "$event = 'CREATE' AND $after.session_id = 'b'",
        "queue_tombstones",
        store.queue_tombstones(&["a".to_string(), "b".to_string()])
    );
    assert_all_or_nothing!(
        store,
        "deleted_session",
        "$event = 'CREATE'",
        "insert_tombstone",
        store.insert_tombstone("c")
    );
    assert_all_or_nothing!(
        store,
        "deleted_session",
        "$event = 'DELETE' AND $before.session_id = 'b'",
        "clear_tombstones",
        store.clear_tombstones(vec!["a".to_string(), "b".to_string()])
    );
    // The last table refuses, so the games it would already have deleted
    // must still be there.
    assert_all_or_nothing!(
        store,
        "deleted_session",
        "$event = 'DELETE'",
        "clear_all_data",
        store.clear_all_data()
    );
    assert!(store.get_all_matches().await.unwrap().is_empty());
}

/// The hero names are fixed on every open. A write that fails there must not
/// lock the member out of all their games, and the next open tries again and
/// still queues the game for the site.
#[tokio::test]
async fn a_refused_hero_rename_still_opens_and_is_tried_again() {
    for migrated in [false, true] {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let store = LocalStore::open(dir.path()).await.expect("open store");
            for (sid, hero) in [("s1", "wrecking-ball"), ("s2", "junker-queen")] {
                let mut m = snap(sid, 5);
                m.hero = hero.into();
                store.insert_match(m).await.unwrap();
                store.refresh_session_hero_timeline(sid).await.unwrap();
            }
            if migrated {
                store.fill_timelines(None).await.unwrap();
                store.write_timeline_marker().await.unwrap();
            }
            mark_current(&store).await;
            refuse(
                &store,
                "personal_match",
                "$event = 'UPDATE' AND $after.session_id = 's1'",
            )
            .await;
        }
        let shown = |rows: &[PersonalMatch], sid: &str| {
            let m = rows.iter().find(|m| m.session_id == sid).unwrap();
            (m.display_hero().to_string(), m.synced)
        };
        {
            let store = reopen_store(dir.path()).await;
            let rows = store.get_all_matches().await.unwrap();
            assert_eq!(shown(&rows, "s1"), ("wrecking-ball".to_string(), true));
            assert_eq!(shown(&rows, "s2"), ("Junker Queen".to_string(), false));
            allow(&store, "personal_match").await;
        }
        let store = reopen_store(dir.path()).await;
        let rows = store.get_all_matches().await.unwrap();
        assert_eq!(
            shown(&rows, "s1"),
            ("Wrecking Ball".to_string(), false),
            "migrated: {migrated}"
        );
    }
}
