//! A queued account move waits while the running tracker still tags its
//! games with the old name.

use crate::main_tests::{session, test_match, test_now};
use crate::*;
use storage::{StoreCommand, queue_command, read_commands};

fn move_games(from: &str, to: &str) -> StoreCommand {
    StoreCommand::MoveAccountGames {
        from: from.into(),
        to: to.into(),
    }
}

async fn tick(store: &storage::LocalStore, dir: &std::path::Path, run: &RunNames) {
    let backoff = Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default()));
    let mut st = session(None, test_now());
    apply_queued_commands(&mut st, store, dir, &mut None, &backoff, None, run).await;
}

async fn accounts(store: &storage::LocalStore) -> Vec<Option<String>> {
    let rows = store.get_session_snapshots("open").await.unwrap();
    rows.into_iter().map(|row| row.account).collect()
}

/// A capture of the game in progress, as this run tags it.
async fn capture(store: &storage::LocalStore, account: &str) {
    let mut row = test_match("open", "unknown");
    row.account = Some(account.into());
    store.insert_match(row).await.unwrap();
}

fn run(names: &[&str]) -> RunNames {
    RunNames {
        names: names.iter().map(|name| name.to_string()).collect(),
        read_at: Utc::now(),
    }
}

#[tokio::test]
async fn a_move_from_a_name_this_run_still_uses_waits_for_the_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let old_run = run(&["PlayerOne", "PlayerOld"]);
    capture(&store, "PlayerOld").await;
    queue_command(dir.path(), &move_games("playerold", "PlayerNew")).unwrap();
    // This run does not use PlayerNew, but the move must not overtake the
    // one before it.
    queue_command(dir.path(), &move_games("PlayerNew", "PlayerOne")).unwrap();

    tick(&store, dir.path(), &old_run).await;
    assert_eq!(read_commands(dir.path()).len(), 2);
    capture(&store, "PlayerOld").await;
    tick(&store, dir.path(), &old_run).await;
    let old = Some("PlayerOld".to_string());
    assert_eq!(accounts(&store).await, [old.clone(), old]);

    // The restart applies both in order, also when the old name was saved
    // again in between.
    tick(&store, dir.path(), &run(&["PlayerOne", "PlayerOld"])).await;
    assert!(read_commands(dir.path()).is_empty());
    let one = Some("PlayerOne".to_string());
    assert_eq!(accounts(&store).await, [one.clone(), one]);
}

#[tokio::test]
async fn a_move_from_a_name_this_run_does_not_use_is_applied_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    capture(&store, "PlayerOld").await;
    let new_run = run(&["PlayerOne", "PlayerNew"]);
    queue_command(dir.path(), &move_games("PlayerOld", "PlayerNew")).unwrap();
    tick(&store, dir.path(), &new_run).await;
    assert!(read_commands(dir.path()).is_empty());
    assert_eq!(accounts(&store).await, [Some("PlayerNew".to_string())]);
}
