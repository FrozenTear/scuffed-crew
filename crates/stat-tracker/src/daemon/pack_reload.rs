//! Reader packs that the pack keeper installs while the daemon runs are
//! taken without a restart.
//!
//! The keeper's install hook only marks the pack's group as changed
//! ([`LivePacks::mark_installed`]): cheap, and safe from its task. The
//! daemon loop's command tick ([`between_games`]) does the rest, and only
//! between games. That means no game open, no rank screen held, no
//! pre-game on screen, and no bans and picks or queue title frames held that a
//! game could still take. Between games it starts one load thread for the
//! marked groups. Once that load is done, and if it is still between games,
//! it swaps the new templates in. A game that starts while the load runs
//! keeps the old templates until it ends.
//!
//! A pack that does not load leaves the old templates in place. The tracker
//! logs a WARN and shows the warning a missing pack shows: the bans and
//! picks notice in the status file, or the app's rank pack warning, which
//! loads the packs on disk. Games still record.
//!
//! Covered: the hero portrait matcher (heroes-v1, heroes-v2,
//! heroes-v2-1080), bans-picks-v1, rank-v1 and queue-title-v1. names-v1
//! has its own reload ([`reload_names_after_install`]). The new reader's
//! hero set re-reads its folders by itself (`shadow::heroes::LiveHeroSet`).

use crate::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use daemon::bans_picks::{Engine, LoadFailure, Loader};
use daemon::pregame_dump::PregameDump;
use daemon::queue_title::{QueueTitleFeed, ReadFn};
use daemon::rank::{RankFeed, RankReadFn};
use detect::hero_portrait::PortraitMatcher;
use stat_tracker::packs::layout::{
    BANS_PICKS_PACK_NAME, HEROES_PACK_NAME, HEROES_PORTRAIT_1080_PACK_NAME,
    HEROES_PORTRAIT_PACK_NAME, QUEUE_TITLE_PACK_NAME, RANK_PACK_NAME,
};
use stat_tracker::shadow::queue_title::QueueTitleSetting;
use stat_tracker::shadow::rank::RankSetting;

const HEROES: u8 = 1;
const BANS_PICKS: u8 = 1 << 1;
const RANK: u8 = 1 << 2;
const QUEUE_TITLE: u8 = 1 << 3;

/// The group an installed pack changes; 0 for a pack this module does not
/// reload.
fn group_of(pack: &str) -> u8 {
    match pack {
        HEROES_PACK_NAME | HEROES_PORTRAIT_PACK_NAME | HEROES_PORTRAIT_1080_PACK_NAME => HEROES,
        BANS_PICKS_PACK_NAME => BANS_PICKS,
        RANK_PACK_NAME => RANK,
        QUEUE_TITLE_PACK_NAME => QUEUE_TITLE,
        _ => 0,
    }
}

/// The daemon's one [`LivePacks`]: the keeper's hook marks it, the loop's
/// command tick applies it, and the Tab capture reads its portraits.
pub(crate) static LIVE_PACKS: LivePacks = LivePacks::new();

/// What the keeper's hook and the daemon loop share.
pub(crate) struct LivePacks {
    /// Groups installed since the last load started.
    changed: AtomicU8,
    /// Not between games at the last command tick: the keeper's check for
    /// newer packs waits ([`stat_tracker::packs::Recheck`]).
    game_on: AtomicBool,
    /// Config `rank_reader`, for a rank or queue title feed made after
    /// start because its pack came later.
    rank_reader: AtomicBool,
    /// The portrait matcher taken after start; `None` until one is.
    portraits: RwLock<Option<Arc<PortraitMatcher>>>,
    stage: Mutex<Stage>,
    /// The reload thread failed to start and its WARN was logged. Logged
    /// once until a thread starts.
    spawn_warned: AtomicBool,
}

enum Stage {
    Idle,
    Loading(std::thread::JoinHandle<Loaded>),
    Ready(Loaded),
}

/// One load's results, by group: `None` for a group not loaded.
#[derive(Default)]
struct Loaded {
    heroes: Option<Result<PortraitMatcher, String>>,
    bans_picks: Option<Result<Arc<dyn Engine>, LoadFailure>>,
    rank: Option<Result<RankReadFn, String>>,
    queue_title: Option<Result<ReadFn, String>>,
}

/// How each group's pack is loaded; tests swap these.
#[derive(Clone, Copy)]
struct Loaders {
    heroes: fn(&Path) -> Result<PortraitMatcher, String>,
    rank: fn(&Path) -> Result<RankReadFn, String>,
    queue_title: fn(&Path) -> Result<ReadFn, String>,
}

const REAL: Loaders = Loaders {
    heroes: load_heroes,
    rank: load_rank,
    queue_title: load_queue_title,
};

fn load_rank(data_dir: &Path) -> Result<RankReadFn, String> {
    daemon::rank::load_read(data_dir).map_err(|e| e.to_string())
}

fn load_queue_title(data_dir: &Path) -> Result<ReadFn, String> {
    stat_tracker::shadow::queue_title::Reader::load(data_dir)
        .map(daemon::queue_title::read_fn)
        .map_err(|e| e.to_string())
}

/// The hero packs as the startup matcher loads them. No portrait at all is
/// a pack that did not load: the matcher it replaces is kept.
fn load_heroes(data_dir: &Path) -> Result<PortraitMatcher, String> {
    let matcher = PortraitMatcher::load_installed(data_dir);
    if matcher.is_empty() {
        return Err("no hero portrait loaded".to_string());
    }
    Ok(matcher)
}

/// What a load or a swap needs from the daemon besides the feeds.
struct Env<'a> {
    data_dir: &'a Path,
    /// `debug_save_pregame_screens`, for a saver made for a late queue
    /// title feed.
    save_pregame_screens: bool,
    poll: Duration,
    /// The env overrides of the rank and queue title readers.
    rank_env: Option<RankSetting>,
    queue_env: Option<QueueTitleSetting>,
    loaders: Loaders,
}

impl LivePacks {
    pub(crate) const fn new() -> Self {
        Self {
            changed: AtomicU8::new(0),
            game_on: AtomicBool::new(false),
            rank_reader: AtomicBool::new(false),
            portraits: RwLock::new(None),
            stage: Mutex::new(Stage::Idle),
            spawn_warned: AtomicBool::new(false),
        }
    }

    /// The keeper's install hook: `pack` (an [`InstalledPack`] name) is in
    /// place. Only marks it; the loop loads it between games.
    ///
    /// [`InstalledPack`]: stat_tracker::packs::InstalledPack
    pub(crate) fn mark_installed(&self, pack: &str) {
        let group = group_of(pack);
        if group != 0 {
            self.changed.fetch_or(group, Ordering::SeqCst);
        }
    }

    /// A game is in progress (or a reader holds its screens), as the last
    /// command tick saw it: the keeper holds a check for newer packs.
    pub(crate) fn game_on(&self) -> bool {
        self.game_on.load(Ordering::Relaxed)
    }

    /// Config `rank_reader`, set once at start.
    pub(crate) fn set_rank_reader(&self, on: bool) {
        self.rank_reader.store(on, Ordering::Relaxed);
    }

    /// The portrait matcher to use now: the one taken last, else `startup`.
    pub(crate) fn portraits(&self, startup: &Arc<PortraitMatcher>) -> Arc<PortraitMatcher> {
        self.portraits
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| Arc::clone(startup))
    }
}

/// The portrait matcher for a Tab capture ([`LIVE_PACKS`]).
pub(crate) fn portrait_matcher(startup: &Arc<PortraitMatcher>) -> Arc<PortraitMatcher> {
    LIVE_PACKS.portraits(startup)
}

/// The daemon loop's command tick: start a load of the packs installed
/// since the last one, or swap a finished load in, only between games.
/// `running` is the game gate: Overwatch is running.
pub(crate) fn between_games(
    ctx: &DaemonCtx,
    st: &SessionState,
    running: bool,
    pregame_dump: &mut Option<PregameDump>,
    rank_feed: &mut Option<RankFeed>,
) {
    let now = Instant::now();
    let game_open = st
        .active_game
        .as_ref()
        .is_some_and(|game| takes_reads(game.finished(), game.outcome_recorded_at, running, now));
    let idle = is_between_games(
        game_open,
        running,
        pregame_dump.as_ref(),
        rank_feed.as_ref(),
        now,
    );
    let env = Env {
        data_dir: &ctx.data_dir,
        save_pregame_screens: ctx.save_pregame_screens,
        poll: ctx.auto_detect.poll_interval(ctx.use_new_reader),
        rank_env: RankSetting::env_override(),
        queue_env: QueueTitleSetting::env_override(),
        loaders: REAL,
    };
    step(&LIVE_PACKS, &env, idle, pregame_dump, rank_feed);
}

/// Whether the open game can still take a read: Overwatch runs, and the
/// game has no result yet or is inside the post-match grace, when its
/// post-match scoreboard still belongs to it. A finished game stays open
/// until the quiet close (minutes), but past the grace it does not hold a
/// reload back. A game with no result does, while Overwatch runs: it holds
/// the swap and the keeper's check for newer packs until the next game
/// boundary closes it, Overwatch closes, or the command tick closes it
/// (`UNFINISHED_SESSION_MAX`, 6 h with no activity).
fn takes_reads(finished: bool, outcome_at: Option<Instant>, running: bool, now: Instant) -> bool {
    running
        && (!finished
            || outcome_at.is_none_or(|at| {
                now.saturating_duration_since(at) < daemon::session::POST_MATCH_GRACE
            }))
}

/// No game takes reads, and no reader holds a screen or frames a game
/// could still take. With Overwatch closed, no pre-game is on screen.
fn is_between_games(
    game_open: bool,
    running: bool,
    pregame_dump: Option<&PregameDump>,
    rank_feed: Option<&RankFeed>,
    now: Instant,
) -> bool {
    !game_open
        && !rank_feed.is_some_and(RankFeed::holds_screen)
        && !pregame_dump
            .is_some_and(|dump| (running && dump.in_pregame(now)) || dump.holds_reader_frames())
}

fn step(
    live: &LivePacks,
    env: &Env<'_>,
    idle: bool,
    pregame_dump: &mut Option<PregameDump>,
    rank_feed: &mut Option<RankFeed>,
) {
    live.game_on.store(!idle, Ordering::Relaxed);
    let mut stage = live.stage.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(&*stage, Stage::Loading(load) if load.is_finished())
        && let Stage::Loading(load) = std::mem::replace(&mut *stage, Stage::Idle)
    {
        match load.join() {
            Ok(loaded) => *stage = Stage::Ready(loaded),
            Err(_) => {
                tracing::warn!(target: "scuffed_stat_tracker", "reader packs: the reload thread panicked; the tracker keeps the packs it has");
            }
        }
    }
    if !idle {
        return;
    }
    match std::mem::replace(&mut *stage, Stage::Idle) {
        Stage::Ready(loaded) => apply(live, env, loaded, pregame_dump, rank_feed),
        Stage::Loading(load) => *stage = Stage::Loading(load),
        Stage::Idle => {
            let groups = live.changed.swap(0, Ordering::SeqCst);
            if groups != 0
                && let Some(load) =
                    start_load(live, env, groups, pregame_dump.as_ref(), rank_feed.as_ref())
            {
                *stage = Stage::Loading(load);
            }
        }
    }
}

/// One thread that loads `groups`, skipping a group whose reader is off.
/// `None` when nothing is left to load, or the thread did not start (the
/// groups are marked again, for the next tick).
fn start_load(
    live: &LivePacks,
    env: &Env<'_>,
    groups: u8,
    pregame_dump: Option<&PregameDump>,
    rank_feed: Option<&RankFeed>,
) -> Option<std::thread::JoinHandle<Loaded>> {
    let rank_reader = live.rank_reader.load(Ordering::Relaxed);
    let heroes = groups & HEROES != 0;
    let bans: Option<Loader> = (groups & BANS_PICKS != 0)
        .then(|| pregame_dump.and_then(PregameDump::bans_feed))
        .flatten()
        .map(daemon::bans_picks::BansPicksFeed::loader);
    let rank = groups & RANK != 0
        && (rank_feed.is_some() || RankSetting::for_config(rank_reader, env.rank_env).is_on());
    let queue = groups & QUEUE_TITLE != 0
        && (pregame_dump.is_some_and(PregameDump::has_queue_reader)
            || QueueTitleSetting::for_config(rank_reader, env.queue_env).is_on());
    if !heroes && bans.is_none() && !rank && !queue {
        return None;
    }
    let (dir, loaders) = (env.data_dir.to_path_buf(), env.loaders);
    let started = std::thread::Builder::new()
        .name("reader-pack-reload".to_string())
        .spawn(move || Loaded {
            heroes: heroes.then(|| (loaders.heroes)(&dir)),
            bans_picks: bans.map(|load| load()),
            rank: rank.then(|| (loaders.rank)(&dir)),
            queue_title: queue.then(|| (loaders.queue_title)(&dir)),
        });
    match started {
        Ok(load) => {
            live.spawn_warned.store(false, Ordering::Relaxed);
            Some(load)
        }
        Err(e) => {
            if !live.spawn_warned.swap(true, Ordering::Relaxed) {
                tracing::warn!(target: "scuffed_stat_tracker", error = %e, "reader packs: the reload thread did not start; the tracker tries again");
            }
            live.changed.fetch_or(groups, Ordering::SeqCst);
            None
        }
    }
}

/// Swap in what loaded; keep what is there for what did not.
fn apply(
    live: &LivePacks,
    env: &Env<'_>,
    loaded: Loaded,
    pregame_dump: &mut Option<PregameDump>,
    rank_feed: &mut Option<RankFeed>,
) {
    const KEPT: &str = "the tracker keeps the pack it has";
    match loaded.heroes {
        Some(Ok(matcher)) => {
            *live.portraits.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(matcher));
            tracing::info!(target: "scuffed_stat_tracker", "hero portraits: newer pack taken between games");
        }
        Some(Err(e)) => {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, "hero portraits: the new pack did not load; {KEPT}");
        }
        None => {}
    }
    let bans_feed = pregame_dump.as_mut().and_then(PregameDump::bans_feed_mut);
    match (loaded.bans_picks, bans_feed) {
        (Some(Ok(engine)), Some(feed)) => {
            feed.set_engine(engine);
            tracing::info!(target: "scuffed_stat_tracker", "bans and picks: newer pack taken between games");
        }
        (Some(Err(failure)), Some(feed)) => {
            tracing::warn!(target: "scuffed_stat_tracker", error = ?failure, "bans and picks: the new pack did not load; {KEPT}");
            feed.publish_load_failure(&failure);
        }
        _ => {}
    }
    match loaded.rank {
        Some(Ok(read)) => {
            match rank_feed {
                Some(feed) => feed.set_read(read),
                None => *rank_feed = Some(RankFeed::with_read(read)),
            }
            tracing::info!(target: "scuffed_stat_tracker", "rank update: newer pack taken between games");
        }
        Some(Err(e)) => {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, "rank update: the new pack did not load; {KEPT}");
        }
        None => {}
    }
    match loaded.queue_title {
        Some(Ok(read)) => {
            if set_queue_read(env, read, pregame_dump) {
                tracing::info!(target: "scuffed_stat_tracker", "queue title: newer pack taken between games");
            } else {
                tracing::warn!(target: "scuffed_stat_tracker", "queue title: the newer pack loaded, but no saver could be made for it; the read is not taken");
            }
        }
        Some(Err(e)) => {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, "queue title: the new pack did not load; {KEPT}");
        }
        None => {}
    }
}

/// The queue title feed takes `read`; with no feed (its pack came after
/// start) one is made, and with no saver a saver for it alone. False when
/// that saver could not be made, so the read was dropped.
fn set_queue_read(env: &Env<'_>, read: ReadFn, pregame_dump: &mut Option<PregameDump>) -> bool {
    match pregame_dump {
        Some(dump) => match dump.queue_feed_mut() {
            Some(feed) => feed.set_read(read),
            None => dump.set_queue_feed(QueueTitleFeed::with_read(read)),
        },
        None => {
            *pregame_dump = PregameDump::with_readers(
                env.save_pregame_screens,
                None,
                Some(QueueTitleFeed::with_read(read)),
                env.data_dir,
                env.poll,
            );
            return pregame_dump.is_some();
        }
    }
    true
}

#[cfg(test)]
#[path = "tests_pack_reload.rs"]
mod tests;
