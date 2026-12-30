//! Persistence of `enemy_heroes`: a later insert must not replace a
//! newer aggregation with an older one, and attach writes every snapshot.

use super::tests::snap;
use super::*;
use crate::teammate_heroes::{BOARD_V1, BoardHeroSlot, BoardHeroes};

fn heroes(frames: u16, hero: &str) -> BoardHeroes {
    BoardHeroes {
        reader: BOARD_V1.into(),
        slots: (0..5)
            .map(|_| BoardHeroSlot {
                hero: Some(hero.into()),
                confidence: 0.9,
                reads: frames,
                frames,
            })
            .collect(),
    }
}

#[tokio::test]
async fn attach_before_insert_then_insert_keeps_the_enemy_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    assert!(
        !store
            .attach_enemy_heroes("g1", Some(heroes(1, "ana")))
            .await
            .unwrap(),
        "no row yet"
    );
    let mut row = snap("g1", 1);
    row.enemy_heroes = Some(heroes(1, "ana"));
    store.insert_match(row).await.unwrap();
    let snaps = store.get_session_snapshots("g1").await.unwrap();
    assert_eq!(snaps.len(), 1);
    assert_eq!(
        snaps[0]
            .enemy_heroes
            .as_ref()
            .map(BoardHeroes::board_frames),
        Some(1)
    );
}

#[tokio::test]
async fn a_later_insert_does_not_overwrite_a_newer_enemy_list() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    let mut first = snap("g1", 1);
    first.enemy_heroes = Some(heroes(1, "ana"));
    store.insert_match(first).await.unwrap();
    store
        .attach_enemy_heroes("g1", Some(heroes(2, "kiriko")))
        .await
        .unwrap();
    let mut stale = snap("g1", 2);
    stale.enemy_heroes = Some(heroes(1, "ana"));
    store.insert_match(stale).await.unwrap();
    let snaps = store.get_session_snapshots("g1").await.unwrap();
    assert_eq!(snaps.len(), 2);
    for row in &snaps {
        let stored = row.enemy_heroes.as_ref().expect("slots");
        assert_eq!(stored.board_frames(), 2);
        assert_eq!(stored.slots[0].hero.as_deref(), Some("kiriko"));
    }
}

#[tokio::test]
async fn attach_none_does_not_wipe_a_stored_enemy_list() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store.insert_match(snap("g1", 1)).await.unwrap();
    store
        .attach_enemy_heroes("g1", Some(heroes(2, "kiriko")))
        .await
        .unwrap();
    store.attach_enemy_heroes("g1", None).await.unwrap();
    let snaps = store.get_session_snapshots("g1").await.unwrap();
    let stored = snaps[0].enemy_heroes.as_ref().expect("slots");
    assert_eq!(stored.board_frames(), 2);
    assert_eq!(stored.slots[0].hero.as_deref(), Some("kiriko"));
}

#[tokio::test]
async fn a_privacy_failure_does_not_stop_the_game_from_storing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store.insert_match(snap("g1", 1)).await.unwrap();
    let mut bad = heroes(1, "ana");
    bad.slots[0].hero = Some("Name#1234".into());
    store.attach_enemy_heroes("g1", Some(bad)).await.unwrap();
    let snaps = store.get_session_snapshots("g1").await.unwrap();
    assert_eq!(snaps.len(), 1);
    assert!(snaps[0].enemy_heroes.is_none());
}

#[tokio::test]
async fn attach_reports_no_change_when_the_stored_enemy_list_is_already_current() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store.insert_match(snap("g1", 1)).await.unwrap();
    assert!(
        store
            .attach_enemy_heroes("g1", Some(heroes(2, "kiriko")))
            .await
            .unwrap()
    );
    let rev = store.rev();
    assert!(
        !store
            .attach_enemy_heroes("g1", Some(heroes(2, "kiriko")))
            .await
            .unwrap(),
        "the same list is not a change"
    );
    assert_eq!(store.rev(), rev, "an unchanged attach does not bump rev");
}
