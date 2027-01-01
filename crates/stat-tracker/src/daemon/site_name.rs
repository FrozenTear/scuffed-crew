//! The in-game name from the website, for a member who saved no
//! `player_name` here: they set it in the web UI and linked the tracker with
//! only a token.
//!
//! It is asked for in the background once the store is open ([`Fetch`]), so
//! a slow or down website never costs a Tab. Until it comes, Tabs are
//! recorded as for a member with no name saved. The next Tab after it came
//! uses it ([`DaemonCtx::names_now`]).

use crate::*;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// How often a paused sync is looked at again.
const PAUSED_LOOK: Duration = Duration::from_secs(60);

/// What the fetch leaves for the daemon.
#[derive(Default)]
pub(crate) struct SiteName {
    pub(super) names: OnceLock<OwnNames>,
    /// The site refused the token or the request, and the upload clock does
    /// not know it yet.
    refused: Mutex<Option<sync::SyncAttempt>>,
}

/// The saved names with the site's name as `player_name`, and `playing_on`
/// matched against them.
pub(super) struct OwnNames {
    saved: Vec<String>,
    playing_on: Option<String>,
}

impl DaemonCtx {
    /// The member's in-game names and the playing-on override as known now.
    /// One capture takes them once: a name match is an index into the list.
    pub(crate) fn names_now(&self) -> (&[String], Option<&str>) {
        match self.site_name.names.get() {
            Some(names) => (&names.saved, names.playing_on.as_deref()),
            None => (&self.own_names, self.playing_on.as_deref()),
        }
    }
}

impl SiteName {
    /// The name came: the own-row seeds and the next Tab use it.
    pub(crate) fn arrived(
        &self,
        name: String,
        mut config: config::Config,
        seeds: Option<&Mutex<detect::own_row::SeedStore>>,
    ) {
        if let Some(seeds) = seeds {
            seeds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .name_known(&name);
        }
        config.player_name = Some(name);
        let _ = self.names.set(OwnNames {
            saved: config.own_player_names(),
            playing_on: stat_tracker::account::resolved_playing_on(&config),
        });
        // Reads of the open game that were tried without this name.
        stat_tracker::account_tag::forget_attempts();
    }

    /// Tell the upload clock that the site refused the name request, as it
    /// learns a refusal from before the start ([`startup_backoff`]). Without
    /// this a new token saved in Settings is not looked for.
    pub(crate) fn tell_refusal(&self, backoff: &Mutex<sync::SyncBackoff>) {
        let refused = self
            .refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(attempt) = refused else {
            return;
        };
        let mut clock = backoff.lock().unwrap_or_else(|e| e.into_inner());
        if attempt == sync::SyncAttempt::Forbidden {
            clock.mark_forbidden();
        } else {
            clock.record_auth_rejected();
        }
    }
}

/// The task that asks the site for the name until it answers. It must not
/// hold the daemon context: that would keep the store open at exit.
pub(crate) struct Fetch<C> {
    /// Asked before every try.
    pub(crate) client: C,
    pub(crate) config: config::Config,
    pub(crate) seeds: Option<Arc<Mutex<detect::own_row::SeedStore>>>,
    pub(crate) site_name: Arc<SiteName>,
    backoff: sync::SyncBackoff,
    /// The URL and token the site last answered with a 403.
    forbidden: Option<config::SyncConfig>,
    first: bool,
}

impl<C: Fn() -> Option<sync::SyncClient>> Fetch<C> {
    pub(crate) fn new(
        client: C,
        config: config::Config,
        seeds: Option<Arc<Mutex<detect::own_row::SeedStore>>>,
        site_name: Arc<SiteName>,
    ) -> Self {
        Self {
            client,
            config,
            seeds,
            site_name,
            backoff: sync::SyncBackoff::default(),
            forbidden: None,
            first: true,
        }
    }

    /// Meant for `tokio::spawn`.
    pub(crate) async fn run(mut self) {
        while let Some(wait) = self.attempt().await {
            tokio::time::sleep(wait).await;
        }
    }

    /// One try, and the wait before the next: that of a failed upload.
    /// `None` when the site answered. While sync is paused on a refused
    /// token nothing is sent. The wait after a 403 is an hour, so it is cut
    /// into looks for another token.
    pub(crate) async fn attempt(&mut self) -> Option<Duration> {
        let data_dir = &self.config.data_dir;
        let client =
            (self.client)().filter(|client| !sync_credentials_rejected(data_dir, Some(client)));
        let Some(client) = client else {
            return Some(PAUSED_LOOK);
        };
        let asked_as = client.credentials();
        let now = Instant::now();
        if self.forbidden.as_ref() == Some(&asked_as) && !self.backoff.should_attempt(now) {
            return Some(self.backoff.retry_after(now).min(PAUSED_LOOK));
        }
        let attempt = match ask(&client, data_dir, std::mem::take(&mut self.first)).await {
            Ok(Some(name)) => {
                self.site_name
                    .arrived(name, self.config.clone(), self.seeds.as_deref());
                return None;
            }
            Ok(None) => return None,
            Err(attempt) => attempt,
        };
        if is_refusal(attempt) {
            *self
                .site_name
                .refused
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(attempt);
        }
        let now = Instant::now();
        self.backoff.observe(attempt, now);
        let wait = self.backoff.retry_after(now);
        if attempt == sync::SyncAttempt::Forbidden {
            self.forbidden = Some(asked_as);
            return Some(PAUSED_LOOK);
        }
        Some(if wait.is_zero() { PAUSED_LOOK } else { wait })
    }
}

fn is_refusal(attempt: sync::SyncAttempt) -> bool {
    matches!(
        attempt,
        sync::SyncAttempt::AuthRejected
            | sync::SyncAttempt::TokenExpired
            | sync::SyncAttempt::Forbidden
    )
}

/// One request. `Ok(None)`: the site has no name for this member. A refusal
/// is written down for the app and the reader pack job, as for an upload.
/// `first` is false for a repeated failure, which is not a warning again.
pub(crate) async fn ask(
    client: &sync::SyncClient,
    data_dir: &std::path::Path,
    first: bool,
) -> Result<Option<String>, sync::SyncAttempt> {
    let asked_as = client.credentials();
    let e = match client.fetch_daemon_config().await {
        Ok(remote) => {
            match &remote.player_name {
                Some(name) => {
                    tracing::info!(target: "scuffed_stat_tracker", player_name = %name, "player_name fetched from server");
                }
                None => {
                    tracing::info!(
                        target: "scuffed_stat_tracker",
                        "server has no player_name configured: set it in the web UI under My Stats → Settings"
                    );
                }
            }
            return Ok(remote.player_name);
        }
        Err(e) => e,
    };
    let attempt = e.attempt();
    if is_refusal(attempt) && client.credentials() != asked_as {
        // Settings saved another token while this request ran: the refusal
        // is the old token's. Ask again with the new one.
        return Err(sync::SyncAttempt::NoServerCall);
    }
    match attempt {
        sync::SyncAttempt::AuthRejected | sync::SyncAttempt::TokenExpired => {
            let expired = attempt == sync::SyncAttempt::TokenExpired;
            let reason = if expired {
                sync::AuthPauseReason::Expired
            } else {
                sync::AuthPauseReason::Rejected
            };
            if let Err(err) = sync::write_auth_pause_reason(
                data_dir,
                &asked_as.server_url,
                &asked_as.token,
                reason,
            ) {
                tracing::warn!(target: "scuffed_stat_tracker", error = %err, "could not record sync auth pause");
            }
            if expired {
                tracing::error!(
                    target: "scuffed_stat_tracker",
                    error = %e,
                    "sync token expired on daemon-config: pausing until it is relinked in Settings"
                );
            } else {
                tracing::error!(
                    target: "scuffed_stat_tracker",
                    error = %e,
                    "sync token rejected by daemon-config: pausing sync until the URL or token changes in Settings"
                );
            }
        }
        sync::SyncAttempt::Forbidden => {
            record_forbidden(client, data_dir);
            tracing::error!(target: "scuffed_stat_tracker", error = %e, "the site refused the daemon-config request (HTTP 403), continuing without player_name");
        }
        _ if first => {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, "could not fetch daemon config from server (continuing without player_name); the tracker will try again");
        }
        _ => {
            tracing::debug!(target: "scuffed_stat_tracker", error = %e, "daemon config still not fetched");
        }
    }
    Err(attempt)
}
