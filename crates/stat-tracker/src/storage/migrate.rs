//! The on-open pack-key hero migration.

use surrealdb_types::{RecordId, SurrealValue};

use super::{LocalStore, PersonalMatch, rewrite_match_log_session};

/// Display name and role for a pack file key or a hero the table already names.
///
/// `wrecking-ball` becomes `Wrecking Ball` / Tank. A stored display name such
/// as `Wrecking Ball` keeps that text and still returns the table role, so a
/// wrong role can be corrected. A folded alias such as `Lucio` keeps its
/// stored spelling. `None` when the text is not a known hero.
fn known_hero_role(raw: &str) -> Option<(String, String)> {
    let from_pack = scuffed_types::hero_for_pack_file(raw);
    let display = from_pack
        .map(|row| row.display)
        .or_else(|| scuffed_types::hero_key_to_name(raw))?;
    let role = scuffed_types::role_for_hero_name(display)?.to_string();
    let hero = if from_pack.is_some() || raw.trim() == display {
        display.to_string()
    } else {
        raw.trim().to_string()
    };
    Some((hero, role))
}

/// Write `hero` and `role` from the hero table when this text is a known hero.
fn apply_known_hero(hero: &mut String, role: &mut String) -> bool {
    let Some((next_hero, next_role)) = known_hero_role(hero) else {
        return false;
    };
    let mut changed = false;
    if *hero != next_hero {
        *hero = next_hero;
        changed = true;
    }
    if *role != next_role {
        *role = next_role;
        changed = true;
    }
    changed
}

/// Rewrite pack-key heroes, and fix a wrong role on a canonical hero.
///
/// Returns whether any field changed. The row is marked unsynced only when
/// the hero or role that would be uploaded changes.
fn rewrite_pack_key_fields(row: &mut PersonalMatch) -> bool {
    let before_hero = row.display_hero().to_string();
    let before_role = row.display_role().to_string();
    let mut changed = false;
    changed |= apply_known_hero(&mut row.hero, &mut row.role);
    if let Some(current) = row.corrected_hero.clone() {
        let mut hero = current;
        let had_role = row.corrected_role.is_some();
        let mut role = row.corrected_role.clone().unwrap_or_default();
        if apply_known_hero(&mut hero, &mut role) {
            let hero_changed = row.corrected_hero.as_deref() != Some(hero.as_str());
            let role_changed = had_role && row.corrected_role.as_deref() != Some(role.as_str());
            if hero_changed || role_changed {
                row.corrected_hero = Some(hero);
                if had_role || hero_changed {
                    row.corrected_role = Some(role);
                }
                changed = true;
            }
        }
    }
    for segment in &mut row.heroes_played {
        changed |= apply_known_hero(&mut segment.hero, &mut segment.role);
    }
    if !changed {
        return false;
    }
    if before_hero != row.display_hero() || before_role != row.display_role() {
        row.synced = false;
        row.sync_rev = row.sync_rev.saturating_add(1);
        row.upload_reject = None;
    }
    true
}

/// `store_meta` record holding the tracker version that last finished
/// [`LocalStore::migrate_pack_key_heroes`].
fn pack_key_marker() -> RecordId {
    RecordId::new("store_meta", "pack_key_heroes")
}

#[derive(Debug, serde::Deserialize, SurrealValue)]
#[surreal(crate = "::surrealdb_types")]
struct PackKeyMarker {
    #[surreal(default)]
    version: String,
}

/// Rows read per page by [`LocalStore::migrate_pack_key_heroes`].
const PACK_KEY_PAGE: usize = 500;

impl LocalStore {
    /// Give rows stored before `recognizer` and `suspect_fields` existed the
    /// defaults the schema has for them.
    ///
    /// SurrealDB applies a field's `DEFAULT` to a new row only. An `UPDATE` of
    /// a row without the field is refused, so no edit, result or synced mark
    /// of such a game could be stored.
    ///
    /// Runs on every open; a second run finds no row. Uploads already read a
    /// row without a recognizer as `ocr-v1`, so no game is queued. A failure
    /// does not keep the store from opening: the next open tries again.
    pub(super) async fn fill_row_defaults(&self) {
        let _rev = self.rev_guard();
        let filled = self
            .write(
                "UPDATE personal_match SET recognizer = recognizer ?? 'ocr-v1', \
                 suspect_fields = suspect_fields ?? [] \
                 WHERE recognizer = NONE OR suspect_fields = NONE RETURN NONE",
            )
            .await;
        if let Err(e) = filled {
            tracing::warn!(
                error = %e,
                "could not bring games from an older version up to date; trying again at the next start"
            );
        }
    }

    /// [`Self::migrate_pack_key_heroes`], unless this version has finished it
    /// on this store. It reads every row, and new reads are stored with the
    /// display name and its role already. Another version runs it again: its
    /// hero table may differ, and it may read rows this one skips.
    ///
    /// The Edit form can store a role that is not the hero's. The game shows
    /// that role until another version runs the pass. The website always
    /// takes the role from the hero.
    pub(super) async fn migrate_pack_key_heroes_once_per_version(
        &self,
        version: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let marker: Option<PackKeyMarker> = self
            .db()
            .await
            .query("SELECT version FROM $rid")
            .bind(("rid", pack_key_marker()))
            .await?
            .take(0)
            // A marker this version cannot read: run the pass.
            .unwrap_or_default();
        if marker.is_some_and(|m| m.version == version) {
            return Ok(());
        }
        if !self.migrate_pack_key_heroes().await? {
            return Ok(());
        }
        let _rev = self.rev_guard();
        let marked = self
            .write("UPSERT $rid SET version = $v RETURN NONE")
            .bind(("rid", pack_key_marker()))
            .bind(("v", version.to_string()))
            .await;
        if let Err(e) = marked {
            tracing::warn!(
                error = %e,
                "could not note that the saved hero names are checked; checking them again at the next start"
            );
        }
        Ok(())
    }

    /// Rewrite saved pack-key heroes to the display name, and set the role
    /// from the hero table. A row that already says `Wrecking Ball` keeps
    /// that name and still gets Tank when the stored role is wrong.
    ///
    /// Runs at the first open by each version. A second run finds nothing to
    /// change and writes nothing. A game is queued for upload only when the
    /// hero or role that would be sent actually changes.
    ///
    /// Reads the rows in pages (never the whole table). Each row is renamed
    /// as stored; the uploaded hero is compared on the row as reads show it
    /// (with its game's `hero_timeline` record). Timeline records are renamed
    /// too, written after the row pass so every page compares against the
    /// records as they were.
    ///
    /// A write that fails does not keep the store from opening: the game
    /// keeps its old name, a warning says so, and the next open tries again.
    /// Its timeline record is left alone too, or that next pass would see no
    /// change in what the site gets and not queue the game. A read that
    /// fails is still an error. Returns whether every write landed.
    pub async fn migrate_pack_key_heroes(
        &self,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let _rev = self.rev_guard();
        let mut rewritten = 0usize;
        let mut reupload = 0usize;
        let mut sessions = std::collections::BTreeSet::new();
        let mut failed = std::collections::BTreeSet::new();
        let mut last_error = None;
        let mut renamed: std::collections::HashMap<String, super::timeline::TimelineRecord> =
            std::collections::HashMap::new();
        let mut pages = super::export::RowPages::new(PACK_KEY_PAGE);
        while let Some(rows) = pages.next(self).await? {
            // Records count only on a migrated store; before the marker the
            // move rebuilds them from these (renamed) rows.
            let old = if self.timeline_migrated() {
                self.load_timelines(rows.iter().map(|r| r.session_id.as_str()))
                    .await?
            } else {
                std::collections::HashMap::new()
            };
            for mut row in rows {
                let record = old.get(&row.session_id);
                let shown = |row: &PersonalMatch, t: Option<&super::timeline::TimelineRecord>| {
                    let mut view = row.clone();
                    if let Some(t) = t {
                        view.heroes_played = t.heroes_played.clone();
                        view.segment_resolutions = t.segment_resolutions.clone();
                    }
                    (
                        view.display_hero().to_string(),
                        view.display_role().to_string(),
                    )
                };
                let before = shown(&row, record);
                let row_changed = rewrite_pack_key_fields(&mut row);
                let new_record = record.map(|t| {
                    let mut t = t.clone();
                    let mut changed = false;
                    for segment in &mut t.heroes_played {
                        changed |= apply_known_hero(&mut segment.hero, &mut segment.role);
                    }
                    if changed {
                        renamed.insert(row.session_id.clone(), t.clone());
                    }
                    t
                });
                let queue = before != shown(&row, new_record.as_ref());
                if !row_changed && !queue {
                    continue;
                }
                if let Err(e) = self.write_rewritten_match(&row, queue).await {
                    failed.insert(row.session_id.clone());
                    last_error = Some(e.to_string());
                    continue;
                }
                if !row.session_id.is_empty() {
                    sessions.insert(row.session_id.clone());
                }
                rewritten += 1;
                if queue {
                    reupload += 1;
                }
            }
        }
        for (session_id, t) in &renamed {
            if failed.contains(session_id) {
                continue;
            }
            if let Err(e) = self.put_timeline(t).await {
                failed.insert(session_id.clone());
                last_error = Some(e.to_string());
            }
        }
        for session in self.get_all_sessions().await? {
            // The update below is keyed by session id, and an empty id would
            // rename every session row that has one.
            if session.session_id.is_empty() {
                continue;
            }
            let Some((hero, role)) = known_hero_role(&session.hero) else {
                continue;
            };
            if session.hero == hero && session.role == role {
                continue;
            }
            let written = self
                .write(
                    "UPDATE match_session SET hero = $hero, role = $role WHERE session_id = $sid",
                )
                .bind(("hero", hero.to_string()))
                .bind(("role", role))
                .bind(("sid", session.session_id.clone()))
                .await;
            if let Err(e) = written {
                failed.insert(session.session_id);
                last_error = Some(e.to_string());
                continue;
            }
            sessions.insert(session.session_id);
        }
        for session_id in sessions.difference(&failed) {
            rewrite_match_log_session(
                self.data_dir.as_path(),
                session_id,
                Some(&|row| {
                    rewrite_pack_key_fields(row);
                }),
            );
        }
        if rewritten > 0 {
            tracing::info!(rewritten, reupload, "rewrote saved pack key heroes");
        }
        if let Some(error) = last_error {
            tracing::warn!(
                games = failed.len(),
                error = %error,
                "could not rewrite the saved hero names of some games; trying again at the next start"
            );
        }
        Ok(failed.is_empty())
    }

    async fn write_rewritten_match(
        &self,
        row: &PersonalMatch,
        reupload: bool,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let Some(id) = row.id.clone() else {
            return Ok(());
        };
        let mut sql =
            String::from("UPDATE $id SET hero = $hero, role = $role, heroes_played = $hp");
        if reupload {
            sql.push_str(", synced = false, upload_reject = '', sync_rev = (sync_rev ?? 0) + 1");
        }
        if row.corrected_hero.is_some() {
            sql.push_str(", corrected_hero = $ch, corrected_role = $cr");
        }
        let mut query = self
            .write(sql)
            .bind(("id", id))
            .bind(("hero", row.hero.clone()))
            .bind(("role", row.role.clone()))
            .bind(("hp", row.heroes_played.clone()));
        if let Some(hero) = row.corrected_hero.clone() {
            query = query
                .bind(("ch", hero))
                .bind(("cr", row.corrected_role.clone().unwrap_or_default()));
        }
        query.await?;
        Ok(())
    }
}
