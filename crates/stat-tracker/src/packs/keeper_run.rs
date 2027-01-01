//! The pack keeper's job ([`PackKeeper::run`]), and its check for newer
//! packs once every pack is settled ([`PackKeeper::check_for_updates`]).

use super::*;

/// How often a settled keeper asks the site for newer packs
/// ([`Recheck::hourly`]).
pub const RECHECK_EVERY: Duration = Duration::from_secs(60 * 60);
/// The most random time added to each wait for a check, so trackers that
/// started together do not all ask at once.
pub const RECHECK_JITTER: Duration = Duration::from_secs(5 * 60);
/// How often a check that waits for a game to end asks again.
const GAME_WAIT: Duration = Duration::from_secs(60);

/// The keeper's check for newer packs: the list is read again `every`
/// (plus up to `jitter`) once every pack is settled. Only a pack whose
/// listed version differs from the installed one is downloaded, by the
/// same install path as any other try, which checks its size and sha256.
pub struct Recheck {
    pub every: Duration,
    pub jitter: Duration,
    /// True while a game is in progress: a check waits until it is false.
    pub game_on: Box<dyn Fn() -> bool + Send>,
}

impl Recheck {
    /// Every [`RECHECK_EVERY`] plus up to [`RECHECK_JITTER`].
    pub fn hourly(game_on: impl Fn() -> bool + Send + 'static) -> Self {
        Self {
            every: RECHECK_EVERY,
            jitter: RECHECK_JITTER,
            game_on: Box::new(game_on),
        }
    }
}

/// A random time from zero to `max`.
pub(super) fn random_up_to(max: Duration) -> Duration {
    use std::hash::{BuildHasher, Hasher};
    let max_ms = u64::try_from(max.as_millis()).unwrap_or(u64::MAX);
    if max_ms == 0 {
        return Duration::ZERO;
    }
    // Each RandomState gets new random keys: no extra dependency for one
    // number an hour.
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    Duration::from_millis(random % max_ms.saturating_add(1))
}

/// How the log line for settled tries ends: a keeper with a check for
/// newer packs keeps running ([`Recheck::hourly`]). Settled also covers a
/// pack the list does not name and a server without the pack routes, so
/// the line speaks of listed packs only.
fn after_settle(rechecking: bool) -> &'static str {
    if rechecking {
        "every listed pack is current; the next check is in about an hour"
    } else {
        "the tracker stopped retrying"
    }
}

impl PackKeeper {
    /// Keep checking for newer packs once every pack is settled, as
    /// `recheck` says, instead of returning. A pack it installs goes
    /// through the same install path and hook ([`Self::on_installed`]).
    /// Call it before [`Self::run`].
    pub fn check_for_updates(&mut self, recheck: Recheck) {
        self.recheck = Some(recheck);
    }

    /// The daemon's job: [`sync_on_startup`], then [`Self::run`] from what
    /// it came to. Meant for `tokio::spawn`. While sync is paused on a
    /// refused token nothing is sent, and `run` starts with a wait.
    pub async fn run_from_start(mut self) {
        if let Some(creds) = (self.credentials)() {
            let startup = sync_on_startup(&creds.server_url, &creds.token, &self.data_dir).await;
            if let Some(hook) = &self.on_installed {
                startup.run.installed.iter().for_each(hook);
            }
            if !startup.goes_on() {
                // No list, or a stop (a 429, a busy lock): the other packs
                // are not on their way, so nobody should wait for them.
                self.first_try = None;
            }
            self.carry_on_from(startup);
        }
        self.run().await;
    }

    /// Start [`Self::run`] from the list and the outcome of a startup sync.
    pub(super) fn carry_on_from(&mut self, startup: StartupSync) {
        let goes_on = startup.goes_on();
        let StartupSync {
            server_url,
            mut run,
        } = startup;
        self.learn(&server_url, &mut run, Duration::ZERO);
        self.startup = Some((run.report, goes_on));
    }

    /// Meant for `tokio::spawn`. Returns once every pack is settled, unless
    /// [`Self::check_for_updates`] was called: then it runs until it is
    /// dropped. A try that fails is tried again by the same rules either
    /// way ([`Backoff`]); a 429 keeps its wait.
    ///
    /// A check for newer packs waits while a game is in progress, reads
    /// the list again, and tries again a download whose outer size or
    /// sha256 did not match the list (the next check retries it, it is
    /// not given up for the run). Inner manifest mismatches stay refused.
    /// A check falls due once the keeper has slept `every` since the last
    /// one, settled or still trying: a retry's wait is cut short to meet
    /// it, unless it is a 429's or a paced gap. Every try of a check,
    /// including retries, waits while a game is in progress.
    pub async fn run(mut self) {
        let mut backoff = Backoff::default();
        let mut voice = Voice::default();
        let mut first_try = self.first_try.take();
        let mut tried = self.first_pass().await;
        let mut settled_before = false;
        // Time slept since the last check for newer packs.
        let mut since_check = Duration::ZERO;
        // A check has started and its tries are not settled yet.
        let mut checking = false;
        loop {
            if voice.arrivals(&tried.report) {
                backoff.pack_arrived();
            }
            let verdict = tried.verdict();
            let wait = backoff.wait_after(verdict, self.jitter);
            let missing = if wait.is_some() || first_try.is_some() {
                missing_off_runtime(self.data_dir.clone(), tried.report.clone()).await
            } else {
                Vec::new()
            };
            if let Some(first) = first_try.take() {
                // Nobody listening is fine.
                let _ = first.send(FirstTry {
                    missing: missing.clone(),
                    next_try_in: wait,
                });
            }
            let wait = match wait {
                Some(wait) => {
                    // A retry does not sleep past a check that falls due,
                    // except for a 429, whose wait is the site's, and a
                    // paced gap, which stays at least the paced wait.
                    let wait = match &self.recheck {
                        Some(recheck) if verdict.limited.is_none() => {
                            let cut = wait.min(recheck.every.saturating_sub(since_check));
                            if self.paced {
                                cut.max(wait)
                            } else {
                                cut.max(Duration::from_secs(RETRY_FLOOR_SECS))
                            }
                        }
                        _ => wait,
                    };
                    voice.waiting(&tried.report, missing, verdict, wait);
                    wait
                }
                None => {
                    checking = false;
                    if !settled_before || voice.waits > 0 {
                        voice.done(&tried.report, after_settle(self.recheck.is_some()));
                    }
                    settled_before = true;
                    let Some(recheck) = &self.recheck else {
                        return;
                    };
                    // The next check's tries start afresh.
                    (backoff, voice) = (Backoff::default(), Voice::default());
                    since_check = Duration::ZERO;
                    let wait = recheck.every + random_up_to(recheck.jitter);
                    tracing::debug!(
                        in_secs = wait.as_secs(),
                        "reader packs: next check for newer packs"
                    );
                    wait
                }
            };
            self.nap(wait).await;
            since_check += wait;
            if self
                .recheck
                .as_ref()
                .is_some_and(|recheck| since_check >= recheck.every)
            {
                self.wait_for_no_game().await;
                self.start_check();
                checking = true;
                since_check = Duration::ZERO;
            } else if checking {
                self.wait_for_no_game().await;
            }
            tried = self.attempt(Scope::All).await;
        }
    }

    async fn nap(&mut self, wait: Duration) {
        (self.sleep)(wait).await;
        if let Some(list) = &mut self.list {
            list.age += wait;
        }
    }

    /// Hold a check while a game is in progress.
    async fn wait_for_no_game(&mut self) {
        let mut said = false;
        while self
            .recheck
            .as_ref()
            .is_some_and(|recheck| (recheck.game_on)())
        {
            if !said {
                tracing::info!(
                    "reader packs: a game is in progress; the check for newer packs waits until it ends"
                );
                said = true;
            }
            self.nap(GAME_WAIT).await;
        }
    }

    /// A check reads the list again, and tries again a download whose
    /// outer size or sha256 did not match the list.
    fn start_check(&mut self) {
        tracing::debug!("reader packs: checking the site for newer packs");
        self.list = None;
        self.refused
            .retain(|_, (_, message)| message.as_str() != PACK_BYTES_MISMATCH);
    }
}
