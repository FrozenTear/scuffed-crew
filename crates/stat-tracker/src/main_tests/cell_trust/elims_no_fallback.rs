//! Daemon tests: a stored stat never falls back below a value the same game
//! already stored when the capture gate holds a jump on that cell (weekly
//! review 2026-11-16, Wrecking Ball games with 30+ elims). A held read
//! below the accepted value (so below the stored unsure value too) drops
//! the row to the accepted value, flagged, and the stored unsure value
//! stays the base for later checks (`elims_unsure_base.rs`). A child of
//! `cell_trust.rs`, kept apart so both files stay under the size limit.
//!
//! `Some((v, true))` is a cell the digit reader does not vouch for (held);
//! `sure(v)` is a vouched read.

use super::*;

/// Rialto 13c3fc574a5aca40: rows 25, 29 (sure), 33 held and flagged, 33
/// again, then a final Tab with a vouched 35. The quiet final board makes
/// 29 to 35 a lone +6 jump from the gate's accepted 29 (past `JUMP_MAX`),
/// so the gate holds the sure read. From the stored 33, 35 is a +2 within
/// the rate cap, so the row stores 35, flagged, the same as an unvouched
/// 35 would, and never falls back to the accepted 29.
#[tokio::test]
async fn a_gate_held_sure_jump_stores_the_read_plausible_from_the_stored_one() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let held_33 = [
        Some((33, true)),
        sure(11),
        sure(2),
        sure(8656),
        sure(1263),
        sure(2574),
    ];
    let (_, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([25, 9, 2, 6862, 1048, 2029])),
            (111, all_sure([29, 9, 2, 8446, 1263, 2429])),
            (70, held_33),
            (7, held_33),
            (81, all_sure([35, 12, 2, 8707, 1263, 2674])),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
    assert_eq!(elims, vec![25, 29, 33, 33, 35], "stored elims");
    assert!(
        rows[4].suspect_fields.iter().any(|f| f == "e"),
        "the stored 35 is flagged: {:?}",
        rows[4].suspect_fields
    );
}

/// Lijiang Tower 087e7b495ba0f516 with every elims cell held from 33 on.
/// Busy Tabs store the unsure 33 and 38; the quiet repeat Tabs of the same
/// board keep them. The stored Lijiang series was
/// 22,28,28,33,28,28,38,28,28,28,28,28. This pins the #632 behaviour
/// (held repeat Tabs keep the stored unsure read) and passes before this
/// change too; it guards the real series, it is not a regression test for
/// the gate-held sure read.
#[tokio::test]
async fn held_repeat_tabs_keep_the_stored_unsure_read() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let held_33 = [
        Some((33, true)),
        sure(13),
        sure(9),
        sure(9961),
        sure(1736),
        sure(5632),
    ];
    let held_38 = [
        Some((38, true)),
        sure(17),
        sure(10),
        sure(10468),
        sure(1837),
        sure(5714),
    ];
    let (_, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([22, 8, 9, 8337, 1561, 4954])),
            (36, all_sure([28, 13, 9, 9318, 1611, 5332])),
            (13, all_sure([28, 13, 9, 9318, 1611, 5332])),
            (26, held_33),
            (4, held_33),
            (11, held_33),
            (34, held_38),
            (3, held_38),
            (9, held_38),
            (6, held_38),
            (28, held_38),
            (5, held_38),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
    assert_eq!(elims, vec![22, 28, 28, 33, 33, 33, 38, 38, 38, 38, 38, 38]);
}

/// Lijiang shape with one vouched read on a quiet repeat Tab: 28 accepted,
/// held 33 stored, then a sure 33 on the same quiet board is a lone +5
/// jump from the accepted 28 and the gate holds it. The row keeps 33,
/// flagged, and does not drop to 28.
#[tokio::test]
async fn a_gate_held_sure_repeat_does_not_drop_to_the_accepted_value() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let held_33 = [
        Some((33, true)),
        sure(13),
        sure(9),
        sure(9961),
        sure(1736),
        sure(5632),
    ];
    let (_, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([22, 8, 9, 8337, 1561, 4954])),
            (36, all_sure([28, 13, 9, 9318, 1611, 5332])),
            (26, held_33),
            (4, all_sure([33, 13, 9, 9961, 1736, 5632])),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
    assert_eq!(elims, vec![22, 28, 33, 33], "stored elims");
    assert!(
        rows[3].suspect_fields.iter().any(|f| f == "e"),
        "the kept 33 is flagged: {:?}",
        rows[3].suspect_fields
    );
}

/// Control, not a regression test: it passes before this change too.
/// After the stored unsure 33, a Tab whose own row is suspect (it may be
/// another player's) reads a higher sure 36. None of that row's digits
/// land in the stored row, so the gate-held sure read path never takes a
/// digit from a row that may not be the player's.
#[tokio::test]
async fn control_a_suspect_own_row_never_replaces_the_stored_unsure_read() {
    use detect::own_row::combine;
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let sure_row = Some(combine(Some(0), o9_lit(0, 1.5), true));
    let suspect_row = Some(combine(Some(0), None, true));
    let held_33 = [
        Some((33, true)),
        sure(11),
        sure(2),
        sure(8656),
        sure(1263),
        sure(2574),
    ];
    o10_run_rows(
        &ctx,
        vec![
            (0, all_sure([25, 9, 2, 6862, 1048, 2029]), sure_row),
            (111, all_sure([29, 9, 2, 8446, 1263, 2429]), sure_row),
            (70, held_33, sure_row),
            (20, all_sure([36, 12, 2, 8707, 1263, 2674]), suspect_row),
        ],
    )
    .await;
    let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
    assert_eq!(&elims[..3], &[25, 29, 33]);
    assert!(
        !elims.contains(&36),
        "a suspect row's digit was stored: {elims:?}"
    );
    assert_eq!(elims.len(), 4, "the suspect Tab is stored: {elims:?}");
    assert_eq!(elims[3], 33, "the suspect Tab keeps the stored unsure 33");
    assert!(
        rows[3].suspect_fields.iter().any(|f| f == "e"),
        "the kept 33 is flagged: {:?}",
        rows[3].suspect_fields
    );
}

/// The Rialto shape ending on a quiet board with 35 elims: a vouched 35
/// the gate holds as a lone jump stores the same row as an unvouched 35,
/// flagged both times.
#[tokio::test]
async fn a_vouched_and_an_unvouched_held_read_store_the_same() {
    let held_33 = [
        Some((33, true)),
        sure(11),
        sure(2),
        sure(8656),
        sure(1263),
        sure(2574),
    ];
    let held_35 = [
        Some((35, true)),
        sure(12),
        sure(2),
        sure(8707),
        sure(1263),
        sure(2674),
    ];
    let mut stored = Vec::new();
    for last in [all_sure([35, 12, 2, 8707, 1263, 2674]), held_35] {
        let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let (_, seen) = o10_run(
            &ctx,
            vec![
                (0, all_sure([25, 9, 2, 6862, 1048, 2029])),
                (111, all_sure([29, 9, 2, 8446, 1263, 2429])),
                (70, held_33),
                (7, held_33),
                (81, last),
            ],
        )
        .await;
        assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
        let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
        let last = rows.last().unwrap();
        assert!(
            last.suspect_fields.iter().any(|f| f == "e"),
            "the final elims is flagged: {:?}",
            last.suspect_fields
        );
        stored.push(rows.iter().map(|r| r.elims).collect::<Vec<u32>>());
    }
    assert_eq!(stored[0], vec![25, 29, 33, 33, 35], "vouched 35");
    assert_eq!(stored[1], stored[0], "unvouched 35 stores the same");
}

/// QA 701 series: 25, 29 (sure), 33 held, a sure 27 below the accepted 29
/// (a monotonic hold), then a real sure 35 on the same quiet board. The
/// held 27 is never stored: the row drops to the accepted 29, flagged,
/// and the unsure 33 stays the base for the next check. From 33 the 35 is
/// a +2, so it is stored (flagged), not held as a lone +6 jump from 29.
#[tokio::test]
async fn a_held_lower_sure_read_keeps_the_unsure_read_as_the_next_base() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let held_33 = [
        Some((33, true)),
        sure(11),
        sure(2),
        sure(8656),
        sure(1263),
        sure(2574),
    ];
    let (_, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([25, 9, 2, 6862, 1048, 2029])),
            (111, all_sure([29, 9, 2, 8446, 1263, 2429])),
            (70, held_33),
            (20, all_sure([27, 11, 2, 8656, 1263, 2574])),
            (60, all_sure([35, 11, 2, 8656, 1263, 2574])),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
    assert_eq!(elims, vec![25, 29, 33, 29, 35], "stored elims");
    assert!(!elims.contains(&27), "the held 27 is never stored");
    for (row, what) in [(2, "held 33"), (3, "fallback 29"), (4, "35")] {
        assert!(
            rows[row].suspect_fields.iter().any(|f| f == "e"),
            "the {what} is flagged: {:?}",
            rows[row].suspect_fields
        );
    }
    for row in &rows[..2] {
        assert!(
            !row.suspect_fields.iter().any(|f| f == "e"),
            "a sure row is not flagged: {:?}",
            row.suspect_fields
        );
    }
}

/// Issue #1269 (game 087e7b49, drop below earlier sure 33): after sure 22,
/// sure 28, sure 33, a misread of 38 as sure 28 (even repeated) is held by
/// the monotonic gate so the stored row stays at 33, flagged, and the
/// end-of-game unsure verdict stays Unsure.
#[tokio::test]
async fn game_087e7b49_drop_below_earlier_sure_33_stays_flagged_and_unsure_at_end() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (_, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([22, 8, 9, 8337, 1561, 4954])),
            (36, all_sure([28, 13, 9, 9318, 1611, 5332])),
            (30, all_sure([33, 13, 9, 9961, 1736, 5632])),
            (34, all_sure([28, 17, 10, 10468, 1837, 5714])),
            (10, all_sure([28, 17, 10, 10468, 1837, 5714])),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let mut rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
    assert_eq!(elims, vec![22, 28, 33, 33, 33]);
    for row in &rows[3..] {
        assert!(
            row.suspect_fields.iter().any(|f| f == "e"),
            "drop below earlier sure 33 must stay flagged: {:?}",
            row.suspect_fields
        );
    }
    let verdicts = stat_tracker::games::stat_reads::load(dir.path()).confirm("o10", true);
    let elims_verdict = verdicts[0].expect("elims verdict");
    assert_eq!(
        elims_verdict.verdict,
        stat_tracker::unsure_rule::Verdict::Unsure
    );
    stat_tracker::games::stat_reads::apply_verdicts(&mut rows, "o10", &verdicts);
    assert!(rows.last().unwrap().suspect_fields.iter().any(|f| f == "e"));
}

/// Issue #1269 (game 087e7b49, drop below board-supported unsure 33/38):
/// sure 22, sure 28, held 33, held 38, then repeated sure 28 (38 misread
/// as 28 passing SUSPECT_CONF). Both 28 rows stay flagged in `suspect_fields`
/// because 28 is below `high_shown` (38), and `stat_reads` marks them unsure
/// so `confirm_stat` never confirms 28 via AgreesWithSure or SureRead.
#[tokio::test]
async fn game_087e7b49_repeated_sure_drop_below_stored_unsure_stays_flagged() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let held_33 = [
        Some((33, true)),
        sure(13),
        sure(9),
        sure(9961),
        sure(1736),
        sure(5632),
    ];
    let held_38 = [
        Some((38, true)),
        sure(17),
        sure(10),
        sure(10468),
        sure(1837),
        sure(5714),
    ];
    let (st, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([22, 8, 9, 8337, 1561, 4954])),
            (36, all_sure([28, 13, 9, 9318, 1611, 5332])),
            (26, held_33),
            (34, held_38),
            (10, all_sure([28, 17, 10, 10468, 1837, 5714])),
            (10, all_sure([28, 17, 10, 10468, 1837, 5714])),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let mut rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    for (idx, row) in rows[2..].iter().enumerate() {
        assert!(
            row.suspect_fields.iter().any(|f| f == "e"),
            "row {} after unsure 33/38 must stay flagged: {:?}",
            idx + 2,
            row.suspect_fields
        );
    }
    let gate = st.active_game.as_ref().unwrap().gate.unwrap();
    assert_eq!(gate.high_shown[0], 38);
    let verdicts = stat_tracker::games::stat_reads::load(dir.path()).confirm("o10", true);
    let elims_verdict = verdicts[0].expect("elims verdict");
    assert_eq!(
        elims_verdict.verdict,
        stat_tracker::unsure_rule::Verdict::Unsure
    );
    stat_tracker::games::stat_reads::apply_verdicts(&mut rows, "o10", &verdicts);
    assert!(rows.last().unwrap().suspect_fields.iter().any(|f| f == "e"));
}

/// Issue #1269 (game 15ebc43e): sure 31, held 39, then held 31 (39 misread
/// as 31 and held). The held 31 must not clobber the stored 39 back down to
/// 31, and `confirm_stat` must not confirm 31 via AgreesWithSure.
#[tokio::test]
async fn game_15ebc43e_held_drop_to_accepted_31_keeps_39_and_stays_unsure() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let held_39 = [
        Some((39, true)),
        sure(14),
        sure(7),
        sure(11800),
        sure(2100),
        sure(6100),
    ];
    let held_31 = [
        Some((31, true)),
        sure(14),
        sure(7),
        sure(11800),
        sure(2100),
        sure(6100),
    ];
    let (_, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([31, 11, 6, 9800, 1900, 5200])),
            (90, held_39),
            (10, held_31),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let mut rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
    assert_eq!(
        elims,
        vec![31, 39, 39],
        "held 31 must not clobber stored 39"
    );
    assert!(
        rows[2].suspect_fields.iter().any(|f| f == "e"),
        "kept 39 stays flagged: {:?}",
        rows[2].suspect_fields
    );
    let verdicts = stat_tracker::games::stat_reads::load(dir.path()).confirm("o10", true);
    let elims_verdict = verdicts[0].expect("elims verdict");
    assert_eq!(
        elims_verdict.verdict,
        stat_tracker::unsure_rule::Verdict::Unsure
    );
    stat_tracker::games::stat_reads::apply_verdicts(&mut rows, "o10", &verdicts);
    assert!(rows[2].suspect_fields.iter().any(|f| f == "e"));
}

/// Issue #1269 (game 15ebc43e, repeated sure 31 after held 39): even when
/// the misread 31 passes SUSPECT_CONF twice, both rows stay flagged because
/// `high_shown` is 39, and `confirm_stat` never confirms 31.
#[tokio::test]
async fn game_15ebc43e_repeated_sure_31_after_held_39_stays_flagged() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let held_39 = [
        Some((39, true)),
        sure(14),
        sure(7),
        sure(11800),
        sure(2100),
        sure(6100),
    ];
    let (_, seen) = o10_run(
        &ctx,
        vec![
            (0, all_sure([31, 11, 6, 9800, 1900, 5200])),
            (90, held_39),
            (10, all_sure([31, 14, 7, 11800, 2100, 6100])),
            (10, all_sure([31, 14, 7, 11800, 2100, 6100])),
        ],
    )
    .await;
    assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
    let mut rows = ctx.store.get_session_snapshots("o10").await.unwrap();
    for (idx, row) in rows[1..].iter().enumerate() {
        assert!(
            row.suspect_fields.iter().any(|f| f == "e"),
            "row {} must stay flagged: {:?}",
            idx + 1,
            row.suspect_fields
        );
    }
    let verdicts = stat_tracker::games::stat_reads::load(dir.path()).confirm("o10", true);
    let elims_verdict = verdicts[0].expect("elims verdict");
    assert_eq!(
        elims_verdict.verdict,
        stat_tracker::unsure_rule::Verdict::Unsure
    );
    stat_tracker::games::stat_reads::apply_verdicts(&mut rows, "o10", &verdicts);
    assert!(rows.last().unwrap().suspect_fields.iter().any(|f| f == "e"));
}

/// Regression: valid reads are not over-flagged by `high_shown` or
/// `saw_higher`. Covers (1) catching up with a clean sure read at or above
/// `high_shown`, and (2) an implausible gate-held ghost spike (13 -> 91 -> 13)
/// that is never stored and therefore never raises `high_shown`.
#[tokio::test]
async fn valid_reads_and_ghost_spikes_are_not_over_flagged() {
    // 1. Clean catch-up to high_shown clears the flag and confirms 39.
    {
        let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let held_39 = [
            Some((39, true)),
            sure(14),
            sure(7),
            sure(11800),
            sure(2100),
            sure(6100),
        ];
        let (_, seen) = o10_run(
            &ctx,
            vec![
                (0, all_sure([31, 11, 6, 9800, 1900, 5200])),
                (90, held_39),
                (10, all_sure([31, 14, 7, 11800, 2100, 6100])),
                (30, all_sure([39, 15, 7, 12400, 2200, 6400])),
            ],
        )
        .await;
        assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
        let mut rows = ctx.store.get_session_snapshots("o10").await.unwrap();
        assert_eq!(rows[3].elims, 39);
        assert!(
            !rows[3].suspect_fields.iter().any(|f| f == "e"),
            "clean catch-up to 39 must not be flagged: {:?}",
            rows[3].suspect_fields
        );
        let verdicts = stat_tracker::games::stat_reads::load(dir.path()).confirm("o10", true);
        let elims_verdict = verdicts[0].expect("elims verdict");
        assert_eq!(
            (elims_verdict.verdict, elims_verdict.value),
            (stat_tracker::unsure_rule::Verdict::Confirmed, Some(39))
        );
        stat_tracker::games::stat_reads::apply_verdicts(&mut rows, "o10", &verdicts);
        assert!(!rows[3].suspect_fields.iter().any(|f| f == "e"));
    }
    // 2. Implausible gate-held ghost spike (13 -> held 91 -> sure 13) never
    // raises `high_shown` and leaves the clean sure 13 unflagged and confirmed.
    {
        let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        let ghost_91 = [
            Some((91, true)),
            sure(4),
            sure(2),
            sure(3200),
            sure(900),
            sure(1100),
        ];
        let (st, seen) = o10_run(
            &ctx,
            vec![
                (0, all_sure([13, 4, 2, 3200, 900, 1100])),
                (10, ghost_91),
                (10, all_sure([13, 4, 2, 3200, 900, 1100])),
            ],
        )
        .await;
        assert!(seen.iter().all(|tab| tab.recorded), "{seen:?}");
        let mut rows = ctx.store.get_session_snapshots("o10").await.unwrap();
        let elims: Vec<u32> = rows.iter().map(|r| r.elims).collect();
        assert_eq!(elims, vec![13, 13, 13]);
        assert!(
            !rows[2].suspect_fields.iter().any(|f| f == "e"),
            "clean sure 13 after rejected ghost 91 must not be flagged: {:?}",
            rows[2].suspect_fields
        );
        let gate = st.active_game.as_ref().unwrap().gate.unwrap();
        assert_eq!(gate.high_shown[0], 13);
        let verdicts = stat_tracker::games::stat_reads::load(dir.path()).confirm("o10", true);
        let elims_verdict = verdicts[0].expect("elims verdict");
        assert_eq!(
            (elims_verdict.verdict, elims_verdict.value),
            (stat_tracker::unsure_rule::Verdict::Confirmed, Some(13))
        );
        stat_tracker::games::stat_reads::apply_verdicts(&mut rows, "o10", &verdicts);
        assert!(!rows[2].suspect_fields.iter().any(|f| f == "e"));
    }
}

/// Regression: `high_shown` resets on a new game (`split = true`) and on an
/// un-latch, and older `GateState` saves missing `high_shown` load cleanly.
#[test]
fn high_shown_resets_on_new_game_and_unlatch_and_loads_older_saves() {
    let clean = [false; capture_gate::GATE_COLS];
    let elims_held = [true, false, false, false, false, false];
    let row = |e: u32, d: u32| {
        let mut m = test_match("s", "unknown");
        m.elims = e;
        m.assists = 10;
        m.deaths = 5;
        m.damage = d;
        m.healing = 1500;
        m.mitigation = 3000;
        m
    };
    let mut p1 = row(28, 8000);
    let g1 = hold_new_reader_stats_with_guesses(
        &mut p1, None, clean, clean, false, true, None, [None; 6],
    );
    assert_eq!(g1.state.high_shown[0], 28);

    // Unsure 38 raises high_shown to 38.
    let mut p2 = row(38, 9000);
    let g2 = hold_new_reader_stats_with_guesses(
        &mut p2,
        Some((g1.state, std::time::Duration::from_secs(60))),
        elims_held,
        elims_held,
        false,
        true,
        None,
        [Some(38), None, None, None, None, None],
    );
    assert_eq!(p2.elims, 38);
    assert_eq!(g2.state.high_shown[0], 38);

    // New game (`split = true`) drops high_shown from the previous game so a
    // clean low start is not flagged.
    let mut p_new = row(2, 500);
    let g_new = hold_new_reader_stats_with_guesses(
        &mut p_new,
        Some((g2.state, std::time::Duration::from_secs(120))),
        clean,
        clean,
        true,
        true,
        None,
        [None; 6],
    );
    assert_eq!(p_new.elims, 2);
    assert_eq!(g_new.state.high_shown[0], 2);
    assert!(
        p_new.suspect_fields.is_empty(),
        "{:?}",
        p_new.suspect_fields
    );

    // Older save JSON without `high_shown` deserializes with 0s.
    let mut json = serde_json::to_value(g2.state).unwrap();
    json.as_object_mut().unwrap().remove("high_shown");
    let loaded: capture_gate::GateState = serde_json::from_value(json).unwrap();
    assert_eq!(loaded.high_shown, [0; capture_gate::GATE_COLS]);

    // Low-trust un-latch resets high_shown so subsequent clean reads at the
    // un-latched value are not flagged.
    let mut low = row(35, 9000);
    let g_low = hold_new_reader_stats_with_guesses(
        &mut low, None, clean, clean, false, false, None, [None; 6],
    );
    assert!(g_low.state.low_trust);
    assert_eq!(g_low.state.high_shown[0], 35);
    let mut unlatch1 = row(12, 4000);
    let g_u1 = hold_new_reader_stats_with_guesses(
        &mut unlatch1,
        Some((g_low.state, std::time::Duration::from_secs(30))),
        clean,
        clean,
        false,
        true,
        None,
        [None; 6],
    );
    assert!(!g_u1.unlatches.is_empty(), "expected un-latch down to 12");
    assert_eq!(unlatch1.elims, 12);
    assert_eq!(g_u1.state.high_shown[0], 12);
    let mut after_unlatch = row(12, 4000);
    let _g_u2 = hold_new_reader_stats_with_guesses(
        &mut after_unlatch,
        Some((g_u1.state, std::time::Duration::from_secs(30))),
        clean,
        clean,
        false,
        true,
        None,
        [None; 6],
    );
    assert!(
        !after_unlatch.suspect_fields.iter().any(|f| f == "e"),
        "post-unlatch valid 12 must not be flagged: {:?}",
        after_unlatch.suspect_fields
    );
}
