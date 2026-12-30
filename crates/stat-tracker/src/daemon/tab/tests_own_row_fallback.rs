//! Guarded fallback for a suspect own row on an open game.

use crate::main_tests::*;
use crate::*;

const SURE: [u32; 6] = [8, 10, 6, 2705, 6211, 640];
const D4433270_FINAL: [u32; 6] = [28, 12, 10, 10875, 2148, 4798];
const NINEBAB_OTHER: [u32; 6] = [14, 2, 5, 5577, 166, 819];
const SIXOA_SURE: [u32; 6] = [2, 1, 6, 2673, 324, 0];
const SIXOA_OTHER: [u32; 6] = [14, 1, 3, 5571, 0, 117];

fn cols(c: Counters) -> [u32; 6] {
    [
        c.elims,
        c.assists,
        c.deaths,
        c.damage,
        c.healing,
        c.mitigation,
    ]
}

fn row_stats(row: &storage::PersonalMatch) -> [u32; 6] {
    [
        row.elims,
        row.assists,
        row.deaths,
        row.damage,
        row.healing,
        row.mitigation,
    ]
}

fn own(row: usize, sure: bool) -> detect::own_row::OwnRow {
    detect::own_row::OwnRow {
        row: Some(row),
        trust: if sure {
            detect::own_row::Trust::Sure
        } else {
            detect::own_row::Trust::Suspect
        },
        source: if sure {
            detect::own_row::Source::Both
        } else {
            detect::own_row::Source::SeedOnly
        },
    }
}

fn board_row(row: usize, stats: [u32; 6], held: [bool; 6]) -> shadow::BoardRead {
    let mut fields = vec![shadow::FieldRead {
        name: "map".into(),
        value: Some(shadow::Value::Text("Busan".into())),
        confidence: 0.9,
        suspect: false,
    }];
    fields.push(shadow::FieldRead {
        name: format!("r{row}.hero"),
        value: Some(shadow::Value::Text("zenyatta".into())),
        confidence: 0.9,
        suspect: false,
    });
    for (suffix, value, held) in [
        ("e", stats[0], held[0]),
        ("a", stats[1], held[1]),
        ("d", stats[2], held[2]),
        ("dmg", stats[3], held[3]),
        ("h", stats[4], held[4]),
        ("mit", stats[5], held[5]),
    ] {
        fields.push(shadow::FieldRead {
            name: format!("r{row}.{suffix}"),
            value: (!held).then_some(shadow::Value::Int(value)),
            confidence: if held { 0.2 } else { 0.9 },
            suspect: held,
        });
    }
    shadow::BoardRead {
        status: shadow::BoardStatus::Read,
        team_size: Some(5),
        fields,
        elapsed_ms: 1,
        header_dimmed: false,
    }
}

fn tab(
    row: usize,
    sure: bool,
    stats: [u32; 6],
    held: [bool; 6],
) -> (FrameAnalysis, shadow::BoardRead) {
    let mut analysis = o8_analysis(None, Some("zenyatta"));
    analysis.player_row_idx = Some(row);
    analysis.own_row = Some(own(row, sure));
    (analysis, board_row(row, stats, held))
}

fn sure_tab(stats: [u32; 6]) -> (FrameAnalysis, shadow::BoardRead) {
    tab(0, true, stats, [false; 6])
}

fn suspect_tab(row: usize, stats: [u32; 6]) -> (FrameAnalysis, shadow::BoardRead) {
    tab(row, false, stats, [false; 6])
}

async fn fallback_ctx(dir: &std::path::Path) -> DaemonCtx {
    let mut ctx = o8_ctx(dir, true).await;
    ctx.own_name = Some(o9_store(dir));
    ctx
}

struct TabOut {
    recorded: bool,
    gate_state: Option<GateState>,
    best_guess: Option<storage::PersonalMatch>,
}

struct OpenGame {
    st: SessionState,
    now: Instant,
}

impl OpenGame {
    fn new() -> Self {
        let now = test_now();
        let mut active = game(detect::MatchOutcome::Unknown, None, now);
        active.session_id = "fb".into();
        active.map = Some("Busan".into());
        active.map_source = Some(boundary::MapSource::TopBar);
        active.session_created = false;
        Self {
            st: session(Some(active), now),
            now,
        }
    }

    async fn tab(
        &mut self,
        ctx: &DaemonCtx,
        analysis: FrameAnalysis,
        board: shadow::BoardRead,
    ) -> TabOut {
        *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
            analysis,
            board: Some(board),
        });
        let req = build_capture_request(self.st.active_game.as_ref().unwrap(), false, self.now);
        let report = handle_capture(ctx, req).await.unwrap();
        let out = TabOut {
            recorded: report.recorded,
            gate_state: report.gate_state,
            best_guess: report.best_guess.clone(),
        };
        apply_capture_report(
            &mut self.st,
            &ctx.store,
            &ctx.data_dir,
            "fb",
            Ok(report),
            self.now,
        )
        .await;
        self.now += Duration::from_secs(20);
        out
    }
}

fn flagged_own_row(row: &storage::PersonalMatch) {
    for field in ["hero", "e", "a", "d", "dmg", "h", "mit"] {
        assert!(
            row.suspect_fields.iter().any(|got| got == field),
            "missing {field} in {:?}",
            row.suspect_fields
        );
    }
}

fn assert_baselines(gate: GateState, accepted: [u32; 6], high: [u32; 6]) {
    assert_eq!(cols(gate.accepted), accepted, "accepted must stay");
    assert_eq!(gate.high_shown, high, "high_shown must stay");
    assert!(
        !gate.has_unsure_shown.iter().any(|&shown| shown),
        "fallback must not land in unsure_shown: {:?}",
        gate.unsure_shown
    );
}

#[tokio::test]
async fn d4433270_same_row_fallback_keeps_newer_flagged_stats() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    let first = sure_tab([20, 8, 6, 8000, 1500, 3000]);
    assert!(game.tab(&ctx, first.0, first.1).await.recorded);
    let mid = suspect_tab(0, [24, 10, 8, 9500, 1800, 4000]);
    let mid_report = game.tab(&ctx, mid.0, mid.1).await;
    assert!(mid_report.recorded);
    let last = suspect_tab(0, D4433270_FINAL);
    let last_report = game.tab(&ctx, last.0, last.1).await;
    assert!(last_report.recorded);
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().expect("row");
    assert_eq!(row_stats(stored), D4433270_FINAL);
    flagged_own_row(stored);
    let gate = last_report.gate_state.expect("gate");
    assert_baselines(
        gate,
        [20, 8, 6, 8000, 1500, 3000],
        [20, 8, 6, 8000, 1500, 3000],
    );
}

#[tokio::test]
async fn ninebab76bc_other_player_row_keeps_todays_hold() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    let first = tab(4, true, SURE, [false; 6]);
    assert!(game.tab(&ctx, first.0, first.1).await.recorded);
    let other = suspect_tab(3, NINEBAB_OTHER);
    let report = game.tab(&ctx, other.0, other.1).await;
    assert!(report.recorded);
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().expect("row");
    assert_eq!(row_stats(stored), SURE, "other-player stats stay out");
    flagged_own_row(stored);
    assert_baselines(report.gate_state.expect("gate"), SURE, SURE);
    let next = tab(4, true, [10, 11, 7, 2816, 6404, 640], [false; 6]);
    let sure = game.tab(&ctx, next.0, next.1).await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().expect("row");
    assert_eq!(row_stats(stored), [10, 11, 7, 2816, 6404, 640]);
    assert!(
        stored.suspect_fields.is_empty(),
        "later sure final stays clean: {:?}",
        stored.suspect_fields
    );
    assert_eq!(
        cols(sure.gate_state.expect("gate").accepted),
        [10, 11, 7, 2816, 6404, 640]
    );
}

#[tokio::test]
async fn sixoa636e9_other_player_row_keeps_todays_hold() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    let first = tab(2, true, SIXOA_SURE, [false; 6]);
    assert!(game.tab(&ctx, first.0, first.1).await.recorded);
    let other = suspect_tab(3, SIXOA_OTHER);
    let report = game.tab(&ctx, other.0, other.1).await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    assert_eq!(row_stats(rows.last().expect("row")), SIXOA_SURE);
    assert_baselines(report.gate_state.expect("gate"), SIXOA_SURE, SIXOA_SURE);
    let next = tab(2, true, SIXOA_SURE, [false; 6]);
    game.tab(&ctx, next.0, next.1).await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().expect("row");
    assert_eq!(row_stats(stored), SIXOA_SURE);
    assert!(
        stored.suspect_fields.is_empty(),
        "{:?}",
        stored.suspect_fields
    );
}

#[tokio::test]
async fn a_wrong_high_fallback_is_replaced_cleanly_by_a_lower_sure_read() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    let first = sure_tab([10, 4, 2, 3000, 800, 400]);
    game.tab(&ctx, first.0, first.1).await;
    let wrong = suspect_tab(0, [12, 5, 3, 3600, 900, 500]);
    let wrong_report = game.tab(&ctx, wrong.0, wrong.1).await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    assert_eq!(row_stats(rows.last().unwrap()), [12, 5, 3, 3600, 900, 500]);
    assert_baselines(
        wrong_report.gate_state.expect("gate"),
        [10, 4, 2, 3000, 800, 400],
        [10, 4, 2, 3000, 800, 400],
    );
    let sure = sure_tab([11, 4, 2, 3100, 820, 410]);
    let sure_report = game.tab(&ctx, sure.0, sure.1).await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().unwrap();
    assert_eq!(row_stats(stored), [11, 4, 2, 3100, 820, 410]);
    assert!(
        stored.suspect_fields.is_empty(),
        "lower sure read replaces fallback cleanly: {:?}",
        stored.suspect_fields
    );
    assert_eq!(
        cols(sure_report.gate_state.expect("gate").accepted),
        [11, 4, 2, 3100, 820, 410]
    );
}

#[tokio::test]
async fn a_restart_mid_game_keeps_fallback_off_the_baselines() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    game.tab(
        &ctx,
        sure_tab([10, 4, 2, 3000, 800, 400]).0,
        sure_tab([10, 4, 2, 3000, 800, 400]).1,
    )
    .await;
    game.tab(
        &ctx,
        suspect_tab(0, [12, 5, 3, 3600, 900, 500]).0,
        suspect_tab(0, [12, 5, 3, 3600, 900, 500]).1,
    )
    .await;
    persist_active_game(dir.path(), game.st.active_game.as_ref());
    let recovered = recover_active_gate(dir.path());
    assert_eq!(cols(recovered.accepted), [10, 4, 2, 3000, 800, 400]);
    assert_eq!(recovered.high_shown, [10, 4, 2, 3000, 800, 400]);
    ctx.own_name
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .clear_confident_row();
    game.st.active_game = Some(recover_active_game(dir.path()).expect("skeleton"));
    game.now = test_now() + Duration::from_secs(40);
    let sure = sure_tab([11, 4, 2, 3100, 820, 410]);
    game.tab(&ctx, sure.0, sure.1).await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().unwrap();
    assert_eq!(row_stats(stored), [11, 4, 2, 3100, 820, 410]);
    assert!(
        stored.suspect_fields.is_empty(),
        "restart then lower sure read is clean: {:?}",
        stored.suspect_fields
    );
}

fn recover_active_gate(dir: &std::path::Path) -> GateState {
    recover_active_game(dir)
        .expect("skeleton")
        .gate
        .expect("gate")
}

#[tokio::test]
async fn a_game_that_ends_on_fallback_keeps_the_newer_flagged_stats() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    game.tab(
        &ctx,
        sure_tab([20, 8, 6, 8000, 1500, 3000]).0,
        sure_tab([20, 8, 6, 8000, 1500, 3000]).1,
    )
    .await;
    game.tab(
        &ctx,
        suspect_tab(0, D4433270_FINAL).0,
        suspect_tab(0, D4433270_FINAL).1,
    )
    .await;
    let mut active = game.st.active_game.take().expect("open");
    assert!(
        active.best_guess.is_none(),
        "a stored fallback is not a best guess"
    );
    assert!(
        !store_best_guess_on_close(&ctx.store, dir.path(), &mut active).await,
        "close does not replace a stored fallback with a guess"
    );
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().unwrap();
    assert_eq!(row_stats(stored), D4433270_FINAL);
    flagged_own_row(stored);
}

#[tokio::test]
async fn a_suspect_first_board_is_still_not_stored() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    let first = suspect_tab(0, [10, 4, 2, 3000, 800, 400]);
    let report = game.tab(&ctx, first.0, first.1).await;
    assert!(!report.recorded);
    assert!(report.best_guess.is_none());
    assert!(
        ctx.store
            .get_session_snapshots("fb")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn two_fallback_reads_do_not_jump_backwards() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    game.tab(
        &ctx,
        sure_tab([10, 4, 2, 3000, 800, 400]).0,
        sure_tab([10, 4, 2, 3000, 800, 400]).1,
    )
    .await;
    game.tab(
        &ctx,
        suspect_tab(0, [12, 5, 3, 3400, 900, 480]).0,
        suspect_tab(0, [12, 5, 3, 3400, 900, 480]).1,
    )
    .await;
    game.tab(
        &ctx,
        suspect_tab(0, [11, 5, 3, 3300, 880, 470]).0,
        suspect_tab(0, [11, 5, 3, 3300, 880, 470]).1,
    )
    .await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    let stored = rows.last().unwrap();
    assert_eq!(
        row_stats(stored),
        [12, 5, 3, 3400, 900, 480],
        "a later fallback below the shown row keeps the shown values"
    );
    flagged_own_row(stored);
}

#[tokio::test]
async fn a_held_cell_does_not_take_a_suspect_guess() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    game.tab(
        &ctx,
        sure_tab([10, 4, 2, 3000, 800, 400]).0,
        sure_tab([10, 4, 2, 3000, 800, 400]).1,
    )
    .await;
    let mut held = [false; 6];
    held[4] = true;
    let report = game
        .tab(
            &ctx,
            tab(0, false, [12, 5, 3, 3400, 900, 480], held).0,
            tab(0, false, [12, 5, 3, 3400, 900, 480], held).1,
        )
        .await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    assert_eq!(row_stats(rows.last().unwrap()), [10, 4, 2, 3000, 800, 400]);
    assert_baselines(
        report.gate_state.expect("gate"),
        [10, 4, 2, 3000, 800, 400],
        [10, 4, 2, 3000, 800, 400],
    );
}

#[tokio::test]
async fn a_rate_cap_jump_does_not_store_fallback_stats() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = fallback_ctx(dir.path()).await;
    let mut game = OpenGame::new();
    game.tab(
        &ctx,
        sure_tab([10, 4, 2, 3000, 800, 400]).0,
        sure_tab([10, 4, 2, 3000, 800, 400]).1,
    )
    .await;
    // 20 s later the kill cap is 20/5+8 = 12, so +20 elims is refused.
    game.tab(
        &ctx,
        suspect_tab(0, [30, 4, 2, 3000, 800, 400]).0,
        suspect_tab(0, [30, 4, 2, 3000, 800, 400]).1,
    )
    .await;
    let rows = ctx.store.get_session_snapshots("fb").await.unwrap();
    assert_eq!(row_stats(rows.last().unwrap()), [10, 4, 2, 3000, 800, 400]);
}
