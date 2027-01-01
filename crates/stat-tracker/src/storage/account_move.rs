//! The member's own account changes: moving the games saved under one name to
//! another ([`super::StoreCommand::MoveAccountGames`]), and setting one
//! game's account in Edit ([`super::StoreCommand::SetGameAccount`]).

use std::collections::{HashMap, HashSet};

use super::files::{rewrite_match_log, rewrite_match_log_session};
use super::{LocalStore, PersonalMatch, Refused};
use crate::account::{ACCOUNT_FIELD, AccountTag, names_eq, resolve_account_tags};
use crate::config::own_name;

/// The sessions whose game counts as `name`'s, from each row's session id and
/// account tag. A game whose captures name two accounts belongs to neither
/// (unless the member set one of them), and a row with no session id is left out.
pub(crate) fn games_under<'a>(
    rows: impl IntoIterator<Item = (&'a str, AccountTag)>,
    name: &str,
) -> HashSet<String> {
    let mut tags: HashMap<&str, Vec<AccountTag>> = HashMap::new();
    for (session_id, tag) in rows {
        if !session_id.is_empty() {
            tags.entry(session_id).or_default().push(tag);
        }
    }
    tags.into_iter()
        .filter(|(_, tags)| resolve_account_tags(tags).is_some_and(|got| names_eq(&got, name)))
        .map(|(session_id, _)| session_id.to_string())
        .collect()
}

/// Put the member's own choice on one row: the name (or none), and the mark
/// that makes it win over every read.
pub(crate) fn set_row_account(m: &mut PersonalMatch, account: Option<&str>) {
    m.account = account.map(str::to_string);
    if !m.field_edited(ACCOUNT_FIELD) {
        m.edited_fields.push(ACCOUNT_FIELD.to_string());
    }
    m.upload_reject = None;
}

impl LocalStore {
    /// Set one game's account to the member's choice, `None` for no account,
    /// and queue the game for upload. Captures stored later keep their own
    /// read, and the choice still wins over them.
    pub async fn set_game_account(
        &self,
        session_id: &str,
        account: Option<&str>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        super::require_session_id(session_id)?;
        let account = match account {
            None => None,
            Some(raw) => match own_name(raw) {
                Some(name) => Some(name.to_string()),
                None => return Err(Box::new(Refused("refused: not an account name".into()))),
            },
        };
        let _rev = self.rev_guard_session(session_id);
        self.write(
            "UPDATE personal_match SET account = $account, \
             edited_fields = array::add(edited_fields ?? [], $mark), synced = false, \
             upload_reject = '', sync_rev = (sync_rev ?? 0) + 1 \
             WHERE session_id = $sid",
        )
        .bind(("account", account.clone()))
        .bind(("mark", ACCOUNT_FIELD.to_string()))
        .bind(("sid", session_id.to_string()))
        .await?;
        rewrite_match_log_session(
            &self.data_dir,
            session_id,
            Some(&|m| set_row_account(m, account.as_deref())),
        );
        Ok(())
    }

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
                "SELECT VALUE [session_id, account, (edited_fields ?? []) CONTAINS $mark] \
                 FROM personal_match WHERE session_id != '' \
                 AND (account != NONE OR (edited_fields ?? []) CONTAINS $mark)",
            )
            .bind(("mark", ACCOUNT_FIELD.to_string()))
            .await?;
        let rows: Vec<(String, Option<String>, bool)> = response.take(0)?;
        let games = games_under(
            rows.iter().map(|(session_id, name, set_by_member)| {
                let tag = AccountTag {
                    name: name.clone(),
                    set_by_member: *set_by_member,
                };
                (session_id.as_str(), tag)
            }),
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
