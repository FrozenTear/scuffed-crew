//! Tests of the `matches.jsonl` an older version left: nothing writes to it
//! any more, and a deleted game still leaves it.

use super::tests::{session_row, snap};
use super::*;
use crate::model::{BansPicksStatus, OUTCOME_SOURCE_END_TITLE};

fn log_line(session_id: &str) -> Vec<u8> {
    let mut line = serde_json::to_vec(&snap(session_id, 1)).unwrap();
    line.push(b'\n');
    line
}

/// One game, with steps that used to correct its lines in the log: result,
/// map, hero, edit, bans and picks, and an upload the site refuses.
async fn play_game(store: &LocalStore) {
    store
        .create_session(&session_row("g", "unknown"))
        .await
        .unwrap();
    let mut row = snap("g", 1);
    row.outcome = "unknown".into();
    store.insert_match(row.clone()).await.unwrap();
    store
        .set_session_outcome("g", "defeat", Some(OUTCOME_SOURCE_END_TITLE))
        .await
        .unwrap();
    store.set_session_map("g", "Ilios").await.unwrap();
    store.set_session_hero("g", "Ana", "Support").await.unwrap();
    let edit = MatchEdit {
        elims: Some(30),
        ..Default::default()
    };
    store.edit_match("g", &edit).await.unwrap();
    // This one takes the session's result and the member's edit.
    row.elims = 2;
    store.insert_match(row).await.unwrap();
    assert!(
        store
            .attach_bans_picks_status("g", &BansPicksStatus::ReaderOff)
            .await
            .unwrap()
    );
    assert!(store.attach_bans_picks("g", "{}").await.unwrap());
    let claims = SyncClaim::capture(&store.get_session_snapshots("g").await.unwrap());
    store
        .quarantine_upload(&claims, None, "refused")
        .await
        .unwrap();
    let rows = store.get_session_snapshots("g").await.unwrap();
    assert!(rows.iter().all(|m| m.upload_reject.is_some()));
    store.clear_upload_reject("g").await.unwrap();
}

/// P2: a correction used to read, parse and rewrite the whole file.
#[tokio::test]
async fn a_game_does_not_touch_an_old_capture_log() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("matches.jsonl");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    let before = [log_line("g"), log_line("other")].concat();
    std::fs::write(&log, &before).unwrap();
    play_game(&store).await;
    assert!(std::fs::read(&log).unwrap() == before, "the log changed");
}

/// The delete covers the old file, also with a damaged byte in the game's
/// own line or in another one. Everything else stays byte for byte.
#[tokio::test]
async fn a_delete_drops_the_game_from_a_damaged_old_capture_log() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("matches.jsonl");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store.insert_match(snap("gone", 1)).await.unwrap();

    let damaged = |session_id: &str| {
        let mut line = log_line(session_id);
        let at = line.windows(4).position(|w| w == b"Test").expect("hero");
        line[at] = 0xff;
        line
    };
    let cut = b"{\"hero\":\"Ana\",\"se\n".to_vec();
    let keep = [log_line("keep"), damaged("keep"), cut].concat();
    std::fs::write(
        &log,
        [log_line("gone"), keep.clone(), damaged("gone")].concat(),
    )
    .unwrap();

    store.delete_session("gone").await.unwrap();
    assert!(std::fs::read(&log).unwrap() == keep);
}
