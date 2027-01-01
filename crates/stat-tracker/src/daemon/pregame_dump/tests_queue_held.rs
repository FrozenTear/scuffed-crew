//! A restart during pre-game (issue #1237, 10 Dec: systemd stopped the
//! daemon in hero select) must not lose the queue title the old process
//! already held. The game is still recorded when that title cannot be read.

use super::*;
use crate::daemon::queue_title::{QueueTitleFeed, ReadFn};
use image::DynamicImage;
use stat_tracker::model::{QUEUE_TITLE_WARNING, QueueTitle};
use stat_tracker::shadow::queue_title::{Field, Screen};
use std::sync::Arc;

const POLL: Duration = Duration::from_millis(1_500);

/// A reader that names `value` on the hero ban and the hero select, and
/// nothing on the map vote. Those two screens are the ones the title is
/// read from.
fn reads(value: &'static str, confidence: f32) -> ReadFn {
    Arc::new(move |_img, screen| {
        if !matches!(screen, Screen::HeroBan | Screen::HeroSelect) {
            return Field::none();
        }
        Field {
            value: Some(value.to_string()),
            confidence,
            bbox: None,
        }
    })
}

fn shot(folder: &str, name: &'static str, width: u32) -> PregameOp<Arc<DynamicImage>> {
    PregameOp::Save(PregameShot {
        folder: folder.to_string(),
        name,
        frame: Arc::new(DynamicImage::new_rgb8(width, 36)),
    })
}

/// Map vote, hero select last, and hero ban last, as a pre-game that was
/// saved before the stop. The map vote is not a title frame.
fn pregame(folder: &str) -> ShotBatch {
    vec![
        shot(folder, PregamePhase::MapVote.last_name(), 48),
        shot(folder, PregamePhase::HeroSelect.last_name(), 96),
        shot(folder, PregamePhase::HeroBan.last_name(), 64),
    ]
}

/// The saver the daemon builds when the queue title reader is on and the
/// debug screen saves are off: frames are held in memory, nothing is written
/// under `debug/pregame`.
fn saver(dir: &std::path::Path, read: ReadFn) -> PregameDump {
    PregameDump::with_readers(
        false,
        None,
        Some(QueueTitleFeed::with_read(read)),
        dir,
        POLL,
    )
    .expect("a saver for the queue title reader")
}

/// The old process: session `sid` is open, its pre-game frames are held, and
/// the game is not recorded yet. Then the process stops, as a service stop does.
async fn stop_during_pregame(dir: &std::path::Path, sid: &str, read: ReadFn, frames: ShotBatch) {
    let mut dump = saver(dir, read);
    dump.set_session(Some(sid));
    dump.send(frames);
    assert!(dump.finish(Duration::from_secs(30)).await);
}

async fn record(store: &storage::LocalStore, sid: &str) {
    store
        .insert_match(crate::main_tests::test_match(sid, "victory"))
        .await
        .unwrap();
}

async fn title(store: &storage::LocalStore, sid: &str) -> QueueTitle {
    let rows = store.get_session_snapshots(sid).await.unwrap();
    assert!(!rows.is_empty(), "the game is recorded");
    let t = rows[0]
        .queue_title
        .clone()
        .expect("a queue title on the game");
    assert!(rows.iter().all(|r| r.queue_title.as_ref() == Some(&t)));
    t
}

/// Stop during pre-game, then the new process records `sid`.
async fn restart_and_record(dir: &std::path::Path, sid: &str, read: ReadFn) -> QueueTitle {
    let mut dump = saver(dir, read);
    dump.set_session(Some(sid));
    let store = storage::LocalStore::open(dir).await.expect("store");
    record(&store, sid).await;
    dump.attach_queue_title(&store, sid, Some(sid)).await;
    title(&store, sid).await
}

#[tokio::test]
async fn a_restart_during_pregame_keeps_the_queue_title() {
    let dir = tempfile::tempdir().unwrap();
    let read = reads("ROLE QUEUE", 0.93);
    stop_during_pregame(
        dir.path(),
        "s1",
        Arc::clone(&read),
        pregame("20261210_075500"),
    )
    .await;
    let held = dir.path().join(super::queue_held::HELD_READ_FILE);
    assert!(held.is_file(), "the read is kept in the data dir");
    assert!(
        !held.with_extension("json.tmp").exists(),
        "the write is renamed into place"
    );
    let t = restart_and_record(dir.path(), "s1", read).await;
    assert!(!held.exists(), "a stored title uses up the kept read");
    assert_eq!(t.value.as_deref(), Some("ROLE QUEUE"));
    assert_eq!(t.confidence, 0.93);
    assert!(!t.unsure);
    assert_eq!(t.warning(), None);
}

#[tokio::test]
async fn a_restart_keeps_a_stadium_title_and_sends_stadium_queue() {
    let dir = tempfile::tempdir().unwrap();
    let read = reads("STADIUM", 0.91);
    stop_during_pregame(
        dir.path(),
        "st",
        Arc::clone(&read),
        pregame("20261210_075501"),
    )
    .await;
    let mut dump = saver(dir.path(), read);
    dump.set_session(Some("st"));
    let store = storage::LocalStore::open(dir.path()).await.expect("store");
    record(&store, "st").await;
    dump.attach_queue_title(&store, "st", Some("st")).await;
    let rows = store.get_session_snapshots("st").await.unwrap();
    assert_eq!(rows.len(), 1, "the game is recorded");
    let t = rows[0].queue_title.clone().expect("a queue title");
    assert_eq!(t.value.as_deref(), Some("STADIUM"));
    assert!(!t.unsure);
    let slot = crate::sync::rank_slot(&rows[0]).expect("stadium sends rank.queue");
    assert_eq!(slot.queue, scuffed_types::api::RankQueue::Stadium);
    assert!(!slot.queue.is_competitive_slot());
    assert!(!slot.tier_read);
}

#[tokio::test]
async fn a_held_title_does_not_land_on_another_session() {
    let dir = tempfile::tempdir().unwrap();
    let read = reads("ROLE QUEUE", 0.93);
    stop_during_pregame(
        dir.path(),
        "s1",
        Arc::clone(&read),
        pregame("20261210_075502"),
    )
    .await;
    let mut dump = saver(dir.path(), read);
    let store = storage::LocalStore::open(dir.path()).await.expect("store");
    record(&store, "s2").await;
    dump.attach_queue_title(&store, "s2", Some("s2")).await;
    let other = title(&store, "s2").await;
    assert_eq!((other.value.as_deref(), other.unsure), (None, true));
    assert_eq!(other.warning(), Some(QUEUE_TITLE_WARNING));
    dump.set_session(Some("s1"));
    record(&store, "s1").await;
    dump.attach_queue_title(&store, "s1", Some("s1")).await;
    let kept = title(&store, "s1").await;
    assert_eq!(kept.value.as_deref(), Some("ROLE QUEUE"));
    assert!(!kept.unsure);
}

#[test]
fn the_held_read_lives_in_the_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = super::pregame_dir(dir.path());
    assert_eq!(super::queue_held::data_dir(&root).unwrap(), dir.path());
}

#[tokio::test]
async fn a_stale_held_read_is_not_used_and_the_game_still_warns() {
    let dir = tempfile::tempdir().unwrap();
    let old = (chrono::Utc::now() - chrono::Duration::minutes(31))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let body = format!(
        r#"{{"session_id":"s1","value":"ROLE QUEUE","confidence":0.93,"read_at":"{old}"}}"#
    );
    std::fs::write(dir.path().join(super::queue_held::HELD_READ_FILE), body).unwrap();
    let t = restart_and_record(dir.path(), "s1", reads("ROLE QUEUE", 0.93)).await;
    assert_eq!((t.value.as_deref(), t.unsure), (None, true));
    assert_eq!(t.warning(), Some(QUEUE_TITLE_WARNING));
}

#[tokio::test]
async fn an_unreadable_held_file_still_records_the_game_and_warns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(super::queue_held::HELD_READ_FILE);
    std::fs::write(&path, b"not json").unwrap();
    let t = restart_and_record(dir.path(), "s1", reads("ROLE QUEUE", 0.93)).await;
    assert_eq!((t.value.as_deref(), t.unsure), (None, true));
    assert_eq!(t.warning(), Some(QUEUE_TITLE_WARNING));
    assert!(!path.exists(), "an unreadable held read is dropped");
}

#[tokio::test]
async fn a_partial_held_write_is_not_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(super::queue_held::HELD_READ_FILE);
    let body = format!(
        r#"{{"session_id":"s1","value":"ROLE QUEUE","confidence":0.93,"read_at":"{}"}}"#,
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    std::fs::write(path.with_extension("json.tmp"), body).unwrap();
    let t = restart_and_record(dir.path(), "s1", reads("ROLE QUEUE", 0.93)).await;
    assert_eq!((t.value.as_deref(), t.unsure), (None, true));
    assert_eq!(t.warning(), Some(QUEUE_TITLE_WARNING));
}

#[tokio::test]
async fn a_restart_with_no_readable_title_still_records_the_game_and_warns() {
    let dir = tempfile::tempdir().unwrap();
    // The map vote is saved, and it is not a frame the title is read from.
    let frames = vec![shot(
        "20261210_075503",
        PregamePhase::MapVote.last_name(),
        48,
    )];
    stop_during_pregame(dir.path(), "s1", reads("ROLE QUEUE", 0.93), frames).await;
    let t = restart_and_record(dir.path(), "s1", reads("ROLE QUEUE", 0.93)).await;
    assert_eq!((t.value.as_deref(), t.unsure), (None, true));
    assert_eq!(t.warning(), Some(QUEUE_TITLE_WARNING));
}

/// Stop during pre-game, then the new process holds `frames` of its own
/// (session `sid`) and records `sid`.
async fn restart_holding(
    dir: &std::path::Path,
    sid: &str,
    read: ReadFn,
    frames: ShotBatch,
    age: Option<chrono::Duration>,
) -> QueueTitle {
    let mut dump = saver(dir, read);
    dump.set_session(Some(sid));
    dump.send(frames);
    if let Some(by) = age {
        dump.queue_feed_mut().expect("queue feed").age_frames(by);
    }
    let store = storage::LocalStore::open(dir).await.expect("store");
    record(&store, sid).await;
    dump.attach_queue_title(&store, sid, Some(sid)).await;
    title(&store, sid).await
}

#[tokio::test]
async fn a_kept_title_is_used_when_the_new_frames_read_weak() {
    let dir = tempfile::tempdir().unwrap();
    stop_during_pregame(
        dir.path(),
        "s1",
        reads("ROLE QUEUE", 0.93),
        pregame("20261210_075510"),
    )
    .await;
    let held = dir.path().join(super::queue_held::HELD_READ_FILE);
    assert!(held.is_file());
    // The new process holds this game frames, but its read is weak.
    let t = restart_holding(
        dir.path(),
        "s1",
        reads("ROLE QUEUE", 0.2),
        pregame("20261210_080000"),
        None,
    )
    .await;
    assert_eq!(t.value.as_deref(), Some("ROLE QUEUE"));
    assert_eq!(t.confidence, 0.93);
    assert!(!t.unsure);
    assert_eq!(t.warning(), None);
    assert!(!held.exists(), "a stored title uses up the kept read");
}

#[tokio::test]
async fn a_kept_title_is_used_when_the_new_frames_do_not_fit() {
    let dir = tempfile::tempdir().unwrap();
    stop_during_pregame(
        dir.path(),
        "s1",
        reads("ROLE QUEUE", 0.93),
        pregame("20261210_075511"),
    )
    .await;
    let held = dir.path().join(super::queue_held::HELD_READ_FILE);
    assert!(held.is_file());
    // The new process holds frames older than the game window.
    let t = restart_holding(
        dir.path(),
        "s1",
        reads("OPEN QUEUE", 0.95),
        pregame("20261210_070000"),
        Some(chrono::Duration::minutes(
            crate::daemon::bans_picks::GAME_WINDOW_MINUTES + 1,
        )),
    )
    .await;
    assert_eq!(t.value.as_deref(), Some("ROLE QUEUE"));
    assert!(!t.unsure);
    assert_eq!(t.warning(), None);
    assert!(!held.exists(), "a stored title uses up the kept read");
}

#[tokio::test]
async fn a_confident_new_read_wins_over_the_kept_title() {
    let dir = tempfile::tempdir().unwrap();
    stop_during_pregame(
        dir.path(),
        "s1",
        reads("ROLE QUEUE", 0.93),
        pregame("20261210_075512"),
    )
    .await;
    let t = restart_holding(
        dir.path(),
        "s1",
        reads("OPEN QUEUE", 0.95),
        pregame("20261210_080001"),
        None,
    )
    .await;
    assert_eq!(t.value.as_deref(), Some("OPEN QUEUE"));
    assert!(!t.unsure);
}

#[tokio::test]
async fn weak_new_frames_of_another_session_do_not_take_the_kept_title() {
    let dir = tempfile::tempdir().unwrap();
    stop_during_pregame(
        dir.path(),
        "s1",
        reads("ROLE QUEUE", 0.93),
        pregame("20261210_075513"),
    )
    .await;
    let t = restart_holding(
        dir.path(),
        "s2",
        reads("ROLE QUEUE", 0.2),
        pregame("20261210_080002"),
        None,
    )
    .await;
    assert_eq!((t.value.as_deref(), t.unsure), (None, true));
    assert_eq!(t.warning(), Some(QUEUE_TITLE_WARNING));
}

/// A title read that hangs at a stop ends with the time the stop gives the
/// saver. The rest of the deadline belongs to the store's close.
#[tokio::test]
async fn a_slow_title_read_does_not_hold_up_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let (let_go, hang) = std::sync::mpsc::channel::<()>();
    let hang = std::sync::Mutex::new(hang);
    let read: ReadFn = Arc::new(move |_img, _screen| {
        let _ = hang.lock().unwrap().recv_timeout(Duration::from_secs(20));
        Field::none()
    });
    let mut dump = saver(dir.path(), read);
    dump.set_session(Some("s1"));
    dump.send(pregame("20261210_075510"));
    let started = Instant::now();
    dump.finish(Duration::from_millis(200)).await;
    let took = started.elapsed();
    drop(let_go);
    assert!(took < Duration::from_secs(5), "the stop waited {took:?}");
    assert!(!dir.path().join(super::queue_held::HELD_READ_FILE).exists());
}
