//! Daemon tests: a game that closes, or whose skeleton goes stale, with no
//! stored row keeps the board it holds: its best guess, or the board it took
//! over from the game before. See `mod.rs`.

use super::*;

const BOARD: [u32; 6] = [30, 12, 9, 14000, 5000, 900];
const FRESH: [u32; 6] = [1, 0, 0, 300, 150, 0];

fn guess_row() -> storage::PersonalMatch {
    let mut row = test_match("only-a-guess", "unknown");
    row.map_name = "Busan".into();
    row.elims = 21;
    row.suspect_fields = vec!["h".into()];
    row
}

/// A game on disk with a best guess and no stored row, last seen a day ago.
/// It also holds the next game's first board (4 elims).
fn day_old_guess(outcome: detect::MatchOutcome) -> PersistedGame {
    let mut p = restart_skeletons::persisted_with_hold(
        "only-a-guess",
        outcome,
        Some("Busan"),
        false,
        4,
        Utc::now() - chrono::Duration::hours(24),
    );
    p.best_guess = Some(guess_row());
    p
}

async fn rows_after_stale_start(p: PersistedGame) -> Vec<storage::PersonalMatch> {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let st = restart_skeletons::begin_from_persisted(dir.path(), &store, p).await;
    assert!(st.active_game.is_none(), "a day-old game is not resumed");
    assert!(!active_game_path(dir.path()).exists());
    store.get_all_matches().await.unwrap()
}

#[tokio::test]
async fn a_stale_restart_stores_the_best_guess() {
    let mut p = day_old_guess(detect::MatchOutcome::Unknown);
    p.deferred = None;
    let started = SurrealDatetime::from(Utc::now() - chrono::Duration::hours(25));
    p.match_times.started_at = Some(started);
    let times = p.match_times.clone();
    let rows = rows_after_stale_start(p).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].session_id, "only-a-guess");
    assert_eq!((rows[0].elims, rows[0].outcome.as_str()), (21, "unknown"));
    assert_eq!(rows[0].suspect_fields, vec!["h".to_string()], "flagged");
    assert_eq!(rows[0].match_times, Some(times));
}

/// The guess takes the result of a finished game, and the next game's board
/// is still kept on a game of its own.
#[tokio::test]
async fn a_stale_best_guess_keeps_its_result_and_a_held_board_its_game() {
    let mut p = day_old_guess(detect::MatchOutcome::Defeat);
    p.outcome_source = Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE.into());
    let rows = rows_after_stale_start(p).await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    let guess = rows.iter().find(|r| r.elims == 21).expect("the guess");
    assert_eq!(guess.session_id, "only-a-guess");
    assert_eq!(guess.outcome, "defeat");
    let held = rows.iter().find(|r| r.elims == 4).expect("the held board");
    assert_ne!(held.session_id, "only-a-guess");
}

/// A game with a stored row has no use for an old guess.
#[tokio::test]
async fn a_stale_game_with_a_stored_row_stores_no_guess() {
    let mut p = day_old_guess(detect::MatchOutcome::Unknown);
    p.deferred = None;
    p.session_created = true;
    assert!(rows_after_stale_start(p).await.is_empty());
}

/// The map came after the guess, from an end screen: with no stored row it
/// is only on the game, and the guess takes it. On a close and on a stale
/// restart.
#[tokio::test]
async fn a_best_guess_takes_the_map_the_game_read_later() {
    let mut blank = guess_row();
    blank.map_name = String::new();

    let mut p = day_old_guess(detect::MatchOutcome::Unknown);
    p.deferred = None;
    p.best_guess = Some(blank.clone());
    let restarted = rows_after_stale_start(p).await;

    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_created = false;
    g.best_guess = Some(blank);
    let mut st = session(Some(g), now);
    let end_screen = boundary::PollDecision::Update(boundary::UpdateCurrent {
        record_outcome: Some(detect::MatchOutcome::Victory),
        adopt_map: Some("Busan".into()),
        result: None,
        arm_pending: false,
        arm_reset: false,
        clear_awaiting: false,
    });
    apply_poll_decision(&mut st, &store, dir.path(), end_screen, now, true, None).await;
    apply_poll_decision(&mut st, &store, dir.path(), map_vote(), now, true, None).await;
    let closed = store.get_all_matches().await.unwrap();

    for rows in [restarted, closed] {
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].elims, 21);
        assert_eq!(rows[0].map_name, "Busan");
        assert_eq!(rows[0].game_mode, "Control");
    }
}

/// A decided game whose only board was taken over from the game before.
fn game_with_only_an_imported_board(now: Instant) -> SessionState {
    let mut g = game(detect::MatchOutcome::Victory, Some(600), now);
    g.session_id = "b".into();
    g.map = Some("Busan".into());
    g.session_created = false;
    g.last_activity = now - Duration::from_secs(600);
    g.set_outcome_source(Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE));
    g.import_hold(Some((
        counters_from_cols(FRESH),
        Some("Ana".into()),
        Some(Utc::now() - chrono::Duration::minutes(12)),
        Some("cv-test".into()),
    )));
    session(Some(g), now)
}

fn map_vote() -> boundary::PollDecision {
    boundary::PollDecision::Open(boundary::OpenNew {
        reason: boundary::CloseReason::MapVote,
        seal_outcome: None,
        new_outcome: detect::MatchOutcome::Unknown,
        new_map: None,
        candidates: Vec::new(),
        new_result: None,
    })
}

#[tokio::test]
async fn every_close_stores_an_imported_board_on_its_own_game() {
    for close in ["map vote", "tab", "quiet", "shutdown"] {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let now = test_now();
        let mut st = game_with_only_an_imported_board(now);
        match close {
            "map vote" => {
                apply_poll_decision(&mut st, &store, dir.path(), map_vote(), now, true, None).await;
            }
            "tab" => assert!(open_fresh_if_tab_starts_one(&mut st, &store, dir.path(), now).await),
            "quiet" => {
                let after = Duration::from_secs(300);
                let sync = || std::future::ready(());
                assert!(
                    close_quiet_session_and_sync(&mut st, &store, dir.path(), now, after, sync)
                        .await
                );
            }
            _ => close_session_on_shutdown(&mut st, &store, dir.path()).await,
        }
        let rows = store.get_all_matches().await.unwrap();
        assert_eq!(rows.len(), 1, "{close}: {rows:?}");
        assert_eq!(rows[0].session_id, "b", "{close}");
        assert_eq!(o10_stats(&rows[0]), FRESH, "{close}");
        assert_eq!(rows[0].outcome, "victory", "{close}");
        assert_eq!(rows[0].map_name, "Busan", "{close}");
        assert_eq!(rows[0].recognizer, "cv-test", "{close}");
        let next = st.active_game.as_ref();
        assert!(
            next.is_none_or(|g| g.session_id != "b" && g.deferred.is_none()),
            "{close}: the next game takes nothing over"
        );
        assert!(
            !dir.path().join("debug/unrecorded_games.jsonl").exists(),
            "{close}: a stored game is not an unrecorded one"
        );
    }
}

/// A Tab on another map closes a game whose result was read once. The board
/// that game took over is stored on it, never on the game the Tab opens.
#[tokio::test]
async fn a_split_keeps_an_imported_board_on_the_game_it_closes() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let now = test_now();
    let mut st = o10_session(now);
    let g = st.active_game.as_mut().unwrap();
    g.import_hold(Some((counters_from_cols(FRESH), None, None, None)));
    g.note_result(detect::MatchOutcome::Victory, false);

    let next = [6, 3, 4, 2000, 900, 100];
    let mut analysis = o8_analysis(None, Some("ana"));
    analysis.map_from_panel = Some("Nepal".into());
    analysis.map_panel_raw = Some("NEPAL".into());
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
        analysis,
        board: Some(o10_board(all_sure(next))),
    });
    let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
    let report = handle_capture(&ctx, req).await.unwrap();
    assert!(report.split && report.recorded, "another map is a new game");
    apply_capture_report(&mut st, &ctx.store, dir.path(), "o10", Ok(report), now).await;

    let opened = st.active_game.as_ref().unwrap().session_id.clone();
    assert_eq!(o10_rows(&ctx, &opened).await, vec![next]);
    let closed = ctx.store.get_session_snapshots("o10").await.unwrap();
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(o10_stats(&closed[0]), FRESH);
    assert_eq!(closed[0].outcome, "victory");
}

/// The whole way of a held board under each reader: held on the finished
/// game, kept over a restart, handed to the next game, and stored when that
/// one closes with no Tab. It names the reader that read it.
#[tokio::test]
async fn a_held_board_is_stored_with_the_reader_that_read_it() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for new_reader in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), new_reader).await;
        let t0 = test_now();
        let mut st = o10_session(t0);
        for (secs, cells, held) in [(0, BOARD, false), (60, FRESH, true)] {
            let now = t0 + Duration::from_secs(secs);
            let mut analysis = o8_analysis(None, Some("ana"));
            for row in &mut analysis.rows {
                for (cell, value) in row.stats.iter_mut().zip(cells) {
                    cell.value = value.to_string();
                }
            }
            *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
                analysis,
                board: new_reader.then(|| o10_board(all_sure(cells))),
            });
            let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
            let report = handle_capture(&ctx, req).await.unwrap();
            assert_eq!((report.recorded, report.armed_reset), (!held, held));
            apply_capture_report(&mut st, &ctx.store, dir.path(), "o10", Ok(report), now).await;
        }
        st.active_game = recover_active_game(dir.path());
        for _ in 0..2 {
            let now = Instant::now();
            apply_poll_decision(&mut st, &ctx.store, dir.path(), map_vote(), now, true, None).await;
        }
        let rows = ctx.store.get_all_matches().await.unwrap();
        assert_eq!(rows.len(), 2, "{rows:?}");
        let stored = rows.iter().find(|r| r.session_id == "o10").unwrap();
        let held = rows.iter().find(|r| r.session_id != "o10").unwrap();
        assert_eq!(o10_stats(held), FRESH);
        assert_eq!(held.recognizer, stored.recognizer);
        let ocr_v1 = held.recognizer == scuffed_types::RECOGNIZER_OCR_V1;
        assert_eq!(ocr_v1, !new_reader, "{}", held.recognizer);
    }
}
