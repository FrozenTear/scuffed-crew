//! What the bans and picks feed holds, and what a game that has its bans
//! already is told after a restart.

use super::*;
use crate::daemon::bans_picks::{BansPicksFeed, LoadFailure};
use image::DynamicImage;
use stat_tracker::ocr_status::{publish_bans_picks_notice, read_status};

const POLL: Duration = Duration::from_millis(1_500);
const JSON: &str = r#"{"bans_picks_recognizer":"cv-v1"}"#;

/// A feed with no pack: a game whose frames are read gets `PackMissing`.
fn feed(dir: &std::path::Path) -> BansPicksFeed {
    BansPicksFeed::with_loader(
        dir.to_path_buf(),
        true,
        Arc::new(|| Err(LoadFailure::NotInstalled)),
    )
}

fn shot(
    folder: &str,
    name: &'static str,
    frame: &Arc<DynamicImage>,
) -> PregameShot<Arc<DynamicImage>> {
    PregameShot {
        folder: folder.to_string(),
        name,
        frame: Arc::clone(frame),
    }
}

/// How many of each screen's frames the feed keeps, all fed at `w`x`h`:
/// ban vote, hero select, hero select's first, saved, staged, turned-down
/// ban results.
fn kept(w: u32, h: u32) -> [usize; 6] {
    let dir = tempfile::tempdir().unwrap();
    let mut feed = feed(dir.path());
    let frames: [Arc<DynamicImage>; 6] =
        std::array::from_fn(|_| Arc::new(DynamicImage::new_luma8(w, h)));
    let save = |name, i: usize| PregameOp::Save(shot("game1", name, &frames[i]));
    feed.observe(&[
        save(PregamePhase::HeroBan.last_name(), 0),
        save(PregamePhase::HeroSelect.last_name(), 1),
        save(PregamePhase::HeroSelect.first_name(), 2),
        save(BAN_RESULTS_NAME, 3),
        PregameOp::Stage(shot("game1", BAN_RESULTS_NAME, &frames[4])),
        save(RejectLabel::BanResults.file_name(), 5),
    ]);
    assert!(feed.has_frames(), "the game still gets its status");
    frames.map(|f| Arc::strong_count(&f) - 1)
}

#[test]
fn a_frame_of_a_size_the_reader_refuses_is_not_kept() {
    assert_eq!(kept(2560, 1440), [1; 6]);
    // 1080p: the hero select is not read at that size.
    assert_eq!(kept(1920, 1080), [1, 0, 0, 1, 1, 1]);
    assert_eq!(kept(3840, 2160), [0; 6]);
}

#[test]
fn a_roster_staged_before_a_folder_opens_drops_no_ban_frames() {
    let dir = tempfile::tempdir().unwrap();
    let mut feed = feed(dir.path());
    let f = Arc::new(DynamicImage::new_luma8(2560, 1440));
    feed.observe(&[PregameOp::Save(shot(
        "game1",
        PregamePhase::HeroBan.last_name(),
        &f,
    ))]);
    feed.observe(&[PregameOp::Stage(shot(PENDING_DIR, ROSTER_NAME, &f))]);
    assert!(feed.has_frames());
    // A new game's map vote still does.
    feed.observe(&[PregameOp::Save(shot(
        "game2",
        PregamePhase::MapVote.first_name(),
        &f,
    ))]);
    assert!(!feed.has_frames());
}

#[tokio::test]
async fn a_game_with_stored_bans_shows_no_warning_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    store.attach_bans_picks("g1", JSON).await.unwrap();
    publish_bans_picks_notice(dir.path(), "");
    let health = || read_status(dir.path()).and_then(|s| s.health_notice());
    // A fresh saver, as after a restart: no frames held.
    let mut dump =
        PregameDump::with_bans_picks(false, Some(feed(dir.path())), dir.path(), POLL).unwrap();
    dump.attach_bans_picks(&store, "g1").await;
    assert_eq!(health(), None);
    // A game with none is told.
    store
        .insert_match(crate::main_tests::test_match("g2", "defeat"))
        .await
        .unwrap();
    dump.attach_bans_picks(&store, "g2").await;
    assert!(health().is_some());
}
