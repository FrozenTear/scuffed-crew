//! Incremental compact snapshot: after every mutation the cache path
//! matches a full rebuild, unmarked writes fall back to full, and a raced
//! write is not hidden by publishing the cache.

use super::snapshot_cache::{DIRTY_SESSION_CAP, FULL_REBUILD_AFTER, SnapshotBuild};
use super::snapshot_dirty::DirtyState;
use super::tests::{session_row, snap};
use super::*;
use crate::model::{BansPicksStatus, MatchTimes, QueueTitle, RankNumber, RankUpdate};
use crate::teammate_heroes::{BOARD_V1, BoardHeroSlot, BoardHeroes};
use chrono::{TimeZone, Utc};

const KEEP: &str = "keep";
const EDIT: &str = "edit";

fn at(secs: i64) -> SurrealDatetime {
    SurrealDatetime::from(Utc.timestamp_opt(1_800_000_000 + secs, 0).unwrap())
}

fn row(session_id: &str, secs: i64, map: &str, elims: u32) -> PersonalMatch {
    let mut m = snap(session_id, elims);
    m.played_at = at(secs);
    m.map_name = map.into();
    m.game_mode = crate::parse::stored_game_mode(map);
    m.name_recognizer = Some("names-v1".into());
    m
}

fn session_at(session_id: &str, secs: i64) -> MatchSession {
    MatchSession {
        session_id: session_id.into(),
        hero: "Test".into(),
        map_name: "Busan".into(),
        role: "Tank".into(),
        started_at: at(secs),
        last_capture_at: at(secs),
        capture_count: 1,
        final_outcome: "victory".into(),
        outcome_source: None,
    }
}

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

fn json_of(snap: &Snapshot) -> String {
    serde_json::to_string(snap).expect("json")
}

async fn assert_same(store: &LocalStore, step: &str) {
    let incremental = store.compact_snapshot().await.expect("incremental");
    let full = store
        .compact_snapshot_paged(super::export::EXPORT_PAGE)
        .await
        .expect("full");
    assert_eq!(incremental.matches, full.matches, "{step}: matches");
    assert_eq!(
        serde_json::to_value(&incremental.sessions).unwrap(),
        serde_json::to_value(&full.sessions).unwrap(),
        "{step}: sessions"
    );
    assert_eq!(
        incremental.pending_deletes, full.pending_deletes,
        "{step}: pending deletes"
    );
    assert_eq!(json_of(&incremental), json_of(&full), "{step}: json");
}

async fn two_sessions() -> (tempfile::TempDir, LocalStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open");
    store.insert_match(row(KEEP, 1, "Busan", 1)).await.unwrap();
    store.insert_match(row(EDIT, 2, "Busan", 2)).await.unwrap();
    store.create_session(&session_at(KEEP, 1)).await.unwrap();
    store.create_session(&session_at(EDIT, 2)).await.unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    (dir, store)
}

fn assert_incremental(store: &LocalStore) {
    match store.last_snapshot_build() {
        SnapshotBuild::Incremental { dirty } => {
            assert!(dirty >= 1, "incremental with no dirty sessions");
        }
        other => panic!("expected incremental, got {other:?}"),
    }
}

fn assert_full(store: &LocalStore) {
    match store.last_snapshot_build() {
        SnapshotBuild::Full { .. } => {}
        other => panic!("expected full rebuild, got {other:?}"),
    }
}

fn raw_match_order(snap: &Snapshot) -> Vec<(String, u32)> {
    snap.matches
        .iter()
        .map(|m| (m.session_id.clone(), m.elims))
        .collect()
}

#[tokio::test]
async fn incremental_and_full_keep_the_same_raw_tie_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open");
    store
        .insert_match(row("tie-a", 60, "Busan", 70))
        .await
        .unwrap();
    store
        .insert_match(row("tie-b", 60, "Busan", 71))
        .await
        .unwrap();
    store
        .create_session(&session_at("tie-a", 60))
        .await
        .unwrap();
    store
        .create_session(&session_at("tie-b", 60))
        .await
        .unwrap();
    store
        .queue_tombstones(&["gone-b".into(), "gone-a".into()])
        .await
        .unwrap();
    store.export_snapshot(dir.path()).await.unwrap();

    let full_before = store
        .compact_snapshot_paged(super::export::EXPORT_PAGE)
        .await
        .unwrap();
    let first = full_before.matches[0].session_id.clone();
    store.set_session_map(&first, "Ilios").await.unwrap();
    let incremental = store.compact_snapshot().await.unwrap();
    let full = store
        .compact_snapshot_paged(super::export::EXPORT_PAGE)
        .await
        .unwrap();
    assert_eq!(
        raw_match_order(&incremental),
        raw_match_order(&full),
        "raw match order must match; full before dirty {:?}",
        raw_match_order(&full_before)
    );
    assert_eq!(
        incremental
            .sessions
            .iter()
            .map(|s| s.session_id.as_str())
            .collect::<Vec<_>>(),
        full.sessions
            .iter()
            .map(|s| s.session_id.as_str())
            .collect::<Vec<_>>(),
        "raw session order must match"
    );
    assert_eq!(incremental.pending_deletes, full.pending_deletes);
}

#[tokio::test]
async fn after_export_a_session_write_rebuilds_incrementally() {
    let (_dir, store) = two_sessions().await;
    store.insert_match(row(EDIT, 3, "Busan", 3)).await.unwrap();
    store.compact_snapshot().await.unwrap();
    assert_incremental(&store);
    assert_same(&store, "insert after export").await;
}

#[tokio::test]
async fn unmarked_write_falls_back_to_full_and_matches() {
    let (dir, store) = two_sessions().await;
    drop(store.rev_guard());
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "bare rev_guard").await;
    store.export_snapshot(dir.path()).await.unwrap();
    let written = read_snapshot(dir.path()).expect("file");
    let full = store
        .compact_snapshot_paged(super::export::EXPORT_PAGE)
        .await
        .unwrap();
    assert_eq!(json_of(&written), json_of(&full));
}

#[tokio::test]
async fn dirty_session_cap_falls_back_to_full() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open");
    for i in 0..=DIRTY_SESSION_CAP {
        let sid = format!("s{i}");
        store
            .insert_match(row(&sid, i as i64, "Busan", i as u32))
            .await
            .unwrap();
        store
            .create_session(&session_at(&sid, i as i64))
            .await
            .unwrap();
    }
    store.export_snapshot(dir.path()).await.unwrap();
    for i in 0..=DIRTY_SESSION_CAP {
        store
            .insert_match(row(&format!("s{i}"), 100 + i as i64, "Busan", 50))
            .await
            .unwrap();
    }
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "over cap").await;
}

#[tokio::test]
async fn stale_full_rebuild_interval_forces_full() {
    let (_dir, store) = two_sessions().await;
    store.insert_match(row(EDIT, 4, "Busan", 4)).await.unwrap();
    store.age_last_full_rebuild_for_test(FULL_REBUILD_AFTER + std::time::Duration::from_secs(1));
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "interval").await;
}

#[tokio::test]
async fn force_full_rebuild_is_honoured() {
    let (_dir, store) = two_sessions().await;
    store.insert_match(row(EDIT, 5, "Busan", 5)).await.unwrap();
    store.force_snapshot_full_rebuild();
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "forced full").await;
}

#[tokio::test]
async fn raced_write_is_not_hidden_by_publishing_the_cache() {
    let (_dir, store) = two_sessions().await;
    store.insert_match(row(EDIT, 6, "Busan", 6)).await.unwrap();
    let hold = store.hold_snapshot_build_for_test();
    let store2 = store.clone();
    let task = tokio::spawn(async move { store2.compact_snapshot().await });
    hold.notified().await;
    store.insert_match(row(KEEP, 7, "Busan", 7)).await.unwrap();
    hold.notify_waiters();
    let first = task.await.unwrap().unwrap();
    match store.snapshot_dirty().state {
        DirtyState::Sessions(ids) => {
            assert!(ids.contains(KEEP), "raced write must stay dirty: {ids:?}");
        }
        DirtyState::Full => {}
    }
    let second = store.compact_snapshot().await.unwrap();
    let full = store
        .compact_snapshot_paged(super::export::EXPORT_PAGE)
        .await
        .unwrap();
    assert_eq!(second.matches, full.matches);
    assert!(
        full.matches
            .iter()
            .any(|m| m.session_id == KEEP && m.elims == 7),
        "full rebuild sees the raced row"
    );
    let _ = first;
}

#[tokio::test]
async fn cache_publish_does_not_hide_a_write_that_commits_after_the_read() {
    let (dir, store) = two_sessions().await;
    let write_hold = store.hold_write_for_test();
    let store_w = store.clone();
    let write = tokio::spawn(async move { store_w.insert_match(row(EDIT, 8, "Busan", 11)).await });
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

    match store.snapshot_dirty().state {
        DirtyState::Sessions(ids) => {
            assert!(
                ids.contains(EDIT),
                "cache publish must leave {EDIT} dirty: {ids:?}"
            );
        }
        DirtyState::Full => {}
    }
    let cached = store.compact_snapshot().await.unwrap();
    assert!(
        cached
            .matches
            .iter()
            .any(|m| m.session_id == EDIT && m.elims == 11),
        "cache publish must not hide a write that committed after the read"
    );
}

#[tokio::test]
async fn swap_drops_the_cache_and_next_snapshot_is_full() {
    let (_dir, store) = two_sessions().await;
    store.compact_snapshot().await.unwrap();
    let abort = std::sync::atomic::AtomicBool::new(false);
    let outcome = idle_vacuum::compact_open_store(&store, &abort, || async {})
        .await
        .expect("compact");
    assert!(
        matches!(outcome, idle_vacuum::CompactOutcome::Swapped { .. }),
        "{outcome:?}"
    );
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "after swap").await;
}

#[tokio::test]
async fn incremental_matches_full_after_every_writer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open");

    store.insert_match(row(KEEP, 1, "Busan", 10)).await.unwrap();
    store.insert_match(row(EDIT, 2, "Busan", 20)).await.unwrap();
    store.create_session(&session_at(KEEP, 1)).await.unwrap();
    store.create_session(&session_at(EDIT, 2)).await.unwrap();
    assert_same(&store, "seed").await;
    store.export_snapshot(dir.path()).await.unwrap();

    store.insert_match(row(EDIT, 3, "Busan", 21)).await.unwrap();
    store.compact_snapshot().await.unwrap();
    assert_incremental(&store);
    assert_same(&store, "insert_match").await;

    store.create_session(&session_at(EDIT, 3)).await.unwrap();
    assert_same(&store, "create_session").await;

    store
        .append_capture(
            EDIT,
            at(4),
            "victory",
            Some(crate::model::OUTCOME_SOURCE_END_TITLE),
        )
        .await
        .unwrap();
    assert_same(&store, "append_capture").await;

    store
        .set_session_hero(EDIT, "Ana", "Support")
        .await
        .unwrap();
    assert_same(&store, "set_session_hero").await;

    store.refresh_session_hero_timeline(EDIT).await.unwrap();
    assert_same(&store, "refresh_session_hero_timeline").await;

    store
        .resolve_hero_segment(EDIT, 0, SEGMENT_CONFIRM)
        .await
        .unwrap();
    assert_same(&store, "resolve_hero_segment").await;

    store.set_session_map(EDIT, "Ilios").await.unwrap();
    assert_same(&store, "set_session_map").await;

    store
        .set_session_map_keeping_member_choices(EDIT, "Busan")
        .await
        .unwrap();
    assert_same(&store, "set_session_map_keeping_member_choices").await;

    store
        .set_session_outcome(EDIT, "defeat", Some(crate::model::OUTCOME_SOURCE_MANUAL))
        .await
        .unwrap();
    assert_same(&store, "set_session_outcome").await;

    store
        .edit_match(
            EDIT,
            &MatchEdit {
                outcome: Some("victory".into()),
                ..MatchEdit::default()
            },
        )
        .await
        .unwrap();
    assert_same(&store, "edit_match").await;

    assert!(
        store
            .attach_teammate_heroes(EDIT, Some(heroes(4)))
            .await
            .unwrap()
    );
    assert_same(&store, "attach_teammate_heroes").await;

    assert!(
        store
            .attach_enemy_heroes(EDIT, Some(heroes(5)))
            .await
            .unwrap()
    );
    assert_same(&store, "attach_enemy_heroes").await;

    assert!(store.attach_match_times(EDIT, &times()).await.unwrap());
    assert_same(&store, "attach_match_times").await;

    assert!(
        store
            .attach_bans_picks(EDIT, r#"{"bans_picks_recognizer":"cv-v1"}"#)
            .await
            .unwrap()
    );
    assert_same(&store, "attach_bans_picks").await;

    let _ = store
        .attach_bans_picks_status(EDIT, &BansPicksStatus::NoFrames)
        .await
        .unwrap();
    assert_same(&store, "attach_bans_picks_status").await;

    assert!(store.attach_queue_title(EDIT, &title()).await.unwrap());
    assert_same(&store, "attach_queue_title").await;

    assert!(store.attach_rank_update(EDIT, &rank()).await.unwrap());
    assert_same(&store, "attach_rank_update").await;

    store.upsert_timeline(EDIT, &[], &[]).await.unwrap();
    assert_same(&store, "upsert_timeline").await;

    store
        .apply_command(&StoreCommand::EditMatch {
            session_id: EDIT.into(),
            edit: MatchEdit {
                elims: Some(99),
                ..MatchEdit::default()
            },
        })
        .await
        .unwrap();
    assert_same(&store, "apply_command").await;

    let rows = store.get_session_snapshots(EDIT).await.unwrap();
    store.mark_synced(&SyncClaim::capture(&rows)).await.unwrap();
    assert_same(&store, "mark_synced").await;

    let rows = store.get_session_snapshots(EDIT).await.unwrap();
    store
        .quarantine_upload(&SyncClaim::capture(&rows), None, "nope")
        .await
        .unwrap();
    assert_same(&store, "quarantine_upload").await;

    store.clear_upload_reject(EDIT).await.unwrap();
    assert_same(&store, "clear_upload_reject").await;

    let rows = store.get_session_snapshots(KEEP).await.unwrap();
    store
        .quarantine_upload(&SyncClaim::capture(&rows), None, "nope")
        .await
        .unwrap();
    store.clear_rejected_uploads().await.unwrap();
    assert_same(&store, "clear_rejected_uploads").await;

    // Keep rule: newest untracked, older tracked stays.
    store
        .insert_match(row("dm-last", 10, "Busan", 30))
        .await
        .unwrap();
    store
        .insert_match(row("dm-last", 11, "Ilios", 31))
        .await
        .unwrap();
    let mut newest = row("dm-last", 12, "Busan", 32);
    newest.corrected_map_name = Some("Château Guillard".into());
    store.insert_match(newest).await.unwrap();
    store
        .create_session(&session_at("dm-last", 10))
        .await
        .unwrap();
    assert_same(&store, "keep-rule untracked newest").await;

    // Account tags that disagree across captures.
    let mut a = row("acct", 20, "Busan", 40);
    a.account = Some("Main".into());
    store.insert_match(a).await.unwrap();
    let mut b = row("acct", 21, "Busan", 41);
    b.account = Some("Alt".into());
    store.insert_match(b).await.unwrap();
    store.create_session(&session_at("acct", 20)).await.unwrap();
    assert_same(&store, "disagreeing accounts").await;

    // Tie timestamps across two sessions.
    store
        .insert_match(row("tie-a", 60, "Busan", 70))
        .await
        .unwrap();
    store
        .insert_match(row("tie-b", 60, "Busan", 71))
        .await
        .unwrap();
    assert_same(&store, "tie timestamps").await;

    // Blank session ids: each row is its own game, write is Full.
    store.insert_match(row("", 40, "Busan", 50)).await.unwrap();
    store.insert_match(row("", 41, "Busan", 51)).await.unwrap();
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "blank session ids").await;
    store.export_snapshot(dir.path()).await.unwrap();

    store.delete_session(KEEP).await.unwrap();
    assert_same(&store, "delete_session").await;

    store.queue_tombstones(&["gone".to_string()]).await.unwrap();
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "queue_tombstones").await;
    store.export_snapshot(dir.path()).await.unwrap();

    store
        .clear_tombstones(vec!["gone".to_string()])
        .await
        .unwrap();
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "clear_tombstones").await;
    store.export_snapshot(dir.path()).await.unwrap();

    store
        .migrate_timeline_if_needed(&TimelineBackup::Ready(None))
        .await
        .unwrap();
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "timeline migrate").await;
    store.export_snapshot(dir.path()).await.unwrap();

    let abort = std::sync::atomic::AtomicBool::new(false);
    let outcome = idle_vacuum::compact_open_store(&store, &abort, || async {})
        .await
        .expect("compact");
    assert!(
        matches!(outcome, idle_vacuum::CompactOutcome::Swapped { .. }),
        "{outcome:?}"
    );
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "vacuum swap").await;

    store.export_snapshot(dir.path()).await.unwrap();
    store
        .insert_match(row(EDIT, 80, "Busan", 22))
        .await
        .unwrap();
    store.compact_snapshot().await.unwrap();
    assert_incremental(&store);
    assert_same(&store, "insert after swap").await;

    store.clear_all_data().await.unwrap();
    store.compact_snapshot().await.unwrap();
    assert_full(&store);
    assert_same(&store, "clear_all_data").await;

    let _ = session_row(EDIT, "victory");
}
