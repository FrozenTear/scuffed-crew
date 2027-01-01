//! The rows an upload pass works on: always a game's newest stored row, and
//! no pass on its own for a game only the member can release.

use super::tests_report_kit::Logged;
use crate::{main_tests::*, *};

type Sent = Arc<std::sync::Mutex<Vec<storage::PersonalMatch>>>;

async fn row(store: &storage::LocalStore, elims: u32) -> storage::PersonalMatch {
    let rows = store.get_all_matches().await.unwrap();
    rows.into_iter().find(|m| m.elims == elims).unwrap()
}

async fn pass(store: &storage::LocalStore, dir: &std::path::Path) -> Vec<storage::PersonalMatch> {
    let sent = Sent::default();
    let seen = Arc::clone(&sent);
    try_sync_with(store, dir, None, move |rows, _| {
        seen.lock().unwrap().extend(rows);
        async { Ok(upload_ok()) }
    })
    .await;
    std::mem::take(&mut *sent.lock().unwrap())
}

fn elims(rows: &[storage::PersonalMatch]) -> Vec<u32> {
    rows.iter().map(|row| row.elims).collect()
}

/// A game whose two rows are on the site. The older one missed the map, and
/// the back-fill of it queues that row alone.
async fn store_with_only_the_older_row_unsent() -> (tempfile::TempDir, storage::LocalStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    for (elims, map, age) in [(3, "", 30), (20, "Busan", 0)] {
        let mut row = test_match("s1", "victory");
        row.elims = elims;
        row.map_name = map.into();
        row.game_mode = parse::stored_game_mode(map);
        row.played_at = SurrealDatetime::from(Utc::now() - chrono::Duration::seconds(age));
        store.insert_match(row).await.unwrap();
    }
    let claims = storage::SyncClaim::capture(&store.get_all_matches().await.unwrap());
    store.mark_synced(&claims).await.unwrap();
    store.set_session_map("s1", "Busan").await.unwrap();
    assert!(row(&store, 20).await.synced);
    assert!(!row(&store, 3).await.synced);
    (dir, store)
}

#[tokio::test]
async fn a_game_with_only_an_older_row_unsent_uploads_its_newest_row() {
    let (dir, store) = store_with_only_the_older_row_unsent().await;
    assert_eq!(elims(&pass(&store, dir.path()).await), [20]);
    let rows = store.get_all_matches().await.unwrap();
    assert!(rows.iter().all(|row| row.synced), "{rows:?}");
    assert!(pass(&store, dir.path()).await.is_empty(), "sent once");
}

/// The newest row is claimed with the older one: a change to it while it is
/// on its way keeps the game queued.
#[tokio::test]
async fn a_change_to_the_resent_row_during_the_upload_keeps_the_game_queued() {
    let (dir, store) = store_with_only_the_older_row_unsent().await;
    let writer = store.clone();
    try_sync_with(&store, dir.path(), None, move |_, _| {
        let writer = writer.clone();
        async move {
            let edit = storage::MatchEdit {
                elims: Some(21),
                ..Default::default()
            };
            writer.edit_match("s1", &edit).await.unwrap();
            Ok(upload_ok())
        }
    })
    .await;
    let again = pass(&store, dir.path()).await;
    assert_eq!(elims(&again), [20]);
    assert_eq!(again[0].corrected_elims, Some(21));
}

/// The site refused the newest row, then a back-fill queued an older one.
#[tokio::test]
async fn an_older_row_does_not_go_up_in_place_of_a_refused_newer_one() {
    let (dir, store) = store_with_only_the_older_row_unsent().await;
    // An edit queues every row, and the site refuses it.
    let edit = storage::MatchEdit {
        elims: Some(21),
        ..Default::default()
    };
    store.edit_match("s1", &edit).await.unwrap();
    let newest = storage::SyncClaim::capture(&[row(&store, 20).await]);
    store
        .quarantine_upload(&newest, None, "matches[0]: no")
        .await
        .unwrap();
    assert!(row(&store, 20).await.upload_rejection().is_some());

    assert_eq!(elims(&pass(&store, dir.path()).await), [20]);
    let newest = row(&store, 20).await;
    assert!(newest.synced && newest.upload_rejection().is_none());
    assert!(store.get_unsynced().await.unwrap().is_empty());
}

/// A game with no stored hero list, and only its newest row unsent: what the
/// older rows know still goes with it.
#[tokio::test]
async fn an_unsent_newest_row_takes_what_the_synced_rows_know() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    // The newest row first: a later insert copies the name recognizer over.
    for (elims, hero, age) in [(20, "Kiriko", 0), (3, "Ana", 60), (5, "Ana", 30)] {
        let mut row = test_match("s1", "victory");
        row.elims = elims;
        row.hero = hero.into();
        row.name_recognizer = (elims != 20).then(|| "names-v1".into());
        row.played_at = SurrealDatetime::from(Utc::now() - chrono::Duration::seconds(age));
        store.insert_match(row).await.unwrap();
    }
    let mut older = store.get_unsynced().await.unwrap();
    older.retain(|row| row.elims != 20);
    let claims = storage::SyncClaim::capture(&older);
    store.mark_synced(&claims).await.unwrap();
    let unsent = store.get_unsynced().await.unwrap();
    assert_eq!(elims(&unsent), [20]);
    assert!(unsent[0].heroes_played.is_empty() && unsent[0].name_recognizer.is_none());

    let sent = pass(&store, dir.path()).await;
    assert_eq!(elims(&sent), [20]);
    assert_eq!(sent[0].display_hero(), "Ana");
    assert_eq!(sent[0].name_recognizer.as_deref(), Some("names-v1"));
    assert!(store.get_unsynced().await.unwrap().is_empty());
}

/// P10: a held game starts no pass on the idle tick, and goes out on the
/// next one after the member picks the map.
#[tokio::test]
async fn a_held_game_starts_no_idle_sync_until_the_member_releases_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let mut held = test_match("held", "victory");
    held.map_name.clear();
    store.insert_match(held).await.unwrap();
    // The tasks run on this thread. A pass logs the games it holds. The second
    // dispatcher is for parallel tests, as in `Logged::during`.
    let _two = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let log = Logged::at(tracing::Level::INFO);
    let _sub = tracing::subscriber::set_default(log.subscriber());
    tracing::callsite::rebuild_interest_cache();
    let passes = || {
        let mut lines = log.all();
        lines.retain(|line| line.contains("held games for review"));
        lines.len()
    };
    let (port, rx) = spawn_upload_sink();
    let client = loopback_client(port);
    let backoff = Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default()));
    let mut sync_task = None;
    let start = Instant::now();
    let mut checked = start;
    let mut idle = async |ticks: u32, task: &mut Option<tokio::task::JoinHandle<()>>| {
        maybe_spawn_idle_sync(
            task,
            &backoff,
            &store,
            Some(&client),
            dir.path(),
            &mut checked,
            start + IDLE_SYNC_EVERY * ticks,
        )
        .await;
    };

    idle(1, &mut sync_task).await;
    sync_task.take().expect("the check").await.unwrap();
    assert_eq!(passes(), 0, "only the member can release this game");
    assert!(pass(&store, dir.path()).await.is_empty());
    assert_eq!(passes(), 1, "a pass shows in the log");

    store.set_session_map("held", "Busan").await.unwrap();
    idle(2, &mut sync_task).await;
    sync_task.take().expect("released").await.unwrap();
    let body = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(body.contains("held"), "{body}");
}

#[tokio::test]
async fn held_games_do_not_hide_a_game_that_waits() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let waiting = async || uploads_waiting(&store, store.get_unsynced().await.unwrap()).await;
    assert!(!waiting().await);
    let mut held = test_match("held", "victory");
    held.map_name.clear();
    let mut lone = held.clone();
    lone.session_id.clear();
    store.insert_match(held).await.unwrap();
    store.insert_match(lone).await.unwrap();
    assert!(!waiting().await);

    // A pass settles a local-only game without the site.
    let mut local = test_match("dm", "victory");
    local.map_name = "Château Guillard".into();
    local.game_mode = "Deathmatch".into();
    store.insert_match(local).await.unwrap();
    assert!(waiting().await);
    assert!(pass(&store, dir.path()).await.is_empty());
    assert!(!waiting().await);

    store
        .insert_match(test_match("ready", "victory"))
        .await
        .unwrap();
    assert!(waiting().await);
}

#[test]
fn claims_cover_a_games_rows_and_lone_rows_by_store_id() {
    let id = |n: i64| surrealdb_types::RecordId::new("personal_match", n);
    let rows: Vec<_> = [("a", 1), ("a", 2), ("b", 3), ("", 4), ("", 5)]
        .into_iter()
        .map(|(sid, n)| storage::PersonalMatch {
            id: Some(id(n)),
            ..test_match(sid, "victory")
        })
        .collect();
    let claims = storage::SyncClaim::capture(&rows);
    let covered = |indexes: &[usize]| -> Vec<surrealdb_types::RecordId> {
        claims_covering(&claims, &rows, indexes.iter().copied())
            .into_iter()
            .map(|claim| claim.id)
            .collect()
    };
    assert_eq!(covered(&[1]), [id(1), id(2)]);
    assert_eq!(covered(&[3]), [id(4)]);
    assert_eq!(covered(&[4, 2]), [id(3), id(5)]);
    assert!(covered(&[9]).is_empty());
}
