//! The capture write path and the reads: `insert_match`, sessions,
//! captures, counts, and the SurrealQL projection rows. The live snapshot
//! export is in `export.rs`.

use serde::Deserialize;
use surrealdb_types::{Datetime as SurrealDatetime, SurrealValue};

use super::rules::carry_member_edits;
use super::{
    LocalStore, MatchSession, PersonalMatch, name_recognizer_absent, outcome_is_decided,
    rewrite_match_log_session,
};

impl LocalStore {
    pub async fn insert_match(
        &self,
        mut match_data: PersonalMatch,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = if match_data.session_id.is_empty() {
            self.rev_guard()
        } else {
            self.rev_guard_session(&match_data.session_id)
        };
        self.wait_if_write_held().await;
        let _edits = self.edit_lock.lock().await;
        if !match_data.session_id.is_empty() {
            // A capture that was in flight when its game was deleted must not
            // bring the game back. The caller already logged the row to
            // `matches.jsonl`; drop the session from there too.
            if self.deleted_here(&match_data.session_id) {
                tracing::info!(
                    session_id = %match_data.session_id,
                    "row for a deleted game not stored"
                );
                rewrite_match_log_session(&self.data_dir, &match_data.session_id, None);
                return Ok(());
            }
            // A capture requested before the result was known carries
            // `unknown`. When the session was decided meanwhile (a poll, a
            // GUI edit), the new row takes that result, or it would be the
            // one row of the game held back from upload (MAIN-1). A session
            // whose result was withheld (no named read) stays unknown. A
            // session from before the source field existed has no source and
            // keeps the outcome it already stored.
            if !outcome_is_decided(&match_data.outcome)
                && let Some(session) = self.session_outcome(&match_data.session_id).await?
            {
                let unread =
                    session.outcome_source.as_deref() == Some(crate::model::OUTCOME_SOURCE_UNREAD);
                let adopt = outcome_is_decided(&session.final_outcome) && !unread;
                if adopt || unread {
                    let outcome = if adopt {
                        session.final_outcome.clone()
                    } else {
                        "unknown".to_string()
                    };
                    let source = session.outcome_source.clone();
                    match_data.outcome = outcome.clone();
                    match_data.outcome_source = source.clone();
                    rewrite_match_log_session(
                        &self.data_dir,
                        &match_data.session_id,
                        Some(&|m| {
                            // A session marked unread must not blank a row
                            // that already named its own read.
                            if !outcome_is_decided(&m.outcome) {
                                m.outcome = outcome.clone();
                                m.outcome_source = source.clone();
                            }
                        }),
                    );
                }
            }
        }
        // The game's fields a later snapshot did not read itself, read once
        // for all of them ([`carry_game_fields`]).
        if !match_data.session_id.is_empty() && lacks_game_fields(&match_data) {
            let snaps = self.get_session_snapshots(&match_data.session_id).await?;
            carry_game_fields(&mut match_data, &snaps);
        }
        match_data.teammate_heroes =
            crate::teammate_heroes::keep_valid_teammate_heroes(match_data.teammate_heroes);
        match_data.enemy_heroes =
            crate::enemy_heroes::keep_valid_enemy_heroes(match_data.enemy_heroes);
        if !match_data.session_id.is_empty() {
            let snaps = self.get_session_snapshots(&match_data.session_id).await?;
            if carry_member_edits(&snaps, &mut match_data) {
                // The caller logged the row without them.
                rewrite_match_log_session(
                    &self.data_dir,
                    &match_data.session_id,
                    Some(&|m| {
                        if m.played_at == match_data.played_at {
                            carry_member_edits(&snaps, m);
                        }
                    }),
                );
            }
            let stored_teammates = snaps
                .iter()
                .rev()
                .find_map(|row| row.teammate_heroes.clone());
            match_data.teammate_heroes = crate::teammate_heroes::fresher_teammate_heroes(
                match_data.teammate_heroes,
                stored_teammates,
            );
            let stored_enemies = snaps.iter().rev().find_map(|row| row.enemy_heroes.clone());
            match_data.enemy_heroes =
                crate::enemy_heroes::fresher_enemy_heroes(match_data.enemy_heroes, stored_enemies);
        }
        // A decided row with no source is a pre-PR game (or one adopted
        // from such a session). It keeps its result. A present source that
        // is not a named read is unread. New automatic writes name a read,
        // or mark unread, before they get here.
        let keep_unsourced =
            match_data.outcome_source.is_none() && outcome_is_decided(&match_data.outcome);
        let stored = crate::model::gate_stored_outcome(
            &match_data.outcome,
            match_data.outcome_source.as_deref(),
            keep_unsourced,
        );
        match_data.outcome = stored.outcome;
        match_data.outcome_source = stored.source;
        match_data.id = None;
        let created: Option<PersonalMatch> = self
            .db()
            .await
            .create("personal_match")
            .content(match_data)
            .await?;
        self.drop_if_deleted_meanwhile(created).await?;
        tracing::debug!("match inserted into local store");
        Ok(())
    }

    /// The `deleted_here` check in [`Self::insert_match`] runs before an
    /// await. A delete that marks and commits during that await would miss
    /// the row created after it, and the game would come back. Re-check
    /// after the write and remove just that row.
    pub(super) async fn drop_if_deleted_meanwhile(
        &self,
        created: Option<PersonalMatch>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let Some(row) = created else {
            return Ok(());
        };
        if row.session_id.is_empty() || !self.deleted_here(&row.session_id) {
            return Ok(());
        }
        if let Some(id) = row.id {
            self.write("DELETE $rid").bind(("rid", id)).await?;
        }
        rewrite_match_log_session(&self.data_dir, &row.session_id, None);
        tracing::info!(
            session_id = %row.session_id,
            "row for a game deleted during the write removed"
        );
        Ok(())
    }

    /// [`Self::delete_session`] removed this session in this process.
    fn deleted_here(&self, session_id: &str) -> bool {
        self.deleted_here
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(session_id)
    }

    /// The session row's outcome and the read behind it, when one exists.
    async fn session_outcome(
        &self,
        session_id: &str,
    ) -> Result<Option<SessionOutcome>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query(
                "SELECT final_outcome, outcome_source, last_capture_at FROM match_session \
                 WHERE session_id = $sid ORDER BY last_capture_at DESC LIMIT 1",
            )
            .bind(("sid", session_id.to_string()))
            .await?;
        let rows: Vec<SessionOutcome> = result.take(0)?;
        Ok(rows.into_iter().next())
    }

    /// The stored session has no win, loss or draw.
    pub async fn session_is_undecided(
        &self,
        session_id: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        Ok(self
            .session_outcome(session_id)
            .await?
            .is_some_and(|s| !outcome_is_decided(&s.final_outcome)))
    }

    pub async fn match_count(&self) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query("SELECT count() AS total FROM personal_match GROUP ALL")
            .await?;
        let row: Option<CountRow> = result.take(0)?;
        Ok(row.map(|r| r.total).unwrap_or(0))
    }

    pub async fn get_all_matches(
        &self,
    ) -> Result<Vec<PersonalMatch>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query("SELECT * FROM personal_match ORDER BY played_at DESC")
            .await?;
        let mut matches: Vec<PersonalMatch> = result.take(0)?;
        self.hydrate_rows(&mut matches).await?;
        Ok(matches)
    }

    /// Copy a row into a compact store, keeping its record id so
    /// `mark_synced` and `UPDATE $id` still hit the same row after a swap.
    pub(super) async fn copy_match_kept(
        &self,
        mut match_data: PersonalMatch,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = self.rev_guard();
        let Some(id) = match_data.id.clone() else {
            return Err("compact copy: match row has no record id".into());
        };
        match_data.id = None;
        self.write("UPSERT $rid CONTENT $row RETURN NONE")
            .bind(("rid", id))
            .bind(("row", match_data))
            .await?;
        Ok(())
    }

    /// [`Self::get_all_matches`] as stored, without the `hero_timeline`
    /// records: vacuum copies rows verbatim.
    pub(super) async fn get_all_matches_raw(
        &self,
    ) -> Result<Vec<PersonalMatch>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query("SELECT * FROM personal_match ORDER BY played_at DESC")
            .await?;
        Ok(result.take(0)?)
    }

    /// Create the session row, idempotently: if a row with this `session_id`
    /// already exists (a previous capture created it but its snapshot insert
    /// failed, so the caller retries "creation"), it is overwritten rather
    /// than duplicated — there is no unique index protecting `session_id`.
    pub async fn create_session(
        &self,
        session: &MatchSession,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = if session.session_id.is_empty() {
            self.rev_guard()
        } else {
            self.rev_guard_session(&session.session_id)
        };
        self.write_session(session, false).await
    }

    /// Copy a session as stored. A pre-PR result with no source keeps that
    /// result. Vacuum uses this so a rewrite does not mark old games unread.
    pub(super) async fn create_session_kept(
        &self,
        session: &MatchSession,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = self.rev_guard();
        self.write_session(session, true).await
    }

    async fn write_session(
        &self,
        session: &MatchSession,
        keep_unsourced: bool,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // A capture that was in flight when its game was deleted must not
        // bring the session row back.
        if self.deleted_here(&session.session_id) {
            tracing::info!(
                session_id = %session.session_id,
                "session row for a deleted game not created"
            );
            return Ok(());
        }
        let stored = crate::model::gate_stored_outcome(
            &session.final_outcome,
            session.outcome_source.as_deref(),
            keep_unsourced,
        );
        // Not `UPSERT .. WHERE`: SurrealDB drops the error of the row that one
        // creates (see `write.rs`).
        const SET: &str = "hero = $hero, map_name = $map, role = $role, \
             started_at = $started, last_capture_at = $last, capture_count = $count, \
             final_outcome = $outcome, outcome_source = $source, session_id = $sid";
        self.write(format!(
            "LET $updated = (UPDATE match_session SET {SET} WHERE session_id = $sid \
             RETURN VALUE id); \
             IF array::is_empty($updated) {{ CREATE match_session SET {SET} }}"
        ))
        .bind(("hero", session.hero.clone()))
        .bind(("map", session.map_name.clone()))
        .bind(("role", session.role.clone()))
        .bind(("started", session.started_at))
        .bind(("last", session.last_capture_at))
        .bind(("count", session.capture_count))
        .bind(("outcome", stored.outcome))
        .bind(("source", stored.source))
        .bind(("sid", session.session_id.clone()))
        .await?;
        Ok(())
    }

    /// Append a capture to an existing session: bump the capture count and time,
    /// and refresh the final outcome (the active game owns the authoritative value).
    ///
    /// An `unknown` outcome never replaces a decided one. The capture's outcome
    /// was taken when the Tab was pressed; a result decided while it ran (an
    /// end-reel poll, a GUI edit) stays (MAIN-1).
    pub async fn append_capture(
        &self,
        session_id: &str,
        capture_time: SurrealDatetime,
        outcome: &str,
        source: Option<&str>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = if session_id.is_empty() {
            self.rev_guard()
        } else {
            self.rev_guard_session(session_id)
        };
        // A carried board is written after the current row and carries an
        // older timestamp. Do not move last_capture_at backwards. Sessions
        // are listed by that stamp.
        let mut existing = self
            .db()
            .await
            .query("SELECT last_capture_at FROM match_session WHERE session_id = $sid")
            .bind(("sid", session_id.to_string()))
            .await?;
        let rows: Vec<SessionStamp> = existing.take(0)?;
        let time = match rows.first() {
            Some(row) => {
                let have: chrono::DateTime<chrono::Utc> = row.last_capture_at.into();
                let incoming: chrono::DateTime<chrono::Utc> = capture_time.into();
                if have > incoming {
                    row.last_capture_at
                } else {
                    capture_time
                }
            }
            None => capture_time,
        };
        // Capture path: the caller passes the open game's id, never an empty
        // one. Both updates below are keyed by it, and an empty id would bump
        // every session row that has one.
        debug_assert!(
            !session_id.is_empty(),
            "append_capture with an empty session id"
        );
        // Fixed fragments only; the outcome and its source are bind parameters.
        // A decided label with no named read replaces a stored win or loss
        // with unread. A capture that is already unread keeps that mark.
        // An already-unknown capture does not.
        let stored = if source == Some(crate::model::OUTCOME_SOURCE_UNREAD) {
            crate::model::StoredOutcome {
                outcome: crate::model::MatchOutcome::Unknown.to_string(),
                source: Some(crate::model::OUTCOME_SOURCE_UNREAD.to_string()),
            }
        } else {
            crate::model::stored_outcome(outcome, source)
        };
        let withheld = stored.source.as_deref() == Some(crate::model::OUTCOME_SOURCE_UNREAD);
        let query = if withheld || outcome_is_decided(&stored.outcome) {
            "UPDATE match_session SET last_capture_at = $time, capture_count += 1, \
             final_outcome = $outcome, outcome_source = $source WHERE session_id = $sid"
        } else {
            "UPDATE match_session SET last_capture_at = $time, capture_count += 1 WHERE session_id = $sid"
        };
        self.write(query)
            .bind(("time", time))
            .bind(("outcome", stored.outcome))
            .bind(("source", stored.source))
            .bind(("sid", session_id.to_string()))
            .await?;
        Ok(())
    }

    pub async fn get_all_sessions(
        &self,
    ) -> Result<Vec<MatchSession>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query("SELECT * FROM match_session ORDER BY last_capture_at DESC")
            .await?;
        let sessions: Vec<MatchSession> = result.take(0)?;
        Ok(sessions)
    }

    /// The `limit` sessions with the newest capture, newest first.
    pub async fn recent_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<MatchSession>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query("SELECT * FROM match_session ORDER BY last_capture_at DESC LIMIT $limit")
            .bind(("limit", limit as i64))
            .await?;
        let sessions: Vec<MatchSession> = result.take(0)?;
        Ok(sessions)
    }

    pub async fn get_session_snapshots(
        &self,
        session_id: &str,
    ) -> Result<Vec<PersonalMatch>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query("SELECT * FROM personal_match WHERE session_id = $sid ORDER BY played_at ASC")
            .bind(("sid", session_id.to_string()))
            .await?;
        let mut matches: Vec<PersonalMatch> = result.take(0)?;
        self.hydrate_rows(&mut matches).await?;
        Ok(matches)
    }

    pub async fn clear_all_data(&self) -> Result<(), Box<dyn std::error::Error>> {
        let _rev = self.rev_guard();
        // Local reset only — deliberately does NOT tombstone: clearing a
        // machine must not wipe the account's server history.
        // The marker (`store_meta`) stays: an empty store already has the new
        // layout, so the next start takes no backup and moves nothing.
        self.write(
            "DELETE personal_match RETURN NONE; DELETE match_session RETURN NONE; \
             DELETE deleted_session RETURN NONE; DELETE hero_timeline RETURN NONE",
        )
        .await?;
        super::clear_mouse_summaries(&self.data_dir);
        super::clear_mouse_status(&self.data_dir);
        super::idle_vacuum::clear_vacuum_leftovers(&self.data_dir);
        tracing::info!("cleared all match data from local store");
        Ok(())
    }

    pub async fn last_capture_time(&self) -> Option<String> {
        let mut result = self
            .db()
            .await
            .query("SELECT played_at FROM personal_match ORDER BY played_at DESC LIMIT 1")
            .await
            .ok()?;
        let row: Option<LastCaptureRow> = result.take(0).ok()?;
        row.map(|r| {
            let dt: chrono::DateTime<chrono::Utc> = r.played_at.into();
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
    }
}

/// A new snapshot is missing one of the fields that belong to the whole
/// game ([`carry_game_fields`]).
fn lacks_game_fields(m: &PersonalMatch) -> bool {
    name_recognizer_absent(&m.name_recognizer)
        || m.bans_picks.is_none()
        || m.bans_picks_status.is_none()
        || m.queue_title.is_none()
        || m.rank_update.is_none()
        || m.match_times.is_none()
        || m.team_size.is_none()
        || m.teammate_heroes.is_none()
}

/// Fill the fields that belong to the whole game, and that a later snapshot
/// did not read itself, from the game's stored snapshots (oldest first),
/// newest stored value first:
///
/// * the name recognizer (a resend that omits it clears the server's copy);
/// * the bans and picks result and its status;
/// * the queue title;
/// * the rank update;
/// * the game's real start and end;
/// * the board's team size;
/// * the teammate hero slots (heroes only, never player names);
/// * the enemy hero slots (heroes only, never player names).
fn carry_game_fields(m: &mut PersonalMatch, snaps: &[PersonalMatch]) {
    let newest = || snaps.iter().rev();
    if name_recognizer_absent(&m.name_recognizer)
        && let Some(kept) = newest().find_map(|row| {
            row.name_recognizer
                .as_deref()
                .filter(|id| !id.is_empty())
                .map(str::to_string)
        })
    {
        m.name_recognizer = Some(kept);
    }
    if m.bans_picks.is_none() {
        m.bans_picks = newest().find_map(|row| row.bans_picks.clone());
    }
    if m.bans_picks_status.is_none() {
        m.bans_picks_status = newest().find_map(|row| row.bans_picks_status.clone());
    }
    if m.queue_title.is_none() {
        m.queue_title = newest().find_map(|row| row.queue_title.clone());
    }
    if m.rank_update.is_none() {
        m.rank_update = newest().find_map(|row| row.rank_update.clone());
    }
    if m.match_times.is_none() {
        m.match_times = newest().find_map(|row| row.match_times.clone());
    }
    if m.team_size.is_none() {
        m.team_size = newest().find_map(|row| row.team_size);
    }
    if m.teammate_heroes.is_none() {
        m.teammate_heroes = newest().find_map(|row| row.teammate_heroes.clone());
    }
    if m.enemy_heroes.is_none() {
        m.enemy_heroes = newest().find_map(|row| row.enemy_heroes.clone());
    }
}

#[derive(Deserialize, SurrealValue)]
struct CountRow {
    total: usize,
}

#[derive(Deserialize, SurrealValue)]
struct LastCaptureRow {
    played_at: SurrealDatetime,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct SessionStamp {
    last_capture_at: SurrealDatetime,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct SessionOutcome {
    final_outcome: String,
    #[serde(default)]
    #[surreal(default)]
    outcome_source: Option<String>,
    #[serde(default)]
    #[surreal(default)]
    #[allow(dead_code)]
    last_capture_at: Option<SurrealDatetime>,
}
