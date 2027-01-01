//! The wiring for the opt-in HUD hero portrait reader
//! ([`stat_tracker::detect::hud_own_hero`]): which frames it reads, what it
//! learns from, and what it does with its answer.
//!
//! Off by default: config `hud_own_hero_reader`, or
//! [`stat_tracker::detect::hud_own_hero::ENV`] set and not blank
//! ([`HudOwnHeroSetting::for_config`]). Off, [`HudOwnHeroFeed::for_config`]
//! is `None`: the poll tick reads no portrait, no cache is loaded, and no
//! file or folder is made. ocr-v1 and the new reader run as before.
//!
//! On, per poll tick of an open, unfinished game (not a cheap outcome-only
//! tick), [`tick`] reads the HUD portrait from the pixels under its crop
//! ([`HudReader::read_frame`]), matches it against the learned templates
//! and feeds the verdict to [`StableHeroTracker`]. When RGB NCC rejects a
//! gated crop, the edge fallback (`R`) may still name a hero; that accept
//! feeds the same smoother. The confirmed hero is kept in memory, logged
//! when it changes (with its source), and published as a name only in
//! [`COMPANION_HUD_HERO_FILE`] for the Companion Matchup page, tied to
//! this daemon pid and the open session. It is cleared when the game
//! ends. It is not stored with the game, sent, or used to change a saved
//! hero. An edge-accepted crop is never learned.
//!
//! Learning: only from a hero the tracker already trusts, a Tab capture
//! whose hero came from the career panel (ocr-v1) or the hero pack reads
//! (new reader), as `HeroSource::is_authority` says ([`after_capture`]).
//! The Tab overlay greys the HUD (chroma near 0), so the Tab frame itself is never learned.
//! The live portrait read before the Tab and the first live portrait after
//! it, each within [`LEARN_WINDOW`], must be the same picture (NCC at least
//! [`SAME_VARIANT_SCORE`]); only then is the later one learned under that
//! hero. A swap during the Tab, or a portrait the cache already names as
//! another hero, learns nothing. When [`DISAGREEING_TABS`] trusted Tabs in a
//! row name one hero and the cache names another for it, the cache was
//! taught wrong: those pictures are dropped and the Tabs' hero is learned.
//!
//! Fail safe: a cache that does not load stops the reader for this run; a
//! frame it cannot read or a save that fails is skipped. Each logs one
//! warning per run, not per frame, and puts one line in the app's Tracker
//! health ([`stat_tracker::ocr_status::publish_hud_own_hero_notice`]).
//! Nothing here returns an error to the loop: a game records and closes
//! exactly as it would with the reader off.
//!
//! Cache file load and save (compact u8 and fsync) run on a small,
//! lazy-started background worker thread so disk I/O never stalls the async
//! poll loop or delays Tab key handling.
//!
//! Its learned pictures stay in `<data_dir>/private/hud-own-hero` on this
//! computer. No report, upload or log line carries them.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use stat_tracker::detect::hud_own_hero::{
    EdgeLibrary, HudMatch, HudOwnHeroSetting, HudPortraitCache, HudRead, HudReader, LearnResult,
    MatchSource, Portrait, ReadError, RejectReason, SAME_VARIANT_SCORE, StableHeroTracker,
    gate_reason, hero_label, ncc, read_portrait,
};

/// How far apart the trusted Tab read and each of the live portraits
/// around it may be.
pub(crate) const LEARN_WINDOW: Duration = Duration::from_secs(20);

/// Trusted Tabs in a row that must name the same other hero before the
/// learned pictures behind a name are dropped. One wrong Tab can teach a
/// wrong picture, so one Tab alone must not undo a right one.
const DISAGREEING_TABS: u32 = 2;

/// Confirmed HUD hero for the Companion, name only. Tied to the live
/// daemon pid and the open session. Removed when the game ends.
pub(crate) const COMPANION_HUD_HERO_FILE: &str = "companion_hud_hero.json";

/// The start of every Tracker health line of this reader.
const NOTICE_HEAD: &str = "Hero portrait reader";

/// The end of every Tracker health line of this reader.
const NOTICE_TAIL: &str = "Games still record.";

enum IoReq {
    Load,
    Save(HudPortraitCache),
}

enum IoRes {
    Loaded(std::io::Result<HudPortraitCache>),
    Saved(std::io::Result<()>),
}

/// Single-owner background worker for cache disk I/O (load and serialized
/// saves), started lazily on the first read of an open game.
struct CacheWorker {
    tx: Option<mpsc::Sender<IoReq>>,
    rx: mpsc::Receiver<IoRes>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl CacheWorker {
    fn start(data_dir: PathBuf) -> std::io::Result<Self> {
        let (req_tx, req_rx) = mpsc::channel::<IoReq>();
        let (res_tx, res_rx) = mpsc::channel::<IoRes>();
        let handle = std::thread::Builder::new()
            .name("hud-own-hero-io".into())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    let res = match req {
                        IoReq::Load => {
                            IoRes::Loaded(HudPortraitCache::load_from_data_dir(&data_dir))
                        }
                        IoReq::Save(cache) => IoRes::Saved(cache.save_to_data_dir(&data_dir)),
                    };
                    if res_tx.send(res).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            tx: Some(req_tx),
            rx: res_rx,
            handle: Some(handle),
        })
    }

    fn send(&self, req: IoReq) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.send(req).is_ok())
    }
}

/// Scores `R` off the poll thread so a large cache cannot stall Tab.
struct EdgeWorker {
    tx: Option<mpsc::Sender<(u64, HudPortraitCache, Portrait, HudMatch)>>,
    rx: mpsc::Receiver<(u64, HudRead)>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl EdgeWorker {
    fn start() -> std::io::Result<Self> {
        let (req_tx, req_rx) = mpsc::channel::<(u64, HudPortraitCache, Portrait, HudMatch)>();
        let (res_tx, res_rx) = mpsc::channel::<(u64, HudRead)>();
        let handle = std::thread::Builder::new()
            .name("hud-own-hero-edge".into())
            .spawn(move || {
                let mut library = EdgeLibrary::default();
                while let Ok((seq, cache, portrait, _baseline)) = req_rx.recv() {
                    let read = read_portrait(&cache, &portrait, &mut library);
                    if res_tx.send((seq, read)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            tx: Some(req_tx),
            rx: res_rx,
            handle: Some(handle),
        })
    }

    fn send(&self, job: (u64, HudPortraitCache, Portrait, HudMatch)) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.send(job).is_ok())
    }
}

impl Drop for EdgeWorker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CacheWorker {
    fn drop(&mut self) {
        // Close the request channel first so the worker exits after its
        // current I/O finishes, then join so an in-flight save completes
        // cleanly instead of leaving a temp file behind.
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

enum CacheState {
    /// Loaded on the first portrait of a game, so a reader that is on but
    /// never sees a game touches no file and spawns no worker.
    NotLoaded,
    /// Load is running on the background worker.
    Loading,
    Ready(HudPortraitCache),
    /// The cache did not load: no more reads this run.
    Stopped,
}

/// A trusted hero waiting for the first live portrait after its Tab.
struct PendingLabel {
    hero: &'static str,
    at: Instant,
    before: Portrait,
}

/// Trusted Tabs in a row that contradicted the cache the same way.
struct Doubt {
    /// The hero the cache names.
    named: String,
    /// The hero the Tabs name.
    tab: &'static str,
    tabs: u32,
}

/// The reader's state for this run: one owner that loads and saves the
/// cache on a background worker thread.
pub(crate) struct HudOwnHeroFeed {
    data_dir: PathBuf,
    reader: HudReader,
    cache: CacheState,
    worker: Option<CacheWorker>,
    save_in_flight: bool,
    save_dirty: bool,
    tracker: StableHeroTracker,
    /// The open game the tracker's state belongs to.
    session: Option<String>,
    /// The last live (gate-passing) portrait of this game.
    last_live: Option<(Instant, Portrait)>,
    label: Option<PendingLabel>,
    /// The cache against the last trusted Tabs. Kept from game to game.
    doubt: Option<Doubt>,
    /// A warning was logged and published this run.
    warned: bool,
    /// Last trusted Tab hero of the open game, for fallback logs.
    tab_hero: Option<String>,
    /// Source of the currently confirmed hero.
    confirmed_source: Option<MatchSource>,
    stats: GameStats,
    last_fallback_log: Option<(String, bool)>,
    last_fallback_at: Option<Instant>,
    edge_worker: Option<EdgeWorker>,
    edge_pending: bool,
    edge_seq: u64,
    pending_edge: Option<(Instant, Portrait)>,
}

/// Per-game fallback counters, logged when the game ends.
#[derive(Default)]
struct GameStats {
    baseline_accepts: u32,
    fallback_accepts: u32,
    fallback_rejects: u32,
    fallback_tab_disagrees: u32,
}

impl Drop for HudOwnHeroFeed {
    fn drop(&mut self) {
        if self.save_dirty
            && let (CacheState::Ready(cache), Some(worker)) = (&self.cache, self.worker.as_ref())
        {
            self.save_dirty = false;
            let _ = worker.send(IoReq::Save(cache.clone()));
        }
        let _ = std::fs::remove_file(self.data_dir.join(COMPANION_HUD_HERO_FILE));
    }
}

impl HudOwnHeroFeed {
    /// The feed when config `hud_own_hero_reader` or the env override turns
    /// the reader on, else `None` (one info line either way).
    pub(crate) fn for_config(hud_own_hero_reader: bool, data_dir: &Path) -> Option<Self> {
        let env = HudOwnHeroSetting::env_override();
        let setting = HudOwnHeroSetting::for_config(hud_own_hero_reader, env);
        if setting.is_on() {
            tracing::info!(target: "scuffed_stat_tracker", config = hud_own_hero_reader, env = ?env, "HUD hero reader: on");
        } else {
            tracing::info!(target: "scuffed_stat_tracker", config = hud_own_hero_reader, env = ?env, "HUD hero reader: off");
        }
        Self::with_setting(setting, data_dir)
    }

    /// [`Self::for_config`] with the setting already resolved. Makes no
    /// file, folder or worker thread either way.
    pub(crate) fn with_setting(setting: HudOwnHeroSetting, data_dir: &Path) -> Option<Self> {
        setting.is_on().then(|| Self {
            data_dir: data_dir.to_path_buf(),
            reader: HudReader::default(),
            cache: CacheState::NotLoaded,
            worker: None,
            save_in_flight: false,
            save_dirty: false,
            tracker: StableHeroTracker::default(),
            session: None,
            last_live: None,
            label: None,
            doubt: None,
            warned: false,
            tab_hero: None,
            confirmed_source: None,
            stats: GameStats::default(),
            last_fallback_log: None,
            last_fallback_at: None,
            edge_worker: None,
            edge_pending: false,
            edge_seq: 0,
            pending_edge: None,
        })
    }

    /// The hero the HUD portrait confirms for the open game, if any. It
    /// has no consumer yet (the daemon only logs a change), so only tests
    /// read it.
    #[cfg(test)]
    pub(crate) fn confirmed(&self) -> Option<&str> {
        self.tracker.confirmed()
    }

    /// Source of the confirmed hero, for tests.
    #[cfg(test)]
    pub(crate) fn confirmed_source(&self) -> Option<MatchSource> {
        self.confirmed_source
    }

    /// Templates in the loaded cache, or 0 if it is not ready.
    #[cfg(test)]
    pub(crate) fn template_count(&self) -> usize {
        match &self.cache {
            CacheState::Ready(cache) => cache.template_count(),
            _ => 0,
        }
    }

    /// Load an empty cache and store one masked template (tests).
    #[cfg(test)]
    pub(crate) fn seed_template(&mut self, hero: &str, masked: Vec<u8>) {
        self.cache = CacheState::Ready(HudPortraitCache::default());
        if let CacheState::Ready(cache) = &mut self.cache {
            let rgb: Vec<f32> = masked.into_iter().map(f32::from).collect();
            cache.insert_template_unchecked(hero, rgb);
        }
    }

    /// The reader stopped for this run (its cache did not load).
    pub(crate) fn stopped(&self) -> bool {
        matches!(self.cache, CacheState::Stopped)
    }

    /// A warning was logged and published this run.
    #[cfg(test)]
    pub(crate) fn warned(&self) -> bool {
        self.warned
    }

    /// Wait for an in-flight edge score (tests).
    #[cfg(test)]
    pub(crate) fn wait_edge(&mut self) {
        while self.edge_pending {
            let Some(worker) = self.edge_worker.as_ref() else {
                self.edge_pending = false;
                break;
            };
            match worker.rx.recv() {
                Ok((seq, read)) => self.apply_edge(seq, read),
                Err(_) => {
                    self.edge_pending = false;
                    self.edge_worker = None;
                    break;
                }
            }
        }
    }

    /// Wait for any in-flight background load or save to finish (tests
    /// only, so unit tests never race the worker or sleep).
    #[cfg(test)]
    pub(crate) fn wait_io(&mut self) {
        self.poll_io();
        while matches!(self.cache, CacheState::Loading) || self.save_in_flight {
            let Some(worker) = self.worker.as_ref() else {
                break;
            };
            match worker.rx.recv() {
                Ok(res) => self.apply_io(res),
                Err(_) => {
                    self.worker_lost();
                    break;
                }
            }
        }
    }

    fn worker_lost(&mut self) {
        self.worker = None;
        self.save_in_flight = false;
        self.save_dirty = false;
        if matches!(self.cache, CacheState::Loading) {
            self.warn_once("stopped: its cache worker exited while loading");
            self.cache = CacheState::Stopped;
        }
    }

    fn apply_io(&mut self, res: IoRes) {
        match res {
            IoRes::Loaded(Ok(cache)) => {
                self.cache = CacheState::Ready(cache);
            }
            IoRes::Loaded(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                self.cache = CacheState::Ready(HudPortraitCache::default());
            }
            IoRes::Loaded(Err(e)) => {
                self.warn_once(&format!(
                    "stopped: its saved pictures could not be loaded ({e})"
                ));
                self.cache = CacheState::Stopped;
            }
            IoRes::Saved(Ok(())) => {
                self.save_in_flight = false;
                self.kick_save();
            }
            IoRes::Saved(Err(e)) => {
                self.save_in_flight = false;
                self.warn_once(&format!(
                    "could not save what it learned ({e}), so it is kept until the tracker stops"
                ));
                self.kick_save();
            }
        }
    }

    /// Drain completed background I/O without blocking.
    fn poll_io(&mut self) {
        loop {
            let next = match self.worker.as_ref() {
                Some(worker) => worker.rx.try_recv(),
                None => return,
            };
            match next {
                Ok(res) => self.apply_io(res),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker_lost();
                    return;
                }
            }
        }
    }

    /// Send a queued save to the background worker if none is in flight.
    fn kick_save(&mut self) {
        if self.save_in_flight || !self.save_dirty {
            return;
        }
        let CacheState::Ready(cache) = &self.cache else {
            return;
        };
        if self.worker.is_none() {
            match CacheWorker::start(self.data_dir.clone()) {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => {
                    self.save_dirty = false;
                    self.warn_once(&format!(
                        "could not save what it learned ({e}), so it is kept until the tracker stops"
                    ));
                    return;
                }
            }
        }
        if let Some(worker) = self.worker.as_ref() {
            if worker.send(IoReq::Save(cache.clone())) {
                self.save_in_flight = true;
                self.save_dirty = false;
            } else {
                self.worker_lost();
                self.warn_once(
                    "could not save what it learned (cache worker stopped), so it is kept until the tracker stops",
                );
            }
        }
    }

    /// Follow the open game: a game that ends (closes or has its result)
    /// or a new one that opens resets the tracker and drops the held
    /// portraits, so one game's hero never carries into the next.
    pub(crate) fn follow_game(&mut self, open: Option<&str>) {
        self.poll_io();
        self.poll_edge();
        if self.session.as_deref() == open {
            if open.is_none() {
                self.publish_confirmed();
            }
            return;
        }
        if self.session.is_some() || self.tracker.confirmed().is_some() {
            tracing::debug!(target: "scuffed_stat_tracker", "HUD hero reader: game changed, starting over");
        }
        self.log_game_summary();
        self.tracker.reset();
        self.last_live = None;
        self.label = None;
        self.edge_seq = self.edge_seq.wrapping_add(1);
        self.edge_pending = false;
        self.pending_edge = None;
        self.tab_hero = None;
        self.confirmed_source = None;
        self.stats = GameStats::default();
        self.last_fallback_log = None;
        self.last_fallback_at = None;
        self.session = open.map(str::to_string);
        self.publish_confirmed();
    }

    fn log_game_summary(&self) {
        if self.session.is_none() {
            return;
        }
        if self.stats.baseline_accepts == 0
            && self.stats.fallback_accepts == 0
            && self.stats.fallback_rejects == 0
        {
            return;
        }
        tracing::info!(
            target: "scuffed_stat_tracker",
            baseline_accepts = self.stats.baseline_accepts,
            fallback_accepts = self.stats.fallback_accepts,
            fallback_rejects = self.stats.fallback_rejects,
            fallback_tab_disagrees = self.stats.fallback_tab_disagrees,
            "HUD hero reader: game summary"
        );
    }

    /// Write the confirmed hero name for Matchup, or remove the file when
    /// there is no confirmed hero for the open game.
    fn publish_confirmed(&self) {
        let path = self.data_dir.join(COMPANION_HUD_HERO_FILE);
        let Some(session) = self.session.as_deref() else {
            let _ = std::fs::remove_file(&path);
            return;
        };
        let Some(hero) = self.tracker.confirmed() else {
            let _ = std::fs::remove_file(&path);
            return;
        };
        let body = serde_json::json!({
            "pid": std::process::id(),
            "session_id": session,
            "hero": hero,
        });
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, body.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    /// The cache if already loaded. On first use, starts loading it on the
    /// background worker and returns `None` without blocking the poll loop.
    fn cache(&mut self) -> Option<&mut HudPortraitCache> {
        self.poll_io();
        if matches!(self.cache, CacheState::NotLoaded) {
            match CacheWorker::start(self.data_dir.clone()) {
                Ok(worker) if worker.send(IoReq::Load) => {
                    self.worker = Some(worker);
                    self.cache = CacheState::Loading;
                }
                Ok(_) => {
                    self.warn_once("stopped: its cache worker stopped before loading");
                    self.cache = CacheState::Stopped;
                }
                Err(e) => {
                    self.warn_once(&format!(
                        "stopped: its saved pictures could not be loaded ({e})"
                    ));
                    self.cache = CacheState::Stopped;
                }
            }
            return None;
        }
        match &mut self.cache {
            CacheState::Ready(cache) => Some(cache),
            _ => None,
        }
    }

    /// One poll tick's read of the HUD portrait.
    pub(crate) fn observe(&mut self, read: Result<Portrait, ReadError>, now: Instant) {
        self.poll_edge();
        let portrait = match read {
            Ok(p) => p,
            // No portrait area on this frame: nothing to read, no fault.
            Err(ReadError::EmptyFrame) => return,
            Err(e) => {
                self.warn_once(&format!("skipped a frame: {e}"));
                return;
            }
        };
        let (live, baseline) = {
            let Some(cache) = self.cache() else {
                return;
            };
            let live = gate_reason(&portrait, &cache.config.gate).is_none();
            (live, cache.match_portrait(&portrait))
        };
        if live && fallback_candidate(&baseline) {
            self.queue_edge(portrait.clone(), baseline, now);
            self.last_live = Some((now, portrait));
            return;
        }
        self.edge_seq = self.edge_seq.wrapping_add(1);
        self.edge_pending = false;
        let source = baseline.hero().map(|_| MatchSource::Baseline);
        let read = HudRead {
            verdict: baseline.clone(),
            source,
            baseline,
            edge: None,
        };
        self.apply_read(portrait, read, live, now);
    }

    fn queue_edge(&mut self, portrait: Portrait, baseline: HudMatch, now: Instant) {
        self.pending_edge = Some((now, portrait.clone()));
        self.poll_io();
        let CacheState::Ready(cache) = &self.cache else {
            return;
        };
        if self.edge_worker.is_none() {
            match EdgeWorker::start() {
                Ok(worker) => self.edge_worker = Some(worker),
                Err(e) => {
                    self.warn_once(&format!("skipped an edge fallback: {e}"));
                    return;
                }
            }
        }
        self.edge_seq = self.edge_seq.wrapping_add(1);
        let seq = self.edge_seq;
        let cache = cache.clone();
        if self
            .edge_worker
            .as_ref()
            .is_some_and(|w| w.send((seq, cache, portrait, baseline)))
        {
            self.edge_pending = true;
        } else {
            self.edge_worker = None;
            self.edge_pending = false;
            self.warn_once("skipped an edge fallback: its worker stopped");
        }
    }

    fn poll_edge(&mut self) {
        loop {
            let next = match self.edge_worker.as_ref() {
                Some(worker) => worker.rx.try_recv(),
                None => return,
            };
            match next {
                Ok((seq, read)) => self.apply_edge(seq, read),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.edge_worker = None;
                    self.edge_pending = false;
                    return;
                }
            }
        }
    }

    fn apply_edge(&mut self, seq: u64, read: HudRead) {
        if seq != self.edge_seq {
            return;
        }
        self.edge_pending = false;
        let Some((now, portrait)) = self.pending_edge.take() else {
            return;
        };
        self.apply_read(portrait, read, true, now);
    }

    fn apply_read(&mut self, portrait: Portrait, read: HudRead, live: bool, now: Instant) {
        if live {
            if matches!(read.baseline, HudMatch::Matched { .. }) {
                self.stats.baseline_accepts += 1;
            }
            if let Some(edge) = &read.edge {
                if read.fallback_accepted() {
                    self.stats.fallback_accepts += 1;
                } else {
                    self.stats.fallback_rejects += 1;
                }
                if self
                    .tab_hero
                    .as_deref()
                    .is_some_and(|tab| edge.best_hero.as_deref() != Some(tab))
                {
                    self.stats.fallback_tab_disagrees += 1;
                }
                self.log_fallback(&read);
            }
            if !read.fallback_accepted() {
                self.learn_pending(&portrait, &read.baseline, now);
            }
            self.last_live = Some((now, portrait));
        }
        let before = self.tracker.confirmed().map(str::to_string);
        let after = self.tracker.observe(&read.verdict).map(str::to_string);
        if before.as_deref() != after.as_deref() {
            self.confirmed_source = after.as_ref().and(read.source);
            tracing::info!(
                target: "scuffed_stat_tracker",
                hero = ?after,
                previous = ?before,
                source = self.confirmed_source.map(MatchSource::as_str),
                "HUD hero reader: confirmed hero changed"
            );
            self.publish_confirmed();
        }
    }

    fn log_fallback(&mut self, read: &HudRead) {
        let Some(edge) = &read.edge else {
            return;
        };
        let key = (
            edge.best_hero.clone().unwrap_or_default(),
            edge.would_accept,
        );
        let now = Instant::now();
        let changed = self.last_fallback_log.as_ref() != Some(&key);
        let due = self
            .last_fallback_at
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(30));
        if !changed && !due && !edge.would_accept {
            return;
        }
        self.last_fallback_log = Some(key);
        self.last_fallback_at = Some(now);
        let (baseline_reason, baseline_score, baseline_hero) = match &read.baseline {
            HudMatch::Matched { hero_id, score, .. } => {
                ("matched", Some(*score), Some(hero_id.as_str()))
            }
            HudMatch::Rejected {
                reason,
                best_score,
                best_hero,
            } => (reject_name(*reason), *best_score, best_hero.as_deref()),
        };
        tracing::info!(
            target: "scuffed_stat_tracker",
            baseline = baseline_reason,
            baseline_score,
            baseline_hero,
            fallback_hero = edge.best_hero.as_deref(),
            fallback_score = edge.best_score,
            runner_up = edge.runner_up.as_ref().map(|r| r.0.as_str()),
            runner_up_score = edge.runner_up.as_ref().map(|r| r.1),
            offset_dx = edge.dx,
            offset_dy = edge.dy,
            accepted = edge.would_accept,
            why = edge.reject_why.unwrap_or("accepted"),
            tab_hero = self.tab_hero.as_deref(),
            "HUD hero reader: edge fallback"
        );
    }

    /// A Tab capture of `session` stored or held a board whose hero came
    /// from a trusted source. Arms learning: the live portrait read before
    /// it, if recent, is kept to compare with the first one after it.
    pub(crate) fn trusted_hero(&mut self, session: &str, hero: &str, now: Instant) {
        self.poll_io();
        self.poll_edge();
        if self.stopped() || self.session.as_deref() != Some(session) {
            return;
        }
        let Some(key) = hero_label(hero) else {
            return;
        };
        self.tab_hero = Some(key.to_string());
        let Some((at, before)) = &self.last_live else {
            return;
        };
        if now.saturating_duration_since(*at) > LEARN_WINDOW {
            return;
        }
        self.label = Some(PendingLabel {
            hero: key,
            at: now,
            before: before.clone(),
        });
    }

    /// Count a trusted Tab naming `tab` for a picture the cache calls
    /// `named`. True once [`DISAGREEING_TABS`] in a row said the same.
    fn cache_is_wrong(&mut self, named: &str, tab: &'static str) -> bool {
        let tabs = match &self.doubt {
            Some(d) if d.named == named && d.tab == tab => d.tabs + 1,
            _ => 1,
        };
        let wrong = tabs >= DISAGREEING_TABS;
        self.doubt = (!wrong).then(|| Doubt {
            named: named.to_string(),
            tab,
            tabs,
        });
        wrong
    }

    /// Learn `after` under the armed hero when it is the same picture as
    /// the portrait before the Tab and the cache names no other hero for
    /// it, or names one that enough Tabs contradict
    /// ([`Self::cache_is_wrong`]). Queues a background save on a change.
    fn learn_pending(&mut self, after: &Portrait, verdict: &HudMatch, now: Instant) {
        let Some(label) = self.label.take() else {
            return;
        };
        if now.saturating_duration_since(label.at) > LEARN_WINDOW {
            return;
        }
        if ncc(&label.before.masked, &after.masked) < SAME_VARIANT_SCORE {
            tracing::debug!(target: "scuffed_stat_tracker", hero = label.hero, "HUD hero reader: the portrait changed around the Tab, nothing learned");
            return;
        }
        let wrong = match verdict.hero() {
            Some(named) if named != label.hero => {
                if !self.cache_is_wrong(named, label.hero) {
                    tracing::debug!(target: "scuffed_stat_tracker", hero = label.hero, named, "HUD hero reader: the portrait names another hero, nothing learned");
                    return;
                }
                Some(named)
            }
            Some(_) => {
                self.doubt = None;
                None
            }
            None => None,
        };
        let Some(cache) = self.cache() else {
            return;
        };
        let dropped = wrong.map_or(0, |named| cache.forget_look(after, named));
        if dropped > 0 {
            tracing::info!(target: "scuffed_stat_tracker", hero = label.hero, named = ?wrong, dropped, "HUD hero reader: dropped pictures learned under the wrong hero");
        }
        let learned = cache.learn_read(after, label.hero);
        let added = matches!(
            learned,
            LearnResult::AddedFirstVariant | LearnResult::AddedNewVariant { .. }
        );
        if !added && dropped == 0 {
            return;
        }
        tracing::info!(target: "scuffed_stat_tracker", hero = label.hero, result = ?learned, "HUD hero reader: learned a portrait");
        self.save_dirty = true;
        self.kick_save();
    }

    /// One warning a run: a log line and a line in Tracker health.
    fn warn_once(&mut self, what: &str) {
        if self.warned {
            return;
        }
        self.warned = true;
        let notice = format!("{NOTICE_HEAD} {what}. {NOTICE_TAIL}");
        tracing::warn!(target: "scuffed_stat_tracker", notice = %notice, "HUD hero reader problem; later ones this run are not logged");
        stat_tracker::ocr_status::publish_hud_own_hero_notice(&self.data_dir, &notice);
    }
}

fn fallback_candidate(verdict: &HudMatch) -> bool {
    matches!(
        verdict,
        HudMatch::Rejected {
            reason: RejectReason::LowConfidence | RejectReason::LowMargin,
            ..
        }
    )
}

fn reject_name(reason: RejectReason) -> &'static str {
    match reason {
        RejectReason::GreyscaleOrDead => "greyscale_or_dead",
        RejectReason::TooDim => "too_dim",
        RejectReason::LowContrast => "low_contrast",
        RejectReason::LowConfidence => "low_confidence",
        RejectReason::LowMargin => "low_margin",
        RejectReason::EmptyCache => "empty_cache",
    }
}

fn lock(feed: &Mutex<HudOwnHeroFeed>) -> std::sync::MutexGuard<'_, HudOwnHeroFeed> {
    feed.lock().unwrap_or_else(|e| e.into_inner())
}

/// The open game as the reader sees it: its session while it has no result.
fn open_session(game: Option<&crate::ActiveGame>) -> Option<&str> {
    game.filter(|g| !g.finished())
        .map(|g| g.session_id.as_str())
}

/// One poll tick's frame: follow the open game, then read and match its
/// HUD portrait. Nothing at all with the reader off (`feed` is `None`).
/// No portrait is read with the reader stopped, with no open unfinished
/// game, or on a cheap (outcome-only or tabbed-out pre-game) tick.
///
/// Only the pixels under the portrait crop are read ([`HudReader::read_frame`])
/// and matched in memory against learned variants on the poll loop (matching
/// scales with the number of learned variants); cache load and save (compact
/// u8 and fsync) run on the feed's background worker thread so disk I/O cannot
/// stall Tab key handling.
///
/// Frames where the focus gate knows another window has focus are not
/// read. Unreadable, off, or unknown focus still reads. A current map
/// vote, lock screen, or match end is not a gameplay portrait and is
/// skipped. Killcam and death-spectate have no cheap detector here, so
/// those frames can still be read.
pub(crate) fn tick(
    feed: Option<&Mutex<HudOwnHeroFeed>>,
    game: Option<&crate::ActiveGame>,
    cheap: bool,
    frame: &image::DynamicImage,
) {
    let Some(feed) = feed else {
        return;
    };
    let mut feed = lock(feed);
    feed.poll_edge();
    let open = open_session(game);
    feed.follow_game(open);
    if cheap || open.is_none() || feed.stopped() {
        return;
    }
    if crate::daemon::focus::knows_other_window() || current_non_gameplay_screen(&feed.data_dir) {
        return;
    }
    let read = feed.reader.read_frame(frame);
    feed.observe(read, Instant::now());
}

/// True when the last companion stage is still current and is a vote,
/// lock screen, or match end. A leftover lock after the screen goes is
/// not current, so in-match portraits still read.
fn current_non_gameplay_screen(data_dir: &Path) -> bool {
    let Some(stage) = stat_tracker::companion_stage::companion_stage_for(data_dir) else {
        return false;
    };
    let now = chrono::Utc::now().timestamp();
    if !stat_tracker::companion_stage::stage_is_current(
        stage.seen,
        now,
        std::time::Duration::from_secs(1),
    ) {
        return false;
    }
    matches!(
        stage.kind,
        stat_tracker::companion_stage::StageKind::MapVote
            | stat_tracker::companion_stage::StageKind::HeroBan
            | stat_tracker::companion_stage::StageKind::HeroSelect
            | stat_tracker::companion_stage::StageKind::MatchEnd
    )
}

/// After a Tab capture report: a taken board whose hero came from a
/// trusted source arms learning. Read before the report moves on.
pub(crate) fn after_capture(
    feed: Option<&Mutex<HudOwnHeroFeed>>,
    result: &Result<crate::CaptureReport, String>,
) {
    let (Some(feed), Ok(report)) = (feed, result) else {
        return;
    };
    if !report.career_panel || !report.board_taken() {
        return;
    }
    if let Some(hero) = report.hero_auth.accepted_hero.as_deref() {
        lock(feed).trusted_hero(&report.session_id, hero, Instant::now());
    }
}
