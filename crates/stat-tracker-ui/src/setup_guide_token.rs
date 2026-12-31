//! The setup guide's pasted token: its check, the save after it, and the
//! stop before a token that is not saved is left behind.

use super::{
    GuideStep, GuideUi, SetupDiskPatch, SyncConfig, TokenCheckResult, normalize_base,
    token_check_message,
};

/// Shown when Continue is pressed with a pasted token that is not saved.
pub const TOKEN_NOT_SAVED: &str = "This token is not saved yet. Press Check token to save it, or Skip this step to go on without it.";
/// Shown for Enter in the Website URL field while no token field is open.
pub const TOKEN_MISSING: &str = "Sign in with the site, or paste a token instead.";

impl GuideUi {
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
        if self.check_inflight {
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
        self.check_inflight = true;
        self.token_message = None;
        self.unsaved_note = false;
        Some((base, token))
    }

    pub fn token_checked(
        &mut self,
        result: Result<TokenCheckResult, String>,
    ) -> Option<SetupDiskPatch> {
        self.check_inflight = false;
        match result {
            Err(message) => {
                self.token_message = Some(message);
                None
            }
            Ok(result) => {
                self.token_message = Some(token_check_message(&result));
                match result {
                    TokenCheckResult::Connected { .. } | TokenCheckResult::Unchecked => {
                        self.save_pasted_token()
                    }
                    TokenCheckResult::Rejected | TokenCheckResult::Wait { .. } => None,
                }
            }
        }
    }

    fn save_pasted_token(&mut self) -> Option<SetupDiskPatch> {
        let server_url = normalize_base(&self.sync_url).ok()?;
        let token = self.paste_token.trim().to_string();
        if token.is_empty() {
            return None;
        }
        if let Some(machine) = self.link.as_mut() {
            machine.mark_approved(token.clone());
        }
        self.next_poll_at = None;
        self.saved = Some((server_url.clone(), token.clone()));
        Some(SetupDiskPatch {
            setup_completed: None,
            sync: Some(SyncConfig { server_url, token }),
        })
    }
}

#[cfg(test)]
#[path = "setup_guide_token_tests.rs"]
mod tests;
