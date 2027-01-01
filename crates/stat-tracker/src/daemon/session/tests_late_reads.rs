//! Tests for the rank change and the bans of a game with no stored row yet
//! (Q41). The bans reader's side is in `pregame_dump/tests_bans.rs`.

use crate::{main_tests::*, *};
use stat_tracker::model::{BansPicksStatus, RankNumber, RankUpdate};

const SID: &str = "late";

fn rank(progress: i64) -> RankUpdate {
    RankUpdate {
        progress_pct: Some(RankNumber {
            value: progress,
            confidence: 0.9,
        }),
        ..RankUpdate::default()
    }
}

fn bans() -> daemon::pregame_dump::BansRead {
    daemon::pregame_dump::BansRead {
        status: BansPicksStatus::Ok,
        stored: Some(r#"{"bans_picks_recognizer":"cv-v1"}"#.into()),
    }
}

fn guess() -> storage::PersonalMatch {
    let mut row = test_match(SID, "unknown");
    row.suspect_fields = vec!["h".into()];
    row
}

/// A finished game whose boards all had an unread stat.
fn unstored_game(now: Instant) -> ActiveGame {
    let mut g = game(detect::MatchOutcome::Victory, Some(10), now);
    g.session_id = SID.into();
    g.session_created = false;
    g.best_guess = Some(guess());
    g.set_outcome_source(Some(stat_tracker::model::OUTCOME_SOURCE_END_TITLE));
    g
}

/// The rank screen of the open game: two agreeing reads, then it is gone.
async fn rank_screen(st: &mut SessionState, store: &storage::LocalStore, dir: &std::path::Path) {
    let mut feed = daemon::rank::RankFeed::with_read(Arc::new(|_| None));
    for tick in 0..2 {
        let (now, mono) = (Utc::now(), Instant::now() + Duration::from_secs(tick));
        let read = Some(Some(rank(40)));
        daemon::rank::tick_at(&mut feed, read, false, Some(SID), store, None, now, mono).await;
    }
    daemon::rank::close(&mut feed, store, None).await;
    keep_unstored_rank(&mut feed, st, dir);
    assert!(feed.take_refused().is_none());
}

fn assert_has_both(rows: &[storage::PersonalMatch]) {
    assert!(!rows.is_empty());
    for row in rows {
        assert_eq!(row.rank_update, Some(rank(40)));
        assert_eq!(row.bans_picks, bans().stored);
        assert_eq!(row.bans_picks_status, Some(BansPicksStatus::Ok));
    }
}

#[tokio::test]
async fn a_game_first_stored_at_its_close_keeps_its_rank_and_bans() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = Instant::now();
    let mut st = session(Some(unstored_game(test_now())), now);
    st.active_game.as_mut().unwrap().late.bans = Some(bans());
    rank_screen(&mut st, &store, dir.path()).await;
    // A restart between the rank screen and the close.
    let back = recover_active_game(dir.path()).expect("the game resumes");
    assert_eq!(back.late.rank, Some(rank(40)));
    st.active_game = Some(back);
    retire_active_game(&mut st, &store, dir.path(), None, "test close").await;
    assert_has_both(&store.get_session_snapshots(SID).await.unwrap());
}

/// The first row can also come from a later Tab of the same game.
#[tokio::test]
async fn a_later_capture_takes_the_kept_reads() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = test_now();
    let mut g = unstored_game(now);
    g.late = LateReads {
        rank: Some(rank(40)),
        bans: Some(bans()),
    };
    g.session_created = true;
    store.insert_match(guess()).await.unwrap();
    let st = session(Some(g), now);
    store_open_game_times(&st, &store, SID).await;
    assert_has_both(&store.get_session_snapshots(SID).await.unwrap());
}

/// A game that went stale while the tracker was off is stored at the next
/// start, from the file.
#[tokio::test]
async fn a_stale_skeleton_stores_the_kept_reads() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let yesterday = Utc::now() - chrono::Duration::hours(24);
    let victory = detect::MatchOutcome::Victory;
    let mut p = persisted_with_hold(SID, victory, Some("Busan"), false, 4, yesterday);
    p.deferred = None;
    p.best_guess = Some(guess());
    p.late = LateReads {
        rank: Some(rank(40)),
        bans: Some(bans()),
    };
    begin_from_persisted(dir.path(), &store, p).await;
    assert_has_both(&store.get_session_snapshots(SID).await.unwrap());
}

/// Only an open game with no stored row keeps a refused rank, and the first
/// one stays.
#[tokio::test]
async fn a_refused_rank_is_kept_only_for_the_open_game_without_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    let now = Instant::now();
    let mut stored = unstored_game(test_now());
    stored.session_created = true;
    let mut other = unstored_game(test_now());
    other.session_id = "other".into();
    for g in [stored, other] {
        let mut st = session(Some(g), now);
        rank_screen(&mut st, &store, dir.path()).await;
        assert_eq!(st.active_game.unwrap().late, LateReads::default());
    }
    let mut first = unstored_game(test_now());
    first.late.rank = Some(rank(10));
    let mut st = session(Some(first), now);
    rank_screen(&mut st, &store, dir.path()).await;
    assert_eq!(st.active_game.unwrap().late.rank, Some(rank(10)));
}

/// The run loop keeps a refused rank on the tick that settled it, both ways
/// a screen settles there, and reads the bans on the command tick.
#[test]
fn the_run_loop_keeps_the_reads_of_an_unstored_game() {
    let body = fn_source("run_loop");
    for settle in ["daemon::rank::close(", "daemon::rank::tick("] {
        let at = body.find(settle).unwrap_or_else(|| panic!("{settle}"));
        let keep = body[at..].find("keep_unstored_rank(").expect("kept");
        let decides = body[at..].find("apply_poll_tick(").expect("poll decision");
        assert!(keep < decides, "{settle}");
    }
    assert_eq!(body.matches("keep_unstored_rank(").count(), 2);
    let commands = body.find("cmd_timer.tick() =>").expect("command arm");
    assert!(body[commands..].contains("keep_unstored_bans("));
}
