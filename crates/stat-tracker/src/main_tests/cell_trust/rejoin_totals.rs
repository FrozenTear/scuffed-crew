//! Daemon tests: after a crash and a rejoin the scoreboard starts again from
//! zero, and the new reader's stored rows are the totals from before the
//! crash plus the board (Q11). A child of `cell_trust.rs`, kept apart so both
//! files stay under the size limit.

use super::*;
use stat_tracker::games::stat_reads;
use stat_tracker::unsure_rule::Verdict;

const BEFORE: [u32; 6] = [9, 4, 3, 5_000, 7_000, 900];

/// The game "o10" with [`BEFORE`] stored, then a tracker restart.
async fn crashed_game(ctx: &DaemonCtx) -> (SessionState, Instant) {
    let mut now = test_now();
    let mut st = o10_session(now);
    let tab = o10_tab(ctx, &mut st, &mut now, 0, all_sure(BEFORE), None).await;
    assert!(tab.recorded);
    (restart(ctx, now), now)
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
/// it was read.
#[tokio::test]
async fn the_next_game_does_not_get_the_totals_from_before_the_crash() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, mut now) = crashed_game(&ctx).await;
    for board in [[0; 6], [5, 3, 1, 1_200, 2_500, 100]] {
        o10_tab(&ctx, &mut st, &mut now, 60, all_sure(board), None).await;
    }
    // A result was seen, and the next Tab is on another map.
    let g = st.active_game.as_mut().unwrap();
    g.note_result(detect::MatchOutcome::Defeat, false);
    now += Duration::from_secs(300);
    let next = [1, 0, 0, 300, 200, 50];
    let mut capture = r9_frame(counters_from_cols(next), "Rialto");
    capture.analysis.map_from_banner = true;
    *INJECTED_CAPTURE.lock().unwrap() = Some(capture);
    let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
    let report = handle_capture(&ctx, req).await.unwrap();
    assert!(report.split, "another map after a result is the next game");
    assert_eq!(o10_rows(&ctx, &report.session_id).await, [next]);
}
