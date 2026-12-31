//! Dirty-session tracking: each opted-in writer names one session, and
//! every other write stays Full. Each case uses two sessions and asserts
//! the other id is absent.

use super::snapshot_dirty::DirtyState;
use super::tests::{session_row, snap};
use super::*;
use crate::model::{BansPicksStatus, MatchTimes, QueueTitle, RankNumber, RankUpdate};
use crate::teammate_heroes::{BOARD_V1, BoardHeroSlot, BoardHeroes};

const KEEP: &str = "keep";
const EDIT: &str = "edit";

fn heroes(slots: usize) -> BoardHeroes {
    BoardHeroes {
        reader: BOARD_V1.into(),
        slots: (0..slots)
            .map(|_| BoardHeroSlot {
                hero: Some("ana".into()),
                confidence: 0.9,
                reads: 2,
                frames: 2,
            })
            .collect(),
    }
}

fn times() -> MatchTimes {
    MatchTimes {
        started_at: None,
        ended_at: None,
    }
}

fn title() -> QueueTitle {
    QueueTitle {
        value: Some("OPEN QUEUE".into()),
        confidence: 0.93,
        ..QueueTitle::default()
    }
}

fn rank() -> RankUpdate {
    RankUpdate {
        hero_sr: Some(RankNumber {
            value: 2500,
            confidence: 0.9,
        }),
        ..RankUpdate::default()
    }
}

async fn two_sessions() -> (tempfile::TempDir, LocalStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open");
    store.insert_match(snap(KEEP, 1)).await.unwrap();
    store.insert_match(snap(EDIT, 1)).await.unwrap();
    store
        .create_session(&session_row(KEEP, "victory"))
        .await
        .unwrap();
    store
        .create_session(&session_row(EDIT, "victory"))
        .await
        .unwrap();
    clear_dirty(&store);
    (dir, store)
}

fn clear_dirty(store: &LocalStore) {
    let snap = store.snapshot_dirty();
    assert!(
        store.clear_snapshot_dirty_if(snap.generation),
        "setup clear must see a quiet generation"
    );
}

fn dirty_ids(store: &LocalStore) -> DirtyState {
    store.snapshot_dirty().state
}

fn assert_only(store: &LocalStore, session_id: &str) {
    match dirty_ids(store) {
        DirtyState::Sessions(ids) => {
            assert!(ids.contains(session_id), "expected {session_id} in {ids:?}");
            assert!(
                !ids.contains(KEEP) || session_id == KEEP,
                "other session {KEEP} must be absent: {ids:?}"
            );
            assert!(
                !ids.contains(EDIT) || session_id == EDIT,
                "other session {EDIT} must be absent: {ids:?}"
            );
            assert_eq!(ids.len(), 1, "only {session_id}: {ids:?}");
        }
        DirtyState::Full => panic!("expected session {session_id}, got Full"),
    }
}

fn assert_full(store: &LocalStore) {
    assert_eq!(dirty_ids(store), DirtyState::Full);
}

fn assert_sessions(store: &LocalStore, want: &[&str]) {
    match dirty_ids(store) {
        DirtyState::Sessions(ids) => {
            let got: Vec<&str> = ids.iter().map(String::as_str).collect();
            assert_eq!(got, want);
        }
        DirtyState::Full => panic!("expected {want:?}, got Full"),
    }
}

#[tokio::test]
async fn open_starts_full() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open");
    assert_full(&store);
}

#[tokio::test]
async fn insert_match_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store.insert_match(snap(EDIT, 2)).await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn create_session_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .create_session(&session_row(EDIT, "defeat"))
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn append_capture_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .append_capture(
            EDIT,
            SurrealDatetime::from(chrono::Utc::now()),
            "victory",
            Some(crate::model::OUTCOME_SOURCE_END_TITLE),
        )
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn set_session_hero_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .set_session_hero(EDIT, "Ana", "Support")
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn refresh_session_hero_timeline_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store.refresh_session_hero_timeline(EDIT).await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn resolve_hero_segment_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .resolve_hero_segment(EDIT, 0, SEGMENT_CONFIRM)
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn set_session_map_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store.set_session_map(EDIT, "Busan").await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn set_session_map_keeping_member_choices_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .set_session_map_keeping_member_choices(EDIT, "Busan")
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn set_session_outcome_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .set_session_outcome(EDIT, "defeat", Some(crate::model::OUTCOME_SOURCE_MANUAL))
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn edit_match_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .edit_match(
            EDIT,
            &MatchEdit {
                outcome: Some("defeat".into()),
                ..MatchEdit::default()
            },
        )
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn attach_teammate_heroes_records_that_session() {
    let (_dir, store) = two_sessions().await;
    assert!(
        store
            .attach_teammate_heroes(EDIT, Some(heroes(4)))
            .await
            .unwrap()
    );
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn attach_enemy_heroes_records_that_session() {
    let (_dir, store) = two_sessions().await;
    assert!(
        store
            .attach_enemy_heroes(EDIT, Some(heroes(5)))
            .await
            .unwrap()
    );
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn attach_match_times_records_that_session() {
    let (_dir, store) = two_sessions().await;
    assert!(store.attach_match_times(EDIT, &times()).await.unwrap());
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn attach_bans_picks_records_that_session() {
    let (_dir, store) = two_sessions().await;
    assert!(
        store
            .attach_bans_picks(EDIT, r#"{"bans_picks_recognizer":"cv-v1"}"#)
            .await
            .unwrap()
    );
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn attach_bans_picks_status_records_that_session() {
    let (_dir, store) = two_sessions().await;
    assert!(
        store
            .attach_bans_picks_status(EDIT, &BansPicksStatus::NoFrames)
            .await
            .unwrap()
    );
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn attach_queue_title_records_that_session() {
    let (_dir, store) = two_sessions().await;
    assert!(store.attach_queue_title(EDIT, &title()).await.unwrap());
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn attach_rank_update_records_that_session() {
    let (_dir, store) = two_sessions().await;
    assert!(store.attach_rank_update(EDIT, &rank()).await.unwrap());
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn delete_session_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store.delete_session(EDIT).await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn clear_upload_reject_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store.clear_upload_reject(EDIT).await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn upsert_timeline_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store.upsert_timeline(EDIT, &[], &[]).await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn apply_command_records_that_session() {
    let (_dir, store) = two_sessions().await;
    store
        .apply_command(&StoreCommand::EditMatch {
            session_id: EDIT.into(),
            edit: MatchEdit {
                outcome: Some("defeat".into()),
                ..MatchEdit::default()
            },
        })
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn nested_apply_command_unions_session_ids() {
    let (_dir, store) = two_sessions().await;
    store
        .apply_command(&StoreCommand::SetOutcome {
            session_id: EDIT.into(),
            outcome: "defeat".into(),
        })
        .await
        .unwrap();
    assert_only(&store, EDIT);
    store
        .apply_command(&StoreCommand::DeleteSession {
            session_id: KEEP.into(),
        })
        .await
        .unwrap();
    assert_sessions(&store, &[EDIT, KEEP]);
}

#[tokio::test]
async fn mark_synced_records_claim_sessions() {
    let (_dir, store) = two_sessions().await;
    let rows = store.get_session_snapshots(EDIT).await.unwrap();
    store.mark_synced(&SyncClaim::capture(&rows)).await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn quarantine_upload_records_claim_sessions() {
    let (_dir, store) = two_sessions().await;
    let rows = store.get_session_snapshots(EDIT).await.unwrap();
    store
        .quarantine_upload(&SyncClaim::capture(&rows), None, "nope")
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn clear_rejected_uploads_records_touched_sessions() {
    let (_dir, store) = two_sessions().await;
    let rows = store.get_session_snapshots(EDIT).await.unwrap();
    store
        .quarantine_upload(&SyncClaim::capture(&rows), None, "nope")
        .await
        .unwrap();
    clear_dirty(&store);
    store.clear_rejected_uploads().await.unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn apply_retry_rejected_uploads_records_touched_sessions() {
    let (_dir, store) = two_sessions().await;
    let rows = store.get_session_snapshots(EDIT).await.unwrap();
    store
        .quarantine_upload(&SyncClaim::capture(&rows), None, "nope")
        .await
        .unwrap();
    clear_dirty(&store);
    store
        .apply_command(&StoreCommand::RetryRejectedUploads)
        .await
        .unwrap();
    assert_only(&store, EDIT);
}

#[tokio::test]
async fn bare_rev_guard_leaves_full() {
    let (_dir, store) = two_sessions().await;
    drop(store.rev_guard());
    assert_full(&store);
}

#[tokio::test]
async fn clear_all_data_leaves_full() {
    let (_dir, store) = two_sessions().await;
    store.clear_all_data().await.unwrap();
    assert_full(&store);
}

#[tokio::test]
async fn queue_tombstones_leaves_full() {
    let (_dir, store) = two_sessions().await;
    store.queue_tombstones(&[EDIT.to_string()]).await.unwrap();
    assert_full(&store);
}

#[tokio::test]
async fn clear_tombstones_leaves_full() {
    let (_dir, store) = two_sessions().await;
    store.delete_session(EDIT).await.unwrap();
    clear_dirty(&store);
    store
        .clear_tombstones(vec![EDIT.to_string()])
        .await
        .unwrap();
    assert_full(&store);
}

#[tokio::test]
async fn retry_rejected_uploads_once_per_version_leaves_full() {
    let (_dir, store) = two_sessions().await;
    store
        .retry_rejected_uploads_once_per_version("test-dirty")
        .await
        .unwrap();
    assert_full(&store);
}

#[tokio::test]
async fn vacuum_copy_helpers_leave_full() {
    let (_dir, store) = two_sessions().await;
    let row = store.get_all_matches_raw().await.unwrap().remove(0);
    store.copy_match_kept(row).await.unwrap();
    assert_full(&store);
    clear_dirty(&store);
    store
        .create_session_kept(&session_row(EDIT, "victory"))
        .await
        .unwrap();
    assert_full(&store);
    clear_dirty(&store);
    store.insert_tombstone(EDIT).await.unwrap();
    assert_full(&store);
    clear_dirty(&store);
    let timelines = store.all_timelines().await.unwrap();
    if let Some(t) = timelines.first() {
        store.put_timeline(t).await.unwrap();
        assert_full(&store);
    } else {
        store.upsert_timeline(EDIT, &[], &[]).await.unwrap();
        clear_dirty(&store);
        let t = store
            .all_timelines()
            .await
            .unwrap()
            .into_iter()
            .next()
            .expect("timeline");
        store.put_timeline(&t).await.unwrap();
        assert_full(&store);
    }
}

#[tokio::test]
async fn empty_session_id_leaves_full() {
    let (_dir, store) = two_sessions().await;
    store.insert_match(snap("", 9)).await.unwrap();
    assert_full(&store);
    clear_dirty(&store);
    store
        .create_session(&session_row("", "victory"))
        .await
        .unwrap();
    assert_full(&store);
    clear_dirty(&store);
    store.attach_queue_title("", &title()).await.unwrap();
    assert_full(&store);
    clear_dirty(&store);
    store.attach_rank_update("", &rank()).await.unwrap();
    assert_full(&store);
}

#[tokio::test]
async fn empty_claim_session_id_leaves_full() {
    let (_dir, store) = two_sessions().await;
    store.insert_match(snap("", 3)).await.unwrap();
    let rows = store.get_all_matches().await.unwrap();
    let blank: Vec<_> = rows
        .into_iter()
        .filter(|row| row.session_id.is_empty())
        .collect();
    clear_dirty(&store);
    store
        .mark_synced(&SyncClaim::capture(&blank))
        .await
        .unwrap();
    assert_full(&store);
}

#[tokio::test]
async fn swap_sets_full() {
    let (dir, store) = two_sessions().await;
    store.insert_match(snap(EDIT, 2)).await.unwrap();
    assert_only(&store, EDIT);
    let abort = std::sync::atomic::AtomicBool::new(false);
    let outcome = idle_vacuum::compact_open_store(&store, &abort, || async {})
        .await
        .expect("compact");
    assert!(
        matches!(outcome, idle_vacuum::CompactOutcome::Swapped { .. }),
        "{outcome:?}"
    );
    assert_full(&store);
    let _ = dir;
}

#[tokio::test]
async fn clear_does_not_drop_a_write_that_raced_the_export() {
    let (dir, store) = two_sessions().await;
    store.insert_match(snap(EDIT, 2)).await.unwrap();
    let started = store.snapshot_dirty();
    store.insert_match(snap(KEEP, 2)).await.unwrap();
    assert!(
        !store.clear_snapshot_dirty_if(started.generation),
        "a later write must keep the dirty mark"
    );
    assert_sessions(&store, &[EDIT, KEEP]);
    store.export_snapshot(dir.path()).await.unwrap();
    match dirty_ids(&store) {
        DirtyState::Sessions(ids) => assert!(ids.is_empty(), "{ids:?}"),
        DirtyState::Full => panic!("quiet export should clear"),
    }
}

fn strip_ids(snap: &mut Snapshot) {
    for m in &mut snap.matches {
        m.id = None;
    }
}

fn assert_snapshot_eq(left: &Snapshot, right: &Snapshot) {
    let mut left = left.clone();
    let mut right = right.clone();
    strip_ids(&mut left);
    strip_ids(&mut right);
    left.matches.sort_by(|a, b| {
        b.played_at
            .cmp(&a.played_at)
            .then(a.session_id.cmp(&b.session_id))
            .then(a.elims.cmp(&b.elims))
    });
    right.matches.sort_by(|a, b| {
        b.played_at
            .cmp(&a.played_at)
            .then(a.session_id.cmp(&b.session_id))
            .then(a.elims.cmp(&b.elims))
    });
    assert_eq!(left.matches, right.matches);
    assert_eq!(
        serde_json::to_value(&left.sessions).unwrap(),
        serde_json::to_value(&right.sessions).unwrap()
    );
    assert_eq!(left.pending_deletes, right.pending_deletes);
}

#[tokio::test]
async fn export_snapshot_output_is_still_a_full_rebuild() {
    let (dir, store) = two_sessions().await;
    store.insert_match(snap(EDIT, 4)).await.unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    let written = read_snapshot(dir.path()).expect("read snapshot");
    let rebuilt = store.compact_snapshot().await.unwrap();
    assert_snapshot_eq(&written, &rebuilt);
}

#[tokio::test]
async fn in_flight_write_stays_dirty_when_export_reads_before_commit() {
    let (dir, store) = two_sessions().await;
    let write_hold = store.hold_write_for_test();
    let store_w = store.clone();
    let write = tokio::spawn(async move { store_w.insert_match(snap(EDIT, 9)).await });
    write_hold.notified().await;

    let clear_hold = store.hold_export_clear_for_test();
    let store_e = store.clone();
    let dir_e = dir.path().to_path_buf();
    let export = tokio::spawn(async move { store_e.export_snapshot(&dir_e).await });
    clear_hold.notified().await;

    write_hold.notify_waiters();
    write.await.unwrap().unwrap();

    clear_hold.notify_waiters();
    export.await.unwrap().unwrap();

    match dirty_ids(&store) {
        DirtyState::Sessions(ids) => {
            assert!(
                ids.contains(EDIT),
                "session {EDIT} must stay dirty after an export that read before the commit: {ids:?}"
            );
        }
        DirtyState::Full => {}
    }

    store.export_snapshot(dir.path()).await.unwrap();
    let written = read_snapshot(dir.path()).expect("read snapshot");
    assert!(
        written
            .matches
            .iter()
            .any(|m| m.session_id == EDIT && m.elims == 9),
        "the next export must include the committed write"
    );
    let rebuilt = store.compact_snapshot().await.unwrap();
    assert_snapshot_eq(&written, &rebuilt);
}
