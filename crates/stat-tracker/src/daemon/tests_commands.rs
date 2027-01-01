//! A queued command whose write fails: its file stays, nothing claims it
//! worked, it is not tried on every tick, and it lands once the cause is gone.

use std::time::Duration;

use crate::main_tests::{game, session, test_match, test_now};
use crate::*;
use storage::{StoreCommand, queue_command, read_commands};

/// A store that refuses every update of the row with 10 eliminations until
/// [`lift`]. The event is defined before the tracker's open, by the engine
/// itself: the store has no way to run raw SQL from here.
async fn refusing_store(dir: &std::path::Path) -> storage::LocalStore {
    use surrealdb::engine::local::SurrealKv;
    {
        let store = storage::LocalStore::open(dir).await.unwrap();
        store
            .insert_match(test_match("open", "unknown"))
            .await
            .unwrap();
        let mut other = test_match("other", "victory");
        other.elims = 3;
        store.insert_match(other).await.unwrap();
    }
    assert!(storage::wait_for_engine_close(dir, Duration::from_secs(10)).await);
    {
        let path = dir.join("stats.surrealkv");
        let db = surrealdb::Surreal::new::<SurrealKv>(path.to_str().unwrap())
            .await
            .unwrap();
        db.use_ns("stat_tracker").use_db("local").await.unwrap();
        db.query(
            "DEFINE EVENT refuse ON personal_match WHEN $event = 'UPDATE' AND $after.elims = 10 \
             AND array::len(SELECT * FROM deleted_session WHERE session_id = 'lifted') = 0 \
             THEN { THROW 'refused by the test' }",
        )
        .await
        .unwrap()
        .check()
        .unwrap();
    }
    assert!(storage::wait_for_engine_close(dir, Duration::from_secs(10)).await);
    storage::LocalStore::open(dir).await.unwrap()
}

async fn lift(store: &storage::LocalStore) {
    store
        .queue_tombstones(&["lifted".to_string()])
        .await
        .unwrap();
}

async fn tick(st: &mut SessionState, store: &storage::LocalStore, dir: &std::path::Path) {
    let backoff = Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default()));
    apply_queued_commands(st, store, dir, &mut None, &backoff, None).await;
}

fn set_outcome(sid: &str, outcome: &str) -> StoreCommand {
    StoreCommand::SetOutcome {
        session_id: sid.into(),
        outcome: outcome.into(),
    }
}

async fn outcome_of(store: &storage::LocalStore, sid: &str) -> String {
    store.get_session_snapshots(sid).await.unwrap()[0]
        .display_outcome()
        .to_string()
}

#[tokio::test]
async fn a_failed_command_keeps_its_file_and_lands_later_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = refusing_store(dir.path()).await;
    let now = test_now();
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_id = "open".into();
    let mut st = session(Some(g), now);
    queue_command(dir.path(), &set_outcome("open", "victory")).unwrap();
    queue_command(dir.path(), &set_outcome("open", "defeat")).unwrap();
    queue_command(dir.path(), &set_outcome("other", "draw")).unwrap();

    tick(&mut st, &store, dir.path()).await;
    let left = read_commands(dir.path());
    assert_eq!(
        left.len(),
        2,
        "both commands of the game are kept: {left:?}"
    );
    assert!(command_waits(&left[0].0, Instant::now()));
    assert!(
        !command_waits(&left[1].0, Instant::now()),
        "the later one is held, not failed"
    );
    assert_eq!(outcome_of(&store, "open").await, "unknown");
    assert_eq!(
        outcome_of(&store, "other").await,
        "draw",
        "another game goes on"
    );
    let g = st.active_game.as_ref().unwrap();
    assert!(!g.finished(), "the open game must not claim the result");

    // The cause is gone, but the wait is not over: the next tick does not
    // try the first, and does not let the second overtake it.
    lift(&store).await;
    let rev = store.rev();
    tick(&mut st, &store, dir.path()).await;
    assert_eq!(read_commands(dir.path()).len(), 2);
    assert_eq!(store.rev(), rev, "a waiting command costs no write");

    forget_command_waits(dir.path());
    tick(&mut st, &store, dir.path()).await;
    assert!(read_commands(dir.path()).is_empty());
    assert_eq!(
        outcome_of(&store, "open").await,
        "defeat",
        "the newer one wins"
    );
    let g = st.active_game.as_ref().unwrap();
    assert_eq!(g.outcome, detect::MatchOutcome::Defeat);
}

/// The member can always delete a game, also one whose edits keep failing.
/// What is left of the queue then has nothing to change.
#[tokio::test]
async fn a_delete_does_not_wait_behind_a_failed_edit() {
    let dir = tempfile::tempdir().unwrap();
    let store = refusing_store(dir.path()).await;
    let mut st = session(None, test_now());
    queue_command(dir.path(), &set_outcome("open", "victory")).unwrap();
    queue_command(
        dir.path(),
        &StoreCommand::DeleteSession {
            session_id: "open".into(),
        },
    )
    .unwrap();
    tick(&mut st, &store, dir.path()).await;
    assert!(
        store
            .get_session_snapshots("open")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(read_commands(dir.path()).len(), 1);
    forget_command_waits(dir.path());
    tick(&mut st, &store, dir.path()).await;
    assert!(read_commands(dir.path()).is_empty());
    assert!(
        store
            .get_session_snapshots("open")
            .await
            .unwrap()
            .is_empty()
    );
}

/// An older command this version does not know is set aside once the tick
/// applied a newer one of its game: no later start, and not the app, puts
/// the older choice back.
#[tokio::test]
async fn a_newer_command_sets_an_older_skipped_one_aside() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(test_match("open", "unknown"))
        .await
        .unwrap();
    let older = dir.path().join("commands").join("cmd_1.json");
    std::fs::create_dir_all(older.parent().unwrap()).unwrap();
    std::fs::write(&older, r#"{"op":"from_later","session_id":"open"}"#).unwrap();
    queue_command(dir.path(), &set_outcome("open", "defeat")).unwrap();
    tick(&mut session(None, test_now()), &store, dir.path()).await;
    assert_eq!(outcome_of(&store, "open").await, "defeat");

    // The same file as a version that knows it reads it.
    let aside = older.with_extension("json.skipped");
    assert!(!older.exists() && aside.exists());
    let known = serde_json::to_vec(&set_outcome("open", "victory")).unwrap();
    std::fs::write(&aside, known).unwrap();
    assert!(stat_tracker::games::rows::queued_commands(dir.path()).is_empty());
    tick(&mut session(None, test_now()), &store, dir.path()).await;
    assert_eq!(outcome_of(&store, "open").await, "defeat");
}

#[test]
fn the_wait_doubles_up_to_five_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cmd.json");
    let now = test_now();
    assert!(!command_waits(&file, now));
    let waits: Vec<u64> = (0..9)
        .map(|_| note_command_failure(&file, now).as_secs())
        .collect();
    assert_eq!(waits, [3, 6, 12, 24, 48, 96, 192, 300, 300]);
    assert!(command_waits(&file, now + Duration::from_secs(299)));
    assert!(!command_waits(&file, now + Duration::from_secs(300)));
    forget_command_waits(dir.path());
}

/// A result whose write failed when it was read is stored at the close.
#[tokio::test]
async fn the_close_stores_a_result_the_store_does_not_have() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    for (sid, stored) in [("lost", "unknown"), ("kept", "defeat")] {
        store.insert_match(test_match(sid, stored)).await.unwrap();
        store
            .create_session(&storage::MatchSession {
                session_id: sid.into(),
                hero: "Ana".into(),
                map_name: "Busan".into(),
                role: "Support".into(),
                started_at: SurrealDatetime::from(Utc::now()),
                last_capture_at: SurrealDatetime::from(Utc::now()),
                capture_count: 1,
                final_outcome: stored.into(),
                outcome_source: Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE.into()),
            })
            .await
            .unwrap();
        let mut g = game(detect::MatchOutcome::Victory, Some(5), now);
        g.session_id = sid.into();
        g.set_outcome_source(Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE));
        let mut st = session(None, now);
        commit_retired_game(&mut st, &store, dir.path(), g, true, "test").await;
    }
    assert_eq!(outcome_of(&store, "lost").await, "victory");
    assert_eq!(
        outcome_of(&store, "kept").await,
        "defeat",
        "a stored result is not written over"
    );
}
