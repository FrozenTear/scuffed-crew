//! The back-fill and manual-edit writers: `set_session_*`, the hero
//! timeline, segment resolutions and `edit_match`.

use surrealdb_types::Datetime as SurrealDatetime;

use super::timeline::{UPSERT_TIMELINE, timeline_id};
use super::{
    LocalStore, MatchEdit, PersonalMatch, SegmentResolution, apply_match_edit,
    apply_segment_action, collect_segment_resolutions, derive_hero_segments,
    rewrite_match_log_session,
};

/// Store the edit overlay of each row in `$rows` and queue it for upload.
const WRITE_EDITED_ROWS: &str = "FOR $m IN $rows { \
     UPDATE $m.id SET corrected_hero = $m.corrected_hero, corrected_role = $m.corrected_role, \
     corrected_map_name = $m.corrected_map_name, corrected_outcome = $m.corrected_outcome, \
     corrected_elims = $m.corrected_elims, corrected_deaths = $m.corrected_deaths, \
     corrected_assists = $m.corrected_assists, corrected_damage = $m.corrected_damage, \
     corrected_healing = $m.corrected_healing, corrected_mitigation = $m.corrected_mitigation, \
     game_mode = $m.game_mode, edited_fields = $m.edited_fields, edited_at = $m.edited_at, \
     suspect_fields = $m.suspect_fields, \
     synced = false, upload_reject = '', sync_rev = (sync_rev ?? 0) + 1 RETURN NONE; }";

/// Store the suspect names of each row in `$rows`.
const WRITE_SUSPECTS: &str =
    "FOR $m IN $rows { UPDATE $m.id SET suspect_fields = $m.suspect_fields RETURN NONE; }";

/// The rows whose suspect names an edit of `storage_field` clears, with
/// those names dropped.
fn rows_with_cleared_suspects(
    snaps: Vec<PersonalMatch>,
    storage_field: &str,
) -> Vec<PersonalMatch> {
    snaps
        .into_iter()
        .filter_map(|mut m| {
            let before = m.suspect_fields.clone();
            crate::suspect::clear_edited_suspects(&mut m.suspect_fields, storage_field);
            (m.suspect_fields != before).then_some(m)
        })
        .collect()
}

/// The rows whose uploaded hero or role changes with this timeline. Compared
/// through the real display methods, so it stays in step with the sync path
/// (a `corrected_hero` pins the value whatever the timeline says).
fn rows_to_upload_again(
    snaps: &[PersonalMatch],
    segments: &[super::HeroSegment],
) -> Vec<surrealdb_types::RecordId> {
    snaps
        .iter()
        .filter(|m| {
            let mut probe = (*m).clone();
            probe.heroes_played = segments.to_vec();
            m.display_hero() != probe.display_hero() || m.display_role() != probe.display_role()
        })
        .filter_map(|m| m.id.clone())
        .collect()
}

impl LocalStore {
    /// MANUAL repair helper: stamp a hero/role onto a session and ALL its
    /// snapshots. Destroys the per-snapshot raw reads by design — explicit
    /// human intent overrides the captured values, exactly like
    /// `set_session_map`. The automatic detection path must NOT use this (it
    /// used to, which recorded a 97%-Ana game as Rein when a late swap won
    /// last-write; it now derives a hero timeline instead — see
    /// [`Self::refresh_session_hero_timeline`]).
    pub async fn set_session_hero(
        &self,
        session_id: &str,
        hero: &str,
        role: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        // Write through to the capture rows like set_session_map/outcome do:
        // the GUI and the sync path read personal_match, not match_session, so
        // a session-only update is invisible to both (the 07-18 "Tracer" game).
        // The `hero != $hero` guard keeps re-sync churn out of the every-capture
        // refresh path.
        self.write(
            "UPDATE match_session SET hero = $hero, role = $role WHERE session_id = $sid; \
                 UPDATE personal_match SET hero = $hero, role = $role, synced = false, \
                 upload_reject = '', sync_rev = (sync_rev ?? 0) + 1 \
                 WHERE session_id = $sid AND (hero != $hero OR role != $role)",
        )
        .bind(("hero", hero.to_string()))
        .bind(("role", role.to_string()))
        .bind(("sid", session_id.to_string()))
        .await?;
        // Keep the append-only log in step too (HW-1a jsonl parity). Nothing
        // in the app reads matches.jsonl any more; a manual repair is rare,
        // so the rewrite stays until the log itself is retired.
        let (hero, role) = (hero.to_string(), role.to_string());
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&|m| {
                m.hero = hero.clone();
                m.role = role.clone();
                m.upload_reject = None;
            }),
        );
        Ok(())
    }

    /// AUTOMATIC hero path (HS-1). Re-derive the session's hero timeline from
    /// its RAW snapshots and stamp the result (`heroes_played`) onto every
    /// snapshot row — WITHOUT touching the per-snapshot `hero`/`role` reads,
    /// unlike [`Self::set_session_hero`]. The derived primary (majority over
    /// the segments) then drives `display_hero`/`display_role`, so a late hero
    /// swap is recorded as its own segment instead of a last-write that
    /// mislabels the whole game (the 97%-Ana-recorded-as-Rein bug).
    ///
    /// Runs after every capture, so it mirrors the churn-avoidance of the
    /// other back-fills: it writes a row only when its timeline actually
    /// changed, and re-queues it for sync (`synced = false`) only when the
    /// row's EFFECTIVE (uploaded) hero/role would change — a stable-hero game
    /// is a no-op for sync after its first snapshot. The rows themselves are
    /// rewritten on every capture: a segment's `snapshots` and `last_seen`
    /// move each time. Only the SurrealKV `personal_match` rows carry the
    /// timeline; `matches.jsonl` (no reader) and `match_session` do not, and
    /// the daemon's `live_snapshot.json` picks it up on its next write.
    pub async fn refresh_session_hero_timeline(
        &self,
        session_id: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let (snaps, skipped) = self.session_rows(session_id).await?;
        // A list made without the skipped rows would replace a better one.
        if snaps.is_empty() || skipped > 0 {
            return Ok(());
        }
        // Resolutions are stamped uniformly across a session's rows; gather the
        // union so a partially-written row can't drop a decision.
        let resolutions = collect_segment_resolutions(&snaps);
        let segments = derive_hero_segments(&snaps, &resolutions);

        if self.timeline_migrated() {
            return self
                .store_session_timeline(session_id, &snaps, &segments, &resolutions)
                .await;
        }
        self.stamp_row_timelines(&snaps, &segments, None).await?;
        // matches.jsonl is not stamped: nothing reads it, and this runs after
        // every capture, so a whole-file rewrite here cost a parse of every
        // logged row per capture.
        Ok(())
    }

    /// [`Self::refresh_session_hero_timeline`] on a migrated store: the
    /// timeline is one `hero_timeline` record, written once when it changed.
    /// `snaps` are hydrated, so each row's display is the stored timeline's.
    /// Only rows whose uploaded hero or role changes are written (re-queued
    /// for sync); no row gets a timeline copy.
    async fn store_session_timeline(
        &self,
        session_id: &str,
        snaps: &[super::PersonalMatch],
        segments: &[super::HeroSegment],
        resolutions: &[SegmentResolution],
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let stored = self.get_timeline(session_id).await?;
        if self.timeline_is_unreadable(session_id) {
            // Not `Refused`: a member's decision stays queued for a version
            // that can.
            return Err("this version cannot read the game's stored hero timeline".into());
        }
        let current = stored
            .as_ref()
            .is_some_and(|t| t.heroes_played == segments && t.segment_resolutions == resolutions);
        // No list stored and nothing to store: leave the rows' own copies
        // (an older game keeps showing what it shows today).
        if current || (stored.is_none() && segments.is_empty() && resolutions.is_empty()) {
            return Ok(());
        }
        self.write(format!(
            "{UPSERT_TIMELINE}; \
             UPDATE $changed SET synced = false, upload_reject = '', \
             sync_rev = (sync_rev ?? 0) + 1 RETURN NONE"
        ))
        .bind(("rid", timeline_id(session_id)))
        .bind(("sid", session_id.to_string()))
        .bind(("hp", segments.to_vec()))
        .bind(("sr", resolutions.to_vec()))
        .bind(("changed", rows_to_upload_again(snaps, segments)))
        .await?;
        Ok(())
    }

    /// Before the timeline move: stamp `segments` on the rows that carry
    /// another list, and `resolutions` (a decision the member just made) on
    /// the rows without it. Only rows whose uploaded hero or role changes
    /// are queued for sync; a segment's `snapshots` and `last_seen` move
    /// with every capture. No write when every row is current.
    async fn stamp_row_timelines(
        &self,
        snaps: &[PersonalMatch],
        segments: &[super::HeroSegment],
        resolutions: Option<&[SegmentResolution]>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let ids = |pick: &dyn Fn(&PersonalMatch) -> bool| -> Vec<surrealdb_types::RecordId> {
            snaps
                .iter()
                .filter(|m| pick(m))
                .filter_map(|m| m.id.clone())
                .collect()
        };
        let stamped = ids(&|m| m.heroes_played != segments);
        let resolved = ids(&|m| resolutions.is_some_and(|r| m.segment_resolutions != r));
        if stamped.is_empty() && resolved.is_empty() {
            return Ok(());
        }
        self.write(
            "UPDATE $resolved SET segment_resolutions = $sr RETURN NONE; \
             UPDATE $stamped SET heroes_played = $hp RETURN NONE; \
             UPDATE $changed SET synced = false, upload_reject = '', \
             sync_rev = (sync_rev ?? 0) + 1 RETURN NONE",
        )
        .bind(("resolved", resolved))
        .bind(("sr", resolutions.unwrap_or_default().to_vec()))
        .bind(("stamped", stamped))
        .bind(("hp", segments.to_vec()))
        .bind(("changed", rows_to_upload_again(snaps, segments)))
        .await?;
        Ok(())
    }

    /// MANUAL confirm/dismiss of one derived hero segment (HS-1). Records the
    /// decision in `segment_resolutions` (keyed by segment index; a repeat on
    /// the same index replaces it, and an unrecognized action clears it,
    /// except that Undo of a Dismiss over a hand confirm restores the
    /// confirm: [`apply_segment_action`]) on
    /// EVERY snapshot row (uniform, like `heroes_played`), re-derives the
    /// timeline so the flags and the effective primary update, and queues the
    /// rows whose uploaded hero changes, all in one write. Handles the 1-snapshot flap (e.g. Lijiang "Wuyang"/"Mizuki"):
    /// confirm keeps it as a real swap, dismiss drops it from display+majority.
    pub async fn resolve_hero_segment(
        &self,
        session_id: &str,
        segment: u32,
        action: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let mut snaps = self.rows_to_edit(session_id).await?;
        if snaps.is_empty() {
            return Ok(());
        }
        let mut resolutions = collect_segment_resolutions(&snaps);
        apply_segment_action(&mut resolutions, segment, action);
        let segments = derive_hero_segments(&snaps, &resolutions);

        // The decision, the flags it sets and the re-queued rows are one
        // write. The decision itself is never uploaded, only its effect.
        if !self.timeline_migrated() {
            return self
                .stamp_row_timelines(&snaps, &segments, Some(&resolutions))
                .await;
        }
        // A game with no record shows its last row's own list. Compare every
        // row against that one, so the rows whose uploaded hero changes are
        // queued again.
        if self.get_timeline(session_id).await?.is_none() {
            let shown = snaps
                .last()
                .map(|m| m.heroes_played.clone())
                .unwrap_or_default();
            for m in &mut snaps {
                m.heroes_played = shown.clone();
            }
        }
        self.store_session_timeline(session_id, &snaps, &segments, &resolutions)
            .await
    }

    /// Set a session's map and stamp it onto ALL its snapshots, re-queuing
    /// them for sync. A game has exactly one map, so snapshots that disagree
    /// (missed or misread the label) are corrected, not preserved. A row with
    /// a member's own map keeps the mode of that map.
    pub async fn set_session_map(
        &self,
        session_id: &str,
        map: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let snaps = self.get_session_snapshots(session_id).await?;
        self.write_session_map(session_id, map, snaps, Vec::new())
            .await
    }

    /// The session's map, and the map and mode of every row but the `kept`
    /// ones, in one write. `snaps` are the session's other rows.
    async fn write_session_map(
        &self,
        session_id: &str,
        map: &str,
        snaps: Vec<PersonalMatch>,
        kept: Vec<surrealdb_types::RecordId>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mode = crate::parse::stored_game_mode(map);
        let keeping = !kept.is_empty();
        self.write(format!(
            "UPDATE match_session SET map_name = $map WHERE session_id = $sid; \
             UPDATE personal_match SET map_name = $map, \
             game_mode = IF corrected_map_name {{ game_mode }} ELSE {{ $mode }}, synced = false, \
             upload_reject = '', sync_rev = (sync_rev ?? 0) + 1 \
             WHERE session_id = $sid AND id NOT IN $kept \
             AND (map_name != $map OR (!corrected_map_name AND game_mode != $mode)); \
             {WRITE_SUSPECTS}"
        ))
        .bind(("map", map.to_string()))
        .bind(("mode", mode.clone()))
        .bind(("sid", session_id.to_string()))
        .bind(("kept", kept))
        .bind(("rows", rows_with_cleared_suspects(snaps, "map_name")))
        .await?;
        let map = map.to_string();
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&|m| {
                if keeping && m.has_member_map_edit() {
                    return;
                }
                m.map_name = map.clone();
                if m.corrected_map_name.is_none() {
                    m.game_mode = mode.clone();
                }
                m.upload_reject = None;
                crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "map_name");
            }),
        );
        Ok(())
    }

    /// [`Self::set_session_map`] that leaves a member's own map choice alone.
    ///
    /// A row that carries a member's map choice
    /// ([`PersonalMatch::has_member_map_edit`]) keeps the `map_name` read
    /// under the choice and the `game_mode` stored with it. The session and
    /// every other row take `map`, as in [`Self::set_session_map`]: rows
    /// stored after a choice carry it, but a game from an older version can
    /// have rows without it. Returns how many rows were left alone. With
    /// none, this is [`Self::set_session_map`].
    ///
    /// [`PersonalMatch::has_member_map_edit`]: super::PersonalMatch::has_member_map_edit
    pub async fn set_session_map_keeping_member_choices(
        &self,
        session_id: &str,
        map: &str,
    ) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let snaps = self.get_session_snapshots(session_id).await?;
        let (kept, others): (Vec<_>, Vec<_>) =
            snaps.into_iter().partition(|m| m.has_member_map_edit());
        let kept: Vec<_> = kept.into_iter().filter_map(|m| m.id).collect();
        let count = kept.len();
        self.write_session_map(session_id, map, others, kept)
            .await?;
        Ok(count)
    }

    /// Back-fill an outcome onto a session and every capture snapshot it
    /// contains, re-queuing those snapshots for sync.
    ///
    /// A decided label is written only with `source` naming the read (the
    /// result crop, an outcome screen, or `manual` when the member set it).
    /// With no source the outcome is unread: `unknown`, marked
    /// [`crate::model::OUTCOME_SOURCE_UNREAD`]. The rows stay.
    pub async fn set_session_outcome(
        &self,
        session_id: &str,
        outcome: &str,
        source: Option<&str>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.write_session_outcome(session_id, outcome, source, None)
            .await
    }

    /// The member's own result: the outcome on the session and its rows, and
    /// the edit overlay that uploads it as edited, in one write. With only
    /// the first stored, the game would upload the result as a read.
    pub(super) async fn set_member_outcome(
        &self,
        session_id: &str,
        outcome: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let edit = MatchEdit {
            outcome: Some(outcome.to_string()),
            ..MatchEdit::default()
        };
        self.write_session_outcome(
            session_id,
            outcome,
            Some(crate::model::OUTCOME_SOURCE_MANUAL),
            Some(edit),
        )
        .await
    }

    async fn write_session_outcome(
        &self,
        session_id: &str,
        outcome: &str,
        source: Option<&str>,
        edit: Option<MatchEdit>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let _edits = self.edit_lock.lock().await;
        let stored = crate::model::stored_outcome(outcome, source);
        let now = SurrealDatetime::from(chrono::Utc::now());
        let (write_rows, rows) = match &edit {
            Some(edit) => {
                let mut snaps = self.rows_to_edit(session_id).await?;
                // Clears the outcome's suspect names too.
                snaps.retain_mut(|m| apply_match_edit(m, edit, now));
                (WRITE_EDITED_ROWS, snaps)
            }
            None => {
                let snaps = self.get_session_snapshots(session_id).await?;
                (WRITE_SUSPECTS, rows_with_cleared_suspects(snaps, "outcome"))
            }
        };
        self.write(format!(
            "UPDATE match_session SET final_outcome = $outcome, outcome_source = $source \
             WHERE session_id = $sid; \
             UPDATE personal_match SET outcome = $outcome, outcome_source = $source, \
             synced = false, upload_reject = '', sync_rev = (sync_rev ?? 0) + 1 \
             WHERE session_id = $sid; \
             {write_rows}"
        ))
        .bind(("outcome", stored.outcome.clone()))
        .bind(("source", stored.source.clone()))
        .bind(("sid", session_id.to_string()))
        .bind(("rows", rows))
        .await?;
        let outcome = stored.outcome;
        let source = stored.source;
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&move |m| {
                m.outcome = outcome.clone();
                m.outcome_source = source.clone();
                m.upload_reject = None;
                crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "outcome");
                if let Some(edit) = &edit {
                    apply_match_edit(m, edit, now);
                }
            }),
        );
        Ok(())
    }

    /// Apply a manual stat correction to a game. Writes the fixed values into
    /// the `corrected_*` overlay on EVERY snapshot of the session (leaving the
    /// immutable OCR fields untouched), records which fields were edited, and
    /// re-queues the rows for sync. Editing all snapshots — not just the final
    /// one — means whichever snapshot the server-side per-session upsert lands
    /// last still carries the correction, and mirrors the write-through the
    /// outcome/map/hero back-fills already use. The `matches.jsonl` record is
    /// rewritten with the same overlay so it stays in step.
    pub async fn edit_match(
        &self,
        session_id: &str,
        edit: &MatchEdit,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let _rev = self.rev_guard_session(session_id);
        let _edits = self.edit_lock.lock().await;
        let now = SurrealDatetime::from(chrono::Utc::now());
        let mut rows = self.rows_to_edit(session_id).await?;
        rows.retain_mut(|m| apply_match_edit(m, edit, now));
        if !rows.is_empty() {
            self.write(WRITE_EDITED_ROWS).bind(("rows", rows)).await?;
        }
        let edit = edit.clone();
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&move |m| {
                if apply_match_edit(m, &edit, now) {
                    m.upload_reject = None;
                }
            }),
        );
        Ok(())
    }
}
