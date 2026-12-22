//! Tab board teammate hero reader (`board-v1`) on the capture path.
//!
//! Off unless config `board_hero_reader` or
//! [`stat_tracker::board_hero_setting::ENV`] turns it on. The matcher runs
//! on a background thread, the same way the shadow worker does: capture
//! never waits. A missing pack, a busy worker, a reader miss or a failed
//! privacy check logs a warning and the game is still recorded.

use std::collections::HashMap;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

use image::{DynamicImage, RgbImage};

use stat_tracker::board_hero_setting::BoardHeroSetting;
use stat_tracker::board_heroes_game::GameBoardHeroes;
use stat_tracker::shadow::board_heroes::read_board_heroes;
use stat_tracker::shadow::heroes::{HeroDirs, LiveHeroSet};
use stat_tracker::teammate_heroes::BoardHeroes;

use crate::*;

struct Job {
    session: String,
    image: RgbImage,
    own_hero: Option<String>,
    own_row: Option<usize>,
}

/// Handle to the running reader. `None` on [`DaemonCtx`] when the switch is
/// off: no thread, no pack load, no frame read.
pub(crate) struct BoardHeroFeed {
    tx: SyncSender<Job>,
    games: Arc<Mutex<HashMap<String, GameBoardHeroes>>>,
}

impl BoardHeroFeed {
    /// The feed when config or the env override turns the reader on.
    pub(crate) fn for_config(
        board_hero_reader: bool,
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
            return None;
        }
        Self::start(data_dir, store)
    }

    fn start(data_dir: &std::path::Path, store: storage::LocalStore) -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Job>(1);
        let games = Arc::new(Mutex::new(HashMap::new()));
        let worker_games = Arc::clone(&games);
        let data_dir = data_dir.to_path_buf();
        let handle = tokio::runtime::Handle::try_current().ok();
        let spawned = std::thread::Builder::new()
            .name("board-heroes".into())
            .spawn(move || {
                let live = LiveHeroSet::load(HeroDirs::in_data_dir(&data_dir));
                while let Ok(job) = rx.recv() {
                    let stored = run_job(&live, &worker_games, &job);
                    if let Some(handle) = handle.as_ref() {
                        let store = store.clone();
                        let data_dir = data_dir.clone();
                        let session = job.session.clone();
                        handle.spawn(async move {
                            if let Err(e) = store.attach_teammate_heroes(&session, stored).await {
                                tracing::warn!(
                                    target: "scuffed_stat_tracker",
                                    error = %e,
                                    session_id = %session,
                                    "board hero reader: teammate_heroes not stored"
                                );
                                return;
                            }
                            refresh_snapshot(&store, &data_dir).await;
                        });
                    }
                }
            });
        match spawned {
            Ok(_) => Some(Self { tx, games }),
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

    /// Queue a board without blocking. A busy worker drops the frame and
    /// the game still records.
    pub(crate) fn submit(
        &self,
        frame: &DynamicImage,
        session: &str,
        own_hero: Option<&str>,
        own_row: Option<usize>,
    ) {
        let job = Job {
            session: session.to_string(),
            image: frame.to_rgb8(),
            own_hero: own_hero.map(str::to_string),
            own_row,
        };
        match self.tx.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    session_id = %session,
                    "board hero reader busy, board dropped, game still recorded"
                );
            }
            Err(TrySendError::Disconnected(_)) => {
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
        self.games
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(session)
            .and_then(GameBoardHeroes::finish)
    }
}

fn run_job(
    live: &LiveHeroSet,
    games: &Mutex<HashMap<String, GameBoardHeroes>>,
    job: &Job,
) -> Option<BoardHeroes> {
    let Some(set) = live.current() else {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            session_id = %job.session,
            "board hero reader: hero packs missing, game still recorded"
        );
        return games
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&job.session)
            .and_then(GameBoardHeroes::finish);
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
        return games
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&job.session)
            .and_then(GameBoardHeroes::finish);
    };
    let mut map = games.lock().unwrap_or_else(|e| e.into_inner());
    let game = map.entry(job.session.clone()).or_default();
    let stored = game.push(&read, job.own_hero.as_deref(), job.own_row);
    if stored.is_none() {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            session_id = %job.session,
            "board hero reader: no teammate list for this game, game still recorded"
        );
    }
    stored
}

/// Queue this Tab when the reader is on. Capture never waits.
pub(crate) fn submit_tab(
    feed: Option<&BoardHeroFeed>,
    frame: &DynamicImage,
    session: &str,
    own_hero: Option<&str>,
    own_row: Option<usize>,
) {
    if let Some(feed) = feed {
        feed.submit(frame, session, own_hero, own_row);
    }
}

#[cfg(test)]
mod feed_tests {
    use stat_tracker::board_hero_setting::BoardHeroSetting;

    #[test]
    fn off_by_default_starts_no_feed() {
        assert!(!BoardHeroSetting::for_config(false, None).is_on());
        assert_eq!(
            stat_tracker::board_hero_setting::ENV,
            "STAT_TRACKER_BOARD_HERO_RECOGNIZER"
        );
    }
}
