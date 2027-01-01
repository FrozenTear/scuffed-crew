//! What the board hero reader is given, and which boards it keeps.

use super::*;
use crate::main_tests::*;
use detect::own_row::{OwnRow, Source, Trust};
use stat_tracker::shadow::board_heroes::{BoardSlotRead, BoardSlotState, BoardTeam};
use stat_tracker::shadow::heroes::{HeroPack, HeroRead, PanelRead, RowClass};

fn feed() -> (BoardHeroFeed, tokio::sync::mpsc::Receiver<Job>) {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let feed = BoardHeroFeed {
        tx,
        games: Arc::default(),
        enemy_games: Arc::default(),
        persist: Arc::default(),
        save_enemy: true,
    };
    (feed, rx)
}

fn job(team_size: usize) -> Job {
    Job {
        session: "g1".into(),
        image: RgbImage::new(1, 1),
        team_size,
        own_hero: None,
        own_row: Some(0),
    }
}

fn read(team_size: u8) -> BoardHeroRead {
    let slots = [BoardTeam::Own, BoardTeam::Enemy]
        .into_iter()
        .flat_map(|team| (1..=team_size).map(move |row| (team, row)))
        .map(|(team, row)| BoardSlotRead {
            team,
            row,
            hero: Some("ana".into()),
            state: BoardSlotState::Hero,
            confidence: 0.9,
            lead: 0.2,
            best_class: "ana".into(),
        })
        .collect();
    BoardHeroRead {
        reader: "board-v1",
        team_size,
        pack: "heroes-v2".into(),
        fit_score: 0.95,
        slots,
    }
}

/// P17: a busy worker drops the board before the frame is copied.
#[test]
fn a_busy_reader_drops_the_board_before_copying_the_frame() {
    let (feed, mut rx) = feed();
    feed.submit("g1", || job(5));
    feed.submit("g1", || panic!("the frame was copied for a full queue"));
    assert!(rx.try_recv().is_ok());
    feed.submit("g1", || job(5));
    assert!(rx.try_recv().is_ok(), "room again once the worker took it");
    drop(rx);
    feed.submit("g1", || panic!("the frame was copied for no worker"));
}

/// Q57: a 5v5 board misread as 6v6 does not fix the game at 6v6.
#[test]
fn a_board_read_at_another_team_size_does_not_block_the_next_ones() {
    let (feed, _rx) = feed();
    let fold = |tab, size| fold_read(&feed.games, &feed.enemy_games, true, &job(tab), &read(size));
    assert_eq!(fold(5, 6), None);
    assert_eq!(feed.current_enemy("g1"), None);
    assert_eq!(fold(5, 5).expect("teammates").slots.len(), 4);
    assert_eq!(feed.current_enemy("g1").expect("enemies").slots.len(), 5);
}

/// The career panel's read of `hero`.
fn panel(hero: &str) -> PanelRead {
    PanelRead {
        read: HeroRead {
            row: 0,
            class: RowClass::Hero,
            hero: Some(hero.into()),
            best: hero.into(),
            score: 0.97,
            lead: 0.4,
            second: "dva".into(),
            suspect: false,
        },
        pack: HeroPack::V2,
        box_px: (0, 0, 1, 1),
        rel: (0.03, -0.03, 0.16),
    }
}

fn seed_row(trust: Trust) -> Option<OwnRow> {
    Some(OwnRow {
        row: Some(0),
        trust,
        source: Source::SeedOnly,
    })
}

/// Q57: the reader gets the Tab's team size, and the own row only when the
/// Tab was sure of it. On an unsure row it gets no hero held from an earlier
/// Tab either: a teammate may play it now.
#[tokio::test]
async fn an_unsure_own_row_is_not_given_to_the_board_hero_reader() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for (trust, named, want_hero, want_row) in [
        (Trust::Suspect, None, None, None),
        (Trust::Suspect, Some("ana"), Some("Ana"), None),
        (Trust::Sure, None, Some("Mercy"), Some(0)),
        (Trust::Sure, Some("ana"), Some("Ana"), Some(0)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (feed, mut rx) = feed();
        let ctx = DaemonCtx {
            board_heroes: Some(feed),
            ..o8_ctx(dir.path(), true).await
        };
        let now = test_now();
        let mut active = game(detect::MatchOutcome::Unknown, None, now);
        active.map = Some("Busan".into());
        active.session_created = false;
        active.hero_auth.accepted_hero = Some("Mercy".into());
        let (mut analysis, board) = guard_tab(Some("ana"), named);
        analysis.career_portrait = named.map(panel);
        analysis.own_row = seed_row(trust);
        *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture { analysis, board });
        let req = build_capture_request(&active, false, now);
        handle_capture(&ctx, req).await.unwrap();
        let job = rx.try_recv().expect("the board was queued");
        assert_eq!(
            (job.own_hero.as_deref(), job.own_row, job.team_size),
            (want_hero, want_row, 5),
            "{trust:?} {named:?}"
        );
    }
}

/// Q57 and Q17: a split whose row was sure only by the previous game's row
/// gives the reader neither that row nor its icon's hero. A hero the career
/// panel names is still taken.
#[tokio::test]
async fn a_split_on_a_carried_row_gives_the_reader_only_the_panel_hero() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let sure = |cells: [u32; 6]| cells.map(|n| Some((n, false)));
    for (named, want) in [(None, None), (Some("mercy"), Some("Mercy"))] {
        let dir = tempfile::tempdir().unwrap();
        let (feed, mut rx) = feed();
        let ctx = DaemonCtx {
            board_heroes: Some(feed),
            ..o8_ctx(dir.path(), true).await
        };
        let mut now = test_now();
        let mut st = o10_session(now);
        let mut last = None;
        for (gap, cells, icon, carried) in [
            (0, [30, 12, 9, 14000, 5000, 900], "ana", false),
            (60, [1, 0, 0, 300, 100, 0], "ana", false),
            (30, [3, 1, 0, 900, 400, 0], "mercy", true),
        ] {
            now += std::time::Duration::from_secs(gap);
            let mut analysis = o8_analysis(None, Some(icon));
            analysis.own_row = seed_row(Trust::Sure);
            analysis.continuity_only_sure = carried;
            analysis.career_portrait = named.filter(|_| carried).map(panel);
            *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
                analysis,
                board: Some(o10_board(sure(cells))),
            });
            let req = build_capture_request(st.active_game.as_ref().unwrap(), false, now);
            let sid = req.session_id.clone();
            let report = handle_capture(&ctx, req).await.unwrap();
            last = Some((report.split, report.career_panel));
            apply_capture_report(&mut st, &ctx.store, &ctx.data_dir, &sid, Ok(report), now).await;
            if !carried {
                let _ = rx.try_recv();
            }
        }
        assert_eq!(last, Some((true, named.is_some())));
        let job = rx.try_recv().expect("the split board was queued");
        assert_ne!(job.session, "o10");
        assert_eq!((job.own_hero.as_deref(), job.own_row), (want, None));
    }
}
