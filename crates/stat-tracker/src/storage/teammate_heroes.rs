//! Write `teammate_heroes` onto every snapshot of a game after the privacy
//! check. A failed check drops the field and leaves the game stored.

use crate::teammate_heroes::{BoardHeroes, keep_valid_teammate_heroes};

use super::{LocalStore, rewrite_match_log_session};

impl LocalStore {
    /// Store `heroes` on every snapshot of `session_id`. `None` after a
    /// failed privacy check. `false` when the game is unknown.
    pub async fn attach_teammate_heroes(
        &self,
        session_id: &str,
        heroes: Option<BoardHeroes>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let heroes = keep_valid_teammate_heroes(heroes);
        let _rev = self.rev_guard();
        let snaps = self.get_session_snapshots(session_id).await?;
        if snaps.is_empty() {
            return Ok(false);
        }
        self.db
            .query("UPDATE personal_match SET teammate_heroes = $th WHERE session_id = $sid")
            .bind(("th", heroes.clone()))
            .bind(("sid", session_id.to_string()))
            .await?
            .check()?;
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&|m| m.teammate_heroes = heroes.clone()),
        );
        Ok(true)
    }
}
