//! A lobby that ended without a board gives the next game nothing.

use super::*;
use crate::daemon::bans_picks::{BansPicksFeed, LoadFailure};
use crate::daemon::queue_title::QueueTitleFeed;
use image::DynamicImage;
use stat_tracker::model::BansPicksStatus;
use stat_tracker::shadow::queue_title::Field;

const POLL: Duration = Duration::from_millis(1_500);
const BAN: Seen = Seen::Phase(PregamePhase::HeroBan);
const SELECT: Seen = Seen::Phase(PregamePhase::HeroSelect);
/// The status of a game whose held frames were read: there is no pack.
const READ: BansPicksStatus = BansPicksStatus::PackMissing { linked: true };

struct Rig {
    dir: tempfile::TempDir,
    store: storage::LocalStore,
    dump: PregameDump,
    t0: Instant,
}

impl Rig {
    /// Both readers on, the open game `lobby`, its ban screen seen.
    async fn lobby() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let bans = BansPicksFeed::with_loader(
            dir.path().to_path_buf(),
            true,
            Arc::new(|| Err(LoadFailure::NotInstalled)),
        );
        let queue = QueueTitleFeed::with_read(Arc::new(|_, _| Field {
            value: Some("ROLE QUEUE".to_string()),
            confidence: 0.95,
            bbox: None,
        }));
        let dump =
            PregameDump::with_readers(false, Some(bans), Some(queue), dir.path(), POLL).unwrap();
        let t0 = Instant::now();
        let mut rig = Self {
            dir,
            store,
            dump,
            t0,
        };
        rig.dump.set_session(Some("lobby"));
        rig.tick(0, BAN);
        rig.tick(2, BAN);
        rig.tick(4, Seen::Other);
        assert!(rig.dump.holds_reader_frames());
        rig
    }

    fn at(&self, s: u64) -> Instant {
        self.t0 + Duration::from_secs(s)
    }

    fn tick(&mut self, s: u64, seen: Seen) {
        let frame = Arc::new(DynamicImage::new_luma8(2560, 1440));
        self.dump.observe(self.at(s), seen, Some(frame));
    }

    /// The game `sid` is recorded: its bans status, and its queue title.
    async fn record(&mut self, sid: &str) -> (Option<BansPicksStatus>, Option<String>) {
        self.store
            .insert_match(crate::main_tests::test_match(sid, "victory"))
            .await
            .unwrap();
        self.dump.attach_bans_picks(&self.store, sid).await;
        self.dump
            .attach_queue_title(&self.store, sid, Some(sid))
            .await;
        let row = self
            .store
            .get_session_snapshots(sid)
            .await
            .unwrap()
            .remove(0);
        (row.bans_picks_status, row.queue_title.and_then(|t| t.value))
    }
}

fn from_the_lobby() -> (Option<BansPicksStatus>, Option<String>) {
    (Some(READ), Some("ROLE QUEUE".to_string()))
}

const NOTHING: (Option<BansPicksStatus>, Option<String>) = (Some(BansPicksStatus::NoFrames), None);

/// Seconds after the lobby's last screen that is past [`PREGAME_GAME_GAP`].
const LATER: u64 = 2 + 3 * 60 + 1;

#[tokio::test]
async fn the_next_match_drops_a_cancelled_lobbys_bans_and_title() {
    for next in [Seen::Loading, SELECT] {
        let mut rig = Rig::lobby().await;
        assert!(rig.dump.want(rig.at(LATER)).loading, "looked for");
        rig.tick(LATER, next);
        assert!(!rig.dump.want(rig.at(LATER + 2)).loading, "no more");
        // The next game keeps the lobby's session: no start screen opened one.
        assert_eq!(rig.record("lobby").await, NOTHING, "{next:?}");
    }
}

#[tokio::test]
async fn the_saver_for_the_queue_title_alone_looks_for_the_loading_screen_too() {
    let mut rig = Rig::lobby().await;
    rig.dump.queue_only = true;
    rig.dump.bans = None;
    assert!(!rig.dump.want(rig.at(10)).loading);
    assert!(rig.dump.want(rig.at(LATER)).loading);
    rig.tick(LATER, Seen::Loading);
    assert!(!rig.dump.holds_reader_frames());
}

#[tokio::test]
async fn a_title_kept_for_a_restart_goes_with_the_lobby() {
    let mut rig = Rig::lobby().await;
    let held = serde_json::json!({
        "session_id": "lobby",
        "value": "ROLE QUEUE",
        "confidence": 0.95,
        "read_at": Utc::now(),
    });
    let file = rig.dir.path().join(queue_held::HELD_READ_FILE);
    std::fs::write(&file, held.to_string()).unwrap();
    rig.tick(LATER, Seen::Loading);
    assert!(!file.exists());
    assert_eq!(rig.record("lobby").await, NOTHING);
}

#[tokio::test]
async fn the_lobbys_own_loading_and_select_drop_nothing() {
    let mut rig = Rig::lobby().await;
    rig.tick(20, Seen::Loading);
    rig.tick(40, SELECT);
    rig.tick(42, Seen::Other);
    // The select between rounds, or a hero swap, with no Tab before it.
    rig.tick(42 + LATER, SELECT);
    assert_eq!(rig.record("lobby").await, from_the_lobby());
}

#[tokio::test]
async fn a_new_session_does_not_take_a_lobbys_frames() {
    let mut rig = Rig::lobby().await;
    // The lobby went idle and the next Tab opened a fresh session.
    rig.dump.set_session(Some("next"));
    assert_eq!(rig.record("next").await, NOTHING);
}

#[tokio::test]
async fn frames_held_while_a_decided_game_was_open_are_the_next_games() {
    let mut rig = Rig::lobby().await;
    rig.store
        .insert_match(crate::main_tests::test_match("lobby", "victory"))
        .await
        .unwrap();
    rig.store
        .attach_bans_picks_status("lobby", &BansPicksStatus::NoFrames)
        .await
        .unwrap();
    rig.dump.set_session(Some("next"));
    let (status, _) = rig.record("next").await;
    assert_eq!(status, Some(READ));
}
