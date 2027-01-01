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

/// Seconds after the lobby's ban at which a loading screen is another
/// match's.
const LATER: u64 = 2 + LOBBY_LOADING_GAP.as_secs();
/// Seconds at which the lobby's game folder is closed.
const CLOSED: u64 = 2 + 3 * 60 + 1;

#[tokio::test]
async fn the_next_matchs_loading_screen_drops_a_cancelled_lobbys_bans_and_title() {
    for (at, own) in [(LATER, None), (90, None), (100, Some(20)), (CLOSED, None)] {
        let mut rig = Rig::lobby().await;
        if let Some(own) = own {
            rig.tick(own, Seen::Loading);
        }
        assert!(rig.dump.want(rig.at(at)).loading, "looked for");
        rig.tick(at, Seen::Loading);
        assert!(!rig.dump.want(rig.at(at + 2)).loading, "no more");
        // The next game's select lands in the lobby's folder: still nothing.
        rig.tick(at + 10, SELECT);
        rig.tick(at + 12, Seen::Other);
        // The next game keeps the lobby's session: no start screen opened one.
        assert_eq!(rig.record("lobby").await, NOTHING, "{at} {own:?}");
    }
}

#[tokio::test]
async fn the_next_matchs_roster_drops_a_cancelled_lobbys_bans_and_title() {
    let mut rig = Rig::lobby().await;
    rig.tick(20, SELECT);
    rig.tick(22, Seen::Other);
    let at = 20 + CLOSED;
    // Ticks a poll apart, so two roster samples are needed.
    for s in 0..3 {
        rig.tick(at + s, Seen::Other);
    }
    rig.tick(at + 3, Seen::Roster);
    assert!(rig.dump.holds_reader_frames(), "one sample is not enough");
    rig.tick(at + 4, Seen::Roster);
    assert_eq!(rig.record("lobby").await, NOTHING);
}

#[tokio::test]
async fn the_saver_for_the_queue_title_alone_looks_for_the_loading_screen_too() {
    let mut rig = Rig::lobby().await;
    rig.dump.queue_only = true;
    rig.dump.bans = None;
    assert!(rig.dump.want(rig.at(LATER)).loading);
    rig.tick(LATER, Seen::Loading);
    assert!(!rig.dump.holds_reader_frames());
    assert!(!rig.dump.want(rig.at(LATER + 2)).loading);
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
async fn a_slow_load_that_started_in_time_is_the_lobbys_own() {
    let mut rig = Rig::lobby().await;
    for s in (30..240).step_by(30) {
        assert!(rig.dump.want(rig.at(s)).loading);
        rig.tick(s, Seen::Loading);
    }
    assert_eq!(rig.record("lobby").await, from_the_lobby());
}

#[tokio::test]
async fn a_late_hero_select_alone_drops_nothing() {
    // The match's own select was missed. This is the one between rounds, or
    // a hero swap, with no Tab before it.
    let mut rig = Rig::lobby().await;
    rig.tick(20, Seen::Loading);
    rig.tick(20 + CLOSED, SELECT);
    assert_eq!(rig.record("lobby").await, from_the_lobby());
}

#[tokio::test]
async fn the_loading_screen_after_the_game_closed_drops_nothing() {
    // A crash and a rejoin of the same match, before any Tab.
    let mut rig = Rig::lobby().await;
    rig.tick(20, Seen::Loading);
    rig.dump.game_closed(rig.at(240));
    assert!(!rig.dump.want(rig.at(300)).loading);
    rig.tick(300, Seen::Loading);
    assert_eq!(rig.record("lobby").await, from_the_lobby());
}

#[tokio::test]
async fn a_first_tab_22_minutes_after_the_lobby_still_gets_its_bans() {
    let mut rig = Rig::lobby().await;
    rig.tick(20, Seen::Loading);
    // The session went idle and the first Tab opened a fresh one: no other
    // match was seen, so this is the lobby's.
    rig.dump.set_session(Some("fresh"));
    let mut game = crate::main_tests::test_match("fresh", "victory");
    game.played_at = (Utc::now() + chrono::Duration::minutes(22)).into();
    rig.store.insert_match(game).await.unwrap();
    rig.dump.attach_bans_picks(&rig.store, "fresh").await;
    let row = rig.store.get_session_snapshots("fresh").await.unwrap();
    assert_eq!(row[0].bans_picks_status, Some(READ));
}
