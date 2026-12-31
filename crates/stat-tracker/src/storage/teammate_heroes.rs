//! Write `teammate_heroes` onto every snapshot of a game after the privacy
//! check. A failed check drops the field and leaves the game stored. A
//! write never replaces a newer aggregation with an older one.

use crate::teammate_heroes::{BoardHeroes, fresher_teammate_heroes, keep_valid_teammate_heroes};

use super::{LocalStore, rewrite_match_log_session};

impl LocalStore {
    /// Store `heroes` on every snapshot of `session_id`. `None` after a
    /// failed privacy check keeps the stored list (`fresher_teammate_heroes`).
    /// `false` when the game is unknown.
    pub async fn attach_teammate_heroes(
        &self,
        session_id: &str,
        heroes: Option<BoardHeroes>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let heroes = keep_valid_teammate_heroes(heroes);
        let snaps = self.get_session_snapshots(session_id).await?;
        if snaps.is_empty() {
            return Ok(false);
        }
        let stored = snaps
            .iter()
            .rev()
            .find_map(|row| row.teammate_heroes.clone());
        let heroes = fresher_teammate_heroes(heroes, stored);
        if snaps.iter().all(|row| row.teammate_heroes == heroes) {
            return Ok(false);
        }
        let _rev = self.rev_guard_session(session_id);
        self.db()
            .await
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
