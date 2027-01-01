//! The row of a game the upload sends: its newest stored one with a result,
//! also when only an older row is unsent.

use super::{LocalStore, PersonalMatch, latest_per_game, resolve_upload_account};

/// What the site gets for one game.
#[derive(Debug, Clone)]
pub struct UploadGame {
    /// The newest stored row with a result, synced or not, as
    /// [`latest_per_game`] returns it over all of them.
    pub newest: PersonalMatch,
    /// The account over every stored row of the game.
    pub account: Option<String>,
}

impl LocalStore {
    /// The newest stored row of a game that the site can take. An edit, a
    /// hero decision or a rename can leave only an older row unsent. The site
    /// keeps the last row it is sent, so that one alone would replace newer
    /// stats there.
    ///
    /// `None`: no stored row has a result, or this version cannot read the
    /// newest row or the hero timeline, as in [`Self::get_unsynced`].
    pub async fn upload_game(
        &self,
        session_id: &str,
    ) -> Result<Option<UploadGame>, Box<dyn std::error::Error + Send + Sync>> {
        let rows = self.get_session_snapshots(session_id).await?;
        let account = resolve_upload_account(&rows);
        let newest_first = rows.into_iter().rev();
        let decided = newest_first.filter(|row| row.outcome != "unknown");
        Ok(latest_per_game(decided.collect())
            .pop()
            .filter(|row| !self.newer_row_was_skipped(row))
            .map(|newest| UploadGame { newest, account }))
    }
}
