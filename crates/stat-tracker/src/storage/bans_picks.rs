//! The bans and picks result on a game: [`LocalStore::attach_bans_picks`]
//! and the carry that keeps it on every snapshot of the match.

use chrono::{DateTime, Utc};

use crate::model::BansPicksStatus;

use super::{LocalStore, rewrite_match_log_session};

impl LocalStore {
    /// When the game's first snapshot was taken; `None` for an unknown game.
    pub async fn session_started(
        &self,
        session_id: &str,
    ) -> Result<Option<DateTime<Utc>>, Box<dyn std::error::Error + Send + Sync>> {
        let snaps = self.get_session_snapshots(session_id).await?;
        Ok(snaps.first().map(|m| m.played_at.into()))
    }

    /// The bans and picks result and status stored for `session_id`, each
    /// `None` when the game has none.
    pub async fn session_bans_picks(
        &self,
        session_id: &str,
    ) -> Result<(Option<String>, Option<BansPicksStatus>), Box<dyn std::error::Error + Send + Sync>>
    {
        let snaps = self.get_session_snapshots(session_id).await?;
        let status = snaps.iter().rev().find_map(|m| m.bans_picks_status.clone());
        Ok((snaps.into_iter().rev().find_map(|m| m.bans_picks), status))
    }

    /// Store `json` (the cv-v1 result, `PersonalMatch::bans_picks`) on every
    /// snapshot of `session_id`. `false`, nothing written, when the game is
    /// unknown or already has a result.
    pub async fn attach_bans_picks(
        &self,
        session_id: &str,
        json: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let snaps = self.get_session_snapshots(session_id).await?;
        if snaps.is_empty() || snaps.iter().any(|m| m.bans_picks.is_some()) {
            return Ok(false);
        }
        self.write("UPDATE personal_match SET bans_picks = $bp WHERE session_id = $sid")
            .bind(("bp", json.to_string()))
            .bind(("sid", session_id.to_string()))
            .await?;
        let json = json.to_string();
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&|m| m.bans_picks = Some(json.clone())),
        );
        Ok(true)
    }

    /// Store `status` (`PersonalMatch::bans_picks_status`) on every snapshot
    /// of `session_id`. `false`, nothing written, when the game is unknown,
    /// already has a bans and picks result (its status stays), or already
    /// has this status. A status from an earlier capture of the game, such
    /// as `no_frames`, is replaced by a later one.
    pub async fn attach_bans_picks_status(
        &self,
        session_id: &str,
        status: &BansPicksStatus,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let snaps = self.get_session_snapshots(session_id).await?;
        if snaps.is_empty()
            || snaps.iter().any(|m| m.bans_picks.is_some())
            || snaps
                .iter()
                .all(|m| m.bans_picks_status.as_ref() == Some(status))
        {
            return Ok(false);
        }
        self.write("UPDATE personal_match SET bans_picks_status = $st WHERE session_id = $sid")
            .bind(("st", status.clone()))
            .bind(("sid", session_id.to_string()))
            .await?;
        let status = status.clone();
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&|m| m.bans_picks_status = Some(status.clone())),
        );
        Ok(true)
    }
}
