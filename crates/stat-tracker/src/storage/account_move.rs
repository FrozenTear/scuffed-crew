//! Moving the games saved under one account name to another, when the member
//! asks for it ([`super::StoreCommand::MoveAccountGames`]).

use std::collections::{HashMap, HashSet};

use super::files::rewrite_match_log;
use super::{LocalStore, Refused};
use crate::account::{names_eq, resolve_game_account};
use crate::config::own_name;

/// The sessions whose game counts as `name`'s, from each row's session id and
/// account tag. A game whose captures name two accounts belongs to neither,
/// and a row with no session id is left out.
pub(crate) fn games_under<'a>(
    rows: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    name: &str,
) -> HashSet<String> {
    let mut tags: HashMap<&str, Vec<Option<&str>>> = HashMap::new();
    for (session_id, account) in rows {
        if !session_id.is_empty() {
            tags.entry(session_id).or_default().push(account);
        }
    }
    tags.into_iter()
        .filter(|(_, tags)| {
            resolve_game_account(tags.iter().copied()).is_some_and(|got| names_eq(&got, name))
        })
        .map(|(session_id, _)| session_id.to_string())
        .collect()
}

impl LocalStore {
    /// Put every game saved under `from` under `to`, and queue those games
    /// for upload.
    ///
    /// All rows of a game are queued, not only the tagged ones: with just an
    /// older capture waiting, the site would get that one's stats.
    pub async fn move_account_games(
        &self,
        from: &str,
        to: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (Some(from), Some(to)) = (own_name(from), own_name(to)) else {
            return Err(Box::new(Refused("refused: not an account name".into())));
        };
        let mut response = self
            .db()
            .await
            .query(
                "SELECT VALUE [session_id, account] FROM personal_match \
                 WHERE account != NONE AND session_id != ''",
            )
            .await?;
        let rows: Vec<(String, String)> = response.take(0)?;
        let games = games_under(
            rows.iter()
                .map(|(session_id, account)| (session_id.as_str(), Some(account.as_str()))),
            from,
        );
        if games.is_empty() {
            return Ok(());
        }
        let _rev = self.rev_guard_sessions(games.iter().map(String::as_str));
        self.write(
            "UPDATE personal_match SET account = $to, synced = false, \
             upload_reject = '', sync_rev = (sync_rev ?? 0) + 1 \
             WHERE session_id IN $games",
        )
        .bind(("to", to.to_string()))
        .bind(("games", games.iter().cloned().collect::<Vec<String>>()))
        .await?;
        rewrite_match_log(
            &self.data_dir,
            |session_id| games.contains(session_id),
            Some(&|m| {
                m.account = Some(to.to_string());
                m.upload_reject = None;
            }),
        );
        Ok(())
    }
}
