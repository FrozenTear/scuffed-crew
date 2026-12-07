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
        if !matches!(&*stage, Stage::Loading(load) if !load.is_finished()) {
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
    feed.observe_tick(Some(Some(read)), false, Some("g1"), at);
    assert!(feed.holds_screen());
    assert!(!is_between_games(false, true, None, Some(&feed), now));
}

#[test]
fn a_game_takes_reads_until_its_post_match_grace_ends_or_overwatch_closes() {
    use daemon::session::POST_MATCH_GRACE;
    let now = Instant::now();
    let long_ago = now - POST_MATCH_GRACE - Duration::from_secs(1);
    // no result yet: it is played
    assert!(takes_reads(false, None, true, now));
    // a result just read: its post-match scoreboard still belongs to it
    assert!(takes_reads(true, Some(now), true, now));
    // past the grace the game waits for its quiet close, and the next
    // game's start screen opens the next game: a reload may run between
    assert!(!takes_reads(true, Some(long_ago), true, now));
    // Overwatch closed, with or without a result read
    assert!(!takes_reads(false, None, false, now));
    assert!(!takes_reads(true, Some(now), false, now));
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
