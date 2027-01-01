//! The row an upload sends for a game, and marking many games at once.

use super::tests::snap;
use super::*;

/// The site has the newest row, which this version cannot read. An older row
/// queued again must not go up in its place, also before any read of the
/// unsent rows could see the newest one.
#[tokio::test]
async fn a_game_whose_newest_synced_row_is_unreadable_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    store.insert_match(snap("s1", 3)).await.unwrap();
    store.insert_match(snap("s1", 20)).await.unwrap();
    assert_eq!(
        store.upload_game("s1").await.unwrap().unwrap().newest.elims,
        20
    );
    store
        .write("UPDATE personal_match SET elims = { later: 1 }, synced = true WHERE elims = 20")
        .await
        .unwrap();
    assert_eq!(store.get_unsynced().await.unwrap().len(), 1);
    assert!(store.upload_game("s1").await.unwrap().is_none());
}

/// The site cannot store a row without a result, so the newest one with a
/// result goes. It keeps what older rows of the game know.
#[tokio::test]
async fn the_newest_row_with_a_result_is_the_one_to_send() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    let mut named = snap("s1", 3);
    named.name_recognizer = Some("names-v1".into());
    store.insert_match(named).await.unwrap();
    store.insert_match(snap("s1", 20)).await.unwrap();
    let mut open = snap("s1", 30);
    open.outcome = "unknown".into();
    store.insert_match(open).await.unwrap();
    let game = store.upload_game("s1").await.unwrap().unwrap();
    assert_eq!(game.newest.elims, 20);
    assert_eq!(game.newest.name_recognizer.as_deref(), Some("names-v1"));
    assert!(store.upload_game("none").await.unwrap().is_none());
}

/// More games than one write marks: each one is still judged on its own.
#[tokio::test]
async fn a_game_changed_during_the_upload_does_not_hold_the_others_of_its_batch() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    for game in 0..60 {
        for elims in 0..2 {
            store
                .insert_match(snap(&format!("g{game}"), elims))
                .await
                .unwrap();
        }
    }
    store.insert_match(snap("", 1)).await.unwrap();
    let claims = SyncClaim::capture(&store.get_unsynced().await.unwrap());
    // One row of g7 changes, one of g8 is gone.
    store
        .write(
            "UPDATE personal_match SET sync_rev = 1 WHERE session_id = 'g7' AND elims = 0; \
             DELETE personal_match WHERE session_id = 'g8' AND elims = 0",
        )
        .await
        .unwrap();
    store.mark_synced(&claims).await.unwrap();
    let left: Vec<(String, u32)> = store
        .get_unsynced()
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.session_id, row.elims))
        .collect();
    let expect = [("g7", 0), ("g7", 1), ("g8", 1)].map(|(sid, n)| (sid.to_string(), n));
    assert_eq!(left, expect);
}
