//! Rows this version cannot read: a later tracker wrote them, or they are
//! damaged. Every read skips them and says so in the log once. They stay in
//! the store as they are, so a version that knows them shows them again.

// `RecordId` can hold a regex, whose match cache is not part of its order.
#![allow(clippy::mutable_key_type)]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use surrealdb_types::{Datetime as SurrealDatetime, RecordId, SurrealValue, Value};

use super::timeline::{TIMELINE_TABLE, timeline_id};
use super::{LocalStore, PersonalMatch};

/// The skipped rows, by record id.
pub(super) type SkippedRows = BTreeMap<RecordId, Skipped>;

/// What a skipped row still says about its game.
#[derive(Debug, Clone)]
pub(super) struct Skipped {
    session_id: Option<String>,
    played_at: Option<SurrealDatetime>,
}

impl LocalStore {
    fn skipped(&self) -> std::sync::MutexGuard<'_, SkippedRows> {
        self.skipped_rows.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The rows of one query that this version can read, in their order. The
    /// query must select `id`, or a skipped row is not logged. A table is
    /// always read as the same `T`.
    pub(super) fn readable<T: SurrealValue>(&self, rows: Vec<Value>) -> Vec<T> {
        let known: BTreeSet<RecordId> = self.skipped().keys().cloned().collect();
        let mut out = Vec::with_capacity(rows.len());
        let (mut fixed, mut bad, mut example) = (Vec::new(), Vec::new(), None);
        for row in rows {
            let id = match row.get("id") {
                Value::RecordId(id) => Some(id.clone()),
                _ => None,
            };
            let about = Skipped {
                session_id: match row.get("session_id") {
                    Value::String(sid) if !sid.is_empty() => Some(sid.clone()),
                    _ => None,
                },
                played_at: match row.get("played_at") {
                    Value::Datetime(at) => Some(*at),
                    _ => None,
                },
            };
            match T::from_value(row) {
                Ok(read) => {
                    out.push(read);
                    fixed.extend(id.filter(|id| known.contains(id)));
                }
                Err(e) => {
                    if let Some(id) = id {
                        if !known.contains(&id) {
                            example.get_or_insert_with(|| (format!("{id:?}"), e.to_string()));
                        }
                        bad.push((id, about));
                    }
                }
            }
        }
        if fixed.is_empty() && bad.is_empty() {
            return out;
        }
        let mut skipped = self.skipped();
        for id in &fixed {
            skipped.remove(id);
        }
        let before = skipped.len();
        skipped.extend(bad);
        let new = skipped.len() - before;
        drop(skipped);
        if let Some((row, error)) = example {
            tracing::warn!(
                rows = new,
                example = %row,
                error = %error,
                "stored rows this version cannot read were skipped; they stay in the store for a version that can"
            );
        }
        out
    }

    /// The last read of this game's stored timeline skipped it.
    pub(super) fn timeline_is_unreadable(&self, session_id: &str) -> bool {
        self.skipped().contains_key(&timeline_id(session_id))
    }

    /// A read skipped a row of this row's game that can be newer than it, or
    /// the game's stored timeline.
    pub(super) fn newer_row_was_skipped(&self, row: &PersonalMatch) -> bool {
        self.skipped().iter().any(|(id, skipped)| {
            let table = id.table.as_str();
            skipped.session_id.as_deref() == Some(row.session_id.as_str())
                && (table == "personal_match" || table == TIMELINE_TABLE)
                && skipped.played_at.is_none_or(|at| at >= row.played_at)
        })
    }

    /// Drop the rows of games this version knows only in part. The site keeps
    /// the last snapshot it is sent, so an older one sent in place of a newer
    /// skipped row would replace better stats there. The log names each held
    /// game once.
    pub(super) fn without_half_read_games(&self, rows: Vec<PersonalMatch>) -> Vec<PersonalMatch> {
        // The newest skipped row of a game. `None`: it can be the newest.
        let mut skipped: HashMap<String, Option<SurrealDatetime>> = HashMap::new();
        for (id, row) in self.skipped().iter() {
            let table = id.table.as_str();
            if let Some(sid) = &row.session_id
                && (table == "personal_match" || table == TIMELINE_TABLE)
            {
                skipped
                    .entry(sid.clone())
                    .and_modify(|at| *at = at.zip(row.played_at).map(|(a, b)| a.max(b)))
                    .or_insert(row.played_at);
            }
        }
        let mut newest: HashMap<String, SurrealDatetime> = HashMap::new();
        for row in &rows {
            newest
                .entry(row.session_id.clone())
                .and_modify(|at| *at = row.played_at.max(*at))
                .or_insert(row.played_at);
        }
        newest.retain(|sid, newest| {
            skipped
                .get(sid)
                .is_some_and(|at| at.is_none_or(|at| at >= *newest))
        });
        let held: BTreeSet<String> = newest.into_keys().collect();
        let mut logged = self.held_uploads.lock().unwrap_or_else(|e| e.into_inner());
        for session_id in held.difference(&logged) {
            tracing::warn!(
                session_id,
                "not uploaded: this version cannot read the game's newest stored row or its hero timeline"
            );
        }
        logged.clone_from(&held);
        rows.into_iter()
            .filter(|row| !held.contains(&row.session_id))
            .collect()
    }
}
