//! The upload queue: [`SyncClaim`] and the `sync_rev` compare-and-swap in
//! `mark_synced`, upload quarantine and retry, and the reject text.
//!
//! Every payload write elsewhere re-queues its row in the same statement
//! (`synced = false, upload_reject = '', sync_rev = (sync_rev ?? 0) + 1`);
//! the CAS here relies on that.

use surrealdb_types::SurrealValue;

use super::{LocalStore, PersonalMatch, rewrite_match_log_session};
use crate::model::UPLOAD_RETRY_MARK;

/// Identity and payload revision captured when a row was read for upload.
///
/// [`LocalStore::mark_synced`] commits `synced = true` only while `sync_rev`
/// still equals this value. A local write during the upload bumps `sync_rev`
/// in the same statement that changes the payload, so the compare-and-swap
/// misses and the row stays queued.
#[derive(Debug, Clone)]
pub struct SyncClaim {
    pub id: surrealdb_types::RecordId,
    pub sync_rev: u64,
    pub session_id: String,
}

impl SyncClaim {
    /// Claims for rows that have a store id (fresh parses, which have none,
    /// cannot be marked).
    pub fn capture(rows: &[PersonalMatch]) -> Vec<Self> {
        rows.iter()
            .filter_map(|m| {
                m.id.clone().map(|id| SyncClaim {
                    id,
                    sync_rev: m.sync_rev,
                    session_id: m.session_id.clone(),
                })
            })
            .collect()
    }

    /// Empty `session_id` rows are legacy one-offs: each is its own group so a
    /// revision miss on one does not unmark the others.
    fn group_key(&self) -> String {
        if self.session_id.is_empty() {
            format!("id:{:?}", self.id)
        } else {
            self.session_id.clone()
        }
    }
}

/// The claims' record ids, and each id with its claimed `sync_rev` (what
/// `[id, sync_rev ?? 0] IN $revs` compares with).
fn claim_revs(
    claims: &[SyncClaim],
) -> (
    Vec<surrealdb_types::RecordId>,
    Vec<(surrealdb_types::RecordId, u64)>,
) {
    claims
        .iter()
        .map(|c| (c.id.clone(), (c.id.clone(), c.sync_rev)))
        .unzip()
}

/// How many games [`LocalStore::mark_synced`] marks in one write. A write
/// that loses to a capture runs again as a whole, so it stays small.
const MARK_BATCH: usize = 50;

/// The claims on one game, as the write in `mark_groups_synced` reads them.
#[derive(Debug, Clone, SurrealValue)]
#[surreal(crate = "::surrealdb_types")]
struct ClaimGroup {
    ids: Vec<surrealdb_types::RecordId>,
    revs: Vec<(surrealdb_types::RecordId, u64)>,
}

impl ClaimGroup {
    fn new(claims: &[SyncClaim]) -> Self {
        let (ids, revs) = claim_revs(claims);
        Self { ids, revs }
    }
}

impl LocalStore {
    /// Rows awaiting upload. Holds back `unknown` outcomes: the server only
    /// stores decided games, and one unstorable row at the head of the queue
    /// used to fail the whole batch forever. An outcome back-fill flips the
    /// row to a decided outcome and `synced = false`, releasing it here.
    ///
    /// A closed session with no result is not sent. [`Self::get_unsynced_unknown`]
    /// loads those rows so the caller can mark them synced with no request.
    /// A GUI `SetOutcome` writes a real outcome and `synced = false`, which
    /// releases the row here.
    ///
    /// Rows with [`PersonalMatch::upload_rejection`] set are quarantined.
    /// They stay local until a retry clears the message, except rows a
    /// tracker update put back on the queue with the reason kept
    /// ([`PersonalMatch::upload_retry_pending`]), which are returned.
    pub async fn get_unsynced(
        &self,
    ) -> Result<Vec<PersonalMatch>, Box<dyn std::error::Error + Send + Sync>> {
        self.pending_upload_rows(false).await
    }

    /// Unsynced rows whose outcome is still `unknown`. The server cannot store
    /// them. Callers mark these synced locally and do not put them in a request.
    pub async fn get_unsynced_unknown(
        &self,
    ) -> Result<Vec<PersonalMatch>, Box<dyn std::error::Error + Send + Sync>> {
        self.pending_upload_rows(true).await
    }

    async fn pending_upload_rows(
        &self,
        unknown_only: bool,
    ) -> Result<Vec<PersonalMatch>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query(if unknown_only {
                "SELECT * FROM personal_match WHERE synced = false AND outcome = 'unknown' ORDER BY played_at ASC"
            } else {
                "SELECT * FROM personal_match WHERE synced = false AND outcome != 'unknown' ORDER BY played_at ASC"
            })
            .await?;
        let mut matches: Vec<PersonalMatch> = self.readable(result.take(0)?);
        // The upload sends display_hero/display_role, which come from the
        // game's stored timeline.
        self.hydrate_rows(&mut matches).await?;
        if unknown_only {
            Ok(matches)
        } else {
            Ok(self
                .without_half_read_games(matches)
                .into_iter()
                .filter(|row| row.upload_rejection().is_none() || row.upload_retry_pending())
                .collect())
        }
    }

    /// Remember that the server rejected these rows. `synced` stays false
    /// so a later edit or retry can upload them, and [`Self::get_unsynced`]
    /// skips them until then. `code` is the JSON `code` when the body sent
    /// one. The stored text is the game-list line from
    /// [`format_upload_rejection`]. A row whose `sync_rev` changed during
    /// the upload is left alone: the local edit is the payload that should
    /// be retried.
    pub async fn quarantine_upload(
        &self,
        claims: &[SyncClaim],
        code: Option<&str>,
        message: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = match super::snapshot_dirty::claim_session_ids(claims) {
            Some(ids) => self.rev_guard_sessions(ids),
            None => self.rev_guard(),
        };
        let message = format_upload_rejection(code, message);
        // One statement for the whole game: with only its newest snapshot set
        // aside, the next sync would send an older one.
        let (ids, revs) = claim_revs(claims);
        let mut response = self
            .write(
                "UPDATE $ids SET upload_reject = $msg \
                 WHERE [id, sync_rev ?? 0] IN $revs AND synced = false \
                 RETURN VALUE session_id",
            )
            .bind(("ids", ids))
            .bind(("revs", revs))
            .bind(("msg", message.clone()))
            .await?;
        let touched: Vec<String> = response.take(1)?;
        let touched: std::collections::HashSet<String> =
            touched.into_iter().filter(|sid| !sid.is_empty()).collect();
        for session_id in touched {
            let message = message.clone();
            rewrite_match_log_session(
                &self.data_dir,
                &session_id,
                Some(&move |row| {
                    row.upload_reject = Some(message.clone());
                }),
            );
        }
        Ok(())
    }

    /// Put a quarantined session back on the upload queue.
    pub async fn clear_upload_reject(
        &self,
        session_id: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        self.write("UPDATE personal_match SET upload_reject = '' WHERE session_id = $sid")
            .bind(("sid", session_id.to_string()))
            .await?;
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&|row| {
                row.upload_reject = None;
            }),
        );
        Ok(())
    }

    /// Mark exactly these rows as synced — by identity, not queue position, so
    /// rows inserted while an upload was in flight are never marked by mistake.
    ///
    /// Each claim carries the `sync_rev` observed at read time. The update is
    /// a compare-and-swap: `synced = true` lands only when that revision is
    /// unchanged. A session is one server row (the newest snapshot). If any
    /// claimed snapshot in the session changed during the upload, every claim
    /// in that session is left `synced = false` — marking the unchanged
    /// siblings would let the next sync upload the changed older snapshot
    /// alone and last-write the newer stats off the server.
    pub async fn mark_synced(
        &self,
        claims: &[SyncClaim],
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = match super::snapshot_dirty::claim_session_ids(claims) {
            Some(ids) => self.rev_guard_sessions(ids),
            None => self.rev_guard(),
        };
        if claims.is_empty() {
            return Ok(());
        }
        let mut groups: std::collections::HashMap<String, Vec<SyncClaim>> =
            std::collections::HashMap::new();
        for claim in claims {
            groups
                .entry(claim.group_key())
                .or_default()
                .push(claim.clone());
        }
        let groups: Vec<ClaimGroup> = groups.values().map(|g| ClaimGroup::new(g)).collect();
        for batch in groups.chunks(MARK_BATCH) {
            let left = self.mark_groups_synced(batch).await?;
            if left > 0 {
                tracing::info!(
                    games = left,
                    "sync left games unsynced: a snapshot changed during upload"
                );
            }
        }
        Ok(())
    }

    /// Mark the rows of these games synced in one write. A game is marked
    /// only when every one of its rows still has the `sync_rev` of its claim
    /// (a missing one, a legacy row, compares as 0). Returns how many games
    /// were not. Marking also clears a reason a tracker update kept on a
    /// requeued row ([`PersonalMatch::upload_retry_pending`]): the site took
    /// it.
    async fn mark_groups_synced(
        &self,
        groups: &[ClaimGroup],
    ) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
        let all: Vec<_> = groups.iter().flat_map(|g| g.ids.clone()).collect();
        let mut response = self
            .write(
                "FOR $g IN $groups { \
                 LET $ids = $g.ids; LET $revs = $g.revs; \
                 LET $same = (SELECT VALUE id FROM $ids WHERE [id, sync_rev ?? 0] IN $revs); \
                 UPDATE $ids SET synced = true, upload_reject = '' \
                 WHERE array::len($same) = array::len($ids) RETURN NONE; }; \
                 SELECT VALUE id FROM $all WHERE synced = true",
            )
            .bind(("groups", groups.to_vec()))
            .bind(("all", all))
            .await?;
        let marked: Vec<surrealdb_types::RecordId> = response.take(2)?;
        Ok(groups
            .iter()
            .filter(|g| !g.ids.iter().all(|id| marked.contains(id)))
            .count())
    }

    /// Clear every quarantined upload and put those rows back on the queue.
    /// Rows of a session that already has a newer synced snapshot stay set
    /// aside: putting them back would send older stats after the site already
    /// has a later snapshot of the same game.
    pub async fn clear_rejected_uploads(
        &self,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let targets = self
            .set_aside_rows_without_a_newer_synced_snapshot()
            .await?;
        let mut sessions = Vec::new();
        let mut blank = false;
        for target in &targets {
            if target.session_id.is_empty() {
                blank = true;
            } else if !sessions.iter().any(|id| id == &target.session_id) {
                sessions.push(target.session_id.clone());
            }
        }
        let _rev = if targets.is_empty() || blank {
            self.rev_guard()
        } else {
            self.rev_guard_sessions(sessions.iter().map(String::as_str))
        };
        if targets.is_empty() {
            return Ok(());
        }
        let ids: Vec<surrealdb_types::RecordId> = targets.iter().map(|t| t.id.clone()).collect();
        self.write("UPDATE personal_match SET upload_reject = '' WHERE id IN $ids")
            .bind(("ids", ids))
            .await?;
        for session_id in &sessions {
            rewrite_match_log_session(
                &self.data_dir,
                session_id,
                Some(&|row| {
                    row.upload_reject = None;
                }),
            );
        }
        Ok(())
    }
}

/// `store_meta` record holding the tracker version that last put the
/// set-aside games back on the upload queue.
fn upload_retry_marker() -> surrealdb_types::RecordId {
    surrealdb_types::RecordId::new("store_meta", "upload_retry")
}

#[derive(Debug, serde::Deserialize, SurrealValue)]
#[surreal(crate = "::surrealdb_types")]
struct UploadRetryMarker {
    #[surreal(default)]
    version: String,
}

/// A set-aside row that is safe to put back on the upload queue.
struct SetAsideRow {
    id: surrealdb_types::RecordId,
    session_id: String,
}

impl LocalStore {
    /// Set-aside rows with no newer synced snapshot of the same game.
    /// An older set-aside row must stay off the queue when a later
    /// snapshot is already synced, or the next pass would send the older
    /// stats after the site already has the newer ones. Rows with no
    /// session id have no siblings and are always returned.
    async fn set_aside_rows_without_a_newer_synced_snapshot(
        &self,
    ) -> Result<Vec<SetAsideRow>, Box<dyn std::error::Error + Send + Sync>> {
        let mut result = self
            .db()
            .await
            .query(
                "SELECT * FROM personal_match \
                 WHERE upload_reject != NONE AND upload_reject != ''",
            )
            .await?;
        let rejected: Vec<PersonalMatch> = self.readable(result.take(0)?);
        if rejected.is_empty() {
            return Ok(Vec::new());
        }
        let sessions: Vec<String> = rejected
            .iter()
            .map(|row| row.session_id.clone())
            .filter(|sid| !sid.is_empty())
            .collect();
        let mut newest_synced: std::collections::HashMap<String, chrono::DateTime<chrono::Utc>> =
            std::collections::HashMap::new();
        if !sessions.is_empty() {
            let mut result = self
                .db()
                .await
                .query(
                    "SELECT * FROM personal_match \
                     WHERE synced = true AND session_id IN $sids",
                )
                .bind(("sids", sessions))
                .await?;
            let synced: Vec<PersonalMatch> = self.readable(result.take(0)?);
            for row in synced {
                let at: chrono::DateTime<chrono::Utc> = row.played_at.into();
                newest_synced
                    .entry(row.session_id)
                    .and_modify(|best| {
                        if at > *best {
                            *best = at;
                        }
                    })
                    .or_insert(at);
            }
        }
        let mut out = Vec::new();
        for row in rejected {
            let Some(id) = row.id else {
                continue;
            };
            if !row.session_id.is_empty() {
                let at: chrono::DateTime<chrono::Utc> = row.played_at.into();
                if newest_synced
                    .get(&row.session_id)
                    .is_some_and(|synced_at| *synced_at > at)
                {
                    continue;
                }
            }
            out.push(SetAsideRow {
                id,
                session_id: row.session_id,
            });
        }
        Ok(out)
    }

    /// Put every set-aside game back on the upload queue once for each
    /// tracker version, the first time that version opens the store. A game
    /// the site refused may upload after a site fix or a tracker update.
    /// The site's reason is kept behind [`UPLOAD_RETRY_MARK`], so the Games
    /// tab still shows it while the game waits, and a sync pass that sees
    /// the site refuse that game by name again sets it aside at once with
    /// the new reason, even before any other game uploads. A set-aside row
    /// is left alone when a newer snapshot of the same game is already
    /// synced, so the retry does not send older stats after the site already
    /// has a later snapshot. Returns true when this version had not run it
    /// yet. The version is written only after the games are back on the
    /// queue, so a failure tries again on the next start.
    pub async fn retry_rejected_uploads_once_per_version(
        &self,
        version: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let marker: Option<UploadRetryMarker> = self
            .db()
            .await
            .query("SELECT version FROM $rid")
            .bind(("rid", upload_retry_marker()))
            .await?
            .take(0)?;
        if marker.is_some_and(|m| m.version == version) {
            return Ok(false);
        }
        {
            // `matches.jsonl` keeps the plain reason: nothing reads it back.
            let _rev = self.rev_guard();
            let targets = self
                .set_aside_rows_without_a_newer_synced_snapshot()
                .await?;
            if !targets.is_empty() {
                let ids: Vec<surrealdb_types::RecordId> =
                    targets.iter().map(|t| t.id.clone()).collect();
                self.write(
                    "UPDATE personal_match \
                         SET upload_reject = string::concat($mark, upload_reject) \
                         WHERE id IN $ids \
                         AND !string::starts_with(upload_reject, $mark)",
                )
                .bind(("mark", UPLOAD_RETRY_MARK))
                .bind(("ids", ids))
                .await?;
            }
        }
        let _rev = self.rev_guard();
        self.write("UPSERT $rid SET version = $v RETURN NONE")
            .bind(("rid", upload_retry_marker()))
            .bind(("v", version.to_string()))
            .await?;
        Ok(true)
    }
}

/// Game-list line for a row the server refused. The desktop list shows this
/// text next to the rejected flag.
pub const UPLOAD_REJECTED_BY_SERVER: &str = "Upload rejected by server";

/// Drop a leading `matches[<n>]: ` from the server's batch error. The index
/// is the position inside one HTTP body, which changes every time the batch
/// is split, so it is not a stable description of the row.
fn strip_match_index_prefix(message: &str) -> &str {
    let Some(rest) = message.strip_prefix("matches[") else {
        return message;
    };
    let Some(end) = rest.find("]:") else {
        return message;
    };
    let index = &rest[..end];
    if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return message;
    }
    rest[end + 2..].trim_start()
}

/// Plain wording stored on a quarantined row and shown in the game list.
/// A batch index is dropped. A server `code` is kept in front of the message
/// when the body sent one and the message does not already contain it.
pub fn format_upload_rejection(code: Option<&str>, message: &str) -> String {
    let mut detail = strip_match_index_prefix(message.trim()).trim().to_string();
    if let Some(rest) = detail.strip_prefix(UPLOAD_REJECTED_BY_SERVER) {
        detail = rest.trim().trim_start_matches(':').trim().to_string();
    }
    if let Some(code) = code.map(str::trim).filter(|code| !code.is_empty())
        && !detail.contains(code)
    {
        detail = if detail.is_empty() {
            code.to_string()
        } else {
            format!("{code}: {detail}")
        };
    }
    let text = if detail.is_empty() {
        UPLOAD_REJECTED_BY_SERVER.to_string()
    } else {
        format!("{UPLOAD_REJECTED_BY_SERVER}: {detail}")
    };
    clip_chars(&text, 400)
}

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let end = text
        .char_indices()
        .nth(max)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    format!("{}...", &text[..end])
}
