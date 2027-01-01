//! Live reader packs on injected loaders: a newer pack the keeper installed
//! is taken between games, never while a game or a held screen is on, and
//! a pack that does not load keeps the one in use.

use super::*;
use daemon::bans_picks::BansPicksFeed;
use image::RgbImage;
use stat_tracker::model::{RankNumber, RankUpdate};
use stat_tracker::shadow::bans_picks::{BanResults, BanVote, HeroSelect};
use stat_tracker::shadow::queue_title::{Field, Screen};

const POLL: Duration = Duration::from_millis(1500);

/// The version written for `group` in `dir`; "broken" is a pack that does
/// not load.
fn version(dir: &Path, group: &str) -> Result<String, String> {
    let v = std::fs::read_to_string(dir.join(group)).map_err(|e| e.to_string())?;
    if v == "broken" {
        return Err(format!("the {group} pack is broken"));
    }
    Ok(v)
}

fn publish(dir: &Path, group: &str, v: &str) {
    std::fs::write(dir.join(group), v).unwrap();
}

/// A rank read that gives its pack's version as the progress.
fn fake_rank(dir: &Path) -> Result<RankReadFn, String> {
    let v: i64 = version(dir, "rank")?.parse().unwrap();
    Ok(Arc::new(move |_| {
        Some(RankUpdate {
            progress_pct: Some(RankNumber {
                value: v,
                confidence: 1.0,
            }),
            ..RankUpdate::default()
        })
    }))
}

/// A queue title read that gives its pack's version as the title.
fn fake_queue(dir: &Path) -> Result<ReadFn, String> {
    let v = version(dir, "queue")?;
    Ok(Arc::new(move |_, _| Field {
        value: Some(v.clone()),
        confidence: 1.0,
        bbox: None,
    }))
}

fn fake_heroes(dir: &Path) -> Result<PortraitMatcher, String> {
    version(dir, "heroes")?;
    Ok(PortraitMatcher::load(dir))
}

const FAKE: Loaders = Loaders {
    heroes: fake_heroes,
    rank: fake_rank,
    queue_title: fake_queue,
};

fn env(dir: &Path) -> Env<'_> {
    Env {
        data_dir: dir,
        save_pregame_screens: false,
        poll: POLL,
        rank_env: None,
        queue_env: None,
        loaders: FAKE,
        running: false,
        no_portraits: false,
    }
}

fn rank_of(feed: &Option<RankFeed>) -> i64 {
    let read = feed.as_ref().expect("a rank feed").reader();
    read(&RgbImage::new(1, 1))
        .unwrap()
        .progress_pct
        .unwrap()
        .value
}

fn queue_of(dump: &mut Option<PregameDump>) -> String {
    let feed = dump.as_mut().and_then(PregameDump::queue_feed_mut);
    let read = feed.expect("a queue title feed").reader();
    read(&RgbImage::new(1, 1), Screen::MapVote).value.unwrap()
}

fn queue_dump(dir: &Path) -> Option<PregameDump> {
    let feed = QueueTitleFeed::with_read(fake_queue(dir).unwrap());
    PregameDump::with_readers(false, None, Some(feed), dir, POLL)
}

/// Wait for a load the last [`step`] started to finish (not applied).
fn wait_for_load(live: &LivePacks) {
    for _ in 0..2000 {
        let stage = live.stage.lock().unwrap();
        if !matches!(&*stage, Stage::Loading(flight) if !flight.load.is_finished()) {
            return;
        }
        drop(stage);
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the reload thread did not finish");
}

/// Two ticks between games: the first starts the load, the second swaps.
fn reload_between_games(
    live: &LivePacks,
    dir: &Path,
    dump: &mut Option<PregameDump>,
    rank: &mut Option<RankFeed>,
) {
    step(live, &env(dir), true, dump, rank);
    wait_for_load(live);
    step(live, &env(dir), true, dump, rank);
}

#[test]
fn only_reader_packs_are_marked() {
    let live = LivePacks::new();
    for pack in ["names-v1.tar", "bans-v1.tar", "something-else.tar"] {
        live.mark_installed(pack);
    }
    assert_eq!(live.changed.load(Ordering::SeqCst), 0);
    for pack in [
        HEROES_PACK_NAME,
        HEROES_PORTRAIT_PACK_NAME,
        HEROES_PORTRAIT_1080_PACK_NAME,
        BANS_PICKS_PACK_NAME,
        RANK_PACK_NAME,
        QUEUE_TITLE_PACK_NAME,
    ] {
        live.mark_installed(pack);
    }
    assert_eq!(
        live.changed.load(Ordering::SeqCst),
        HEROES | BANS_PICKS | RANK | QUEUE_TITLE
    );
}

/// Each reader pack, marked alone, marks its own group.
#[test]
fn each_reader_pack_marks_its_group() {
    for (pack, group) in [
        (HEROES_PACK_NAME, HEROES),
        (HEROES_PORTRAIT_PACK_NAME, HEROES),
        (HEROES_PORTRAIT_1080_PACK_NAME, HEROES),
        (BANS_PICKS_PACK_NAME, BANS_PICKS),
        (RANK_PACK_NAME, RANK),
        (QUEUE_TITLE_PACK_NAME, QUEUE_TITLE),
    ] {
        let live = LivePacks::new();
        live.mark_installed(pack);
        assert_eq!(live.changed.load(Ordering::SeqCst), group, "{pack}");
    }
}

#[test]
fn a_newer_pack_installed_mid_run_is_taken_between_games() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "rank", "1");
    publish(dir, "queue", "queue-1");
    publish(dir, "heroes", "1");
    let mut rank = Some(RankFeed::with_read(fake_rank(dir).unwrap()));
    let mut dump = queue_dump(dir);
    let startup = Arc::new(PortraitMatcher::load(dir));
    let live = LivePacks::new();
    assert!(Arc::ptr_eq(&live.portraits(&startup), &startup));

    publish(dir, "rank", "2");
    publish(dir, "queue", "queue-2");
    for pack in [
        RANK_PACK_NAME,
        QUEUE_TITLE_PACK_NAME,
        HEROES_PORTRAIT_PACK_NAME,
    ] {
        live.mark_installed(pack);
    }
    reload_between_games(&live, dir, &mut dump, &mut rank);

    assert_eq!(rank_of(&rank), 2);
    assert_eq!(queue_of(&mut dump), "queue-2");
    let taken = live.portraits(&startup);
    assert!(
        !Arc::ptr_eq(&taken, &startup),
        "the newer hero pack is used"
    );
    assert_eq!(live.changed.load(Ordering::SeqCst), 0);
    // nothing new: the next ticks change nothing
    step(&live, &env(dir), true, &mut dump, &mut rank);
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));
    assert!(Arc::ptr_eq(&live.portraits(&startup), &taken));
}

#[test]
fn no_swap_while_a_game_is_in_progress_it_waits_until_the_game_ends() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "rank", "1");
    let mut rank = Some(RankFeed::with_read(fake_rank(dir).unwrap()));
    let mut dump = None;
    let live = LivePacks::new();
    publish(dir, "rank", "2");
    live.mark_installed(RANK_PACK_NAME);

    // a game is on: nothing is loaded, the mark waits
    step(&live, &env(dir), false, &mut dump, &mut rank);
    assert!(live.game_on(), "the keeper's check waits too");
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));
    assert_eq!(live.changed.load(Ordering::SeqCst), RANK);
    assert_eq!(rank_of(&rank), 1);

    // the load starts between games, and a game starts before it is swapped
    step(&live, &env(dir), true, &mut dump, &mut rank);
    wait_for_load(&live);
    for _ in 0..3 {
        step(&live, &env(dir), false, &mut dump, &mut rank);
        assert_eq!(rank_of(&rank), 1, "never swapped during a game");
    }
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Ready(_)));

    // the game ended: the first tick between games takes it
    step(&live, &env(dir), true, &mut dump, &mut rank);
    assert_eq!(rank_of(&rank), 2);
    assert!(!live.game_on());
}

/// First install: the hero pack comes after the first Tab opened a game.
#[test]
fn the_first_hero_pack_does_not_wait_for_the_game_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "heroes", "1");
    publish(dir, "rank", "2");
    let mut rank = Some(RankFeed::with_read(Arc::new(|_| None)));
    let mut dump = None;
    let startup = Arc::new(PortraitMatcher::load(dir));
    let live = LivePacks::new();
    live.mark_installed(HEROES_PACK_NAME);
    live.mark_installed(RANK_PACK_NAME);
    // With portraits loaded, the newer pack waits.
    step(&live, &env(dir), false, &mut dump, &mut rank);
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));

    let none = Env {
        no_portraits: true,
        ..env(dir)
    };
    step(&live, &none, false, &mut dump, &mut rank);
    wait_for_load(&live);
    step(&live, &none, false, &mut dump, &mut rank);
    assert!(!Arc::ptr_eq(&live.portraits(&startup), &startup), "taken");
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));
    assert_eq!(live.changed.load(Ordering::SeqCst), RANK, "the rest waits");

    // A load started between games: only its portraits are taken in a game.
    let live = LivePacks::new();
    live.mark_installed(HEROES_PACK_NAME);
    live.mark_installed(RANK_PACK_NAME);
    step(&live, &none, true, &mut dump, &mut rank);
    wait_for_load(&live);
    step(&live, &none, false, &mut dump, &mut rank);
    assert!(!Arc::ptr_eq(&live.portraits(&startup), &startup), "taken");
    let read = rank.as_ref().unwrap().reader();
    assert!(read(&RgbImage::new(1, 1)).is_none(), "the old rank pack");
    step(&live, &env(dir), true, &mut dump, &mut rank);
    assert_eq!(rank_of(&rank), 2);
}

#[test]
fn a_held_rank_screen_or_an_open_game_is_not_between_games() {
    let now = Instant::now();
    assert!(is_between_games(false, true, None, None, now));
    assert!(!is_between_games(true, true, None, None, now));
    let mut feed = RankFeed::with_read(Arc::new(|_| None));
    assert!(is_between_games(false, true, None, Some(&feed), now));
    let read = RankUpdate {
        progress_pct: Some(RankNumber {
            value: 40,
            confidence: 0.9,
        }),
        ..RankUpdate::default()
    };
    let at = chrono::Utc::now();
    feed.observe_tick(Some(Some(read)), false, Some("g1"), at, Instant::now());
    assert!(feed.holds_screen());
    assert!(!is_between_games(false, true, None, Some(&feed), now));
}

#[test]
fn a_game_takes_reads_until_its_post_match_grace_ends_or_overwatch_closes() {
    use daemon::session::POST_MATCH_GRACE;
    let now = Instant::now();
    let long_ago = now - POST_MATCH_GRACE - Duration::from_secs(1);
    let recent = now - Duration::from_secs(30);
    // no result yet: it is played
    assert!(takes_reads(false, None, recent, true, now));
    // a result just read: its post-match scoreboard still belongs to it
    assert!(takes_reads(true, Some(now), recent, true, now));
    // past the grace the game waits for its quiet close, and the next
    // game's start screen opens the next game: a reload may run between
    assert!(!takes_reads(true, Some(long_ago), recent, true, now));
    // Overwatch closed, with or without a result read
    assert!(!takes_reads(false, None, recent, false, now));
    assert!(!takes_reads(true, Some(now), recent, false, now));
}

#[test]
fn an_unfinished_game_idle_past_the_session_idle_does_not_hold_a_reload() {
    use daemon::session::UNFINISHED_SESSION_IDLE;
    let now = Instant::now();
    let idle = now - UNFINISHED_SESSION_IDLE - Duration::from_secs(1);
    let recent = now - UNFINISHED_SESSION_IDLE + Duration::from_secs(1);
    assert!(takes_reads(false, None, recent, true, now));
    assert!(!takes_reads(false, None, idle, true, now));
}

#[test]
fn a_broken_new_pack_keeps_the_old_templates() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "rank", "1");
    publish(dir, "queue", "queue-1");
    publish(dir, "heroes", "1");
    let mut rank = Some(RankFeed::with_read(fake_rank(dir).unwrap()));
    let mut dump = queue_dump(dir);
    let startup = Arc::new(PortraitMatcher::load(dir));
    let live = LivePacks::new();
    live.mark_installed(HEROES_PACK_NAME);
    reload_between_games(&live, dir, &mut dump, &mut rank);
    let heroes = live.portraits(&startup);
    assert!(!Arc::ptr_eq(&heroes, &startup));

    for group in ["rank", "queue", "heroes"] {
        publish(dir, group, "broken");
    }
    for pack in [RANK_PACK_NAME, QUEUE_TITLE_PACK_NAME, HEROES_PACK_NAME] {
        live.mark_installed(pack);
    }
    reload_between_games(&live, dir, &mut dump, &mut rank);

    assert_eq!(rank_of(&rank), 1);
    assert_eq!(queue_of(&mut dump), "queue-1");
    assert!(Arc::ptr_eq(&live.portraits(&startup), &heroes));
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));

    // a fixed pack after it is taken
    publish(dir, "rank", "3");
    live.mark_installed(RANK_PACK_NAME);
    reload_between_games(&live, dir, &mut dump, &mut rank);
    assert_eq!(rank_of(&rank), 3);
}

#[test]
fn a_newer_queue_title_pack_is_taken_between_games_and_a_broken_one_keeps_the_feed() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "queue", "6v6 role queue 1");
    let mut dump = queue_dump(dir);
    let mut rank = None;
    let live = LivePacks::new();

    publish(dir, "queue", "6v6 role queue 2");
    live.mark_installed(QUEUE_TITLE_PACK_NAME);
    step(&live, &env(dir), true, &mut dump, &mut rank);
    wait_for_load(&live);
    step(&live, &env(dir), false, &mut dump, &mut rank);
    assert_eq!(queue_of(&mut dump), "6v6 role queue 1", "not during a game");
    step(&live, &env(dir), true, &mut dump, &mut rank);
    assert_eq!(queue_of(&mut dump), "6v6 role queue 2");

    publish(dir, "queue", "broken");
    live.mark_installed(QUEUE_TITLE_PACK_NAME);
    reload_between_games(&live, dir, &mut dump, &mut rank);
    assert_eq!(queue_of(&mut dump), "6v6 role queue 2");
    assert!(rank.is_none(), "no rank pack was installed");
}

#[test]
fn a_rank_or_queue_title_pack_that_came_after_start_makes_its_feed() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let (mut dump, mut rank) = (None, None);
    let live = LivePacks::new();
    publish(dir, "rank", "5");
    publish(dir, "queue", "open queue");
    live.mark_installed(RANK_PACK_NAME);
    live.mark_installed(QUEUE_TITLE_PACK_NAME);

    // config rank_reader off: no feed is made
    reload_between_games(&live, dir, &mut dump, &mut rank);
    assert!(rank.is_none() && dump.is_none());

    // an env override that turns the readers off wins over the config row
    live.set_rank_reader(true);
    live.mark_installed(RANK_PACK_NAME);
    live.mark_installed(QUEUE_TITLE_PACK_NAME);
    let off = Env {
        rank_env: Some(RankSetting::Off),
        queue_env: Some(QueueTitleSetting::Off),
        ..env(dir)
    };
    step(&live, &off, true, &mut dump, &mut rank);
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));
    assert!(rank.is_none() && dump.is_none());

    live.mark_installed(RANK_PACK_NAME);
    live.mark_installed(QUEUE_TITLE_PACK_NAME);
    reload_between_games(&live, dir, &mut dump, &mut rank);
    assert_eq!(rank_of(&rank), 5);
    assert!(dump.as_ref().is_some_and(PregameDump::has_queue_reader));
    assert_eq!(queue_of(&mut dump), "open queue");

    // a saver made for the bans and picks reader alone takes the feed of
    // a queue title pack that came later, and keeps its bans feed
    let bans = BansPicksFeed::with_loader(dir.to_path_buf(), true, blank_loader());
    let mut bans_only = PregameDump::with_readers(false, Some(bans), None, dir, POLL);
    assert!(
        !bans_only
            .as_ref()
            .is_some_and(PregameDump::has_queue_reader)
    );
    publish(dir, "queue", "late queue");
    live.mark_installed(QUEUE_TITLE_PACK_NAME);
    reload_between_games(&live, dir, &mut bans_only, &mut rank);
    assert!(
        bans_only
            .as_ref()
            .is_some_and(PregameDump::has_queue_reader)
    );
    assert_eq!(queue_of(&mut bans_only), "late queue");
    assert!(
        bans_only
            .as_ref()
            .and_then(PregameDump::bans_feed)
            .is_some(),
        "the bans and picks feed stays"
    );
}

/// A bans and picks reader that reads nothing, one per pack version.
struct Blank;

impl Engine for Blank {
    fn vote(&self, _: &RgbImage) -> Option<BanVote> {
        None
    }
    fn select(&self, _: &RgbImage) -> Option<HeroSelect> {
        None
    }
    fn bans(&self, _: &RgbImage, _: &[[u8; 3]]) -> Option<BanResults> {
        None
    }
}

/// A bans and picks loader that hands out a [`Blank`] reader.
fn blank_loader() -> Loader {
    Arc::new(|| -> Result<Arc<dyn Engine>, LoadFailure> { Ok(Arc::new(Blank)) })
}

#[tokio::test]
async fn a_newer_bans_and_picks_pack_replaces_the_reader_and_a_broken_one_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "bans", "1");
    // every engine handed out, by load
    let made: Arc<Mutex<Vec<Arc<dyn Engine>>>> = Arc::default();
    let loader: Loader = Arc::new({
        let (made, dir) = (Arc::clone(&made), dir.to_path_buf());
        move || {
            version(&dir, "bans").map_err(LoadFailure::Failed)?;
            let engine: Arc<dyn Engine> = Arc::new(Blank);
            made.lock().unwrap().push(Arc::clone(&engine));
            Ok(engine)
        }
    });
    let loads = || made.lock().unwrap().len();
    let feed = BansPicksFeed::with_loader(dir.to_path_buf(), true, loader);
    let mut dump = PregameDump::with_readers(false, Some(feed), None, dir, POLL);
    let mut rank = None;
    let bans = |dump: &mut Option<PregameDump>| {
        dump.as_mut()
            .and_then(PregameDump::bans_feed_mut)
            .expect("a bans and picks feed")
            .engine()
            .expect("a reader in use")
    };
    // the first game's read loads version 1 and keeps it
    dump.as_mut()
        .and_then(PregameDump::bans_feed_mut)
        .unwrap()
        .read_now()
        .await;
    assert_eq!(loads(), 1);
    let first = bans(&mut dump);

    publish(dir, "bans", "2");
    let live = LivePacks::new();
    live.mark_installed(BANS_PICKS_PACK_NAME);
    reload_between_games(&live, dir, &mut dump, &mut rank);
    assert_eq!(loads(), 2);
    let second = bans(&mut dump);
    assert!(!Arc::ptr_eq(&first, &second), "the newer pack's reader");
    assert!(Arc::ptr_eq(&second, &made.lock().unwrap()[1]));

    // a pack that does not load keeps the reader and says so in the status
    publish(dir, "bans", "broken");
    live.mark_installed(BANS_PICKS_PACK_NAME);
    reload_between_games(&live, dir, &mut dump, &mut rank);
    assert!(Arc::ptr_eq(&bans(&mut dump), &second));
    let notice = stat_tracker::ocr_status::read_status(dir)
        .unwrap()
        .bans_picks_notice;
    assert!(notice.contains("the pack did not load"), "{notice}");

    // the next game's read uses the kept reader: no load
    dump.as_mut()
        .and_then(PregameDump::bans_feed_mut)
        .unwrap()
        .read_now()
        .await;
    assert_eq!(loads(), 2);
}

/// A queue title only saver, its feed reading `queue-1`.
fn queue_only_dump(dir: &Path) -> PregameDump {
    publish(dir, "queue", "queue-1");
    queue_dump(dir).expect("a saver for the queue title reader")
}

#[test]
fn a_pre_game_on_screen_holds_the_reload_while_overwatch_runs() {
    use daemon::pregame_dump::{PregamePhase, Seen};
    let dir = tempfile::tempdir().unwrap();
    let now = Instant::now();
    // a saver with no pre-game seen and no frames held is between games
    let quiet = queue_only_dump(dir.path());
    assert!(!quiet.in_pregame(now) && !quiet.holds_reader_frames());
    assert!(is_between_games(false, true, Some(&quiet), None, now));

    let mut dump = queue_only_dump(dir.path());
    dump.observe(now, Seen::Phase(PregamePhase::MapVote), None);
    assert!(dump.in_pregame(now), "the map vote is on screen");
    assert!(!dump.holds_reader_frames(), "no frame was fed");
    assert!(
        !is_between_games(false, true, Some(&dump), None, now),
        "a pre-game on screen holds the reload"
    );
    // Overwatch closed: the pre-game it last showed is not on screen
    assert!(is_between_games(false, false, Some(&dump), None, now));

    let mut roster = queue_only_dump(dir.path());
    roster.observe(now, Seen::Roster, None);
    assert!(roster.in_pregame(now), "the roster screen is on");
    assert!(!is_between_games(false, true, Some(&roster), None, now));
    assert!(is_between_games(false, false, Some(&roster), None, now));
}

#[test]
fn held_queue_title_frames_hold_the_reload_inside_the_game_window_only() {
    use daemon::bans_picks::GAME_WINDOW_MINUTES;
    use daemon::pregame_dump::{PregameOp, PregamePhase, PregameShot};
    let dir = tempfile::tempdir().unwrap();
    let now = Instant::now();
    let mut dump = queue_only_dump(dir.path());
    let ban = PregameOp::Save(PregameShot {
        folder: "20261207_1200_g1".to_string(),
        name: PregamePhase::HeroBan.last_name(),
        frame: Arc::new(image::DynamicImage::new_rgb8(64, 36)),
    });
    dump.queue_feed_mut().unwrap().observe(&[ban], None);
    assert!(dump.holds_reader_frames(), "the hero ban frame is held");
    assert!(!dump.in_pregame(now), "no pre-game on screen");
    // a game starting now would take them, Overwatch open or closed
    assert!(!is_between_games(false, true, Some(&dump), None, now));
    assert!(!is_between_games(false, false, Some(&dump), None, now));

    // still inside the window a minute before it ends
    let feed = dump.queue_feed_mut().unwrap();
    feed.age_frames(chrono::Duration::minutes(GAME_WINDOW_MINUTES - 1));
    assert!(dump.holds_reader_frames());
    assert!(!is_between_games(false, false, Some(&dump), None, now));

    // past the window no game starting now takes them
    let feed = dump.queue_feed_mut().unwrap();
    feed.age_frames(chrono::Duration::minutes(2));
    assert!(!dump.holds_reader_frames());
    assert!(is_between_games(false, true, Some(&dump), None, now));
    assert!(is_between_games(false, false, Some(&dump), None, now));
}

#[test]
fn held_bans_and_picks_frames_hold_the_reload_inside_the_game_window_only() {
    use daemon::bans_picks::GAME_WINDOW_MINUTES;
    use daemon::pregame_dump::{PregameOp, PregamePhase, PregameShot};
    let dir = tempfile::tempdir().unwrap();
    let now = Instant::now();
    let feed = BansPicksFeed::with_loader(dir.path().to_path_buf(), true, blank_loader());
    let mut dump = PregameDump::with_readers(false, Some(feed), None, dir.path(), POLL)
        .expect("a saver for the bans and picks reader");
    // no queue title feed: only the bans and picks half can hold
    assert!(!dump.has_queue_reader());
    assert!(!dump.holds_reader_frames(), "no frame was fed");
    assert!(is_between_games(false, true, Some(&dump), None, now));
    let ban = PregameOp::Save(PregameShot {
        folder: "20261207_1200_g1".to_string(),
        name: PregamePhase::HeroBan.last_name(),
        frame: Arc::new(image::DynamicImage::new_rgb8(64, 36)),
    });
    dump.bans_feed_mut().unwrap().observe(&[ban]);
    assert!(dump.holds_reader_frames(), "the hero ban frame is held");
    assert!(!dump.in_pregame(now), "no pre-game on screen");
    // a game starting now would take them, Overwatch open or closed
    assert!(!is_between_games(false, true, Some(&dump), None, now));
    assert!(!is_between_games(false, false, Some(&dump), None, now));

    // still inside the window a minute before it ends
    let feed = dump.bans_feed_mut().unwrap();
    feed.age_frames(chrono::Duration::minutes(GAME_WINDOW_MINUTES - 1));
    assert!(dump.holds_reader_frames());
    assert!(!is_between_games(false, false, Some(&dump), None, now));

    // past the window no game starting now takes them
    let feed = dump.bans_feed_mut().unwrap();
    feed.age_frames(chrono::Duration::minutes(2));
    assert!(!dump.holds_reader_frames());
    assert!(is_between_games(false, true, Some(&dump), None, now));
    assert!(is_between_games(false, false, Some(&dump), None, now));
}

/// [`between_games`] on the daemon's [`LIVE_PACKS`]: whether its tick saw
/// a game on. Only this test ticks it; nothing is marked, so no load runs.
fn game_on_after_tick(ctx: &DaemonCtx, game: Option<ActiveGame>, running: bool) -> bool {
    let st = crate::main_tests::session(game, Instant::now());
    let (mut dump, mut rank) = (None, None);
    between_games(ctx, &st, running, &mut dump, &mut rank);
    LIVE_PACKS.game_on()
}

#[tokio::test]
async fn the_command_tick_holds_the_reload_while_the_open_game_takes_reads() {
    use crate::main_tests::{game, o8_ctx};
    use daemon::session::POST_MATCH_GRACE;
    use detect::MatchOutcome::{Unknown, Victory};
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), false).await;
    // put back what the static held, even when an assert fails
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            LIVE_PACKS.game_on.store(self.0, Ordering::Relaxed);
        }
    }
    let _restore = Restore(LIVE_PACKS.game_on());
    let now = Instant::now();
    let past_grace = POST_MATCH_GRACE.as_secs() + 5;

    // played, no result yet, Overwatch running: the game is open
    assert!(game_on_after_tick(
        &ctx,
        Some(game(Unknown, None, now)),
        true
    ));
    // a result just read: its post-match scoreboard still belongs to it
    assert!(game_on_after_tick(
        &ctx,
        Some(game(Victory, Some(0), now)),
        true
    ));
    // past the grace, Overwatch closed, or no game: between games
    let past = game(Victory, Some(past_grace), now);
    assert!(!game_on_after_tick(&ctx, Some(past), true));
    assert!(!game_on_after_tick(
        &ctx,
        Some(game(Unknown, None, now)),
        false
    ));
    assert!(!game_on_after_tick(&ctx, None, true));
    // an unfinished game idle past UNFINISHED_SESSION_IDLE: reload may run
    let mut idle = game(Unknown, None, now);
    idle.last_activity = now - daemon::session::UNFINISHED_SESSION_IDLE - Duration::from_secs(1);
    assert!(!game_on_after_tick(&ctx, Some(idle), true));
    assert!(matches!(*LIVE_PACKS.stage.lock().unwrap(), Stage::Idle));
}

#[test]
fn a_hero_pack_with_no_loadable_portrait_does_not_load() {
    let empty = tempfile::tempdir().unwrap();
    assert!(load_heroes(empty.path()).is_err(), "no pack at all");
    let junk = tempfile::tempdir().unwrap();
    let pack = junk.path().join("templates").join("heroes-v2");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("ana.png"), b"not a png").unwrap();
    assert!(
        load_heroes(junk.path()).is_err(),
        "a pack whose png does not load is no pack"
    );
}

#[test]
fn a_hero_pack_that_does_not_load_keeps_the_working_matcher() {
    use daemon::tests_report_kit::Logged;
    let good = tempfile::tempdir().unwrap();
    RgbImage::from_pixel(32, 32, image::Rgb([200, 40, 40]))
        .save(good.path().join("ana.png"))
        .unwrap();
    let startup = Arc::new(PortraitMatcher::load(good.path()));
    assert!(!startup.is_empty(), "the matcher in use works");

    let broken = tempfile::tempdir().unwrap();
    let pack = broken.path().join("templates").join("heroes-v2");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("ana.png"), b"not a png").unwrap();
    let real = Env {
        loaders: REAL,
        ..env(broken.path())
    };
    let live = LivePacks::new();
    let (mut dump, mut rank) = (None, None);
    live.mark_installed(HEROES_PORTRAIT_PACK_NAME);
    let log = Logged::warnings();
    log.during(|| {
        step(&live, &real, true, &mut dump, &mut rank);
        wait_for_load(&live);
        step(&live, &real, true, &mut dump, &mut rank);
    });

    assert!(Arc::ptr_eq(&live.portraits(&startup), &startup));
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));
    let warned = log.warned("hero portraits: the new pack did not load");
    assert_eq!(warned.len(), 1, "{:?}", log.all());
    assert!(warned[0].contains("no hero portrait loaded"), "{warned:?}");
}

/// A queue title read the reload takes says so in the log. The saver here
/// can be made, so the read is taken.
#[test]
fn a_late_queue_title_pack_that_is_taken_logs_that_it_was_taken() {
    use daemon::tests_report_kit::Logged;
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let live = LivePacks::new();
    live.set_rank_reader(true);
    publish(dir, "queue", "late queue");
    live.mark_installed(QUEUE_TITLE_PACK_NAME);
    let (mut dump, mut rank) = (None, None);
    let log = Logged::at(tracing::Level::INFO);
    log.during(|| reload_between_games(&live, dir, &mut dump, &mut rank));
    assert!(dump.as_ref().is_some_and(PregameDump::has_queue_reader));
    assert_eq!(queue_of(&mut dump), "late queue");
    let all = log.all();
    assert!(
        all.iter()
            .any(|l| l.contains("queue title: newer pack taken between games")),
        "{all:?}"
    );
    assert!(
        !all.iter().any(|l| l.contains("no saver could be made")),
        "{all:?}"
    );
}

#[test]
fn a_late_queue_title_feed_is_not_made_while_overwatch_runs_and_no_saver_exists() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let live = LivePacks::new();
    live.set_rank_reader(true);
    publish(dir, "queue", "late queue");
    live.mark_installed(QUEUE_TITLE_PACK_NAME);
    let (mut dump, mut rank) = (None, None);
    let running = Env {
        running: true,
        ..env(dir)
    };
    step(&live, &running, true, &mut dump, &mut rank);
    assert!(
        matches!(*live.stage.lock().unwrap(), Stage::Idle),
        "no load starts while Overwatch runs and no saver exists"
    );
    assert!(
        dump.is_none(),
        "no saver while Overwatch runs and none exists"
    );
    assert_eq!(live.changed.load(Ordering::SeqCst), QUEUE_TITLE);

    // another command tick while Overwatch is still running
    step(&live, &running, true, &mut dump, &mut rank);
    assert!(
        matches!(*live.stage.lock().unwrap(), Stage::Idle),
        "the next tick still does not start a load"
    );
    assert!(dump.is_none());
    assert_eq!(live.changed.load(Ordering::SeqCst), QUEUE_TITLE);

    reload_between_games(&live, dir, &mut dump, &mut rank);
    assert!(dump.as_ref().is_some_and(PregameDump::has_queue_reader));
    assert_eq!(queue_of(&mut dump), "late queue");
    assert_eq!(live.changed.load(Ordering::SeqCst), 0);
}

#[test]
fn a_panicked_reload_thread_re_marks_its_groups_once() {
    fn boom(_: &Path) -> Result<RankReadFn, String> {
        panic!("reload");
    }
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "rank", "1");
    let mut rank = Some(RankFeed::with_read(fake_rank(dir).unwrap()));
    let mut dump = None;
    let live = LivePacks::new();
    live.mark_installed(RANK_PACK_NAME);
    let panic_env = Env {
        loaders: Loaders { rank: boom, ..FAKE },
        ..env(dir)
    };
    step(&live, &panic_env, true, &mut dump, &mut rank);
    wait_for_load(&live);
    step(&live, &panic_env, true, &mut dump, &mut rank);
    assert!(
        matches!(*live.stage.lock().unwrap(), Stage::Loading(_)),
        "retried once"
    );
    assert_eq!(rank_of(&rank), 1);

    wait_for_load(&live);
    step(&live, &panic_env, true, &mut dump, &mut rank);
    assert_eq!(
        live.changed.load(Ordering::SeqCst),
        0,
        "a second panic waits for a restart"
    );
    assert!(matches!(*live.stage.lock().unwrap(), Stage::Idle));
}

#[test]
fn a_reload_thread_past_its_bound_is_abandoned_and_retried_once() {
    fn slow(dir: &Path) -> Result<RankReadFn, String> {
        std::thread::sleep(Duration::from_millis(250));
        fake_rank(dir)
    }
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    publish(dir, "rank", "1");
    let mut rank = Some(RankFeed::with_read(fake_rank(dir).unwrap()));
    let mut dump = None;
    let live = LivePacks::new();
    *live.load_limit.lock().unwrap() = Duration::from_millis(20);
    live.mark_installed(RANK_PACK_NAME);
    let slow_env = Env {
        loaders: Loaders { rank: slow, ..FAKE },
        ..env(dir)
    };
    step(&live, &slow_env, true, &mut dump, &mut rank);
    std::thread::sleep(Duration::from_millis(50));
    step(&live, &slow_env, true, &mut dump, &mut rank);
    assert!(
        matches!(*live.stage.lock().unwrap(), Stage::Loading(_)),
        "the timed-out load is retried once"
    );
    assert_eq!(rank_of(&rank), 1);
}

#[test]
fn load_heroes_does_not_run_the_seed_migration() {
    let dir = tempfile::tempdir().unwrap();
    let portraits = dir.path().join("portraits");
    std::fs::create_dir_all(&portraits).unwrap();
    std::fs::write(portraits.join("ana.png"), b"old unpack").unwrap();
    let pack = dir.path().join("templates").join("heroes");
    std::fs::create_dir_all(&pack).unwrap();
    RgbImage::from_pixel(32, 32, image::Rgb([200, 40, 40]))
        .save(pack.join("ana.png"))
        .unwrap();
    assert!(load_heroes(dir.path()).is_ok());
    assert!(
        portraits.join("ana.png").exists(),
        "reload does not move portrait seeds"
    );
}

#[test]
fn hero_folder_stamps_change_when_a_folder_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path().join("templates").join("heroes");
    std::fs::create_dir_all(&pack).unwrap();
    let before = hero_folder_stamps(dir.path());
    let other = dir.path().join("templates").join("heroes-next");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::rename(&pack, dir.path().join("templates").join("heroes-old")).unwrap();
    std::fs::rename(&other, &pack).unwrap();
    assert_ne!(hero_folder_stamps(dir.path()), before);
}

#[test]
fn pack_reload_is_wired_into_the_daemon_loop_hook_and_tab_capture() {
    let event_loop = include_str!("event_loop.rs");
    let lifecycle = include_str!("lifecycle.rs");
    let grab = include_str!("tab/grab.rs");
    assert!(
        event_loop.contains("daemon::pack_reload::between_games"),
        "the command tick applies pack reloads"
    );
    assert!(
        lifecycle.contains("LIVE_PACKS.mark_installed(installed.name)"),
        "the install hook marks reader packs"
    );
    assert!(
        lifecycle.contains("LIVE_PACKS.game_on()"),
        "the hourly check reads the game gate"
    );
    assert!(
        lifecycle.contains("LIVE_PACKS.set_rank_reader(config.rank_reader)"),
        "rank_reader is stored for a late pack"
    );
    assert!(
        grab.contains("daemon::pack_reload::portrait_matcher"),
        "Tab capture uses the matcher taken last"
    );
}
