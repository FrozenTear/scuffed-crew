//! Tests of `move_account_games`: only the old name's games move, and whole.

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
