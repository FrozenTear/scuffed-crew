//! Daemon tests: after a crash and a rejoin the scoreboard starts again from
//! zero, and the stored rows are the totals from before the crash plus the
//! board (Q11). The next game gets none of them. A child of `cell_trust.rs`, kept apart so both
//! files stay under the size limit.

use super::*;
use stat_tracker::games::stat_reads;
use stat_tracker::unsure_rule::Verdict;

const BEFORE: [u32; 6] = [9, 4, 3, 5_000, 7_000, 900];

/// The game "o10" with [`BEFORE`] stored, then a tracker restart.
async fn crashed_game(ctx: &DaemonCtx) -> (SessionState, Instant) {
    crashed_game_at(ctx, BEFORE).await
}

/// [`crashed_game`] with `before` stored.
async fn crashed_game_at(ctx: &DaemonCtx, before: [u32; 6]) -> (SessionState, Instant) {
    let now = test_now();
    let mut st = o10_session(now);
    look(ctx, &mut st, now, before).await;
    assert_eq!(o10_rows(ctx, "o10").await, [before]);
    (restart(ctx, now), now)
}

/// `board` on `map`, sure for both readers.
fn frame(board: [u32; 6], map: &str) -> InjectedCapture {
    let mut frame = r9_frame(counters_from_cols(board), map);
    for row in &mut frame.analysis.rows {
        for (stat, value) in row.stats.iter_mut().zip(board) {
            stat.value = value.to_string();
        }
    }
    frame
}

/// One Tab on Busan at `press`, with the daemon's own session choice.
async fn look(ctx: &DaemonCtx, st: &mut SessionState, press: Instant, board: [u32; 6]) {
    let synced = std::cell::Cell::new(0);
    r9_tab(st, ctx, press, Ok(frame(board, "Busan")), &synced).await;
}

/// The open game as a restarted tracker loads it from disk.
fn restart(ctx: &DaemonCtx, now: Instant) -> SessionState {
    let mut st = session(recover_active_game(&ctx.data_dir), now);
    mark_restart_recovered(&mut st, now);
    st
}

fn accepted(st: &SessionState) -> [u32; 6] {
    gate_cols(st.active_game.as_ref().unwrap().gate.unwrap().accepted)
}

#[tokio::test]
async fn boards_after_a_rejoin_are_stored_on_top_of_the_totals_from_before() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, mut now) = crashed_game(&ctx).await;
    for (n, (board, total)) in [
        ([0; 6], BEFORE),
        ([2, 1, 0, 300, 900, 0], [11, 5, 3, 5_300, 7_900, 900]),
        (
            [5, 3, 1, 1_200, 2_500, 100],
            [14, 7, 4, 6_200, 9_500, 1_000],
        ),
        (
            [7, 3, 1, 2_000, 3_000, 100],
            [16, 7, 4, 7_000, 10_000, 1_000],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if n == 3 {
            // A second restart keeps the part from before, and adds it once.
            st = restart(&ctx, now);
        }
        let tab = o10_tab(&ctx, &mut st, &mut now, 60, all_sure(board), None).await;
        assert!(tab.recorded && !tab.split, "{board:?}: {tab:?}");
        assert_eq!(accepted(&st), total, "{board:?}");
        let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
        let row = rows.last().unwrap();
        assert_eq!(o10_stats(row), total, "{board:?}");
        assert!(row.suspect_fields.is_empty(), "{:?}", row.suspect_fields);
    }
    // The app's Unsure rule sees the totals too, not a drop to zero.
    for stat in stat_reads::load(dir.path()).confirm("o10", true) {
        assert_eq!(stat.unwrap().verdict, Verdict::Confirmed, "{stat:?}");
    }
}

/// A cell the reader is not sure of is stored flagged, on top of the totals
/// from before the crash as well. A cell with no number keeps the last total.
#[tokio::test]
async fn an_unsure_cell_after_a_rejoin_counts_from_the_totals_before() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, mut now) = crashed_game(&ctx).await;
    o10_tab(&ctx, &mut st, &mut now, 60, all_sure([0; 6]), None).await;
    let mut cells = all_sure([2, 1, 0, 300, 900, 0]);
    cells[4] = Some((900, true));
    cells[5] = None;
    o10_tab(&ctx, &mut st, &mut now, 60, cells, None).await;
    let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let row = rows.last().unwrap();
    assert_eq!(o10_stats(row), [11, 5, 3, 5_300, 7_900, 900]);
    assert_eq!(row.suspect_fields, ["h", "mit"]);
    assert_eq!(accepted(&st), [11, 5, 3, 5_300, 7_000, 900]);
}

/// The next game's board, split off a game a rejoin continued, is stored as
/// it was read, with both readers.
#[tokio::test]
async fn the_next_game_does_not_get_the_totals_from_before_the_crash() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for new_reader in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), new_reader).await;
        let (mut st, mut now) = crashed_game(&ctx).await;
        for board in [[0; 6], [5, 3, 1, 1_200, 2_500, 100]] {
            now += Duration::from_secs(60);
            look(&ctx, &mut st, now, board).await;
        }
        // A result was seen, and the next Tab is on another map.
        let g = st.active_game.as_mut().unwrap();
        g.note_result(detect::MatchOutcome::Defeat, false);
        now += Duration::from_secs(300);
        let next = [1, 0, 0, 300, 200, 50];
        let mut capture = frame(next, "Rialto");
        capture.analysis.map_from_banner = true;
        *INJECTED_CAPTURE.lock().unwrap() = Some(capture);
        let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
        let report = handle_capture(&ctx, req).await.unwrap();
        assert!(report.split, "another map after a result is the next game");
        let rows = o10_rows(&ctx, &report.session_id).await;
        assert_eq!(rows, [next], "reader {new_reader}");
    }
}

/// The boards of a game that crashed early and went on to its end.
const EARLY: [u32; 6] = [2, 1, 1, 500, 700, 100];
const AFTER_REJOIN: [[u32; 6]; 4] = [
    [0; 6],
    [6, 2, 2, 2_500, 3_000, 300],
    [13, 5, 4, 5_500, 6_000, 600],
    [20, 8, 7, 8_000, 9_000, 900],
];
const EARLY_TOTAL: [u32; 6] = [22, 9, 8, 8_500, 9_700, 1_000];

/// The game "o10" after [`AFTER_REJOIN`], with [`EARLY_TOTAL`] stored last.
async fn rejoined_game(ctx: &DaemonCtx) -> (SessionState, Instant) {
    let (mut st, mut now) = crashed_game_at(ctx, EARLY).await;
    for board in AFTER_REJOIN {
        now += Duration::from_secs(120);
        look(ctx, &mut st, now, board).await;
    }
    let rows = o10_rows(ctx, "o10").await;
    assert_eq!(rows.len(), 5);
    assert_eq!(rows.last(), Some(&EARLY_TOTAL));
    (st, now)
}

/// The end was missed. The next game's first board is held, and goes onto
/// that game as it was read: as its first row, and as the number for a cell
/// its second board has none for.
#[tokio::test]
async fn a_held_board_of_the_next_game_has_no_totals_from_before_the_crash() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, mut now) = rejoined_game(&ctx).await;
    let first = [1, 0, 0, 300, 400, 0];
    let tab = o10_tab(&ctx, &mut st, &mut now, 60, all_sure(first), None).await;
    assert!(tab.deferred, "{tab:?}");
    let mut second = all_sure([2, 1, 0, 900, 0, 100]);
    second[4] = None;
    let tab = o10_tab(&ctx, &mut st, &mut now, 60, second, None).await;
    assert!(tab.split && tab.recorded, "{tab:?}");
    let third = [3, 1, 1, 1_500, 700, 100];
    o10_tab(&ctx, &mut st, &mut now, 60, all_sure(third), None).await;
    assert_eq!(
        o10_rows(&ctx, &tab.session_id).await,
        [first, [2, 1, 0, 900, 400, 100], third]
    );
    assert_eq!(o10_rows(&ctx, "o10").await.last(), Some(&EARLY_TOTAL));
}

/// The end scoreboard opened again, twice, after the time a finished game
/// stays open is the rejoined game's own board, not a second game.
#[tokio::test]
async fn a_late_tab_on_a_rejoined_games_last_board_is_no_new_game() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for new_reader in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), new_reader).await;
        let (mut st, mut now) = rejoined_game(&ctx).await;
        let g = st.active_game.as_mut().unwrap();
        g.record_outcome_at(detect::MatchOutcome::Victory, now);
        for gap in [180, 40] {
            now += Duration::from_secs(gap);
            look(&ctx, &mut st, now, AFTER_REJOIN[3]).await;
            let sessions = ctx.store.recent_sessions(5).await.unwrap();
            let ids: Vec<_> = sessions.iter().map(|s| s.session_id.as_str()).collect();
            assert_eq!(ids, ["o10"], "reader {new_reader}, {gap} s later");
        }
        // The next game's own board is stored.
        now += Duration::from_secs(300);
        let next = [1, 0, 0, 1_300, 200, 50];
        look(&ctx, &mut st, now, next).await;
        let id = st.active_game.as_ref().unwrap().session_id.clone();
        assert_ne!(id, "o10");
        assert_eq!(o10_rows(&ctx, &id).await, [next], "reader {new_reader}");
        assert_eq!(o10_rows(&ctx, "o10").await.len(), 5);
    }
}
