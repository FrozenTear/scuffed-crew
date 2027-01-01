//! Which rows an upload pass works on: the unsent ones, and for each game its
//! newest stored row. Also whether any game waits for more than the member.

use std::collections::{HashMap, HashSet};

use crate::*;

/// The rows of one pass, `played_at` ASC.
#[derive(Debug, Default)]
pub(crate) struct UploadRows {
    pub(crate) rows: Vec<storage::PersonalMatch>,
    /// The account of each game with a session id.
    pub(crate) accounts: HashMap<String, Option<String>>,
}

/// Add each game's newest stored row to its unsent ones when it is not there
/// (synced before, or refused by the site). The pass then sends that row, and
/// claims it, so a change during the upload keeps the game queued. A newest
/// row that is there takes what older stored rows know (hero list, name
/// recognizer) and keeps its own `sync_rev`. A game whose newest row cannot
/// be read waits for another pass.
pub(crate) async fn with_newest_stored(
    store: &storage::LocalStore,
    mut rows: Vec<storage::PersonalMatch>,
) -> UploadRows {
    let unsent: HashSet<String> = rows
        .iter()
        .map(|row| row.session_id.clone())
        .filter(|sid| !sid.is_empty())
        .collect();
    let mut accounts = HashMap::new();
    let mut newest = HashMap::new();
    for session_id in unsent {
        match store.upload_game(&session_id).await {
            Ok(Some(game)) => {
                accounts.insert(session_id.clone(), game.account);
                newest.insert(session_id, game.newest);
            }
            Ok(None) => {}
            Err(e) => {
                tracing::error!(
                    target: "scuffed_stat_tracker",
                    error = %e,
                    "failed to read a game's stored rows, not sent in this pass"
                );
            }
        }
    }
    rows.retain(|row| row.session_id.is_empty() || newest.contains_key(&row.session_id));
    for row in &mut rows {
        if newest
            .get(&row.session_id)
            .is_some_and(|stored| stored.id == row.id)
            && let Some(stored) = newest.remove(&row.session_id)
        {
            row.heroes_played = stored.heroes_played;
            row.name_recognizer = stored.name_recognizer;
        }
    }
    if !newest.is_empty() {
        rows.extend(newest.into_values());
        rows.sort_by_key(|row| row.played_at);
    }
    UploadRows { rows, accounts }
}

/// True when a pass over these unsent rows would send a game or settle a
/// local-only one. A game held for review does not count: only the member
/// can release it, and the next check after that counts it. This reads the
/// stored rows of each held game, so it does not run on the event loop.
pub(crate) async fn uploads_waiting(
    store: &storage::LocalStore,
    unsent: Vec<storage::PersonalMatch>,
) -> bool {
    let mut games: Vec<Vec<storage::PersonalMatch>> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for row in unsent {
        if row.session_id.is_empty() {
            games.push(vec![row]);
            continue;
        }
        let index = *at.entry(row.session_id.clone()).or_insert(games.len());
        if index == games.len() {
            games.push(Vec::new());
        }
        games[index].push(row);
    }
    // One game at a time: in a real backlog the first one answers.
    for game in games {
        let split = split_local_only(with_newest_stored(store, game).await.rows);
        if !split.local_only.is_empty()
            || newest_games(split.send)
                .iter()
                .any(|row| !sync::row_needs_review(row))
        {
            return true;
        }
    }
    false
}

/// One row per game, newest game first, from rows in `played_at` ASC order.
pub(crate) fn newest_games(mut rows: Vec<storage::PersonalMatch>) -> Vec<storage::PersonalMatch> {
    rows.reverse();
    storage::latest_per_game(rows)
}
