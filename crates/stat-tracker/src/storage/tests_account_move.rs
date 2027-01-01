//! Tests of `move_account_games` (only the old name's games move, and whole)
//! and `set_game_account` (the member's choice wins over every read).

use super::tests::{mark_current, snap};
use super::*;

/// Synced captures, oldest first: `old` has an untagged newest one, `mixed`
/// names two accounts, `""` is an imported game.
async fn tagged_store() -> (tempfile::TempDir, LocalStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    let base = chrono::Utc::now();
    for (i, (session_id, account)) in [
        ("old", Some("PlayerOld")),
        ("old", None),
        ("main", Some("PlayerOne")),
        ("mixed", Some("PlayerOld")),
        ("mixed", Some("PlayerOne")),
        ("untagged", None),
        ("", None),
    ]
    .into_iter()
    .enumerate()
    {
        let mut m = snap(session_id, i as u32);
        m.hero = "Ana".into();
        m.map_name = "Ilios".into();
        m.played_at = (base + chrono::Duration::seconds(i as i64)).into();
        m.account = account.map(str::to_string);
        append_match_log(dir.path(), &m);
        store.insert_match(m).await.unwrap();
    }
    mark_current(&store).await;
    (dir, store)
}

fn move_old() -> StoreCommand {
    StoreCommand::MoveAccountGames {
        from: "playerold".into(),
        to: "PlayerNew".into(),
    }
}

#[tokio::test]
async fn only_the_old_names_games_move_and_upload_again() {
    let (dir, store) = tagged_store().await;
    let in_flight = SyncClaim::capture(&store.get_all_matches().await.unwrap());
    store.apply_command(&move_old()).await.unwrap();
    // An upload that read the games before the move sent the old name, so
    // its end must not count as theirs.
    store.mark_synced(&in_flight).await.unwrap();
    for row in store.get_all_matches().await.unwrap() {
        let moved = row.session_id == "old";
        // The untagged newest capture is queued too: an older one alone
        // would upload older stats.
        assert_eq!(row.synced, !moved, "{}", row.session_id);
        assert_eq!(
            row.account.as_deref() == Some("PlayerNew"),
            moved,
            "{}",
            row.session_id
        );
    }
    let log = read_match_log(dir.path());
    assert_eq!(log.len(), 7);
    for row in log {
        assert_eq!(
            row.account.as_deref() == Some("PlayerNew"),
            row.session_id == "old"
        );
    }
}

#[tokio::test]
async fn a_move_to_no_name_is_refused_and_one_with_no_games_changes_nothing() {
    let (_dir, store) = tagged_store().await;
    let err = store
        .move_account_games("PlayerOld", " #1234")
        .await
        .unwrap_err();
    assert!(err.downcast_ref::<Refused>().is_some(), "{err}");
    store
        .move_account_games("Nobody", "PlayerNew")
        .await
        .unwrap();
    assert!(
        store
            .get_all_matches()
            .await
            .unwrap()
            .iter()
            .all(|m| m.synced)
    );
}

#[test]
fn the_command_keeps_names_out_of_the_log_and_its_file_format() {
    assert_eq!(move_old().for_log(), "MoveAccountGames");
    let json = serde_json::to_string(&move_old()).unwrap();
    assert_eq!(
        json,
        r#"{"op":"move_account_games","from":"playerold","to":"PlayerNew"}"#
    );
}

fn set_account(session_id: &str, account: Option<&str>) -> StoreCommand {
    StoreCommand::SetGameAccount {
        session_id: session_id.into(),
        account: account.map(str::to_string),
    }
}

async fn resolved(store: &LocalStore, session_id: &str) -> Option<String> {
    resolve_upload_account(&store.get_session_snapshots(session_id).await.unwrap())
}

#[tokio::test]
async fn a_set_account_changes_one_game_and_wins_over_a_later_read() {
    let (dir, store) = tagged_store().await;
    store
        .apply_command(&set_account("mixed", Some("PlayerNew")))
        .await
        .unwrap();
    for row in store.get_all_matches().await.unwrap() {
        let set = row.session_id == "mixed";
        assert_eq!(row.synced, !set, "{}", row.session_id);
        assert_eq!(row.account_tag().set_by_member, set, "{}", row.session_id);
        assert!(!row.is_edited(), "the account is no stat correction");
    }
    for row in read_match_log(dir.path()) {
        assert_eq!(row.account_tag().set_by_member, row.session_id == "mixed");
    }

    // The next Tab of the same game reads the other account.
    let mut later = snap("mixed", 30);
    later.played_at = (chrono::Utc::now() + chrono::Duration::minutes(5)).into();
    later.account = Some("PlayerOne".into());
    store.insert_match(later).await.unwrap();
    assert_eq!(
        resolved(&store, "mixed").await.as_deref(),
        Some("PlayerNew")
    );
    let mut newest_first = store.get_session_snapshots("mixed").await.unwrap();
    newest_first.reverse();
    let games = latest_per_game(newest_first);
    assert_eq!(games[0].account.as_deref(), Some("PlayerNew"));

    // A second choice replaces the first, on that row too.
    store
        .apply_command(&set_account("mixed", None))
        .await
        .unwrap();
    assert_eq!(resolved(&store, "mixed").await, None);
    let rows = store.get_session_snapshots("mixed").await.unwrap();
    assert!(rows.iter().all(|m| m.edited_fields == ["account"]));
}

/// A game set to no account stays there when the name it was read under
/// moves, and one set to the old name moves with it.
#[tokio::test]
async fn a_move_goes_by_the_members_choice() {
    let (_dir, store) = tagged_store().await;
    for cmd in [
        set_account("old", None),
        set_account("main", Some("PlayerOld")),
    ] {
        store.apply_command(&cmd).await.unwrap();
    }
    let mut later = snap("old", 30);
    later.account = Some("PlayerOld".into());
    store.insert_match(later).await.unwrap();
    store.apply_command(&move_old()).await.unwrap();
    assert_eq!(resolved(&store, "old").await, None);
    assert_eq!(resolved(&store, "main").await.as_deref(), Some("PlayerNew"));
}

#[tokio::test]
async fn a_set_account_needs_a_game_and_a_name() {
    let (_dir, store) = tagged_store().await;
    for (session_id, account) in [("", None), ("main", Some(" #1234"))] {
        let err = store
            .set_game_account(session_id, account)
            .await
            .unwrap_err();
        assert!(err.downcast_ref::<Refused>().is_some(), "{err}");
    }
    let rows = store.get_all_matches().await.unwrap();
    assert!(rows.iter().all(|m| m.synced && m.edited_fields.is_empty()));
}

#[test]
fn a_set_account_keeps_the_name_out_of_the_log() {
    let cmd = set_account("main", Some("PlayerNew"));
    assert_eq!(cmd.for_log(), r#"SetGameAccount { session_id: "main" }"#);
    assert_eq!(cmd.session_id(), Some("main"));
    assert_eq!(
        serde_json::to_string(&cmd).unwrap(),
        r#"{"op":"set_game_account","session_id":"main","account":"PlayerNew"}"#
    );
}
