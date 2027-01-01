//! What the board hero reader is given, and which boards it keeps.

use super::*;
use crate::main_tests::*;
use detect::own_row::{OwnRow, Source, Trust};
use stat_tracker::shadow::board_heroes::{BoardSlotRead, BoardSlotState, BoardTeam};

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

/// Q57: the reader gets the Tab's team size, and the own row only when the
/// Tab was sure of it.
#[tokio::test]
async fn an_unsure_own_row_is_not_given_to_the_board_hero_reader() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for (trust, want) in [(Trust::Suspect, None), (Trust::Sure, Some(0))] {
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
        let (mut analysis, board) = guard_tab(Some("ana"), Some("ana"));
        analysis.own_row = Some(OwnRow {
            row: Some(0),
            trust,
            source: Source::SeedOnly,
        });
        *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture { analysis, board });
        let req = build_capture_request(&active, false, now);
        handle_capture(&ctx, req).await.unwrap();
        let job = rx.try_recv().expect("the board was queued");
        assert_eq!((job.own_row, job.team_size), (want, 5), "{trust:?}");
    }
}
