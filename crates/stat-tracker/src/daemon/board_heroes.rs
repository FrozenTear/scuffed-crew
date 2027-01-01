//! Tab board teammate hero reader (`board-v1`) on the capture path.
//!
//! Off unless config `board_hero_reader` or
//! [`stat_tracker::board_hero_setting::ENV`] turns it on. The matcher runs
//! on a background thread, the same way the shadow worker does: capture
//! never waits. Persistence of `teammate_heroes` is serialized on that
//! worker and again at insert, so a finished board read is never lost to
//! attach-before-insert, a stale snapshot, or an out-of-order write.
//! Enemy heroes are saved from the same read only when config
//! `save_enemy_heroes` is also on. A missing own row skips the teammate
//! list and still stores enemy slots, because the board read already
//! marks which slots are Enemy.
//! A missing pack, a busy worker, a reader miss or a failed privacy check
//! logs a warning and the game is still recorded.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use image::{DynamicImage, RgbImage};
use tokio::sync::mpsc::{Sender, error::TrySendError};

use stat_tracker::board_hero_setting::BoardHeroSetting;
use stat_tracker::board_heroes_game::GameBoardHeroes;
use stat_tracker::enemy_heroes_game::GameEnemyHeroes;
use stat_tracker::shadow::board_heroes::{BoardHeroRead, read_board_heroes};
use stat_tracker::shadow::heroes::{HeroDirs, LiveHeroSet};
use stat_tracker::teammate_heroes::BoardHeroes;

use crate::*;

/// The running feed's aggregation and persist lock, so game close can
/// store a best-guess row with the latest board read.
static LIVE: Mutex<Option<LivePersist>> = Mutex::new(None);

#[derive(Clone)]
struct LivePersist {
    games: Arc<Mutex<HashMap<String, GameBoardHeroes>>>,
    enemy_games: Arc<Mutex<HashMap<String, GameEnemyHeroes>>>,
    persist: Arc<tokio::sync::Mutex<()>>,
    save_enemy: bool,
}

fn live_persist() -> Option<LivePersist> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn install_live(feed: &BoardHeroFeed) {
    *LIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(live_of(feed));
}

fn live_of(feed: &BoardHeroFeed) -> LivePersist {
    LivePersist {
        games: Arc::clone(&feed.games),
        enemy_games: Arc::clone(&feed.enemy_games),
        persist: Arc::clone(&feed.persist),
        save_enemy: feed.save_enemy,
    }
}

struct Job {
    session: String,
    image: RgbImage,
    /// The Tab's own team size. A board read at another size is dropped.
    team_size: usize,
    own_hero: Option<String>,
    /// `None` when the Tab was not sure which row is the member's.
    own_row: Option<usize>,
}

/// Handle to the running reader. `None` on [`DaemonCtx`] when the switch is
/// off: no thread, no pack load, no frame read.
pub(crate) struct BoardHeroFeed {
    tx: Sender<Job>,
    games: Arc<Mutex<HashMap<String, GameBoardHeroes>>>,
    enemy_games: Arc<Mutex<HashMap<String, GameEnemyHeroes>>>,
    persist: Arc<tokio::sync::Mutex<()>>,
    save_enemy: bool,
}

impl BoardHeroFeed {
    /// The feed when config or the env override turns the reader on.
    pub(crate) fn for_config(
        board_hero_reader: bool,
        save_enemy_heroes: bool,
        data_dir: &std::path::Path,
        store: storage::LocalStore,
    ) -> Option<Self> {
        let env = BoardHeroSetting::env_override();
        let setting = BoardHeroSetting::for_config(board_hero_reader, env);
        if setting.is_on() {
            tracing::info!(
                target: "scuffed_stat_tracker",
                config = board_hero_reader,
                env = ?env,
                "board hero reader: on"
            );
        } else {
            tracing::info!(
                target: "scuffed_stat_tracker",
                config = board_hero_reader,
                env = ?env,
                "board hero reader: off"
            );
            if save_enemy_heroes {
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    "save enemy heroes is on, but the Tab board hero reader is off, so enemy heroes are not stored"
                );
            }
            return None;
        }
        let save_enemy = stat_tracker::enemy_hero_setting::saving_on(save_enemy_heroes, setting);
        if save_enemy {
            tracing::info!(
                target: "scuffed_stat_tracker",
                "save enemy heroes: on"
            );
        } else {
            tracing::info!(
                target: "scuffed_stat_tracker",
                "save enemy heroes: off"
            );
        }
        Self::start(data_dir, store, save_enemy)
    }

    fn start(
        data_dir: &std::path::Path,
        store: storage::LocalStore,
        save_enemy: bool,
    ) -> Option<Self> {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Job>(1);
        let games = Arc::new(Mutex::new(HashMap::new()));
        let enemy_games = Arc::new(Mutex::new(HashMap::new()));
        let persist = Arc::new(tokio::sync::Mutex::new(()));
        let worker_games = Arc::clone(&games);
        let worker_enemy = Arc::clone(&enemy_games);
        let worker_persist = Arc::clone(&persist);
        let data_dir = data_dir.to_path_buf();
        let handle = tokio::runtime::Handle::try_current().ok();
        let spawned = std::thread::Builder::new()
            .name("board-heroes".into())
            .spawn(move || {
                let live = LiveHeroSet::load(HeroDirs::in_data_dir(&data_dir));
                while let Some(job) = rx.blocking_recv() {
                    run_job(&live, &worker_games, &worker_enemy, save_enemy, &job);
                    if let Some(handle) = handle.as_ref() {
                        let store = store.clone();
                        let data_dir = data_dir.clone();
                        let session = job.session.clone();
                        let games = Arc::clone(&worker_games);
                        let enemy_games = Arc::clone(&worker_enemy);
                        let persist = Arc::clone(&worker_persist);
                        handle.block_on(async move {
                            persist_latest(
                                &persist,
                                &games,
                                &enemy_games,
                                save_enemy,
                                &store,
                                &data_dir,
                                &session,
                            )
                            .await;
                        });
                    }
                }
            });
        match spawned {
            Ok(_) => {
                let feed = Self {
                    tx,
                    games,
                    enemy_games,
                    persist,
                    save_enemy,
                };
                install_live(&feed);
                Some(feed)
            }
            Err(e) => {
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    error = %e,
                    "board hero reader failed to start, games still record"
                );
                None
            }
        }
    }

    /// Queue a board without blocking. A busy worker drops the board and
    /// the game still records. `job` copies the whole frame, so it runs only
    /// once the queue has room.
    fn submit(&self, session: &str, job: impl FnOnce() -> Job) {
        match self.tx.try_reserve() {
            Ok(slot) => slot.send(job()),
            Err(TrySendError::Full(())) => {
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    session_id = %session,
                    "board hero reader busy, board dropped, game still recorded"
                );
            }
            Err(TrySendError::Closed(())) => {
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    session_id = %session,
                    "board hero reader gone, board dropped, game still recorded"
                );
            }
        }
    }

    /// Last aggregated teammate list for `session`, if any frame produced one.
    pub(crate) fn current(&self, session: &str) -> Option<BoardHeroes> {
        current_of(&self.games, session)
    }

    /// Last aggregated enemy list for `session`, if saving is on and any
    /// frame produced one.
    pub(crate) fn current_enemy(&self, session: &str) -> Option<BoardHeroes> {
        if !self.save_enemy {
            return None;
        }
        current_enemy_of(&self.enemy_games, session)
    }

    /// Insert this capture under the persist lock so the row takes the
    /// latest worker read, then write that read onto every snapshot.
    pub(crate) async fn commit_stored_capture(
        &self,
        store: &storage::LocalStore,
        data_dir: &std::path::Path,
        staged: &StagedCapture,
        parsed: &mut storage::PersonalMatch,
        now: SurrealDatetime,
    ) -> anyhow::Result<bool> {
        let _guard = self.persist.lock().await;
        parsed.teammate_heroes = self.current(&parsed.session_id);
        parsed.enemy_heroes = self.current_enemy(&parsed.session_id);
        let created = commit_capture_rows(store, data_dir, staged, parsed, now).await?;
        persist_latest_locked(
            &self.games,
            &self.enemy_games,
            self.save_enemy,
            store,
            data_dir,
            &parsed.session_id,
        )
        .await;
        Ok(created)
    }
}

/// Store a close-time best-guess row with the latest cached board read.
/// Same persist lock, `current()` re-read and attach as a stored Tab.
/// The daemon close path uses the process live feed. Tests pass their own
/// feed so a parallel test cannot swap [`LIVE`] out from under the read.
pub(crate) async fn store_best_guess_row(
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
    row: &mut storage::PersonalMatch,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    store_best_guess_row_on(live_persist(), store, data_dir, row).await
}

#[cfg(test)]
pub(crate) async fn store_best_guess_row_for(
    feed: &BoardHeroFeed,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
    row: &mut storage::PersonalMatch,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    store_best_guess_row_on(Some(live_of(feed)), store, data_dir, row).await
}

async fn store_best_guess_row_on(
    live: Option<LivePersist>,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
    row: &mut storage::PersonalMatch,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Some(live) = live else {
        return store.insert_match(row.clone()).await;
    };
    let _guard = live.persist.lock().await;
    row.teammate_heroes = current_of(&live.games, &row.session_id);
    if live.save_enemy {
        row.enemy_heroes = current_enemy_of(&live.enemy_games, &row.session_id);
    }
    store.insert_match(row.clone()).await?;
    persist_latest_locked(
        &live.games,
        &live.enemy_games,
        live.save_enemy,
        store,
        data_dir,
        &row.session_id,
    )
    .await;
    Ok(())
}

fn current_of(
    games: &Mutex<HashMap<String, GameBoardHeroes>>,
    session: &str,
) -> Option<BoardHeroes> {
    games
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(session)
        .and_then(GameBoardHeroes::finish)
}

fn current_enemy_of(
    games: &Mutex<HashMap<String, GameEnemyHeroes>>,
    session: &str,
) -> Option<BoardHeroes> {
    games
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(session)
        .and_then(GameEnemyHeroes::finish)
}

async fn persist_latest(
    persist: &tokio::sync::Mutex<()>,
    games: &Mutex<HashMap<String, GameBoardHeroes>>,
    enemy_games: &Mutex<HashMap<String, GameEnemyHeroes>>,
    save_enemy: bool,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
    session: &str,
) {
    let _guard = persist.lock().await;
    persist_latest_locked(games, enemy_games, save_enemy, store, data_dir, session).await;
}

async fn persist_latest_locked(
    games: &Mutex<HashMap<String, GameBoardHeroes>>,
    enemy_games: &Mutex<HashMap<String, GameEnemyHeroes>>,
    save_enemy: bool,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
    session: &str,
) {
    let heroes = current_of(games, session);
    let mut wrote = false;
    match store.attach_teammate_heroes(session, heroes).await {
        Ok(true) => wrote = true,
        Ok(false) => {
            tracing::debug!(
                target: "scuffed_stat_tracker",
                session_id = %session,
                "board hero reader: no stored row yet, insert will take the latest read"
            );
        }
        Err(e) => {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                error = %e,
                session_id = %session,
                "board hero reader: teammate_heroes not stored"
            );
        }
    }
    if save_enemy {
        let enemy = current_enemy_of(enemy_games, session);
        match store.attach_enemy_heroes(session, enemy).await {
            Ok(true) => wrote = true,
            Ok(false) => {}
            Err(e) => {
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    error = %e,
                    session_id = %session,
                    "board hero reader: enemy_heroes not stored, game still recorded"
                );
            }
        }
    }
    if wrote {
        refresh_snapshot(store, data_dir).await;
    }
}

fn run_job(
    live: &LiveHeroSet,
    games: &Mutex<HashMap<String, GameBoardHeroes>>,
    enemy_games: &Mutex<HashMap<String, GameEnemyHeroes>>,
    save_enemy: bool,
    job: &Job,
) -> Option<BoardHeroes> {
    let Some(set) = live.current() else {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            session_id = %job.session,
            "board hero reader: hero packs missing, game still recorded"
        );
        return current_of(games, &job.session);
    };
    let read = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        read_board_heroes(&job.image, set.as_ref())
    })) {
        Ok(read) => read,
        Err(_) => {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                session_id = %job.session,
                "board hero reader panicked, game still recorded"
            );
            None
        }
    };
    let Some(read) = read else {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            session_id = %job.session,
            "board hero reader: frame was not a board, game still recorded"
        );
        return current_of(games, &job.session);
    };
    fold_read(games, enemy_games, save_enemy, job, &read)
}

/// Add one board read to the job's game. A read at another team size than
/// the Tab's has its rows in the wrong places: it is dropped, so it cannot
/// fix the game at that size either.
fn fold_read(
    games: &Mutex<HashMap<String, GameBoardHeroes>>,
    enemy_games: &Mutex<HashMap<String, GameEnemyHeroes>>,
    save_enemy: bool,
    job: &Job,
    read: &BoardHeroRead,
) -> Option<BoardHeroes> {
    if usize::from(read.team_size) != job.team_size {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            session_id = %job.session,
            read = read.team_size,
            tab = job.team_size,
            "board hero reader: team size differs from the Tab's, board dropped, game still recorded"
        );
        return current_of(games, &job.session);
    }
    let mut map = games.lock().unwrap_or_else(|e| e.into_inner());
    const MAX_BOARD_GAMES: usize = 32;
    if map.len() >= MAX_BOARD_GAMES
        && !map.contains_key(&job.session)
        && let Some(old) = map.keys().min().cloned()
    {
        map.remove(&old);
    }
    let game = map.entry(job.session.clone()).or_default();
    let stored = game.push(read, job.own_hero.as_deref(), job.own_row);
    if stored.is_none() {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            session_id = %job.session,
            "board hero reader: no teammate list for this game, game still recorded"
        );
    }
    drop(map);
    // Enemy slots stay labelled Enemy on the board read, so a missing own
    // row (which skips the teammate list) still stores enemy heroes.
    if save_enemy {
        fold_enemy(enemy_games, job, read);
    }
    stored
}

fn fold_enemy(
    enemy_games: &Mutex<HashMap<String, GameEnemyHeroes>>,
    job: &Job,
    read: &BoardHeroRead,
) {
    let folded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut map = enemy_games.lock().unwrap_or_else(|e| e.into_inner());
        const MAX_BOARD_GAMES: usize = 32;
        if map.len() >= MAX_BOARD_GAMES
            && !map.contains_key(&job.session)
            && let Some(old) = map.keys().min().cloned()
        {
            map.remove(&old);
        }
        let game = map.entry(job.session.clone()).or_default();
        game.push(read)
    }));
    match folded {
        Ok(Some(_)) => {}
        Ok(None) => {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                session_id = %job.session,
                "board hero reader: no enemy list for this game, game still recorded"
            );
        }
        Err(_) => {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                session_id = %job.session,
                "board hero reader: enemy aggregation panicked, game still recorded"
            );
        }
    }
}

/// Queue this Tab when the reader is on. Capture never waits. `own_row` is
/// `None` when the row may be another player's.
pub(crate) fn submit_tab(
    feed: Option<&BoardHeroFeed>,
    frame: &DynamicImage,
    team_size: usize,
    session: &str,
    own_hero: Option<&str>,
    own_row: Option<usize>,
) {
    if let Some(feed) = feed {
        feed.submit(session, || Job {
            session: session.to_string(),
            image: frame.to_rgb8(),
            team_size,
            own_hero: own_hero.map(str::to_string),
            own_row,
        });
    }
}

#[cfg(test)]
#[path = "tests_board_heroes.rs"]
mod queue_tests;

#[cfg(test)]
mod feed_tests {
    use super::*;
    use crate::storage::PersonalMatch;
    use stat_tracker::board_hero_setting::BoardHeroSetting;
    use stat_tracker::teammate_heroes::{BOARD_V1, BoardHeroSlot};

    fn heroes(frames: u16, hero: &str) -> BoardHeroes {
        BoardHeroes {
            reader: BOARD_V1.into(),
            slots: (0..4)
                .map(|_| BoardHeroSlot {
                    hero: Some(hero.into()),
                    confidence: 0.9,
                    reads: frames,
                    frames,
                })
                .collect(),
        }
    }

    fn feed_for_test() -> BoardHeroFeed {
        let (tx, _rx) = tokio::sync::mpsc::channel::<Job>(1);
        BoardHeroFeed {
            tx,
            games: Arc::new(Mutex::new(HashMap::new())),
            enemy_games: Arc::new(Mutex::new(HashMap::new())),
            persist: Arc::new(tokio::sync::Mutex::new(())),
            save_enemy: false,
        }
    }

    async fn persist_feed(
        feed: &BoardHeroFeed,
        store: &storage::LocalStore,
        data_dir: &std::path::Path,
        session: &str,
    ) {
        persist_latest(
            &feed.persist,
            &feed.games,
            &feed.enemy_games,
            feed.save_enemy,
            store,
            data_dir,
            session,
        )
        .await;
    }

    impl BoardHeroFeed {
        fn install_cache(&self, session: &str, heroes: BoardHeroes) {
            self.games
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(session.to_string(), GameBoardHeroes::from_stored(&heroes));
        }

        fn install_for_test(&self, session: &str, heroes: BoardHeroes) {
            self.install_cache(session, heroes);
            install_live(self);
        }
    }

    #[test]
    fn off_by_default_starts_no_feed() {
        assert!(!BoardHeroSetting::for_config(false, None).is_on());
        assert_eq!(
            stat_tracker::board_hero_setting::ENV,
            "STAT_TRACKER_BOARD_HERO_RECOGNIZER"
        );
    }

    #[tokio::test]
    async fn attach_before_insert_is_kept_when_the_row_lands() {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let feed = feed_for_test();
        feed.install_cache("g1", heroes(1, "ana"));
        persist_feed(&feed, &store, dir.path(), "g1").await;
        assert!(store.get_session_snapshots("g1").await.unwrap().is_empty());
        let mut row = test_row("g1");
        row.teammate_heroes = feed.current("g1");
        store.insert_match(row).await.unwrap();
        persist_feed(&feed, &store, dir.path(), "g1").await;
        let snaps = store.get_session_snapshots("g1").await.unwrap();
        assert_eq!(
            snaps[0]
                .teammate_heroes
                .as_ref()
                .and_then(|h| h.slots[0].hero.as_deref()),
            Some("ana")
        );
    }

    #[tokio::test]
    async fn last_tab_insert_keeps_the_newer_board_read() {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let feed = feed_for_test();
        let mut first = test_row("g1");
        first.teammate_heroes = Some(heroes(1, "ana"));
        store.insert_match(first).await.unwrap();
        feed.install_cache("g1", heroes(2, "kiriko"));
        persist_feed(&feed, &store, dir.path(), "g1").await;
        let mut stale = test_row("g1");
        stale.elims = 2;
        stale.teammate_heroes = Some(heroes(1, "ana"));
        store.insert_match(stale).await.unwrap();
        persist_feed(&feed, &store, dir.path(), "g1").await;
        let snaps = store.get_session_snapshots("g1").await.unwrap();
        let newest = snaps.last().unwrap();
        assert_eq!(
            newest
                .teammate_heroes
                .as_ref()
                .and_then(|h| h.slots[0].hero.as_deref()),
            Some("kiriko")
        );
        assert_eq!(
            newest
                .teammate_heroes
                .as_ref()
                .map(BoardHeroes::board_frames),
            Some(2)
        );
    }

    #[tokio::test]
    async fn later_attach_is_not_overwritten_by_an_earlier_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        store.insert_match(test_row("g1")).await.unwrap();
        let feed = feed_for_test();
        feed.install_cache("g1", heroes(1, "ana"));
        persist_feed(&feed, &store, dir.path(), "g1").await;
        feed.install_cache("g1", heroes(2, "kiriko"));
        persist_feed(&feed, &store, dir.path(), "g1").await;
        // A late write of the older list must not win.
        store
            .attach_teammate_heroes("g1", Some(heroes(1, "ana")))
            .await
            .unwrap();
        let snaps = store.get_session_snapshots("g1").await.unwrap();
        assert_eq!(
            snaps[0]
                .teammate_heroes
                .as_ref()
                .and_then(|h| h.slots[0].hero.as_deref()),
            Some("kiriko")
        );
    }

    fn test_row(session: &str) -> PersonalMatch {
        crate::main_tests::test_match(session, "victory")
    }

    #[tokio::test]
    async fn best_guess_close_keeps_the_cached_board_read() {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let feed = feed_for_test();
        feed.install_cache("g-guess", heroes(1, "ana"));
        persist_feed(&feed, &store, dir.path(), "g-guess").await;
        assert!(
            store
                .get_session_snapshots("g-guess")
                .await
                .unwrap()
                .is_empty()
        );
        let now = Instant::now();
        let mut g = crate::main_tests::game(detect::MatchOutcome::Victory, Some(1), now);
        g.session_id = "g-guess".into();
        g.session_created = false;
        let mut guess = test_row("g-guess");
        guess.teammate_heroes = None;
        g.best_guess = Some(guess);
        assert!(store_best_guess_on_close_with(&store, dir.path(), &mut g, Some(&feed)).await);
        let snaps = store.get_session_snapshots("g-guess").await.unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(
            snaps[0]
                .teammate_heroes
                .as_ref()
                .and_then(|h| h.slots[0].hero.as_deref()),
            Some("ana")
        );
    }

    #[tokio::test]
    async fn best_guess_close_reads_the_process_live_feed() {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(dir.path()).await.unwrap();
        let feed = feed_for_test();
        feed.install_for_test("g-live", heroes(1, "ana"));
        persist_feed(&feed, &store, dir.path(), "g-live").await;
        let now = Instant::now();
        let mut g = crate::main_tests::game(detect::MatchOutcome::Victory, Some(1), now);
        g.session_id = "g-live".into();
        g.session_created = false;
        let mut guess = test_row("g-live");
        guess.teammate_heroes = None;
        g.best_guess = Some(guess);
        assert!(store_best_guess_on_close(&store, dir.path(), &mut g).await);
        let snaps = store.get_session_snapshots("g-live").await.unwrap();
        assert_eq!(
            snaps[0]
                .teammate_heroes
                .as_ref()
                .and_then(|h| h.slots[0].hero.as_deref()),
            Some("ana")
        );
    }
}
