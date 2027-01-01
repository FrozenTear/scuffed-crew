//! The saved hero name pass runs once per tracker version on a store, not
//! at every open.

use super::tests::{mark_current, snap};
use super::*;

impl LocalStore {
    /// As a store no version has finished the pass on.
    pub(super) async fn forget_pack_key_pass(&self) {
        self.write("DELETE store_meta:pack_key_heroes")
            .await
            .expect("forget the pass");
    }
}

async fn save_pack_key(store: &LocalStore, session_id: &str) {
    let mut row = snap(session_id, 3);
    row.hero = "wrecking-ball".into();
    row.role = "Damage".into();
    store.insert_match(row).await.unwrap();
}

async fn hero(store: &LocalStore, session_id: &str) -> String {
    let rows = store.get_session_snapshots(session_id).await.unwrap();
    rows[0].hero.clone()
}

async fn wait_closed(dir: &Path) {
    assert!(wait_for_engine_close(dir, std::time::Duration::from_secs(10)).await);
}

#[tokio::test]
async fn a_second_open_by_the_same_version_does_not_read_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    store.forget_pack_key_pass().await;
    save_pack_key(&store, "old").await;
    drop(store);
    wait_closed(dir.path()).await;

    let store = LocalStore::open(dir.path()).await.unwrap();
    assert_eq!(hero(&store, "old").await, "Wrecking Ball");
    // No tracker writes such a row. It shows whether the pass runs.
    save_pack_key(&store, "probe").await;
    drop(store);
    wait_closed(dir.path()).await;

    let store = LocalStore::open(dir.path()).await.unwrap();
    assert_eq!(hero(&store, "probe").await, "wrecking-ball");
}

#[tokio::test]
async fn another_version_runs_the_pass_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    save_pack_key(&store, "s1").await;
    store
        .migrate_pack_key_heroes_once_per_version("9.9.1")
        .await
        .unwrap();
    assert_eq!(hero(&store, "s1").await, "Wrecking Ball");

    save_pack_key(&store, "s2").await;
    mark_current(&store).await;
    store
        .migrate_pack_key_heroes_once_per_version("9.9.1")
        .await
        .unwrap();
    assert_eq!(hero(&store, "s2").await, "wrecking-ball");
    store
        .migrate_pack_key_heroes_once_per_version("9.9.2")
        .await
        .unwrap();
    assert_eq!(hero(&store, "s2").await, "Wrecking Ball");
    let queued = store.get_unsynced().await.unwrap();
    assert_eq!(queued.len(), 1, "only the renamed game is queued");
}

/// A marker of a later version that this one cannot read.
#[tokio::test]
async fn an_unreadable_marker_runs_the_pass() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    save_pack_key(&store, "s1").await;
    store
        .write("UPSERT store_meta:pack_key_heroes SET version = { major: 9 }")
        .await
        .unwrap();
    store
        .migrate_pack_key_heroes_once_per_version("9.9.1")
        .await
        .unwrap();
    assert_eq!(hero(&store, "s1").await, "Wrecking Ball");
}

/// A member can give a hero another role in the Edit form. The same version
/// leaves it at the next start, another version sets the hero's role.
#[tokio::test]
async fn an_edited_role_stays_until_another_version_runs_the_pass() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    store.insert_match(snap("s1", 3)).await.unwrap();
    let edit = MatchEdit {
        hero: Some("Ana".into()),
        role: Some("Damage".into()),
        ..MatchEdit::default()
    };
    store
        .migrate_pack_key_heroes_once_per_version("9.9.1")
        .await
        .unwrap();
    store.edit_match("s1", &edit).await.unwrap();
    for (version, role) in [("9.9.1", "Damage"), ("9.9.2", "Support")] {
        store
            .migrate_pack_key_heroes_once_per_version(version)
            .await
            .unwrap();
        let rows = store.get_session_snapshots("s1").await.unwrap();
        assert_eq!(
            (rows[0].display_hero(), rows[0].display_role()),
            ("Ana", role)
        );
    }
}
