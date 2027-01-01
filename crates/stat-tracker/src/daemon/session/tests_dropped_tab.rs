//! Tests for the board of a Tab whose report is dropped because another
//! game opened while it was read (Q40).

use crate::{main_tests::*, *};

fn opened(id: &str, outcome: detect::MatchOutcome, now: Instant) -> ActiveGame {
    ActiveGame::open_at(id.into(), outcome, Vec::new(), now)
}

async fn store_row(store: &storage::LocalStore, session_id: &str) -> CaptureReport {
    store
        .insert_match(test_match(session_id, "unknown"))
        .await
        .unwrap();
    let mut report = rejected_report(session_id);
    report.recorded = true;
    report
}

async fn stored(store: &storage::LocalStore) -> Vec<String> {
    let rows = store.get_all_matches().await.unwrap();
    rows.into_iter().map(|row| row.session_id).collect()
}

/// A Tab with no game open, and `opens` in its place before the report
/// lands. Returns whether the report counted and the sessions stored.
async fn tab_with_a_game_opening(opens: detect::MatchOutcome) -> (bool, Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut st = session(None, now);
    let req =
        tab_capture_request(&mut st, &store, dir.path(), now, || std::future::ready(())).await;
    let fresh = req.session_id;
    let result = Ok(store_row(&store, &fresh).await);
    st.active_game = Some(opened("next", opens, now));
    let sid = settle_tab_probe(
        &mut st,
        &store,
        dir.path(),
        fresh.clone(),
        &result,
        now,
        || std::future::ready(()),
    )
    .await;
    let counted = apply_capture_report(&mut st, &store, dir.path(), &sid, result, now).await;
    let open = st.active_game.expect("the game that opened stays");
    assert_eq!(open.session_id, "next");
    (counted, stored(&store).await, fresh)
}

#[tokio::test]
async fn a_dropped_tab_leaves_no_extra_game() {
    let (counted, rows, _) = tab_with_a_game_opening(detect::MatchOutcome::Unknown).await;
    assert_eq!(rows, Vec::<String>::new());
    assert!(!counted, "nothing is stored to add the bans to");
}

/// An end screen opened the other game, so this board can be the only one
/// of that match.
#[tokio::test]
async fn a_board_read_while_an_end_screen_opened_its_game_stays() {
    let (counted, rows, fresh) = tab_with_a_game_opening(detect::MatchOutcome::Defeat).await;
    assert_eq!(rows, vec![fresh]);
    assert!(counted);
}

/// The same for a board that split the old game: its new session goes, the
/// old game's rows stay.
#[tokio::test]
async fn a_dropped_split_leaves_no_extra_game() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    store_row(&store, "old").await;
    let mut report = store_row(&store, "split").await;
    report.split = true;
    let next = opened("next", detect::MatchOutcome::Unknown, now);
    let mut st = session(Some(next), now);
    assert!(!apply_capture_report(&mut st, &store, dir.path(), "old", Ok(report), now).await);
    assert_eq!(stored(&store).await, vec!["old".to_string()]);
    assert_eq!(st.active_game.unwrap().session_id, "next");
}
