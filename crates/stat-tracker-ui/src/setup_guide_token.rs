//! The setup guide's pasted token: its check, the save after it, and the
//! stop before a token that is not saved is left behind.

use super::{
    Config, GuideStep, GuideUi, SetupDiskPatch, SyncConfig, TOKEN_REJECTED, TOKEN_UNCHECKED,
    connected_as, normalize_base, rate_limit_message, rate_limit_seconds,
};

/// Shown when Continue is pressed with a pasted token that is not saved.
pub const TOKEN_NOT_SAVED: &str = "This token is not saved yet. Press Check token to save it, or Skip this step to go on without it.";
/// Shown for Enter in the Website URL field while no token field is open.
pub const TOKEN_MISSING: &str = "Sign in with the site, or paste a token instead.";

/// Ends the message for a check that failed for another reason than the token.
const NOT_SAVED: &str = " The token was not saved.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenCheckResult {
    Connected {
        display_name: String,
    },
    Rejected,
    /// HTTP 403: the site knows the token and refuses the member, or a
    /// firewall answered. `reason` is the site's own, safe to show.
    Forbidden {
        reason: Option<String>,
    },
    Wait {
        seconds: u64,
    },
    /// HTTP 5xx: the website could not say whether the token is good.
    SiteProblem {
        status: u16,
    },
    /// HTTP 404: the route is not on this server yet.
    Unchecked,
}

pub fn map_token_check(status: u16, body: &str, retry_after_secs: Option<u64>) -> TokenCheckResult {
    if status == 429 {
        // The body is ignored on purpose. A 429 may be plain text or JSON.
        return TokenCheckResult::Wait {
            seconds: rate_limit_seconds(retry_after_secs),
        };
    }
    if status == 404 {
        return TokenCheckResult::Unchecked;
    }
    if status == 403 {
        return TokenCheckResult::Forbidden {
            reason: stat_tracker::sync::forbidden_reason(body),
        };
    }
    if status >= 500 {
        return TokenCheckResult::SiteProblem { status };
    }
    if status == 200
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(body)
        && let Some(name) = value.get("display_name").and_then(|item| item.as_str())
    {
        let name = name.trim();
        if !name.is_empty() {
            return TokenCheckResult::Connected {
                display_name: name.to_string(),
            };
        }
    }
    TokenCheckResult::Rejected
}

pub fn token_check_message(result: &TokenCheckResult) -> String {
    match result {
        TokenCheckResult::Connected { display_name } => connected_as(display_name),
        TokenCheckResult::Rejected => TOKEN_REJECTED.to_string(),
        TokenCheckResult::Forbidden { reason: Some(why) } => {
            format!("The website said: {why}.{NOT_SAVED}")
        }
        TokenCheckResult::Forbidden { reason: None } => {
            format!("The website refused the check and gave no reason.{NOT_SAVED}")
        }
        TokenCheckResult::SiteProblem { status } => format!(
            "The website has a problem (HTTP {status}). Try again in a few minutes.{NOT_SAVED}"
        ),
        TokenCheckResult::Wait { seconds } => rate_limit_message(*seconds),
        TokenCheckResult::Unchecked => TOKEN_UNCHECKED.to_string(),
    }
}

/// The check failed, so its message is shown as an error.
pub(super) fn is_refusal(message: &str) -> bool {
    message == TOKEN_REJECTED || message.ends_with(NOT_SAVED)
}

/// The website and token in config.toml, if it has a token.
pub(super) fn saved_pair(config: &Config) -> Option<(String, String)> {
    let sync = config.sync.as_ref().filter(|sync| !sync.token.is_empty())?;
    Some((sync.server_url.clone(), sync.token.clone()))
}

impl GuideUi {
    /// `patch` could not be written; `config` is what is saved. Its website
    /// and token go back in the fields, unsaved, so Continue stays here and
    /// Check token can try again.
    pub(crate) fn not_saved(&mut self, patch: &SetupDiskPatch, config: &Config) {
        let Some(sync) = &patch.sync else {
            return;
        };
        self.saved = saved_pair(config);
        self.sync_url = sync.server_url.clone();
        self.paste_token = sync.token.clone();
        self.paste_open = true;
        self.unsaved_note = true;
        // Both may say that the token is in use.
        self.token_message = None;
        self.link_message = None;
    }

    /// The fields hold a token that config.toml does not have for this
    /// website.
    pub(super) fn unsaved_token(&self) -> bool {
        let token = self.paste_token.trim();
        let url = stat_tracker::config::normalize_server_url(&self.sync_url);
        !token.is_empty()
            && self
                .saved
                .as_ref()
                .is_none_or(|(saved_url, saved_token)| *saved_url != url || saved_token != token)
    }

    /// Continue on the sign-in step with an unsaved token: stay, and say so.
    /// The field may be folded away, so it is opened.
    pub(super) fn stopped_by_unsaved_token(&mut self) -> bool {
        if self.flow.current() != GuideStep::Sync || !self.unsaved_token() {
            return false;
        }
        self.paste_open = true;
        self.unsaved_note = true;
        true
    }

    /// One check per successful call. A second call while one is running
    /// returns `None` and does not schedule another request.
    pub fn begin_check(&mut self) -> Option<(String, String)> {
        if self.checking.is_some() {
            return None;
        }
        let base = match normalize_base(&self.sync_url) {
            Ok(base) => base,
            Err(message) => {
                self.token_message = Some(message);
                return None;
            }
        };
        let token = self.paste_token.trim().to_string();
        if token.is_empty() {
            let ask = if self.paste_open {
                "Paste a token first."
            } else {
                TOKEN_MISSING
            };
            self.token_message = Some(ask.to_string());
            return None;
        }
        self.checking = Some((base.clone(), token.clone()));
        self.token_message = None;
        self.unsaved_note = false;
        Some((base, token))
    }

    pub fn token_checked(
        &mut self,
        result: Result<TokenCheckResult, String>,
    ) -> Option<SetupDiskPatch> {
        let checked = self.checking.take();
        match result {
            Err(message) => {
                self.token_message = Some(message);
                None
            }
            Ok(result) => {
                self.token_message = Some(token_check_message(&result));
                match result {
                    TokenCheckResult::Connected { .. } | TokenCheckResult::Unchecked => {
                        checked.map(|(server_url, token)| self.save_checked(server_url, token))
                    }
                    TokenCheckResult::Rejected
                    | TokenCheckResult::Forbidden { .. }
                    | TokenCheckResult::SiteProblem { .. }
                    | TokenCheckResult::Wait { .. } => None,
                }
            }
        }
    }

    /// Save the pair the website accepted. The fields may hold something else
    /// by now: that was not checked.
    fn save_checked(&mut self, server_url: String, token: String) -> SetupDiskPatch {
        if let Some(machine) = self.link.as_mut() {
            machine.mark_approved(token.clone());
        }
        self.next_poll_at = None;
        self.saved = Some((server_url.clone(), token.clone()));
        SetupDiskPatch {
            setup_completed: None,
            sync: Some(SyncConfig { server_url, token }),
        }
    }
}

#[cfg(test)]
#[path = "setup_guide_token_tests.rs"]
mod tests;
