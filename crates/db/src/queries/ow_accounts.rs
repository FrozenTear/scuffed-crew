//! Per-account Overwatch stats (#1333): `member_ow_account` rows and the
//! `?account=` filter over `personal_match.account_id`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use surrealdb::types::Datetime as SurrealDatetime;
use surrealdb_types::{RecordId, SurrealValue};

use crate::types::PersonalMatch;
use crate::{with_timeout, Database, DbError, DbResult};
use scuffed_types::{
    account_name_key, OwAccountCrew, OwAccountOwner, PersonalMatchAccount, OW_ACCOUNT_CAP,
};

/// Which of a member's games a stats read includes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum StatsAccountScope {
    /// Every stored game. Members with no accounts, `?account=all` on owner
    /// routes, and callers that want today's unfiltered totals.
    #[default]
    All,
    /// Games tagged with one of `ids`, plus untagged rows when
    /// `include_untagged` is true.
    Filter {
        ids: Vec<String>,
        include_untagged: bool,
    },
    /// Crew-visible games: visible accounts, plus untagged when main is
    /// visible. Members with no accounts keep every game.
    CrewVisible,
    /// No games. Used when crew default selects a hidden main.
    Empty,
}

pub(crate) fn account_scope_sql(scope: &StatsAccountScope) -> &'static str {
    match scope {
        StatsAccountScope::All => "",
        StatsAccountScope::Empty => " AND false",
        StatsAccountScope::Filter {
            include_untagged: true,
            ..
        } => " AND (account_id IN $account_ids OR account_id IS NONE)",
        StatsAccountScope::Filter {
            include_untagged: false,
            ..
        } => " AND account_id IN $account_ids",
        StatsAccountScope::CrewVisible => CREW_VISIBLE_SQL,
    }
}

/// Members with no live accounts keep every game. Otherwise keep visible
/// tagged games, and untagged games only when main is visible.
const CREW_VISIBLE_SQL: &str = " AND (\
    (SELECT count() FROM member_ow_account WHERE member_id = $mid AND merged_into IS NONE GROUP ALL)[0].count = 0 \
    OR account_id IN (SELECT VALUE meta::id(id) FROM member_ow_account WHERE member_id = $mid AND merged_into IS NONE AND hidden = false) \
    OR (account_id IS NONE AND (SELECT VALUE hidden FROM member_ow_account WHERE member_id = $mid AND is_main = true AND merged_into IS NONE LIMIT 1)[0] = false)\
)";

pub(crate) fn bind_account_scope<'a>(
    q: surrealdb::method::Query<'a, surrealdb::engine::any::Any>,
    scope: &'a StatsAccountScope,
) -> surrealdb::method::Query<'a, surrealdb::engine::any::Any> {
    match scope {
        StatsAccountScope::Filter { ids, .. } => q.bind(("account_ids", ids.clone())),
        _ => q,
    }
}

/// Leaderboard and roster scans have no single `$mid`. Bind the visible
/// account ids and the members whose untagged games stay on the board.
pub(crate) const CREW_VISIBLE_GLOBAL_SQL: &str = " AND (\
    member_id NOT IN $members_with_accounts \
    OR account_id IN $visible_account_ids \
    OR (account_id IS NONE AND member_id IN $members_main_visible)\
)";

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct DbOwAccount {
    #[surreal(default)]
    id: Option<RecordId>,
    member_id: String,
    name: String,
    name_key: String,
    #[serde(default)]
    #[surreal(default)]
    aliases: Vec<String>,
    #[serde(default)]
    #[surreal(default)]
    alias_keys: Vec<String>,
    #[serde(default)]
    #[surreal(default)]
    is_main: bool,
    #[serde(default = "default_hidden")]
    #[surreal(default)]
    hidden: bool,
    #[serde(default)]
    #[surreal(default)]
    merged_into: Option<String>,
    created_at: SurrealDatetime,
}

fn default_hidden() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct OwAccount {
    pub id: String,
    pub member_id: String,
    pub name: String,
    pub name_key: String,
    pub aliases: Vec<String>,
    pub alias_keys: Vec<String>,
    pub is_main: bool,
    pub hidden: bool,
    pub merged_into: Option<String>,
    pub created_at: DateTime<Utc>,
}

fn db_to_account(db: DbOwAccount) -> OwAccount {
    let id = db
        .id
        .map(|r| crate::record_id_key_to_string(r.key))
        .unwrap_or_else(|| "unknown".to_string());
    OwAccount {
        id,
        member_id: db.member_id,
        name: db.name,
        name_key: db.name_key,
        aliases: db.aliases,
        alias_keys: db.alias_keys,
        is_main: db.is_main,
        hidden: db.hidden,
        merged_into: db.merged_into.filter(|s| !s.is_empty()),
        created_at: db.created_at.into(),
    }
}

fn account_rid(id: &str) -> RecordId {
    RecordId::new("member_ow_account", id)
}

fn account_lock_rid(member_id: &str) -> RecordId {
    RecordId::new("member_ow_account_lock", member_id)
}

const ACCOUNT_TXN_ATTEMPTS: u32 = 8;

fn is_txn_conflict_text(text: &str) -> bool {
    let msg = text.to_ascii_lowercase();
    msg.contains("transaction conflict") && msg.contains("can be retried")
}

fn txn_conflict(errors: &std::collections::HashMap<usize, surrealdb::Error>) -> bool {
    errors
        .values()
        .any(|e| is_txn_conflict_text(&e.to_string()))
}

/// Outcome of resolving one uploaded account name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveAccount {
    Tagged(String),
    Ignored,
}

impl Database {
    pub async fn list_ow_accounts(&self, member_id: &str) -> DbResult<Vec<OwAccount>> {
        with_timeout(async {
            let mut result = self
                .client
                .query("SELECT * FROM member_ow_account WHERE member_id = $mid")
                .bind(("mid", member_id.to_string()))
                .await?;
            let rows: Vec<DbOwAccount> = result.take(0)?;
            Ok(rows.into_iter().map(db_to_account).collect())
        })
        .await
    }

    pub async fn live_ow_accounts(&self, member_id: &str) -> DbResult<Vec<OwAccount>> {
        Ok(self
            .list_ow_accounts(member_id)
            .await?
            .into_iter()
            .filter(|a| a.merged_into.is_none())
            .collect())
    }

    pub async fn get_ow_account(&self, member_id: &str, id: &str) -> DbResult<Option<OwAccount>> {
        with_timeout(async {
            let mut result = self
                .client
                .query("SELECT * FROM $rid WHERE member_id = $mid")
                .bind(("rid", account_rid(id)))
                .bind(("mid", member_id.to_string()))
                .await?;
            let rows: Vec<DbOwAccount> = result.take(0)?;
            Ok(rows.into_iter().next().map(db_to_account))
        })
        .await
    }

    /// Follow `merged_into` one step so a merged-away id still resolves.
    pub async fn resolve_ow_account_id(
        &self,
        member_id: &str,
        id: &str,
    ) -> DbResult<Option<OwAccount>> {
        let Some(account) = self.get_ow_account(member_id, id).await? else {
            return Ok(None);
        };
        if let Some(target) = account.merged_into.as_deref() {
            return self.get_ow_account(member_id, target).await;
        }
        Ok(Some(account))
    }

    async fn find_live_by_key(
        &self,
        member_id: &str,
        name_key: &str,
    ) -> DbResult<Option<OwAccount>> {
        let live = self.live_ow_accounts(member_id).await?;
        Ok(live
            .into_iter()
            .find(|a| a.name_key == name_key || a.alias_keys.iter().any(|k| k == name_key)))
    }

    /// Create `name` as the first main, visible. No-op when the member
    /// already has any account row.
    pub async fn ensure_first_main_account(
        &self,
        member_id: &str,
        name: &str,
    ) -> DbResult<Option<OwAccount>> {
        self.create_ow_account_locked(member_id, name, true).await
    }

    /// Create or reuse an account under the per-member lock.
    ///
    /// `first_only` is the `main_account` hint: create only when the member
    /// has no account rows yet. Otherwise the first live account is main and
    /// visible, and every later create starts hidden. Existing rows, including
    /// ones the owner unhid, are never updated here.
    async fn create_ow_account_locked(
        &self,
        member_id: &str,
        name: &str,
        first_only: bool,
    ) -> DbResult<Option<OwAccount>> {
        let name_key = account_name_key(name);
        let mut last_conflict: Option<DbError> = None;
        for _attempt in 0..ACCOUNT_TXN_ATTEMPTS {
            if let Some(found) = self.find_live_by_key(member_id, &name_key).await? {
                return Ok(Some(found));
            }
            let id = uuid::Uuid::new_v4().simple().to_string();
            let sql = if first_only {
                "BEGIN TRANSACTION;
                 UPSERT $lock SET member_id = $mid, bumped_at = time::now();
                 LET $all = (SELECT VALUE id FROM member_ow_account WHERE member_id = $mid);
                 LET $hit = (SELECT * FROM member_ow_account
                   WHERE member_id = $mid AND merged_into IS NONE
                     AND (name_key = $key OR alias_keys CONTAINS $key) LIMIT 1);
                 IF array::len($hit) > 0 {
                   RETURN $hit;
                 } ELSE IF array::len($all) > 0 {
                   RETURN [];
                 } ELSE {
                   CREATE $rid SET
                     member_id = $mid, name = $name, name_key = $key,
                     aliases = [], alias_keys = [],
                     is_main = true, hidden = false,
                     merged_into = NONE, created_at = time::now()
                   RETURN AFTER;
                 };
                 COMMIT TRANSACTION;"
            } else {
                "BEGIN TRANSACTION;
                 UPSERT $lock SET member_id = $mid, bumped_at = time::now();
                 LET $all = (SELECT VALUE id FROM member_ow_account WHERE member_id = $mid);
                 LET $live = (SELECT VALUE id FROM member_ow_account
                   WHERE member_id = $mid AND merged_into IS NONE);
                 LET $hit = (SELECT * FROM member_ow_account
                   WHERE member_id = $mid AND merged_into IS NONE
                     AND (name_key = $key OR alias_keys CONTAINS $key) LIMIT 1);
                 IF array::len($hit) > 0 {
                   RETURN $hit;
                 } ELSE IF array::len($all) >= $cap {
                   RETURN [];
                 } ELSE {
                   CREATE $rid SET
                     member_id = $mid, name = $name, name_key = $key,
                     aliases = [], alias_keys = [],
                     is_main = array::len($live) = 0,
                     hidden = array::len($live) > 0,
                     merged_into = NONE, created_at = time::now()
                   RETURN AFTER;
                 };
                 COMMIT TRANSACTION;"
            };
            let outcome = with_timeout(async {
                let mut response = self
                    .client
                    .query(sql)
                    .bind(("lock", account_lock_rid(member_id)))
                    .bind(("rid", account_rid(&id)))
                    .bind(("mid", member_id.to_string()))
                    .bind(("name", name.to_string()))
                    .bind(("key", name_key.clone()))
                    .bind(("cap", OW_ACCOUNT_CAP as i64))
                    .await?;
                let errors = response.take_errors();
                if txn_conflict(&errors) {
                    return Ok(Err(()));
                }
                if let Some((_, err)) = errors.into_iter().next() {
                    // Unique (member_id, name_key): the other writer won.
                    let text = err.to_string().to_ascii_lowercase();
                    if text.contains("already exists") || text.contains("unique") {
                        return Ok(Ok(()));
                    }
                    return Err(DbError::Surreal(err));
                }
                Ok(Ok(()))
            })
            .await?;
            match outcome {
                Ok(()) => {
                    if let Some(found) = self.find_live_by_key(member_id, &name_key).await? {
                        return Ok(Some(found));
                    }
                    return Ok(None);
                }
                Err(()) => {
                    last_conflict = Some(DbError::Conflict("account create conflicted".into()));
                    tokio::time::sleep(std::time::Duration::from_millis(5 * (_attempt as u64 + 1)))
                        .await;
                }
            }
        }
        Err(last_conflict.unwrap_or_else(|| DbError::Conflict("account create conflicted".into())))
    }

    /// Keep the oldest live main and clear any extras. Does not change `hidden`.
    async fn repair_single_main(&self, member_id: &str) -> DbResult<()> {
        let mut mains: Vec<OwAccount> = self
            .live_ow_accounts(member_id)
            .await?
            .into_iter()
            .filter(|a| a.is_main)
            .collect();
        if mains.len() <= 1 {
            return Ok(());
        }
        mains.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        for extra in mains.into_iter().skip(1) {
            with_timeout(async {
                self.client
                    .query("UPDATE $rid SET is_main = false")
                    .bind(("rid", account_rid(&extra.id)))
                    .await?
                    .check()?;
                Ok(())
            })
            .await?;
        }
        Ok(())
    }

    /// Resolve a normalized account name, creating a row when needed.
    ///
    /// The first account is main and visible. Later accounts start hidden.
    /// Past the cap the name is ignored. Creation is serialized per member.
    pub async fn resolve_upload_account(
        &self,
        member_id: &str,
        name: &str,
    ) -> DbResult<ResolveAccount> {
        match self
            .create_ow_account_locked(member_id, name, false)
            .await?
        {
            Some(account) => Ok(ResolveAccount::Tagged(account.id)),
            None => Ok(ResolveAccount::Ignored),
        }
    }

    /// Apply `main_account` then tag each match. Returns how many match
    /// `account` values were present but unused (invalid or past the cap).
    pub async fn ingest_upload_accounts(
        &self,
        member_id: &str,
        main_account: Option<&str>,
        match_accounts: &[Option<Result<String, ()>>],
    ) -> DbResult<(Vec<Option<String>>, u32)> {
        let valid_in_batch = match_accounts.iter().any(|a| matches!(a, Some(Ok(_))));
        if valid_in_batch {
            if let Some(main) = main_account {
                let _ = self.ensure_first_main_account(member_id, main).await?;
            }
        }
        let mut tagged = Vec::with_capacity(match_accounts.len());
        let mut ignored = 0u32;
        for item in match_accounts {
            match item {
                None => tagged.push(None),
                Some(Err(())) => {
                    ignored += 1;
                    tagged.push(None);
                }
                Some(Ok(name)) => match self.resolve_upload_account(member_id, name).await? {
                    ResolveAccount::Tagged(id) => tagged.push(Some(id)),
                    ResolveAccount::Ignored => {
                        ignored += 1;
                        tagged.push(None);
                    }
                },
            }
        }
        Ok((tagged, ignored))
    }

    pub async fn owner_account_views(&self, member_id: &str) -> DbResult<Vec<OwAccountOwner>> {
        let live = self.live_ow_accounts(member_id).await?;
        let untagged = self.count_untagged_matches(member_id).await?;
        let mut views = Vec::with_capacity(live.len());
        for account in live {
            views.push(self.owner_view(member_id, &account, untagged).await?);
        }
        views.sort_by(|a, b| {
            b.is_main
                .cmp(&a.is_main)
                .then_with(|| b.last_played_at.cmp(&a.last_played_at))
        });
        Ok(views)
    }

    pub async fn owner_account_view(
        &self,
        member_id: &str,
        account: &OwAccount,
    ) -> DbResult<OwAccountOwner> {
        let untagged = self.count_untagged_matches(member_id).await?;
        self.owner_view(member_id, account, untagged).await
    }

    async fn owner_view(
        &self,
        member_id: &str,
        account: &OwAccount,
        untagged: u32,
    ) -> DbResult<OwAccountOwner> {
        let (matches, last_played_at) = self
            .account_match_stats(member_id, &account.id, account.is_main)
            .await?;
        Ok(OwAccountOwner {
            id: account.id.clone(),
            name: account.name.clone(),
            aliases: account.aliases.clone(),
            is_main: account.is_main,
            hidden: account.hidden,
            matches,
            untagged_matches: account.is_main.then_some(untagged),
            last_played_at,
        })
    }

    pub async fn crew_account_views(&self, member_id: &str) -> DbResult<Vec<OwAccountCrew>> {
        let mut live = self.live_ow_accounts(member_id).await?;
        live.retain(|a| !a.hidden);
        live.sort_by(|a, b| b.is_main.cmp(&a.is_main).then(a.name.cmp(&b.name)));
        Ok(live
            .into_iter()
            .map(|a| OwAccountCrew {
                id: a.id,
                name: a.name,
                is_main: a.is_main,
            })
            .collect())
    }

    async fn count_untagged_matches(&self, member_id: &str) -> DbResult<u32> {
        #[derive(Deserialize, SurrealValue)]
        struct CountResult {
            count: u32,
        }
        with_timeout(async {
            let mut result = self
                .client
                .query(
                    "SELECT count() FROM personal_match WHERE member_id = $mid AND account_id IS NONE GROUP ALL",
                )
                .bind(("mid", member_id.to_string()))
                .await?;
            let rows: Vec<CountResult> = result.take(0)?;
            Ok(rows.first().map(|c| c.count).unwrap_or(0))
        })
        .await
    }

    async fn account_match_stats(
        &self,
        member_id: &str,
        account_id: &str,
        is_main: bool,
    ) -> DbResult<(u32, Option<DateTime<Utc>>)> {
        #[derive(Deserialize, SurrealValue)]
        struct CountResult {
            count: u32,
        }
        #[derive(Deserialize, SurrealValue)]
        struct Played {
            played_at: SurrealDatetime,
        }
        let matches = with_timeout(async {
            let mut result = self
                .client
                .query(
                    "SELECT count() FROM personal_match WHERE member_id = $mid AND account_id = $aid GROUP ALL",
                )
                .bind(("mid", member_id.to_string()))
                .bind(("aid", account_id.to_string()))
                .await?;
            let rows: Vec<CountResult> = result.take(0)?;
            Ok(rows.first().map(|c| c.count).unwrap_or(0))
        })
        .await?;
        let last = with_timeout(async {
            let sql = if is_main {
                "SELECT played_at FROM personal_match WHERE member_id = $mid AND (account_id = $aid OR account_id IS NONE) ORDER BY played_at DESC LIMIT 1"
            } else {
                "SELECT played_at FROM personal_match WHERE member_id = $mid AND account_id = $aid ORDER BY played_at DESC LIMIT 1"
            };
            let mut result = self
                .client
                .query(sql)
                .bind(("mid", member_id.to_string()))
                .bind(("aid", account_id.to_string()))
                .await?;
            let rows: Vec<Played> = result.take(0)?;
            Ok(rows.into_iter().next().map(|r| r.played_at.into()))
        })
        .await?;
        Ok((matches, last))
    }

    pub async fn set_ow_account_hidden(
        &self,
        member_id: &str,
        id: &str,
        hidden: bool,
    ) -> DbResult<Option<OwAccount>> {
        let Some(account) = self.get_ow_account(member_id, id).await? else {
            return Ok(None);
        };
        if account.merged_into.is_some() {
            return Ok(None);
        }
        self.run_locked_account_txn(
            member_id,
            "BEGIN TRANSACTION;
             UPSERT $lock SET member_id = $mid, bumped_at = time::now();
             UPDATE $rid SET hidden = $hidden
               WHERE member_id = $mid AND merged_into IS NONE;
             COMMIT TRANSACTION;",
            |q| q.bind(("rid", account_rid(id))).bind(("hidden", hidden)),
        )
        .await?;
        self.get_ow_account(member_id, id).await
    }

    async fn run_locked_account_txn<F>(
        &self,
        member_id: &str,
        sql: &'static str,
        bind_extra: F,
    ) -> DbResult<()>
    where
        F: Fn(
            surrealdb::method::Query<'_, surrealdb::engine::any::Any>,
        ) -> surrealdb::method::Query<'_, surrealdb::engine::any::Any>,
    {
        let mut last_conflict: Option<DbError> = None;
        for attempt in 0..ACCOUNT_TXN_ATTEMPTS {
            let outcome = with_timeout(async {
                let query = self
                    .client
                    .query(sql)
                    .bind(("lock", account_lock_rid(member_id)))
                    .bind(("mid", member_id.to_string()));
                let mut response = bind_extra(query).await?;
                let errors = response.take_errors();
                if txn_conflict(&errors) {
                    return Ok(false);
                }
                if let Some((_, err)) = errors.into_iter().next() {
                    return Err(DbError::Surreal(err));
                }
                Ok(true)
            })
            .await?;
            if outcome {
                return Ok(());
            }
            last_conflict = Some(DbError::Conflict("account update conflicted".into()));
            tokio::time::sleep(std::time::Duration::from_millis(5 * (attempt as u64 + 1))).await;
        }
        Err(last_conflict.unwrap_or_else(|| DbError::Conflict("account update conflicted".into())))
    }

    pub async fn set_ow_account_main(
        &self,
        member_id: &str,
        id: &str,
    ) -> DbResult<Option<OwAccount>> {
        let Some(account) = self.get_ow_account(member_id, id).await? else {
            return Ok(None);
        };
        if account.merged_into.is_some() {
            return Ok(None);
        }
        self.run_locked_account_txn(
            member_id,
            "BEGIN TRANSACTION;
             UPSERT $lock SET member_id = $mid, bumped_at = time::now();
             UPDATE member_ow_account SET is_main = false
               WHERE member_id = $mid AND is_main = true;
             UPDATE $rid SET is_main = true
               WHERE member_id = $mid AND merged_into IS NONE;
             COMMIT TRANSACTION;",
            |q| q.bind(("rid", account_rid(id))),
        )
        .await?;
        self.repair_single_main(member_id).await?;
        self.get_ow_account(member_id, id).await
    }

    /// Merge `source_id` into `target_id`. Both must be live and owned.
    pub async fn merge_ow_accounts(
        &self,
        member_id: &str,
        source_id: &str,
        target_id: &str,
    ) -> DbResult<Option<OwAccount>> {
        if source_id == target_id {
            return Err(DbError::Invalid(
                "into must name a different account".into(),
            ));
        }
        let Some(source) = self.get_ow_account(member_id, source_id).await? else {
            return Ok(None);
        };
        let Some(target) = self.get_ow_account(member_id, target_id).await? else {
            return Ok(None);
        };
        if source.merged_into.is_some() || target.merged_into.is_some() {
            return Ok(None);
        }

        let mut aliases = target.aliases.clone();
        let mut alias_keys = target.alias_keys.clone();
        let mut push_alias = |name: &str, key: &str| {
            if key != target.name_key && !alias_keys.iter().any(|k| k == key) {
                aliases.push(name.to_string());
                alias_keys.push(key.to_string());
            }
        };
        push_alias(&source.name, &source.name_key);
        for (name, key) in source.aliases.iter().zip(source.alias_keys.iter()) {
            push_alias(name, key);
        }
        let target_becomes_main = source.is_main || target.is_main;

        self.run_locked_account_txn(
            member_id,
            "BEGIN TRANSACTION;
             UPSERT $lock SET member_id = $mid, bumped_at = time::now();
             UPDATE personal_match SET account_id = $tid
               WHERE member_id = $mid AND account_id = $sid;
             UPDATE member_ow_account SET merged_into = $tid
               WHERE member_id = $mid AND merged_into = $sid;
             UPDATE $target SET aliases = $aliases, alias_keys = $keys, is_main = $main
               WHERE merged_into IS NONE;
             UPDATE $source SET merged_into = $tid, is_main = false
               WHERE merged_into IS NONE;
             COMMIT TRANSACTION;",
            |q| {
                q.bind(("sid", source_id.to_string()))
                    .bind(("tid", target_id.to_string()))
                    .bind(("target", account_rid(target_id)))
                    .bind(("source", account_rid(source_id)))
                    .bind(("aliases", aliases.clone()))
                    .bind(("keys", alias_keys.clone()))
                    .bind(("main", target_becomes_main))
            },
        )
        .await?;
        if target_becomes_main {
            self.repair_single_main(member_id).await?;
        }
        self.get_ow_account(member_id, target_id).await
    }

    /// Delete every Overwatch account row for a member. Call wherever that
    /// member's `personal_match` rows are deleted wholesale.
    pub async fn delete_ow_accounts_for_member(&self, member_id: &str) -> DbResult<()> {
        with_timeout(async {
            self.client
                .query("DELETE member_ow_account WHERE member_id = $mid")
                .bind(("mid", member_id.to_string()))
                .await?
                .check()?;
            Ok(())
        })
        .await
    }

    pub async fn attach_match_accounts(
        &self,
        member_id: &str,
        matches: &mut [PersonalMatch],
    ) -> DbResult<()> {
        let accounts = self.list_ow_accounts(member_id).await?;
        for m in matches.iter_mut() {
            let Some(aid) = m.account_id.as_deref() else {
                m.account = None;
                continue;
            };
            let resolved = accounts.iter().find(|a| a.id == aid).and_then(|a| {
                if let Some(target) = a.merged_into.as_deref() {
                    accounts.iter().find(|t| t.id == target)
                } else {
                    Some(a)
                }
            });
            m.account = resolved.map(|a| PersonalMatchAccount {
                id: a.id.clone(),
                name: a.name.clone(),
            });
        }
        Ok(())
    }

    pub async fn owner_account_scope(
        &self,
        member_id: &str,
        raw: Option<&str>,
    ) -> DbResult<Result<StatsAccountScope, ()>> {
        let live = self.live_ow_accounts(member_id).await?;
        if live.is_empty() {
            return Ok(Ok(StatsAccountScope::All));
        }
        let value = raw.map(str::trim).filter(|s| !s.is_empty());
        let Some(value) = value else {
            let Some(main) = live.iter().find(|a| a.is_main) else {
                return Ok(Ok(StatsAccountScope::All));
            };
            return Ok(Ok(StatsAccountScope::Filter {
                ids: vec![main.id.clone()],
                include_untagged: true,
            }));
        };
        if value.eq_ignore_ascii_case("all") {
            return Ok(Ok(StatsAccountScope::Filter {
                ids: live.iter().map(|a| a.id.clone()).collect(),
                include_untagged: true,
            }));
        }
        match self.resolve_ow_account_id(member_id, value).await? {
            Some(account) if account.merged_into.is_none() => Ok(Ok(StatsAccountScope::Filter {
                ids: vec![account.id.clone()],
                include_untagged: account.is_main,
            })),
            _ => Ok(Err(())),
        }
    }

    pub async fn crew_account_scope(
        &self,
        member_id: &str,
        raw: Option<&str>,
    ) -> DbResult<Result<StatsAccountScope, ()>> {
        let live = self.live_ow_accounts(member_id).await?;
        if live.is_empty() {
            return Ok(Ok(StatsAccountScope::All));
        }
        let value = raw.map(str::trim).filter(|s| !s.is_empty());
        let Some(value) = value else {
            let Some(main) = live.iter().find(|a| a.is_main) else {
                return Ok(Ok(StatsAccountScope::Empty));
            };
            if main.hidden {
                return Ok(Ok(StatsAccountScope::Empty));
            }
            return Ok(Ok(StatsAccountScope::Filter {
                ids: vec![main.id.clone()],
                include_untagged: true,
            }));
        };
        if value.eq_ignore_ascii_case("all") {
            let visible: Vec<String> = live
                .iter()
                .filter(|a| !a.hidden)
                .map(|a| a.id.clone())
                .collect();
            let main_visible = live.iter().any(|a| a.is_main && !a.hidden);
            if visible.is_empty() && !main_visible {
                return Ok(Ok(StatsAccountScope::Empty));
            }
            return Ok(Ok(StatsAccountScope::Filter {
                ids: visible,
                include_untagged: main_visible,
            }));
        }
        match self.resolve_ow_account_id(member_id, value).await? {
            Some(account) if account.merged_into.is_none() && !account.hidden => {
                Ok(Ok(StatsAccountScope::Filter {
                    ids: vec![account.id.clone()],
                    include_untagged: account.is_main,
                }))
            }
            _ => Ok(Err(())),
        }
    }

    /// True when a crew reader may see this stored game.
    pub async fn crew_may_see_match(
        &self,
        member_id: &str,
        account_id: Option<&str>,
    ) -> DbResult<bool> {
        let live = self.live_ow_accounts(member_id).await?;
        if live.is_empty() {
            return Ok(true);
        }
        match account_id {
            None => Ok(live.iter().any(|a| a.is_main && !a.hidden)),
            Some(id) => {
                let resolved = self.resolve_ow_account_id(member_id, id).await?;
                Ok(resolved.is_some_and(|a| a.merged_into.is_none() && !a.hidden))
            }
        }
    }

    pub async fn crew_visible_board_binds(
        &self,
    ) -> DbResult<(Vec<String>, Vec<String>, Vec<String>)> {
        let accounts = with_timeout(async {
            let mut result = self
                .client
                .query("SELECT * FROM member_ow_account WHERE merged_into IS NONE")
                .await?;
            let rows: Vec<DbOwAccount> = result.take(0)?;
            Ok(rows.into_iter().map(db_to_account).collect::<Vec<_>>())
        })
        .await?;
        let mut members_with_accounts = Vec::new();
        let mut visible_account_ids = Vec::new();
        let mut members_main_visible = Vec::new();
        for account in accounts {
            if !members_with_accounts
                .iter()
                .any(|m| m == &account.member_id)
            {
                members_with_accounts.push(account.member_id.clone());
            }
            if !account.hidden {
                visible_account_ids.push(account.id.clone());
            }
            if account.is_main && !account.hidden {
                members_main_visible.push(account.member_id.clone());
            }
        }
        Ok((
            members_with_accounts,
            visible_account_ids,
            members_main_visible,
        ))
    }
}
