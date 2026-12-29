use std::collections::HashMap;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use surrealdb::engine::any::Any;
use surrealdb::types::Datetime as SurrealDatetime;
use surrealdb::Surreal;
use surrealdb_types::RecordId;
use surrealdb_types::SurrealValue;

use scuffed_auth::crypto::EncryptedBlob;

use crate::types::{Member, NostrKeyMode, OrgRole};
use crate::{with_timeout, Database, DbResult};

/// Columns safe to load for list/API paths — omits `nostr_secret_key_encrypted`
/// so encrypted secrets never enter process memory on bulk reads.
const MEMBER_SAFE_COLS: &str = "id, user_id, org_role, display_name, bio, avatar_url, timezone, \
    pronouns, availability_status, nostr_pubkey, nostr_key_mode, joined_at, is_active, \
    main_role, twitch, twitter";

/// Columns the officer encrypted-send path reads. Omits the encrypted secret
/// and every profile column that path does not use.
const OFFICER_CHAT_RECIPIENT_COLS: &str = "id, org_role, is_active, nostr_pubkey";

/// Roster row for officer gift-wrap recipients.
///
/// `send-encrypted` needs the id (ban check), role, active flag, and pubkey.
/// The encrypted Nostr secret stays on the sender load only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficerChatRecipient {
    pub id: String,
    pub org_role: OrgRole,
    pub is_active: bool,
    pub nostr_pubkey: Option<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct OfficerChatRecipientRow {
    #[surreal(default)]
    id: Option<RecordId>,
    org_role: String,
    is_active: bool,
    nostr_pubkey: Option<String>,
    /// Not part of [`OFFICER_CHAT_RECIPIENT_COLS`]. Stays None unless a wider
    /// SELECT loads the column. The recipient test asserts it is None.
    #[serde(default)]
    #[surreal(default)]
    nostr_secret_key_encrypted: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct DbMember {
    #[surreal(default)]
    #[allow(dead_code)]
    id: Option<RecordId>,
    user_id: String,
    org_role: String,
    display_name: String,
    /// Uniqueness key. Omitted from list projections; default keeps those rows decodable.
    #[serde(default)]
    #[surreal(default)]
    display_name_key: Option<String>,
    bio: Option<String>,
    avatar_url: Option<String>,
    timezone: Option<String>,
    pronouns: Option<String>,
    availability_status: Option<String>,
    nostr_pubkey: Option<String>,
    nostr_key_mode: Option<String>,
    /// May be omitted from SELECT projections — both serde and SurrealValue defaults required.
    #[serde(default)]
    #[surreal(default)]
    nostr_secret_key_encrypted: Option<serde_json::Value>,
    joined_at: SurrealDatetime,
    is_active: bool,
    #[serde(default)]
    #[surreal(default)]
    main_role: Option<String>,
    #[serde(default)]
    #[surreal(default)]
    twitch: Option<String>,
    #[serde(default)]
    #[surreal(default)]
    twitter: Option<String>,
}

/// Singleton first-boot lock row (`bootstrap_lock:setup`).
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct DbBootstrapLock {
    #[surreal(default)]
    #[allow(dead_code)]
    id: Option<RecordId>,
    slot: String,
    claimed: bool,
    #[serde(default)]
    #[surreal(default)]
    claimed_at: Option<SurrealDatetime>,
    /// Hash of a `BOOTSTRAP_ADMIN_RESET` that already ran. Not a password.
    #[serde(default)]
    #[surreal(default)]
    env_fingerprint: Option<String>,
}

/// Ensure the unclaimed `bootstrap_lock:setup` sentinel exists.
///
/// CREATE only when the row is missing — never UPDATE — so a claimed lock
/// cannot be reset by re-running migrations (F-API-002).
pub async fn ensure_bootstrap_lock_sentinel(client: &Surreal<Any>) -> DbResult<()> {
    let existing: Option<DbBootstrapLock> = client.select(("bootstrap_lock", "setup")).await?;
    if existing.is_some() {
        return Ok(());
    }
    let row = DbBootstrapLock {
        id: None,
        slot: "setup".into(),
        claimed: false,
        claimed_at: None,
        env_fingerprint: None,
    };
    // Concurrent migrators: the unique record id / slot index rejects the loser.
    let _: Option<DbBootstrapLock> = match client
        .create(("bootstrap_lock", "setup"))
        .content(row)
        .await
    {
        Ok(created) => created,
        Err(e) if is_bootstrap_lock_taken(&e) => None,
        Err(e) => return Err(e.into()),
    };
    Ok(())
}

/// UNIQUE index on `bootstrap_lock.slot`.
pub(crate) const BOOTSTRAP_LOCK_SLOT_INDEX: &str = "bootstrap_lock_slot_idx";

/// True when a sentinel CREATE lost to another migrator: the record
/// `bootstrap_lock:setup` already exists (typed `AlreadyExists` record, or its
/// text), or [`BOOTSTRAP_LOCK_SLOT_INDEX`] already holds the slot. The old
/// check took any "already", "unique" or "exists" text, so another table's
/// "Database record `member:x` already exists" also passed as the lock.
pub(crate) fn is_bootstrap_lock_taken(e: &surrealdb::Error) -> bool {
    crate::errors::is_record_exists_in(e, "bootstrap_lock")
        || crate::errors::is_unique_conflict_on(e, BOOTSTRAP_LOCK_SLOT_INDEX)
}

fn parse_role(s: &str) -> OrgRole {
    match s {
        "admin" => OrgRole::Admin,
        "officer" => OrgRole::Officer,
        "member" => OrgRole::Member,
        _ => OrgRole::Recruit,
    }
}

fn parse_key_mode(s: &str) -> DbResult<Option<NostrKeyMode>> {
    match s {
        "external" => Ok(Some(NostrKeyMode::External)),
        "server_managed" => Ok(Some(NostrKeyMode::ServerManaged)),
        other => Err(crate::DbError::Config(format!(
            "Unknown nostr_key_mode: {other}"
        ))),
    }
}

fn parse_encrypted_secret(v: Option<serde_json::Value>) -> DbResult<Option<EncryptedBlob>> {
    match v {
        None => Ok(None),
        Some(val) if val.is_null() => Ok(None),
        Some(val) => serde_json::from_value(val).map(Some).map_err(|e| {
            crate::DbError::Config(format!("Corrupt nostr_secret_key_encrypted: {e}"))
        }),
    }
}

fn db_to_member(db: DbMember) -> DbResult<Member> {
    let id = db
        .id
        .map(|r| crate::record_id_key_to_string(r.key))
        .unwrap_or_else(|| "unknown".to_string());
    let nostr_key_mode = match db.nostr_key_mode.as_deref() {
        None => None,
        Some(s) => parse_key_mode(s)?,
    };
    Ok(Member {
        id,
        user_id: db.user_id,
        org_role: parse_role(&db.org_role),
        display_name: db.display_name,
        bio: db.bio,
        avatar_url: db.avatar_url,
        timezone: db.timezone,
        pronouns: db.pronouns,
        availability_status: db.availability_status,
        nostr_pubkey: db.nostr_pubkey,
        nostr_key_mode,
        nostr_secret_key_encrypted: parse_encrypted_secret(db.nostr_secret_key_encrypted)?,
        joined_at: db.joined_at.into(),
        is_active: db.is_active,
        main_role: db.main_role,
        twitch: db.twitch,
        twitter: db.twitter,
    })
}

impl Database {
    /// Create a new org member linked to a user.
    ///
    /// Automatically provisions a server-managed Nostr keypair if CryptoService
    /// is configured (ENCRYPTION_KEY set). If not, the member is created without
    /// a keypair — one can be provisioned later.
    pub async fn create_member(
        &self,
        user_id: &str,
        display_name: &str,
        role: OrgRole,
    ) -> DbResult<Member> {
        let display_name_key = crate::display_name::display_name_key(display_name)
            .map_err(|_| crate::DbError::DisplayNameInvalid)?;
        // Generate keypair if crypto is available
        let keypair = crate::queries::nostr_keys::generate_encrypted_keypair(self).ok();

        with_timeout(async {
            let (nostr_pubkey, nostr_key_mode, nostr_secret_key_encrypted) = match keypair {
                Some(kp) => (
                    Some(kp.pubkey),
                    Some(NostrKeyMode::ServerManaged.to_string()),
                    serde_json::to_value(kp.secret_key_encrypted).ok(),
                ),
                None => (None, None, None),
            };

            let db_member = DbMember {
                id: None,
                user_id: user_id.to_string(),
                org_role: role.to_string(),
                display_name: display_name.to_string(),
                display_name_key: Some(display_name_key),
                bio: None,
                avatar_url: None,
                timezone: None,
                pronouns: None,
                availability_status: None,
                nostr_pubkey,
                nostr_key_mode,
                nostr_secret_key_encrypted,
                joined_at: SurrealDatetime::from(Utc::now()),
                is_active: true,
                main_role: None,
                twitch: None,
                twitter: None,
            };
            let created: Option<DbMember> =
                self.client
                    .create("member")
                    .content(db_member)
                    .await
                    .map_err(crate::display_name::map_display_name_key_conflict)?;
            db_to_member(
                created
                    .ok_or_else(|| crate::DbError::NotFound("Failed to create member".into()))?,
            )
        })
        .await
    }

    /// Count active members (for public overview — avoids full list).
    pub async fn count_active_members(&self) -> DbResult<u64> {
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct CountResult {
                count: u64,
            }
            let mut result = self
                .client
                .query("SELECT count() FROM member WHERE is_active = true GROUP ALL")
                .await?;
            let counts: Vec<CountResult> = result.take(0)?;
            Ok(counts.first().map(|c| c.count).unwrap_or(0))
        })
        .await
    }

    /// List all active members (hard-capped, no secrets). Prefer paginated API.
    pub async fn list_members(&self) -> DbResult<Vec<Member>> {
        self.list_members_paginated(500, 0).await
    }

    /// List active members with cursor-based pagination.
    /// Fetches `limit + 1` rows so the caller can detect a next page.
    /// Omits encrypted Nostr secrets from the SELECT projection.
    pub async fn list_members_paginated(&self, limit: u32, offset: u32) -> DbResult<Vec<Member>> {
        self.list_members_paginated_filtered(limit, offset, false)
            .await
    }

    /// List members with cursor-based pagination.
    ///
    /// `include_inactive = false` (default) is active-only — same as
    /// [`Self::list_members_paginated`]. When `true`, deactivated rows are
    /// included; the HTTP layer must gate that on officer+.
    /// Fetches `limit + 1` rows so the caller can detect a next page.
    /// Omits encrypted Nostr secrets from the SELECT projection.
    pub async fn list_members_paginated_filtered(
        &self,
        limit: u32,
        offset: u32,
        include_inactive: bool,
    ) -> DbResult<Vec<Member>> {
        with_timeout(async {
            let fetch = limit + 1;
            // Fixed fragments only — `include_inactive` is a trusted bool, not user SQL.
            let q = if include_inactive {
                format!(
                    "SELECT {MEMBER_SAFE_COLS} FROM member \
                     ORDER BY display_name ASC LIMIT $lim START $off"
                )
            } else {
                format!(
                    "SELECT {MEMBER_SAFE_COLS} FROM member WHERE is_active = true \
                     ORDER BY display_name ASC LIMIT $lim START $off"
                )
            };
            let mut result = self
                .client
                .query(&q)
                .bind(("lim", fetch))
                .bind(("off", offset))
                .await?;
            let members: Vec<DbMember> = result.take(0)?;
            members
                .into_iter()
                .map(db_to_member)
                .collect::<DbResult<Vec<_>>>()
        })
        .await
    }

    /// Get a member by their user_id (full row including encrypted secret for server signing).
    pub async fn get_member_by_user(&self, user_id: &str) -> DbResult<Option<Member>> {
        with_timeout(async {
            let mut result = self
                .client
                .query("SELECT * FROM member WHERE user_id = $uid LIMIT 1")
                .bind(("uid", user_id.to_string()))
                .await?;
            let members: Vec<DbMember> = result.take(0)?;
            match members.into_iter().next() {
                Some(m) => Ok(Some(db_to_member(m)?)),
                None => Ok(None),
            }
        })
        .await
    }

    /// Get a member by their record ID (full row — secrets included for server-side ops).
    /// Prefer [`Self::get_member_safe`] for HTTP responses.
    pub async fn get_member(&self, id: &str) -> DbResult<Option<Member>> {
        with_timeout(async {
            let db_member: Option<DbMember> = self.client.select(("member", id)).await?;
            match db_member {
                Some(m) => Ok(Some(db_to_member(m)?)),
                None => Ok(None),
            }
        })
        .await
    }

    /// Display names for a set of member ids, in one query.
    ///
    /// Missing ids are absent from the map. An empty input does not query.
    /// The projection is `id` and `display_name` only, so encrypted secrets
    /// stay out of the read. Callers turn a blank name into a null API field.
    pub async fn member_display_names(
        &self,
        member_ids: &[String],
    ) -> DbResult<HashMap<String, String>> {
        self.display_names_for(member_ids, false).await
    }

    /// Like [`Self::member_display_names`], but only for members whose record
    /// is active. Inactive and missing ids are absent from the map, so callers
    /// can use it as a visibility filter.
    pub async fn active_member_display_names(
        &self,
        member_ids: &[String],
    ) -> DbResult<HashMap<String, String>> {
        self.display_names_for(member_ids, true).await
    }

    async fn display_names_for(
        &self,
        member_ids: &[String],
        active_only: bool,
    ) -> DbResult<HashMap<String, String>> {
        let mut ids: Vec<&str> = member_ids
            .iter()
            .map(String::as_str)
            .filter(|id| !id.is_empty())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rids: Vec<RecordId> = ids.iter().map(|id| RecordId::new("member", *id)).collect();
        with_timeout(async {
            #[derive(Debug, Deserialize, SurrealValue)]
            struct NameRow {
                id: Option<RecordId>,
                display_name: String,
            }
            // Two fixed query strings, no user input in either.
            let query = if active_only {
                "SELECT id, display_name FROM member WHERE id IN $rids AND is_active = true"
            } else {
                "SELECT id, display_name FROM member WHERE id IN $rids"
            };
            let mut result = self.client.query(query).bind(("rids", rids)).await?;
            let rows: Vec<NameRow> = result.take(0)?;
            let mut map = HashMap::with_capacity(rows.len());
            for row in rows {
                if let Some(rid) = row.id {
                    map.insert(crate::record_id_key_to_string(rid.key), row.display_name);
                }
            }
            Ok(map)
        })
        .await
    }

    /// Officer chat recipients. Selects only id, role, active, and pubkey.
    pub async fn get_officer_chat_recipient(
        &self,
        id: &str,
    ) -> DbResult<Option<OfficerChatRecipient>> {
        let Some(row) = self.load_officer_chat_recipient_row(id).await? else {
            return Ok(None);
        };
        let id = row
            .id
            .map(|r| crate::record_id_key_to_string(r.key))
            .unwrap_or_else(|| "unknown".to_string());
        Ok(Some(OfficerChatRecipient {
            id,
            org_role: parse_role(&row.org_role),
            is_active: row.is_active,
            nostr_pubkey: row.nostr_pubkey,
        }))
    }

    async fn load_officer_chat_recipient_row(
        &self,
        id: &str,
    ) -> DbResult<Option<OfficerChatRecipientRow>> {
        with_timeout(async {
            let q = format!("SELECT {OFFICER_CHAT_RECIPIENT_COLS} FROM $rid LIMIT 1");
            let mut result = self
                .client
                .query(&q)
                .bind(("rid", RecordId::new("member", id)))
                .await?;
            let rows: Vec<OfficerChatRecipientRow> = result.take(0)?;
            Ok(rows.into_iter().next())
        })
        .await
    }

    /// Public/profile path: never loads `nostr_secret_key_encrypted`.
    pub async fn get_member_safe(&self, id: &str) -> DbResult<Option<Member>> {
        with_timeout(async {
            let q = format!("SELECT {MEMBER_SAFE_COLS} FROM $rid LIMIT 1");
            let mut result = self
                .client
                .query(&q)
                .bind(("rid", RecordId::new("member", id)))
                .await?;
            let members: Vec<DbMember> = result.take(0)?;
            match members.into_iter().next() {
                Some(m) => Ok(Some(db_to_member(m)?)),
                None => Ok(None),
            }
        })
        .await
    }

    /// Auth extractor path: safe projection (no encrypted Nostr secret) + suspension check
    /// under a **single** query timeout.
    pub async fn get_member_auth_by_user(&self, user_id: &str) -> DbResult<Option<(Member, bool)>> {
        with_timeout(async {
            let q = format!("SELECT {MEMBER_SAFE_COLS} FROM member WHERE user_id = $uid LIMIT 1");
            let mut result = self
                .client
                .query(&q)
                .bind(("uid", user_id.to_string()))
                .await?;
            let members: Vec<DbMember> = result.take(0)?;
            let Some(raw) = members.into_iter().next() else {
                return Ok(None);
            };
            let member = db_to_member(raw)?;

            #[derive(Deserialize, SurrealValue)]
            struct CountResult {
                count: u64,
            }
            let mut sus = self
                .client
                .query(
                    "SELECT count() FROM moderation_action WHERE member_id = $mid \
                     AND is_active = true AND action_type IN ['suspension', 'ban'] \
                     AND (expires_at IS NONE OR expires_at > time::now()) GROUP ALL",
                )
                .bind(("mid", member.id.clone()))
                .await?;
            let counts: Vec<CountResult> = sus.take(0)?;
            let suspended = counts.first().map(|c| c.count > 0).unwrap_or(false);
            Ok(Some((member, suspended)))
        })
        .await
    }

    /// Load server-managed Nostr encrypted secrets for the DM subscriber index.
    /// Only returns rows that have both a pubkey and an encrypted secret.
    pub async fn list_server_managed_nostr_secrets(
        &self,
    ) -> DbResult<Vec<(String, EncryptedBlob)>> {
        with_timeout(async {
            #[derive(Debug, Deserialize, SurrealValue)]
            struct Row {
                nostr_pubkey: Option<String>,
                #[serde(default)]
                #[surreal(default)]
                nostr_secret_key_encrypted: Option<serde_json::Value>,
            }
            let mut result = self
                .client
                .query(
                    "SELECT nostr_pubkey, nostr_secret_key_encrypted FROM member \
                     WHERE is_active = true AND nostr_key_mode = 'server_managed' \
                     AND nostr_pubkey != NONE AND nostr_secret_key_encrypted != NONE",
                )
                .await?;
            let rows: Vec<Row> = result.take(0)?;
            let mut out = Vec::new();
            for row in rows {
                let (Some(pk), Some(val)) = (row.nostr_pubkey, row.nostr_secret_key_encrypted)
                else {
                    continue;
                };
                if let Ok(blob) = serde_json::from_value::<EncryptedBlob>(val) {
                    out.push((pk, blob));
                }
            }
            Ok(out)
        })
        .await
    }

    /// Update a member's profile fields via field-level SET (no full-document RMW).
    pub async fn update_member(
        &self,
        id: &str,
        display_name: Option<&str>,
        bio: Option<Option<&str>>,
        avatar_url: Option<Option<&str>>,
        timezone: Option<Option<&str>>,
        pronouns: Option<Option<&str>>,
        availability_status: Option<Option<&str>>,
        nostr_pubkey: Option<Option<&str>>,
        is_active: Option<bool>,
        main_role: Option<Option<&str>>,
        twitch: Option<Option<&str>>,
        twitter: Option<Option<&str>>,
    ) -> DbResult<Member> {
        let display_name_key = match display_name {
            Some(name) => Some(
                crate::display_name::display_name_key(name)
                    .map_err(|_| crate::DbError::DisplayNameInvalid)?,
            ),
            None => None,
        };
        with_timeout(async {
            // Ensure row exists first for clear NotFound errors.
            let existing: Option<DbMember> = self.client.select(("member", id)).await?;
            if existing.is_none() {
                return Err(crate::DbError::NotFound(format!("Member {id} not found")));
            }

            let rid = RecordId::new("member", id);
            let mut sets = Vec::new();
            if display_name.is_some() {
                sets.push("display_name = $display_name");
                sets.push("display_name_key = $display_name_key");
            }
            if bio.is_some() {
                sets.push("bio = $bio");
            }
            if avatar_url.is_some() {
                sets.push("avatar_url = $avatar_url");
            }
            if timezone.is_some() {
                sets.push("timezone = $timezone");
            }
            if pronouns.is_some() {
                sets.push("pronouns = $pronouns");
            }
            if availability_status.is_some() {
                sets.push("availability_status = $availability_status");
            }
            if is_active.is_some() {
                sets.push("is_active = $is_active");
            }
            if main_role.is_some() {
                sets.push("main_role = $main_role");
            }
            if twitch.is_some() {
                sets.push("twitch = $twitch");
            }
            if twitter.is_some() {
                sets.push("twitter = $twitter");
            }
            if let Some(new_nostr) = nostr_pubkey {
                match new_nostr {
                    Some(_) => {
                        sets.push("nostr_pubkey = $nostr_pubkey");
                        sets.push("nostr_key_mode = $nostr_key_mode");
                        sets.push("nostr_secret_key_encrypted = NONE");
                    }
                    None => {
                        sets.push("nostr_pubkey = NONE");
                        sets.push("nostr_key_mode = NONE");
                        sets.push("nostr_secret_key_encrypted = NONE");
                    }
                }
            }

            if sets.is_empty() {
                return self
                    .get_member(id)
                    .await?
                    .ok_or_else(|| crate::DbError::NotFound(format!("Member {id} not found")));
            }

            let q = format!("UPDATE $rid SET {} RETURN AFTER", sets.join(", "));
            let mut q = self.client.query(&q).bind(("rid", rid));

            if let Some(name) = display_name {
                q = q.bind(("display_name", name.to_string()));
            }
            if let Some(key) = &display_name_key {
                q = q.bind(("display_name_key", key.clone()));
            }
            if let Some(new_bio) = bio {
                q = q.bind(("bio", new_bio.map(|s| s.to_string())));
            }
            if let Some(new_avatar) = avatar_url {
                q = q.bind(("avatar_url", new_avatar.map(|s| s.to_string())));
            }
            if let Some(new_tz) = timezone {
                q = q.bind(("timezone", new_tz.map(|s| s.to_string())));
            }
            if let Some(new_pronouns) = pronouns {
                q = q.bind(("pronouns", new_pronouns.map(|s| s.to_string())));
            }
            if let Some(new_status) = availability_status {
                q = q.bind(("availability_status", new_status.map(|s| s.to_string())));
            }
            if let Some(active) = is_active {
                q = q.bind(("is_active", active));
            }
            if let Some(new_role) = main_role {
                q = q.bind(("main_role", new_role.map(|s| s.to_string())));
            }
            if let Some(new_twitch) = twitch {
                q = q.bind(("twitch", new_twitch.map(|s| s.to_string())));
            }
            if let Some(new_twitter) = twitter {
                q = q.bind(("twitter", new_twitter.map(|s| s.to_string())));
            }
            if let Some(Some(pubkey)) = nostr_pubkey {
                q = q
                    .bind(("nostr_pubkey", pubkey.to_string()))
                    .bind(("nostr_key_mode", NostrKeyMode::External.to_string()));
            }

            let mut result = q
                .await
                .map_err(crate::display_name::map_display_name_key_conflict)?;
            let updated: Option<DbMember> = result
                .take(0)
                .map_err(crate::display_name::map_display_name_key_conflict)?;
            db_to_member(updated.ok_or_else(|| {
                crate::DbError::NotFound(format!("Member {id} not found after update"))
            })?)
        })
        .await
    }

    /// List members who have a Nostr pubkey (NIP-05). Projection omits secrets.
    ///
    /// Order is `org_role ASC, id ASC`, matching the v3.2.3 planner winner
    /// (`member_active_role_idx`). NIP-05 lookup takes the first row whose
    /// normalized display name matches, so this order is the collision winner.
    pub async fn list_nostr_identities(&self) -> DbResult<Vec<Member>> {
        with_timeout(async {
            let q = format!(
                "SELECT {MEMBER_SAFE_COLS} FROM member \
                 WHERE is_active = true AND nostr_pubkey != NONE \
                 ORDER BY org_role ASC, id ASC LIMIT 2000"
            );
            let mut result = self.client.query(&q).await?;
            let members: Vec<DbMember> = result.take(0)?;
            members
                .into_iter()
                .map(db_to_member)
                .collect::<DbResult<Vec<_>>>()
        })
        .await
    }

    /// Update a member's Nostr keypair fields (key mode + encrypted secret key).
    pub async fn update_member_nostr_keys(
        &self,
        id: &str,
        pubkey: Option<&str>,
        key_mode: Option<&str>,
        encrypted_secret: Option<&EncryptedBlob>,
    ) -> DbResult<Member> {
        with_timeout(async {
            let existing: Option<DbMember> = self.client.select(("member", id)).await?;
            if existing.is_none() {
                return Err(crate::DbError::NotFound(format!("Member {id} not found")));
            }

            let rid = RecordId::new("member", id);
            let enc = encrypted_secret.and_then(|blob| serde_json::to_value(blob).ok());
            let mut result = self
                .client
                .query(
                    "UPDATE $rid SET \
                        nostr_pubkey = $pubkey, \
                        nostr_key_mode = $key_mode, \
                        nostr_secret_key_encrypted = $enc \
                     RETURN AFTER",
                )
                .bind(("rid", rid))
                .bind(("pubkey", pubkey.map(|s| s.to_string())))
                .bind(("key_mode", key_mode.map(|s| s.to_string())))
                .bind(("enc", enc))
                .await?;
            let updated: Option<DbMember> = result.take(0)?;
            db_to_member(updated.ok_or_else(|| {
                crate::DbError::NotFound(format!("Member {id} not found after update"))
            })?)
        })
        .await
    }

    /// Get a member by their Nostr public key.
    pub async fn get_member_by_nostr_pubkey(&self, pubkey: &str) -> DbResult<Option<Member>> {
        with_timeout(async {
            let mut result = self
                .client
                // WITH NOINDEX: the unique index on nostr_pubkey returns zero
                // rows for equality + LIMIT lookups on SurrealDB v3 (verified
                // via probe: count() scan finds the row, index path does not).
                // Member table is org-scale; a scan is fine.
                .query("SELECT * FROM member WITH NOINDEX WHERE nostr_pubkey = $pk AND is_active = true LIMIT 1")
                .bind(("pk", pubkey.to_string()))
                .await?;
            let members: Vec<DbMember> = result.take(0)?;
            match members.into_iter().next() {
                Some(m) => Ok(Some(db_to_member(m)?)),
                None => Ok(None),
            }
        })
        .await
    }

    /// Change a member's org role via field-level SET (no CAS).
    ///
    /// Prefer [`Database::change_member_role_cas`] for admin-panel role edits so
    /// concurrent changes cannot lose updates or return lying-success responses
    /// (DR1-ACCT-004). This unconditional form is retained for provisioning
    /// paths (e.g. application accept) where the target's current role is not a
    /// meaningful precondition.
    pub async fn change_member_role(&self, id: &str, new_role: OrgRole) -> DbResult<Member> {
        with_timeout(async {
            let rid = RecordId::new("member", id);
            let mut result = self
                .client
                .query("UPDATE $rid SET org_role = $role RETURN AFTER")
                .bind(("rid", rid))
                .bind(("role", new_role.to_string()))
                .await?;
            let updated: Option<DbMember> = result.take(0)?;
            db_to_member(
                updated
                    .ok_or_else(|| crate::DbError::NotFound(format!("Member {id} not found")))?,
            )
        })
        .await
    }

    /// Change a member's org role with a compare-and-swap on the current role.
    ///
    /// Only writes when `org_role` still equals `expected` (the role the caller
    /// read before deciding the change is safe). This closes the DR1-ACCT-004
    /// lost-update / false-success window: two concurrent role edits on the same
    /// member can no longer both report success against a role that no longer
    /// holds, and a compensation write cannot clobber a role that changed under
    /// it. Returns:
    /// - [`crate::DbError::NotFound`] if the member does not exist,
    /// - [`crate::DbError::Conflict`] (→ HTTP 409) if the member's role changed
    ///   concurrently (no longer `expected`).
    pub async fn change_member_role_cas(
        &self,
        id: &str,
        expected: OrgRole,
        new_role: OrgRole,
    ) -> DbResult<Member> {
        with_timeout(async {
            let rid = RecordId::new("member", id);
            let mut result = self
                .client
                .query("UPDATE $rid SET org_role = $role WHERE org_role = $expected RETURN AFTER")
                .bind(("rid", rid))
                .bind(("role", new_role.to_string()))
                .bind(("expected", expected.to_string()))
                .await?;
            let updated: Option<DbMember> = result.take(0)?;
            if let Some(row) = updated {
                return db_to_member(row);
            }

            // Zero rows updated: distinguish a missing member from a stale
            // expected-role (concurrent change).
            let existing: Option<DbMember> = self.client.select(("member", id)).await?;
            match existing {
                None => Err(crate::DbError::NotFound(format!("Member {id} not found"))),
                Some(row) => Err(crate::DbError::Conflict(format!(
                    "Member role changed concurrently (expected {expected}, found {})",
                    row.org_role
                ))),
            }
        })
        .await
    }

    /// True if any member row exists at all (active or not, any role).
    ///
    /// This is the **monotonic first-boot bootstrap signal** used to gate the
    /// unauthenticated `/api/auth/setup` endpoint (DR1-ACCT-003). Members are
    /// only ever deactivated, never hard-deleted, so once the first admin is
    /// created this stays true forever. Unlike the live actionable-admin count,
    /// it cannot transiently read false when every admin is merely suspended —
    /// closing the window in which a suspended-out org could have its
    /// unauthenticated admin-creation endpoint reopened.
    pub async fn has_any_member(&self) -> DbResult<bool> {
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct CountResult {
                count: u64,
            }
            let mut result = self
                .client
                .query("SELECT count() FROM member GROUP ALL")
                .await?;
            let counts: Vec<CountResult> = result.take(0)?;
            Ok(counts.first().map(|c| c.count).unwrap_or(0) > 0)
        })
        .await
    }

    /// Atomically claim the first-boot setup lock (F-API-002).
    ///
    /// `UPDATE … WHERE claimed = false` is the same CAS shape as application
    /// status / role-change: two concurrent `/api/auth/setup` calls cannot both
    /// match. Winner proceeds to `create_member(..., Admin)`; loser gets
    /// [`crate::DbError::Conflict`]. The claim is released only when setup's
    /// user or member create fails and no member row exists
    /// ([`Self::release_bootstrap_lock`]). A member row keeps it closed, including
    /// when every admin is later suspended (DR1-ACCT-003).
    pub async fn claim_bootstrap_lock(&self) -> DbResult<()> {
        with_timeout(async {
            let now = SurrealDatetime::from(Utc::now());
            let rid = RecordId::new("bootstrap_lock", "setup");
            let mut result = self
                .client
                .query(
                    "UPDATE $rid SET claimed = true, claimed_at = $now \
                     WHERE claimed = false \
                     RETURN AFTER",
                )
                .bind(("rid", rid))
                .bind(("now", now))
                .await?;
            let updated: Option<DbBootstrapLock> = result.take(0)?;
            if updated.is_some() {
                return Ok(());
            }
            Err(crate::DbError::Conflict("setup already completed".into()))
        })
        .await
    }

    /// Open the first-boot lock again when no member row exists (W1019-14).
    ///
    /// Returns true when a claimed row was cleared. A member row leaves the
    /// claim in place so setup stays closed.
    pub async fn release_bootstrap_lock(&self) -> DbResult<bool> {
        if self.has_any_member().await? {
            return Ok(false);
        }
        with_timeout(async {
            let rid = RecordId::new("bootstrap_lock", "setup");
            let mut result = self
                .client
                .query(
                    "UPDATE $rid SET claimed = false, claimed_at = NONE \
                     WHERE claimed = true \
                     RETURN AFTER",
                )
                .bind(("rid", rid))
                .await?;
            let updated: Option<DbBootstrapLock> = result.take(0)?;
            Ok(updated.is_some())
        })
        .await
    }

    /// True when any member has `org_role = admin`, including inactive rows.
    pub async fn has_any_admin_member(&self) -> DbResult<bool> {
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct CountResult {
                count: u64,
            }
            let mut result = self
                .client
                .query("SELECT count() FROM member WHERE org_role = 'admin' GROUP ALL")
                .await?;
            let counts: Vec<CountResult> = result.take(0)?;
            Ok(counts.first().map(|c| c.count).unwrap_or(0) > 0)
        })
        .await
    }

    /// Stored one-shot marker for `BOOTSTRAP_ADMIN_RESET`. Empty becomes `None`.
    pub async fn bootstrap_env_fingerprint(&self) -> DbResult<Option<String>> {
        with_timeout(async {
            let row: Option<DbBootstrapLock> =
                self.client.select(("bootstrap_lock", "setup")).await?;
            Ok(row
                .and_then(|r| r.env_fingerprint)
                .filter(|s| !s.is_empty()))
        })
        .await
    }

    /// Record that this `BOOTSTRAP_ADMIN_RESET` value already ran.
    ///
    /// Does not change `claimed`. The value is a hash, not the password.
    pub async fn set_bootstrap_env_fingerprint(&self, fingerprint: &str) -> DbResult<()> {
        with_timeout(async {
            let rid = RecordId::new("bootstrap_lock", "setup");
            self.client
                .query("UPDATE $rid SET env_fingerprint = $fp")
                .bind(("rid", rid))
                .bind(("fp", fingerprint.to_string()))
                .await?
                .check()?;
            Ok(())
        })
        .await
    }

    /// Count currently active admin members (is_active = true, org_role = admin).
    pub async fn count_active_admins(&self) -> DbResult<u64> {
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct CountResult {
                count: u64,
            }
            let mut result = self
                .client
                .query(
                    "SELECT count() FROM member WHERE is_active = true AND org_role = 'admin' GROUP ALL",
                )
                .await?;
            let counts: Vec<CountResult> = result.take(0)?;
            Ok(counts.first().map(|c| c.count).unwrap_or(0))
        })
        .await
    }

    /// Count admins who can still use admin tools: active, role=admin, and not
    /// currently suspended or banned.
    ///
    /// This is the last-admin invariant. It MUST be a single SurrealQL
    /// statement so the count is a consistent snapshot — a prior two-query
    /// version (admins, then blocked ids, subtracted in a Rust HashSet) had a
    /// TOCTOU window where a concurrent ban/lift landing between the
    /// round-trips produced a torn over- or under-count (DR1-ACCT-002).
    ///
    /// Correctness note on the `NOT IN` subquery: `member.id` is a RecordId
    /// (`member:<key>`) while `moderation_action.member_id` is stored as the
    /// **bare string key** (see `create_moderation_action`). Comparing the
    /// RecordId directly against those strings never matches (RecordId !=
    /// String), which would silently count suspended/banned admins as
    /// actionable (over-count → could permit removing the last admin). We
    /// normalise the id with `meta::id(id)` — the same v3 accessor used in
    /// `roster.rs` — so both sides are bare strings. An empty subquery makes
    /// `NOT IN ()` true for every admin (no exclusions), and `GROUP ALL`
    /// yields a single count row (0 when no admins match).
    pub async fn count_actionable_admins(&self) -> DbResult<u64> {
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct CountResult {
                count: u64,
            }
            let mut result = self
                .client
                .query(
                    "SELECT count() FROM member \
                     WHERE is_active = true AND org_role = 'admin' \
                     AND meta::id(id) NOT IN ( \
                         SELECT VALUE member_id FROM moderation_action \
                         WHERE is_active = true \
                         AND action_type IN ['suspension', 'ban'] \
                         AND (expires_at IS NONE OR expires_at > time::now()) \
                     ) \
                     GROUP ALL",
                )
                .await?;
            let counts: Vec<CountResult> = result.take(0)?;
            Ok(counts.first().map(|c| c.count).unwrap_or(0))
        })
        .await
    }

    /// Fail with [`crate::DbError::Conflict`] if no actionable admin remains.
    pub async fn assert_has_actionable_admin(&self) -> DbResult<()> {
        let n = self.count_actionable_admins().await?;
        if n == 0 {
            return Err(crate::DbError::Conflict(
                "Would leave org without an actionable admin".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::run_migrations;
    use crate::ModerationActionType;
    use scuffed_auth::crypto::CryptoService;
    use std::sync::Arc;

    async fn test_db_with_crypto() -> Database {
        let key = CryptoService::generate_key();
        let crypto = CryptoService::new(&key, 1).unwrap();
        let mut db = Database::connect_memory().await.unwrap();
        db.crypto = Some(Arc::new(crypto));
        run_migrations(&db.client).await.unwrap();
        db
    }

    #[tokio::test]
    async fn list_paginated_decodes_members_with_server_managed_secrets() {
        let db = test_db_with_crypto().await;
        let m = db
            .create_member("user-1", "Alice", OrgRole::Member)
            .await
            .unwrap();
        assert!(m.nostr_secret_key_encrypted.is_some());
        assert!(m.nostr_pubkey.is_some());

        // Projection omits the secret column — must still decode with #[surreal(default)].
        let listed = db.list_members_paginated(10, 0).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].display_name, "Alice");
        assert!(listed[0].nostr_pubkey.is_some());
        assert!(
            listed[0].nostr_secret_key_encrypted.is_none(),
            "list path must not load secrets"
        );

        // Auth path also omits secrets.
        let (auth_m, sus) = db
            .get_member_auth_by_user("user-1")
            .await
            .unwrap()
            .expect("member");
        assert!(!sus);
        assert!(auth_m.nostr_secret_key_encrypted.is_none());

        // Full get still has the secret for signing.
        let full = db.get_member(&m.id).await.unwrap().unwrap();
        assert!(full.nostr_secret_key_encrypted.is_some());
    }

    #[tokio::test]
    async fn officer_chat_recipient_selects_role_and_pubkey_not_secret() {
        let db = test_db_with_crypto().await;
        let m = db
            .create_member("user-off", "Ada", OrgRole::Officer)
            .await
            .unwrap();
        assert!(
            m.nostr_secret_key_encrypted.is_some(),
            "fixture must store an encrypted secret so a SELECT * would show it"
        );

        let row = db
            .load_officer_chat_recipient_row(&m.id)
            .await
            .unwrap()
            .expect("row");
        assert!(
            row.nostr_secret_key_encrypted.is_none(),
            "officer recipient select must not load nostr_secret_key_encrypted"
        );
        assert_eq!(row.org_role, "officer");
        assert!(row.is_active);
        assert!(row.nostr_pubkey.is_some());

        let view = db
            .get_officer_chat_recipient(&m.id)
            .await
            .unwrap()
            .expect("recipient");
        assert_eq!(view.id, m.id);
        assert_eq!(view.org_role, OrgRole::Officer);
        assert!(view.is_active);
        assert_eq!(view.nostr_pubkey, m.nostr_pubkey);

        assert_eq!(
            OFFICER_CHAT_RECIPIENT_COLS, "id, org_role, is_active, nostr_pubkey",
            "recipient query must stay limited to the columns send-encrypted reads"
        );
        assert!(
            !OFFICER_CHAT_RECIPIENT_COLS.contains("nostr_secret"),
            "column list must not name the encrypted secret"
        );

        assert!(db
            .get_officer_chat_recipient("missing-member")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn list_paginated_filtered_includes_inactive_only_when_asked() {
        let db = test_db_with_crypto().await;
        let active = db
            .create_member("user-a", "Active", OrgRole::Member)
            .await
            .unwrap();
        let inactive = db
            .create_member("user-i", "Inactive", OrgRole::Member)
            .await
            .unwrap();
        db.update_member(
            &inactive.id,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(false),
            None,
            None,
            None,
        )
        .await
        .unwrap();

        let listed = db.list_members_paginated(10, 0).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, active.id);
        assert!(listed[0].is_active);

        let all = db
            .list_members_paginated_filtered(10, 0, true)
            .await
            .unwrap();
        assert_eq!(all.len(), 2);
        let inactive_row = all
            .iter()
            .find(|m| m.id == inactive.id)
            .expect("inactive member present when include_inactive");
        assert!(!inactive_row.is_active);
        assert!(
            all.iter().any(|m| m.id == active.id && m.is_active),
            "active member still present"
        );
    }

    // ── DR1-ACCT-002: atomic actionable-admin count ────────────────────────

    #[tokio::test]
    async fn count_actionable_admins_atomic_matches_expected() {
        let db = test_db_with_crypto().await;
        let a1 = db
            .create_member("u-a1", "Admin1", OrgRole::Admin)
            .await
            .unwrap();
        let a2 = db
            .create_member("u-a2", "Admin2", OrgRole::Admin)
            .await
            .unwrap();
        // A non-admin member must never be counted.
        db.create_member("u-m1", "Member1", OrgRole::Member)
            .await
            .unwrap();

        assert_eq!(db.count_actionable_admins().await.unwrap(), 2);
        assert_eq!(db.count_active_admins().await.unwrap(), 2);

        // Ban admin1 → excluded via the meta::id(id) NOT IN subquery.
        // (If the RecordId-vs-string match were wrong this would stay 2.)
        let ban = db
            .create_moderation_action(&a1.id, ModerationActionType::Ban, "x", &a2.id, None)
            .await
            .unwrap();
        assert_eq!(db.count_actionable_admins().await.unwrap(), 1);
        // count_active_admins ignores moderation entirely → still 2.
        assert_eq!(db.count_active_admins().await.unwrap(), 2);

        // Suspend admin2 → zero actionable (the lockout precondition).
        db.create_moderation_action(&a2.id, ModerationActionType::Suspension, "x", &a1.id, None)
            .await
            .unwrap();
        assert_eq!(db.count_actionable_admins().await.unwrap(), 0);

        // Lifting admin1's ban (is_active=false) restores them to actionable.
        db.lift_moderation_action(&ban.id).await.unwrap();
        assert_eq!(db.count_actionable_admins().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn count_actionable_admins_ignores_expired_suspension() {
        let db = test_db_with_crypto().await;
        let a1 = db
            .create_member("u-a1", "Admin1", OrgRole::Admin)
            .await
            .unwrap();
        // An already-expired suspension must not block (matches old behaviour).
        db.create_moderation_action(
            &a1.id,
            ModerationActionType::Suspension,
            "x",
            &a1.id,
            Some(Utc::now() - chrono::Duration::days(1)),
        )
        .await
        .unwrap();
        assert_eq!(db.count_actionable_admins().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn count_actionable_admins_zero_when_no_admins() {
        let db = test_db_with_crypto().await;
        db.create_member("u-m1", "Member1", OrgRole::Member)
            .await
            .unwrap();
        assert_eq!(db.count_actionable_admins().await.unwrap(), 0);
    }

    // ── DR1-ACCT-003: monotonic first-boot bootstrap signal ────────────────

    #[tokio::test]
    async fn has_any_member_tracks_first_boot() {
        let db = test_db_with_crypto().await;
        assert!(
            !db.has_any_member().await.unwrap(),
            "empty instance: setup must be allowed"
        );
        let admin = db
            .create_member("u-a1", "Admin1", OrgRole::Admin)
            .await
            .unwrap();
        assert!(
            db.has_any_member().await.unwrap(),
            "after first member: setup must be closed"
        );

        // Suspending the only admin drops actionable-admin count to zero (the
        // transient lockout state) but MUST NOT reopen the bootstrap signal.
        db.create_moderation_action(
            &admin.id,
            ModerationActionType::Suspension,
            "lockout",
            &admin.id,
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            db.count_actionable_admins().await.unwrap(),
            0,
            "transient zero-actionable-admin reached"
        );
        assert!(
            db.has_any_member().await.unwrap(),
            "bootstrap signal must stay closed while members exist"
        );
    }

    /// F-API-002: concurrent claims — exactly one winner, loser is Conflict.
    /// Sequential retry stays closed (lock is not reopened).
    #[tokio::test]
    async fn claim_bootstrap_lock_only_one_winner() {
        let db = test_db_with_crypto().await;
        let (r1, r2) = tokio::join!(db.claim_bootstrap_lock(), db.claim_bootstrap_lock());
        let oks = [&r1, &r2].iter().filter(|r| r.is_ok()).count();
        let confs = [&r1, &r2]
            .iter()
            .filter(|r| matches!(r, Err(crate::DbError::Conflict(_))))
            .count();
        assert_eq!(oks, 1, "exactly one claim must win: {r1:?} / {r2:?}");
        assert_eq!(confs, 1, "loser must Conflict: {r1:?} / {r2:?}");

        let r3 = db.claim_bootstrap_lock().await;
        assert!(
            matches!(r3, Err(crate::DbError::Conflict(_))),
            "claimed lock must stay closed, got {r3:?}"
        );
    }

    /// W1019-14: a failed create may release the claim only while no member exists.
    #[tokio::test]
    async fn release_bootstrap_lock_reopens_only_when_no_member() {
        let db = test_db_with_crypto().await;
        db.claim_bootstrap_lock().await.unwrap();
        assert!(
            db.release_bootstrap_lock().await.unwrap(),
            "no member: the claim must reopen"
        );
        db.claim_bootstrap_lock().await.unwrap();

        db.create_member("u-boot", "BootAdmin", OrgRole::Admin)
            .await
            .unwrap();
        assert!(
            !db.release_bootstrap_lock().await.unwrap(),
            "a member row must keep the claim"
        );
        let again = db.claim_bootstrap_lock().await;
        assert!(
            matches!(again, Err(crate::DbError::Conflict(_))),
            "setup must stay closed after a member exists, got {again:?}"
        );
    }

    #[tokio::test]
    async fn delete_local_user_if_no_member_rolls_back_only_an_orphan() {
        let db = test_db_with_crypto().await;
        let orphan = db
            .create_local_user("orphan", "hash-not-verified")
            .await
            .unwrap();
        assert!(db.delete_local_user_if_no_member(&orphan.id).await.unwrap());
        assert!(db.get_user(&orphan.id).await.unwrap().is_none());

        let kept = db
            .create_local_user("kept", "hash-not-verified")
            .await
            .unwrap();
        db.create_member(&kept.id, "Kept", OrgRole::Admin)
            .await
            .unwrap();
        assert!(!db.delete_local_user_if_no_member(&kept.id).await.unwrap());
        assert!(db.get_user(&kept.id).await.unwrap().is_some());
    }

    // ── DR1-ACCT-004: role-change compare-and-swap ─────────────────────────

    #[tokio::test]
    async fn change_member_role_cas_rejects_stale_and_succeeds_fresh() {
        let db = test_db_with_crypto().await;
        let m = db.create_member("u-x", "X", OrgRole::Member).await.unwrap();
        assert_eq!(m.org_role, OrgRole::Member);

        // Fresh expected → succeeds and applies the new role.
        let updated = db
            .change_member_role_cas(&m.id, OrgRole::Member, OrgRole::Officer)
            .await
            .unwrap();
        assert_eq!(updated.org_role, OrgRole::Officer);

        // Stale expected (role already changed under us) → Conflict (409).
        let err = db
            .change_member_role_cas(&m.id, OrgRole::Member, OrgRole::Admin)
            .await
            .unwrap_err();
        assert!(
            matches!(err, crate::DbError::Conflict(_)),
            "stale expected must be a Conflict, got {err:?}"
        );
        // Role unchanged by the rejected CAS.
        assert_eq!(
            db.get_member(&m.id).await.unwrap().unwrap().org_role,
            OrgRole::Officer
        );

        // Missing member → NotFound (distinct from Conflict).
        let missing = db
            .change_member_role_cas("does-not-exist", OrgRole::Member, OrgRole::Admin)
            .await
            .unwrap_err();
        assert!(
            matches!(missing, crate::DbError::NotFound(_)),
            "missing member must be NotFound, got {missing:?}"
        );
    }

    /// One query resolves every requested id. A missing member is left out.
    #[tokio::test]
    async fn member_display_names_batches_present_ids_and_skips_missing() {
        let db = test_db_with_crypto().await;
        let alice = db
            .create_member("user-alice", "Alice", OrgRole::Member)
            .await
            .unwrap();
        let bob = db
            .create_member("user-bob", "Bob", OrgRole::Officer)
            .await
            .unwrap();
        let names = db
            .member_display_names(&[
                alice.id.clone(),
                alice.id.clone(),
                bob.id.clone(),
                "no-such-member".into(),
                String::new(),
            ])
            .await
            .unwrap();
        assert_eq!(names.len(), 2);
        assert_eq!(names.get(&alice.id).map(String::as_str), Some("Alice"));
        assert_eq!(names.get(&bob.id).map(String::as_str), Some("Bob"));
        assert!(!names.contains_key("no-such-member"));
        assert!(db.member_display_names(&[]).await.unwrap().is_empty());

        db.client
            .query("UPDATE $rid SET display_name = ''")
            .bind(("rid", RecordId::new("member", alice.id.as_str())))
            .await
            .unwrap()
            .check()
            .unwrap();
        let blank = db
            .member_display_names(std::slice::from_ref(&alice.id))
            .await
            .unwrap();
        assert_eq!(blank.get(&alice.id).map(String::as_str), Some(""));
    }

    /// The active variant leaves out inactive and missing members.
    #[tokio::test]
    async fn active_member_display_names_skips_inactive() {
        let db = test_db_with_crypto().await;
        let alice = db
            .create_member("user-alice", "Alice", OrgRole::Member)
            .await
            .unwrap();
        let bob = db
            .create_member("user-bob", "Bob", OrgRole::Member)
            .await
            .unwrap();
        db.client
            .query("UPDATE $rid SET is_active = false")
            .bind(("rid", RecordId::new("member", bob.id.as_str())))
            .await
            .unwrap()
            .check()
            .unwrap();
        let ids = [alice.id.clone(), bob.id.clone(), "no-such-member".into()];
        let active = db.active_member_display_names(&ids).await.unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active.get(&alice.id).map(String::as_str), Some("Alice"));
        let all = db.member_display_names(&ids).await.unwrap();
        assert_eq!(all.len(), 2);
    }

    /// Pin NIP-05 list order to `(org_role ASC, id ASC)`, including two
    /// display names that normalize to the same local part.
    #[tokio::test]
    async fn list_nostr_identities_orders_by_org_role_then_id() {
        let db = test_db_with_crypto().await;
        // Inserted out of the intended order. `Soot` and `S.o.o.t` both
        // normalize to NIP-05 `soot`. Display-name order would put
        // `S.o.o.t` (officer, aaa) first; `(org_role, id)` puts admin `zzz`
        // first.
        // Two admins: `yyy` / Zulu and `zzz` / Soot. Display-name order would
        // put Soot first; `id ASC` puts `yyy` first.
        let rows = [
            ("zzz", "u-zzz", "Soot", "admin", Some("pk-zzz"), true),
            ("yyy", "u-yyy", "Zulu", "admin", Some("pk-yyy"), true),
            ("aaa", "u-aaa", "S.o.o.t", "officer", Some("pk-aaa"), true),
            ("mmm", "u-mmm", "Alpha", "member", Some("pk-mmm"), true),
            ("bbb", "u-bbb", "NoKey", "admin", None, true),
            ("ccc", "u-ccc", "Gone", "admin", Some("pk-ccc"), false),
        ];
        for (id, user_id, name, role, pubkey, active) in rows {
            let key = crate::display_name_key(name).expect("display name key");
            db.client
                .query(
                    "CREATE $rid SET \
                     user_id = $uid, org_role = $role, display_name = $name, \
                     display_name_key = $key, is_active = $active, nostr_pubkey = $pk",
                )
                .bind(("rid", RecordId::new("member", id)))
                .bind(("uid", user_id))
                .bind(("role", role))
                .bind(("name", name))
                .bind(("key", key))
                .bind(("active", active))
                .bind(("pk", pubkey.map(str::to_string)))
                .await
                .expect("create member")
                .check()
                .expect("create member check");
        }

        let listed = db.list_nostr_identities().await.expect("list");
        let ids: Vec<&str> = listed.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            ["yyy", "zzz", "mmm", "aaa"],
            "org_role ASC, id ASC; inactive and missing pubkey dropped"
        );
        assert_eq!(listed[0].display_name, "Zulu");
        assert_eq!(listed[1].display_name, "Soot");
        assert_eq!(listed[3].display_name, "S.o.o.t");
    }
}
