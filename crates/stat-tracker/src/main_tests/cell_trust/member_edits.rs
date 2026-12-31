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

fn elims(value: u32) -> MatchEdit {
    MatchEdit {
        elims: Some(value),
        ..MatchEdit::default()
    }
}

fn deaths(value: u32) -> MatchEdit {
    MatchEdit {
        deaths: Some(value),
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

/// The same when the misread was so low that the board looked like the start
/// of a game, on every Tab of it: the member's numbers say it was not.
#[tokio::test]
async fn a_finished_board_with_a_very_low_misread_is_the_same_game() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let real = [19, 3, 11, 5_600, 0, 900];
    for (col, low, edit) in [
        (3, 560, damage(5_600)),
        (0, 1, elims(19)),
        (2, 1, deaths(11)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let synced = std::cell::Cell::new(0);
        let t0 = test_now();
        let at = |secs: u64| t0 + Duration::from_secs(secs);
        let mut st = o10_session(t0);
        let mut last = real;
        last[col] = low;
        let last = counters_from_cols(last);
        for secs in [0, 70] {
            let frame = Ok(r9_frame(last, "Busan"));
            r9_tab(&mut st, &ctx, at(secs), frame, &synced).await;
        }
        for secs in [66, 72] {
            r9_word(&mut st, &ctx, detect::MatchOutcome::Victory, at(secs)).await;
        }
        save(&ctx, &mut st, "o10", edit).await;
        for (secs, board) in [(150, last), (160, counters_from_cols(real)), (170, last)] {
            let frame = Ok(r9_frame(board, "Busan"));
            let verdict = r9_tab(&mut st, &ctx, at(secs), frame, &synced).await;
            assert_eq!(verdict, Some(FinishedGameTab::SameBoard), "{board:?}");
        }
        assert_eq!(ctx.store.get_all_sessions().await.unwrap().len(), 1);
        assert_eq!(newest(&ctx, "o10").await.0, real);
        // The next game on that map still opens one of its own.
        let next = Ok(r9_frame(
            counters_from_cols([1, 0, 0, 560, 0, 100]),
            "Busan",
        ));
        let verdict = r9_tab(&mut st, &ctx, at(185), next, &synced).await;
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
            elims(23),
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
        // A sure higher read of that Tab has already won, also when the
        // member only confirmed the number shown.
        (560, 6_100, 6_100),
        (5_600, 6_100, 6_100),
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
        let replaced = g.gate.unwrap().member_fix[3].unwrap().replaced;
        let known = replaced.contains(&Some(misread));
        assert_eq!(known, misread != 5_600, "{case}");

        // The next Tab starts with the edit: its report changes nothing.
        for damage in [held, 6_500, 7_000] {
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

/// The app showed an unsure 25 over the accepted 23, and the member set 23.
/// The Tab running then reads 25 for sure: that is the number the edit
/// replaced, so it has not won.
#[tokio::test]
async fn a_running_tab_cannot_bring_the_replaced_number_back() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, mut now) = open_game(&ctx, [23, 3, 4, 9_000, 0, 900]).await;
    let mut cells = all_sure([25, 3, 4, 9_300, 0, 900]);
    cells[0] = Some((25, true));
    o10_tab(&ctx, &mut st, &mut now, 60, cells, None).await;
    assert_eq!(newest(&ctx, "o10").await.0[0], 25);
    now += Duration::from_secs(60);
    let ready = || std::future::ready(());
    let req = tab_capture_request(&mut st, &ctx.store, dir.path(), now, ready).await;
    save(&ctx, &mut st, "o10", elims(23)).await;
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
        analysis: o8_analysis(None, Some("ana")),
        board: Some(o10_board(all_sure([25, 3, 4, 9_600, 0, 900]))),
    });
    let report = handle_capture(&ctx, req).await.map_err(|e| e.to_string());
    apply_capture_report(&mut st, &ctx.store, &ctx.data_dir, "o10", report, now).await;
    assert_eq!(accepted(&st)[0], 23);
    assert_eq!(newest(&ctx, "o10").await.0[0], 23);
}

/// The member mistypes a stat and corrects it. The typo is no misread: when
/// the game reaches that number, the sure read of it wins.
#[tokio::test]
async fn a_corrected_typo_does_not_block_the_real_number() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (mut st, mut now) = open_game(&ctx, [9, 3, 5, 5_600, 0, 900]).await;
    save(&ctx, &mut st, "o10", deaths(6)).await;
    save(&ctx, &mut st, "o10", deaths(5)).await;
    for board in [[10, 3, 5, 6_000, 0, 900], [10, 3, 6, 6_300, 0, 900]] {
        o10_tab(&ctx, &mut st, &mut now, 60, all_sure(board), None).await;
        assert_eq!(newest(&ctx, "o10").await.0, board);
    }
    assert!(!newest(&ctx, "o10").await.1.is_edited());
}

/// Two low misreads were corrected before a restart, and the first Tab after
/// it misreads both again. That is not a scoreboard that started from zero.
/// A real rejoin after it still continues the game.
#[tokio::test]
async fn corrected_misreads_after_a_restart_are_no_rejoin() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let frame = |cols: [u32; 6]| {
        let mut frame = r9_frame(counters_from_cols(cols), "Busan");
        for row in &mut frame.analysis.rows {
            for (stat, value) in row.stats.iter_mut().zip(cols) {
                stat.value = value.to_string();
            }
        }
        Ok(frame)
    };
    let misread = [1, 3, 11, 560, 0, 900];
    let real = [19, 3, 11, 5_600, 0, 900];
    for new_reader in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), new_reader).await;
        let synced = std::cell::Cell::new(0);
        let mut now = test_now();
        let mut st = o10_session(now);
        r9_tab(&mut st, &ctx, now, frame(misread), &synced).await;
        assert_eq!(newest(&ctx, "o10").await.0, misread);
        let both = MatchEdit {
            damage: Some(5_600),
            ..elims(19)
        };
        save(&ctx, &mut st, "o10", both).await;
        let mut st = session(recover_active_game(dir.path()), now);
        mark_restart_recovered(&mut st, now);

        now += Duration::from_secs(60);
        r9_tab(&mut st, &ctx, now, frame(misread), &synced).await;
        assert_eq!(st.active_game.as_ref().unwrap().rejoin_carry, None);
        assert_eq!(newest(&ctx, "o10").await.0, real, "reader {new_reader}");

        now += Duration::from_secs(60);
        r9_tab(&mut st, &ctx, now, frame([1, 0, 0, 300, 0, 50]), &synced).await;
        let carry = st.active_game.as_ref().unwrap().rejoin_carry;
        assert_eq!(carry, Some(counters_from_cols(real)));
        // The new reader does not add the carry to its row yet (Q11).
        if !new_reader {
            assert_eq!(newest(&ctx, "o10").await.0, [20, 3, 11, 5_900, 0, 950]);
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
    save(&ctx, &mut st, "o10", deaths(6)).await;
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
