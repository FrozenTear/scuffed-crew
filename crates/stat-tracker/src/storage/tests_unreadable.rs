//! A store with rows, fields and tables of a later version, and damaged
//! rows: it opens, shows what it can, leaves the rest alone, and vacuum
//! copies all of it.

use std::sync::atomic::AtomicBool;

use super::tests::{mark_current, session_row, snap};
use super::tests_schema::raw_engine;
use super::*;
use crate::model::BansPicksStatus;

/// What a later version, or a bad disk, left in the store. An enum is stored
/// as `{ Variant: {} }`.
const LATER: &str = "
    UPDATE personal_match SET from_later = { deep: [1, 2] } WHERE session_id = 'good';
    UPDATE personal_match SET bans_picks_status = { FromSpace: {} } WHERE session_id = 'status';
    UPDATE personal_match SET bans_picks_status =
        { Partial: { missing: [{ BanVote: {} }, { Moon: {} }] } }
        WHERE session_id = 'part';
    UPDATE personal_match SET elims = { value: 7 } WHERE session_id = 'bad';
    UPDATE match_session SET capture_count = 'many' WHERE session_id = 'bad';
    CREATE match_session SET session_id = 12;
    CREATE personal_match:no_time SET session_id = 'no_time', played_at = 'yesterday';
    CREATE deleted_session SET session_id = 12;
    CREATE deleted_session SET session_id = 'gone', deleted_at = time::now(), why = 'later';
    UPSERT hero_timeline:bad SET session_id = 'bad', heroes_played = 'later';
    UPSERT store_meta:later SET note = 'later';
    UPSERT store_meta:upload_retry SET version = '9.9.9';
    DEFINE TABLE later_table SCHEMALESS;
    CREATE later_table:one SET value = 1;
";

async fn wait_closed(dir: &Path) {
    assert!(wait_for_engine_close(dir, std::time::Duration::from_secs(10)).await);
}

async fn later_store(migrated: bool) -> (tempfile::TempDir, LocalStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = LocalStore::open(dir.path()).await.expect("open");
        for sid in ["good", "status", "part", "bad"] {
            store.insert_match(snap(sid, 1)).await.unwrap();
            store
                .create_session(&session_row(sid, "victory"))
                .await
                .unwrap();
        }
        if migrated {
            store.write_timeline_marker().await.unwrap();
        }
    }
    wait_closed(dir.path()).await;
    {
        let db = raw_engine(dir.path()).await;
        db.query(LATER).await.unwrap().check().unwrap();
    }
    wait_closed(dir.path()).await;
    let store = LocalStore::open(dir.path())
        .await
        .expect("a store with rows it cannot read opens");
    (dir, store)
}

fn ids(rows: &[PersonalMatch]) -> Vec<&str> {
    let mut ids: Vec<&str> = rows.iter().map(|m| m.session_id.as_str()).collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn rows_it_cannot_read_are_skipped_and_kept() {
    let (_dir, store) = later_store(true).await;
    let before = store.raw_rows().await.unwrap();
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(ids(&rows), ["good", "part", "status"]);
    let status = |sid: &str| {
        let row = rows.iter().find(|m| m.session_id == sid).unwrap();
        row.bans_picks_status.clone().unwrap()
    };
    assert_eq!(status("status"), BansPicksStatus::Unknown);
    assert!(!status("part").is_known());
    assert!(matches!(status("part"), BansPicksStatus::Partial { .. }));
    assert_eq!(store.get_all_sessions().await.unwrap().len(), 3);
    assert_eq!(store.recent_sessions(9).await.unwrap().len(), 3);
    assert_eq!(store.get_pending_tombstones().await.unwrap(), ["gone"]);
    assert!(store.get_session_snapshots("bad").await.unwrap().is_empty());

    // Page by page, a page of skipped rows does not end the walk.
    for page in [1, 2, 500] {
        let snapshot = store.compact_snapshot_paged(page).await.unwrap();
        assert_eq!(ids(&snapshot.matches), ["good", "part", "status"]);
    }
    assert_eq!(store.raw_rows().await.unwrap(), before, "nothing rewritten");
}

/// A new row of the same game takes the newest status this version knows, so
/// the later version's value is not replaced by a placeholder.
#[tokio::test]
async fn a_later_status_is_not_carried_to_a_new_row() {
    let (_dir, store) = later_store(false).await;
    store.insert_match(snap("status", 2)).await.unwrap();
    let rows = store.get_session_snapshots("status").await.unwrap();
    assert_eq!(rows[0].bans_picks_status, Some(BansPicksStatus::Unknown));
    assert_eq!(rows[1].bans_picks_status, None);
}

/// The site keeps the last snapshot sent, so an older row must not go up
/// alone while the game's newest row is one this version skips.
#[tokio::test]
async fn a_game_with_a_newer_skipped_row_is_not_uploaded() {
    let (_dir, store) = later_store(true).await;
    mark_current(&store).await;
    let hour_ago = SurrealDatetime::from(chrono::Utc::now() - chrono::Duration::hours(1));
    for sid in ["bad", "no_time", "good"] {
        let mut old = snap(sid, 3);
        old.played_at = hour_ago;
        store.insert_match(old).await.unwrap();
    }
    assert_eq!(ids(&store.get_unsynced().await.unwrap()), ["good"]);
    let held = || store.held_uploads.lock().unwrap().clone();
    assert!(held().iter().eq(["bad", "no_time"]), "{:?}", held());

    // A row newer than the skipped one is the game's newest. The game's
    // timeline is still one this version cannot read.
    store.insert_match(snap("bad", 4)).await.unwrap();
    assert_eq!(ids(&store.get_unsynced().await.unwrap()), ["good"]);
    store
        .write("DELETE hero_timeline:bad")
        .await
        .expect("drop the timeline");
    store.skipped_rows.lock().unwrap().clear();
    store.get_all_matches().await.unwrap();
    assert_eq!(
        ids(&store.get_unsynced().await.unwrap()),
        ["bad", "bad", "good"]
    );
    assert!(held().iter().eq(["no_time"]), "{:?}", held());
}

/// An edit stored only on the rows this version can read would be gone once
/// a later version shows the skipped one. It fails, so its command waits.
#[tokio::test]
async fn an_edit_of_a_game_with_a_skipped_row_waits() {
    let (_dir, store) = later_store(true).await;
    store.write("DELETE hero_timeline:bad").await.unwrap();
    for (sid, readable) in [("bad", true), ("no_time", false)] {
        if readable {
            store.insert_match(snap(sid, 2)).await.unwrap();
            store
                .upsert_timeline(sid, &[], &[])
                .await
                .expect("a list made with every row");
        }
        let before = store.raw_rows().await.unwrap();
        let session_id = sid.to_string();
        for cmd in [
            StoreCommand::SetOutcome {
                session_id: session_id.clone(),
                outcome: "defeat".into(),
            },
            StoreCommand::EditMatch {
                session_id: session_id.clone(),
                edit: MatchEdit {
                    elims: Some(20),
                    ..MatchEdit::default()
                },
            },
            StoreCommand::ResolveSegment {
                session_id: session_id.clone(),
                segment: 0,
                action: SEGMENT_CONFIRM.into(),
            },
        ] {
            let err = store.apply_command(&cmd).await.expect_err("not stored");
            assert!(!err.is::<Refused>(), "the command stays queued: {err}");
        }
        store.refresh_session_hero_timeline(sid).await.unwrap();
        assert_eq!(store.raw_rows().await.unwrap(), before, "{sid}");

        // The member can still delete the game, and nothing waits after it.
        let delete = StoreCommand::DeleteSession {
            session_id: session_id.clone(),
        };
        store.apply_command(&delete).await.unwrap();
        store
            .apply_command(&StoreCommand::SetOutcome {
                session_id,
                outcome: "defeat".into(),
            })
            .await
            .expect("nothing left to change");
    }
}

/// The marker is only written after the move, so one it cannot read means a
/// moved store. The records stay as they are.
#[tokio::test]
async fn a_layout_marker_it_cannot_read_counts_as_moved() {
    let (dir, store) = later_store(true).await;
    store
        .write("UPDATE store_meta:schema SET timeline_v = 'two'")
        .await
        .unwrap();
    let before = store.raw_rows().await.unwrap();
    drop(store);
    wait_closed(dir.path()).await;
    let store = LocalStore::open(dir.path()).await.expect("opens");
    assert!(store.timeline_migrated());
    store
        .migrate_timeline_if_needed(&TimelineBackup::Ready(None))
        .await
        .unwrap();
    assert_eq!(store.raw_rows().await.unwrap(), before);
}

#[tokio::test]
async fn a_timeline_it_cannot_read_is_not_written_over() {
    let (_dir, store) = later_store(true).await;
    // Every row of the game reads, only its timeline does not.
    store
        .write("DELETE personal_match WHERE session_id = 'bad'")
        .await
        .unwrap();
    store.insert_match(snap("bad", 2)).await.unwrap();
    let timeline = || async {
        let mut r = store
            .db()
            .await
            .query("SELECT * FROM hero_timeline:bad")
            .await
            .unwrap();
        let row: surrealdb_types::Value = r.take(0).unwrap();
        row
    };
    let before = timeline().await;
    let err = store
        .refresh_session_hero_timeline("bad")
        .await
        .expect_err("not stored");
    assert!(
        !err.is::<Refused>(),
        "a member's decision stays queued: {err}"
    );
    store.upsert_timeline("bad", &[], &[]).await.unwrap();
    assert_eq!(timeline().await, before);
}

/// The timeline move walks the sessions by id, past one whose id it cannot
/// read.
#[tokio::test]
async fn the_timeline_move_passes_a_session_it_cannot_read() {
    let (_dir, store) = later_store(false).await;
    store
        .migrate_timeline_if_needed(&TimelineBackup::Ready(None))
        .await
        .expect("the move finishes");
    assert!(store.timeline_migrated());
}

#[tokio::test]
async fn both_vacuums_copy_every_row_field_and_table() {
    let (dir, store) = later_store(true).await;
    let before = store.raw_rows().await.unwrap();
    assert_eq!(before.count("later_table"), 1);
    assert_eq!(before.count("store_meta"), 3);
    let outcome = idle_vacuum::compact_open_store(&store, &AtomicBool::new(false), || async {})
        .await
        .expect("idle vacuum");
    assert_eq!(
        outcome,
        idle_vacuum::CompactOutcome::Swapped {
            matches: 5,
            sessions: 5,
            tombstones: 2
        }
    );
    assert_eq!(store.raw_rows().await.unwrap(), before);
    drop(store);
    wait_closed(dir.path()).await;

    LocalStore::vacuum(dir.path()).await.expect("manual vacuum");
    let store = LocalStore::open(dir.path()).await.unwrap();
    assert_eq!(store.raw_rows().await.unwrap(), before);
    assert!(
        !store
            .retry_rejected_uploads_once_per_version("9.9.9")
            .await
            .unwrap(),
        "refused uploads are not all tried again after a vacuum"
    );
}
