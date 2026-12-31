//! Daemon tests: a member corrects a stat while the game is open. The gate
//! compares later Tabs with the member's number, through the real command
//! tick, Tab request, gate, store write and report. A child of
//! `cell_trust.rs`, kept apart so both files stay under the size limit.

use super::*;
use boundary::FinishedGameTab;
use storage::{MatchEdit, PersonalMatch, StoreCommand};

/// The member saves `edit` for `sid` in the app, and the daemon applies it.
async fn save(ctx: &DaemonCtx, st: &mut SessionState, sid: &str, edit: MatchEdit) {
    let cmd = StoreCommand::EditMatch {
        session_id: sid.into(),
        edit,
    };
    storage::queue_command(&ctx.data_dir, &cmd).unwrap();
    let backoff = Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default()));
    apply_queued_commands(st, &ctx.store, &ctx.data_dir, &mut None, &backoff, None).await;
    assert!(storage::read_commands(&ctx.data_dir).is_empty());
}

fn damage(value: u32) -> MatchEdit {
    MatchEdit {
        damage: Some(value),
        ..MatchEdit::default()
    }
}

/// The stats the app shows for the newest row of `sid`, and that row.
async fn newest(ctx: &DaemonCtx, sid: &str) -> ([u32; 6], PersonalMatch) {
    let mut rows = ctx.store.get_session_snapshots(sid).await.unwrap();
    let row = rows.pop().unwrap();
    let shown = [
        row.display_elims(),
        row.display_assists(),
        row.display_deaths(),
        row.display_damage(),
        row.display_healing(),
        row.display_mitigation(),
    ];
    (shown, row)
}

fn accepted(st: &SessionState) -> [u32; 6] {
    gate_cols(st.active_game.as_ref().unwrap().gate.unwrap().accepted)
}

/// A game open as "o10" with one stored Tab, `first`.
async fn open_game(ctx: &DaemonCtx, first: [u32; 6]) -> (SessionState, Instant) {
    let mut now = test_now();
    let mut st = o10_session(now);
    let tab = o10_tab(ctx, &mut st, &mut now, 0, all_sure(first), None).await;
    assert!(tab.recorded);
    (st, now)
}

/// The last Tab of a finished game had a misread, too high or too low, and
/// the member corrected it. The finished board shown again is the same game,
/// whether that Tab reads the cell right or misreads it again.
#[tokio::test]
async fn a_finished_board_shown_again_after_an_edit_is_the_same_game() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let last = r9_counters(9, 8, 4200);
    let elims = |value: u32| MatchEdit {
        elims: Some(value),
        ..MatchEdit::default()
    };
    for (edit, right) in [
        (
            damage(1_800),
            Counters {
                damage: 1_800,
                ..last
            },
        ),
        (
            damage(42_000),
            Counters {
                damage: 42_000,
                ..last
            },
        ),
        (elims(5), Counters { elims: 5, ..last }),
        (elims(29), Counters { elims: 29, ..last }),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let synced = std::cell::Cell::new(0);
        let (mut st, t0) = r9_finished_game(&ctx, detect::MatchOutcome::Victory, &synced).await;
        save(&ctx, &mut st, "live", edit).await;
        for (at, board) in [(150, last), (160, right), (170, last)] {
            let press = t0 + Duration::from_secs(at);
            let frame = Ok(r9_frame(board, "Busan"));
            let verdict = r9_tab(&mut st, &ctx, press, frame, &synced).await;
            assert_eq!(verdict, Some(FinishedGameTab::SameBoard), "{board:?}");
        }
        assert_eq!(st.active_game.as_ref().unwrap().session_id, "live");
        assert_eq!(ctx.store.get_all_sessions().await.unwrap().len(), 1);
        assert_eq!(newest(&ctx, "live").await.0, gate_cols(right));
        // The next game on that map still opens one of its own.
        let press = t0 + Duration::from_secs(185);
        let next = Ok(r9_frame(r9_counters(1, 0, 300), "Busan"));
        let verdict = r9_tab(&mut st, &ctx, press, next, &synced).await;
        assert_eq!(verdict, Some(FinishedGameTab::NewGame));
    }
}

/// Damage 5600 read as 56000 or 560, corrected, then a Tab every 20 s: the
/// next sure higher read wins, and so do the ones after it.
#[tokio::test]
async fn the_next_sure_higher_read_replaces_an_edit() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for misread in [56_000, 560] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let (mut st, mut now) = open_game(&ctx, [9, 3, 4, misread, 0, 900]).await;
        save(&ctx, &mut st, "o10", damage(5_600)).await;
        assert_eq!(accepted(&st), [9, 3, 4, 5_600, 0, 900]);
        for board in [
            [9, 3, 4, 5_600, 0, 900],
            [10, 4, 4, 6_100, 0, 1_200],
            [12, 5, 5, 8_000, 0, 1_900],
        ] {
            let tab = o10_tab(&ctx, &mut st, &mut now, 20, all_sure(board), None).await;
            assert!(
                tab.recorded && !tab.split && tab.refresh_baseline,
                "{tab:?}"
            );
            let (shown, row) = newest(&ctx, "o10").await;
            assert_eq!(shown, board, "misread {misread}");
            assert_eq!(row.suspect_fields, Vec::<String>::new());
            assert_eq!(row.is_edited(), board[3] == 5_600);
        }
    }
}

/// The misread the member fixed comes again, sure or not, over many Tabs. It
/// never replaces the member's number, and the next right read still wins.
#[tokio::test]
async fn the_same_misread_again_never_replaces_an_edit() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let elims = MatchEdit {
        elims: Some(23),
        ..MatchEdit::default()
    };
    for (first, edit, fixed, next) in [
        (
            [9, 3, 4, 56_000, 0, 900],
            damage(5_600),
            [9, 3, 4, 5_600, 0, 900],
            [14, 7, 5, 6_100, 0, 9_000],
        ),
        (
            [9, 3, 4, 560, 0, 900],
            damage(5_600),
            [9, 3, 4, 5_600, 0, 900],
            [14, 7, 5, 6_100, 0, 9_000],
        ),
        // A misread that is a normal rise from the member's number.
        (
            [28, 3, 4, 9_000, 0, 900],
            elims,
            [23, 3, 4, 9_000, 0, 900],
            [24, 7, 5, 9_900, 0, 9_000],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let (mut st, mut now) = open_game(&ctx, first).await;
        save(&ctx, &mut st, "o10", edit).await;
        let col = (0..6).find(|&col| first[col] != fixed[col]).unwrap();
        // 25 minutes, with the rest of the board moving on.
        for step in 1..=10 {
            let mut board = first;
            board[1] += step / 3;
            board[5] += 700 * step;
            let mut cells = all_sure(board);
            cells[col] = Some((first[col], step % 3 == 0));
            let tab = o10_tab(&ctx, &mut st, &mut now, 150, cells, None).await;
            assert!(tab.recorded && !tab.split, "{tab:?}");
            let (shown, row) = newest(&ctx, "o10").await;
            assert_eq!(shown[col], fixed[col], "step {step} of {first:?}");
            assert_eq!(shown[5], board[5]);
            assert!(row.is_edited());
        }
        let tab = o10_tab(&ctx, &mut st, &mut now, 20, all_sure(next), None).await;
        assert!(tab.recorded && !tab.split);
        let (shown, row) = newest(&ctx, "o10").await;
        assert_eq!(shown, next);
        assert!(!row.is_edited() && row.suspect_fields.is_empty(), "{row:?}");
    }
}

/// The classic reader takes the same way: its row OCR reads the misread
/// again, then a right number.
#[tokio::test]
async fn the_classic_reader_follows_an_edit_too() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), false).await;
    let mut now = test_now();
    let mut st = o10_session(now);
    for (read, shown, edited) in [
        ("56000", 56_000, false),
        ("56000", 5_600, true),
        ("6100", 6_100, false),
        ("8000", 8_000, false),
    ] {
        let mut analysis = o8_analysis(None, None);
        for row in &mut analysis.rows {
            row.stats[3].value = read.into();
        }
        *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
            analysis,
            board: None,
        });
        now += Duration::from_secs(20);
        let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
        let report = handle_capture(&ctx, req).await;
        let report = report.map_err(|e| e.to_string());
        apply_capture_report(&mut st, &ctx.store, &ctx.data_dir, "o10", report, now).await;
        let (stats, row) = newest(&ctx, "o10").await;
        assert_eq!((stats[3], row.is_edited()), (shown, edited), "{read}");
        if shown == 56_000 {
            save(&ctx, &mut st, "o10", damage(5_600)).await;
        }
    }
}

/// A restart after the edit keeps it: the file has the member's number.
#[tokio::test]
async fn an_edit_holds_over_a_restart() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, _) = open_game(&ctx, [9, 3, 4, 56_000, 0, 900]).await;
    save(&ctx, &mut st, "o10", damage(5_600)).await;
    let back = recover_active_game(dir.path()).expect("the open game");
    let before = st.active_game.as_ref().unwrap();
    assert_eq!(back.gate, before.gate);
    assert_eq!(back.reset_baseline, before.reset_baseline);
    assert_eq!(back.reset_baseline.unwrap().accepted.damage, 5_600);

    let mut now = test_now();
    let mut st = session(Some(back), now);
    for (read, shown) in [(56_000, 5_600), (6_100, 6_100)] {
        let board = all_sure([10, 4, 4, read, 0, 1_200]);
        o10_tab(&ctx, &mut st, &mut now, 20, board, None).await;
        assert_eq!(newest(&ctx, "o10").await.0[3], shown);
    }
}

/// An edit of an older game leaves the open game's gate as it is.
#[tokio::test]
async fn an_edit_of_another_game_does_not_touch_the_open_one() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, _) = open_game(&ctx, [9, 3, 4, 5_600, 0, 900]).await;
    let mut old = newest(&ctx, "o10").await.1;
    (old.id, old.session_id) = (None, "older".into());
    ctx.store.insert_match(old).await.unwrap();
    let before = st.active_game.as_ref().unwrap().gate;
    save(&ctx, &mut st, "older", damage(700)).await;
    assert_eq!(newest(&ctx, "older").await.0[3], 700);
    assert_eq!(st.active_game.as_ref().unwrap().gate, before);
}

/// The member saves while a Tab capture runs. Its report was gated against
/// the misread, and must not put that back.
#[tokio::test]
async fn an_edit_made_while_a_tab_is_read_is_kept() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    // The misread, what the running Tab reads, and what the gate then holds.
    for (misread, running, held) in [
        (56_000, 5_600, 5_600),
        (56_000, 56_000, 5_600),
        (560, 560, 5_600),
        (560, 610, 5_600),
        // A sure higher read of that Tab has already won.
        (560, 6_100, 6_100),
    ] {
        let case = format!("{misread}, then {running}");
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let (mut st, start) = open_game(&ctx, [9, 3, 4, misread, 0, 900]).await;
        let mut now = start + Duration::from_secs(60);
        let ready = || std::future::ready(());
        let req = tab_capture_request(&mut st, &ctx.store, dir.path(), now, ready).await;
        save(&ctx, &mut st, "o10", damage(5_600)).await;
        *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
            analysis: o8_analysis(None, Some("ana")),
            board: Some(o10_board(all_sure([10, 4, 4, running, 0, 1_200]))),
        });
        let report = handle_capture(&ctx, req).await.map_err(|e| e.to_string());
        apply_capture_report(&mut st, &ctx.store, &ctx.data_dir, "o10", report, now).await;
        assert_eq!(accepted(&st)[3], held, "{case}");
        let g = st.active_game.as_ref().unwrap();
        let baseline = g.reset_baseline.unwrap().accepted.damage;
        assert_eq!(baseline, held, "{case}");

        // The next Tab starts with the edit: its report changes nothing.
        for damage in [6_500, 7_000] {
            now += Duration::from_secs(20);
            let ready = || std::future::ready(());
            let req = tab_capture_request(&mut st, &ctx.store, dir.path(), now, ready).await;
            *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
                analysis: o8_analysis(None, Some("ana")),
                board: Some(o10_board(all_sure([11, 5, 4, damage, 0, 1_900]))),
            });
            let report = handle_capture(&ctx, req).await.map_err(|e| e.to_string());
            apply_capture_report(&mut st, &ctx.store, &ctx.data_dir, "o10", report, now).await;
            assert_eq!(accepted(&st)[3], damage, "{case}");
            assert_eq!(newest(&ctx, "o10").await.0[3], damage, "{case}");
        }
    }
}

/// The game end was missed after edits that raised misread low numbers. The
/// next game's first boards hold the same low numbers by chance, and must
/// still open a game of their own.
#[tokio::test]
async fn edits_do_not_hide_the_next_game() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, mut now) = open_game(&ctx, [19, 3, 0, 9_000, 0, 900]).await;
    let deaths = MatchEdit {
        deaths: Some(6),
        ..MatchEdit::default()
    };
    save(&ctx, &mut st, "o10", deaths).await;
    let mut split = None;
    for board in [[1, 0, 0, 300, 0, 100], [2, 0, 0, 500, 0, 200]] {
        let tab = o10_tab(&ctx, &mut st, &mut now, 60, all_sure(board), None).await;
        if tab.split {
            split = Some((tab, board));
        }
    }
    let (tab, board) = split.expect("the next game splits off");
    assert!(tab.recorded, "its board has all six reads: {tab:?}");
    assert_eq!(newest(&ctx, &tab.session_id).await.0, board);
    assert_eq!(newest(&ctx, "o10").await.0, [19, 3, 6, 9_000, 0, 900]);
}

/// After a rejoin the board counts from zero and the part before it is
/// added. That part held the misread, so it follows the edit.
#[tokio::test]
async fn the_part_before_a_rejoin_follows_an_edit() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, _) = open_game(&ctx, [9, 3, 4, 56_100, 0, 900]).await;
    let carry =
        |st: &SessionState| gate_cols(st.active_game.as_ref().unwrap().rejoin_carry.unwrap());
    st.active_game.as_mut().unwrap().rejoin_carry =
        Some(counters_from_cols([8, 3, 4, 56_000, 0, 900]));
    save(&ctx, &mut st, "o10", damage(5_700)).await;
    assert_eq!(carry(&st), [8, 3, 4, 5_600, 0, 900]);
    // A misread from after the rejoin leaves it alone.
    save(&ctx, &mut st, "o10", damage(5_900)).await;
    assert_eq!(carry(&st), [8, 3, 4, 5_600, 0, 900]);
}
