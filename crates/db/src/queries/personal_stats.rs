#[cfg(test)]
use std::cell::Cell;
use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use surrealdb::engine::any::Any;
use surrealdb::types::Datetime as SurrealDatetime;
use surrealdb::Surreal;
use surrealdb_types::{RecordId, SurrealValue};

use crate::queries::ow_accounts::{
    account_scope_sql, bind_account_scope, StatsAccountScope, CREW_VISIBLE_GLOBAL_SQL,
};
use crate::types::{
    HeroStats, LeaderboardHeroAgg, LeaderboardSnapshot, MapStats, MemberHeroScopedAgg,
    MemberLeaderboardRow, PersonalMatch, PersonalStats, RoleStats,
};
use crate::{with_timeout, Database, DbError, DbResult};
use scuffed_types::{BreakdownQueue, StatsVisibility};

/// Per-role aggregates with the read-time role fill.
mod role_fill;

/// Queue and role breakdown, plus the filtered match list.
mod breakdown;

/// `?queue=` filtering for overview, heroes, roles, maps, and breakdown.
#[cfg(test)]
mod queue_filter;

/// DB4: boot backfill of stored hero keys onto canonical display names.
mod hero_backfill;
pub(crate) use hero_backfill::backfill_personal_match_hero_keys;

/// Minimum games required for rate metrics (winrate / kd) on public boards.
pub use crate::types::LEADERBOARD_MIN_GAMES;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct DbPersonalMatch {
    #[surreal(default)]
    #[allow(dead_code)]
    id: Option<RecordId>,
    member_id: String,
    #[surreal(default)]
    session_id: String,
    hero: String,
    map_name: String,
    game_mode: String,
    role: String,
    outcome: String,
    elims: u32,
    deaths: u32,
    assists: u32,
    damage: u32,
    healing: u32,
    mitigation: u32,
    played_at: SurrealDatetime,
    uploaded_at: SurrealDatetime,
    #[surreal(default)]
    edited: bool,
    /// Absent on rows written before the column existed (NONE / missing).
    #[serde(default)]
    #[surreal(default)]
    recognizer: Option<String>,
    /// Absent when the upload omitted the reader, or the row predates the column.
    #[serde(default)]
    #[surreal(default)]
    name_recognizer: Option<String>,
    /// Absent on rows written before the column existed (NONE / missing).
    #[serde(default)]
    #[surreal(default)]
    suspect_fields: Option<Vec<String>>,
    /// Absent when the upload omitted bans and picks, or the row predates the column.
    #[serde(default)]
    #[surreal(default)]
    bans_picks: Option<serde_json::Value>,
    /// Absent when the upload had no rank read, or the row predates the column.
    #[serde(default)]
    #[surreal(default)]
    rank: Option<serde_json::Value>,
    /// Absent on untagged rows and rows written before the column existed.
    #[serde(default)]
    #[surreal(default)]
    account_id: Option<String>,
}

fn db_to_personal_match(db: DbPersonalMatch) -> PersonalMatch {
    let id = db
        .id
        .map(|r| crate::record_id_key_to_string(r.key))
        .unwrap_or_else(|| "unknown".to_string());
    PersonalMatch {
        id,
        member_id: db.member_id,
        session_id: db.session_id,
        hero: db.hero,
        map_name: db.map_name,
        game_mode: db.game_mode,
        role: db.role,
        outcome: db.outcome,
        elims: db.elims,
        deaths: db.deaths,
        assists: db.assists,
        damage: db.damage,
        healing: db.healing,
        mitigation: db.mitigation,
        played_at: db.played_at.into(),
        uploaded_at: db.uploaded_at.into(),
        edited: db.edited,
        recognizer: scuffed_types::effective_recognizer(db.recognizer.as_deref().unwrap_or(""))
            .to_string(),
        name_recognizer: stored_name_recognizer(db.name_recognizer),
        suspect_fields: db.suspect_fields.unwrap_or_default(),
        bans_picks: db
            .bans_picks
            .as_ref()
            .and_then(scuffed_types::bans_picks_from_stored),
        rank: scuffed_types::resolve_rank(db.rank.as_ref()),
        account_id: db.account_id.filter(|id| !id.is_empty()),
        account: None,
    }
}

/// JSON object to store for `bans_picks`. `None` binds NONE, which removes
/// the field on an update.
fn bans_picks_value(value: Option<&scuffed_types::BansPicks>) -> Option<serde_json::Value> {
    value.and_then(|b| serde_json::to_value(b).ok())
}

/// JSON object to store for `rank`. `None` binds NONE, like `bans_picks`.
fn rank_value(value: Option<&scuffed_types::MatchRank>) -> Option<serde_json::Value> {
    value.and_then(|r| serde_json::to_value(r).ok())
}

/// Empty is unknown. The upload route never stores `""`, and a missing column
/// is NONE. Either one reads as `None` (JSON null on the member's own matches).
fn stored_name_recognizer(value: Option<String>) -> Option<String> {
    value.filter(|id| !id.is_empty())
}

/// Stable session id for uploads from pre-session daemons. Derived from the
/// row's content (FNV-1a — stable across releases, unlike `DefaultHasher`),
/// so a retried legacy upload updates the same row instead of duplicating —
/// the same dedup the old `(member, hero, map, played_at)` unique index
/// provided, without its wedge-the-queue failure mode.
///
/// Historical rows stored before session ids existed have `session_id = ''`.
/// Those are not one session: each distinct (hero, map, played_at) is its own
/// game. The migration assigns this same id before building the unique index
/// so those games do not collapse onto a single empty key.
///
/// On upload, a legacy game is matched by member and `played_at` only (see
/// `existing_legacy_session_id`), because an edit changes the hero or map
/// and so this id. This id is used only when no stored legacy row has that
/// `played_at`. Two empty-session entries with the same `played_at` (also in
/// one request) are therefore stored as one game.
fn legacy_session_id(
    member_id: &str,
    hero: &str,
    map_name: &str,
    played_at: &DateTime<Utc>,
) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let played = played_at.to_rfc3339();
    for part in [member_id, hero, map_name, played.as_str()] {
        for b in part.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= u64::from(b'\x1f');
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("legacy-{h:016x}")
}

/// Deterministic `personal_match` record-id key for `(member_id, session_id)`.
///
/// The member id is length-prefixed so `("ab","c")` and `("a","bc")` do not
/// collide. The `pm` prefix forces a string key: a bare hex digit string can
/// be stored as a numeric record id.
fn personal_match_record_key(member_id: &str, session_id: &str) -> String {
    let len = u32::try_from(member_id.len()).unwrap_or(u32::MAX);
    let mut raw = Vec::with_capacity(4 + member_id.len() + session_id.len());
    raw.extend_from_slice(&len.to_be_bytes());
    raw.extend_from_slice(member_id.as_bytes());
    raw.extend_from_slice(session_id.as_bytes());
    format!("pm{}", hex::encode(raw))
}

fn personal_match_rid(member_id: &str, session_id: &str) -> RecordId {
    let key = personal_match_record_key(member_id, session_id);
    RecordId::new("personal_match", key.as_str())
}

fn record_key_of(id: &RecordId) -> String {
    crate::record_id_key_to_string(id.key.clone())
}

/// SurrealDB v3 reports a unique-index violation as `IndexExists` /
/// "already contains", not the word "unique". Matching only "unique" is what
/// wedged the old content-dedup index (see the `pm_dedup_idx` comment).
fn session_index_conflict(err: &surrealdb::Error) -> bool {
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("already contains")
        || msg.contains("indexexists")
        || msg.contains("index exists")
        || msg.contains("pm_session_idx")
}

/// Season window `[starts_at, ends_at)` applied to `played_at`.
pub type SeasonWindow = (DateTime<Utc>, DateTime<Utc>);

/// Fixed SQL fragment for an optional season window. Only this constant is
/// interpolated; the datetimes are always bound as `$season_start` /
/// `$season_end` (same shape as `member_leaderboard`, DR1-P1 reviewed).
const SEASON_FILTER: &str = " AND played_at >= $season_start AND played_at < $season_end";

fn season_filter(season: Option<SeasonWindow>) -> &'static str {
    if season.is_some() {
        SEASON_FILTER
    } else {
        ""
    }
}

/// How a stats read treats `rank.queue`.
///
/// Match lists and breakdown use [`Self::All`] when `?queue=` is omitted, so
/// Stadium stays visible. Main averages use [`Self::Main`] when `?queue=` is
/// omitted, which drops Stadium (`stadium`, `stadium_comp`, `stadium_qp`).
/// [`Self::Only`] keeps one [`BreakdownQueue`] bucket. [`Self::Competitive`]
/// keeps the four Competitive queues (`role_5v5`, `open_5v5`, `role_6v6`,
/// `open_6v6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatsQueueScope {
    /// Every stored queue, including Stadium.
    #[default]
    All,
    /// Every queue except Stadium.
    Main,
    /// One breakdown bucket.
    Only(BreakdownQueue),
    /// The four Competitive queues.
    Competitive,
}

/// No rank object, no queue field, or no queue string.
/// `rank.queue.value IS NONE` covers a rank object whose queue was not read
/// (`{value: null, confidence}`). A non-string value is the same bucket:
/// [`BreakdownQueue::from_stored_queue_value`] ignores it.
pub(super) const QUEUE_NONE_SQL: &str = " AND (rank IS NONE OR rank.queue IS NONE OR rank.queue.value IS NONE OR type::is_string(rank.queue.value) = false)";

/// A string `rank.queue.value` that is not one of the known queues.
pub(super) const QUEUE_UNKNOWN_SQL: &str =
    " AND type::is_string(rank.queue.value) AND rank.queue.value NOT IN $known_queues";

pub(super) const QUEUE_KNOWN_SQL: &str = " AND rank.queue.value = $queue";

/// Stadium queues stay out of default main averages. A missing queue is kept.
pub(super) const QUEUE_EXCLUDE_STADIUM_SQL: &str =
    " AND (rank.queue.value IS NONE OR rank.queue.value NOT IN $stadium_queues)";

/// `?queue=competitive`: the four Competitive wires. Missing, unknown, Quick
/// Play and Stadium values are out.
pub(super) const QUEUE_COMPETITIVE_SQL: &str = " AND rank.queue.value IN $competitive_queues";

pub(super) fn queue_scope_sql(scope: StatsQueueScope) -> &'static str {
    match scope {
        StatsQueueScope::All => "",
        StatsQueueScope::Main => QUEUE_EXCLUDE_STADIUM_SQL,
        StatsQueueScope::Competitive => QUEUE_COMPETITIVE_SQL,
        StatsQueueScope::Only(BreakdownQueue::None) => QUEUE_NONE_SQL,
        StatsQueueScope::Only(BreakdownQueue::Unknown) => QUEUE_UNKNOWN_SQL,
        StatsQueueScope::Only(_) => QUEUE_KNOWN_SQL,
    }
}

pub(super) fn bind_queue_scope(
    q: surrealdb::method::Query<'_, Any>,
    scope: StatsQueueScope,
) -> surrealdb::method::Query<'_, Any> {
    match scope {
        StatsQueueScope::All => q,
        StatsQueueScope::Main => {
            let stadium: Vec<String> = scuffed_types::stadium_rank_queue_wires()
                .into_iter()
                .map(str::to_string)
                .collect();
            q.bind(("stadium_queues", stadium))
        }
        StatsQueueScope::Competitive => {
            let competitive: Vec<String> = scuffed_types::competitive_rank_queue_wires()
                .into_iter()
                .map(str::to_string)
                .collect();
            q.bind(("competitive_queues", competitive))
        }
        StatsQueueScope::Only(BreakdownQueue::Unknown) => {
            let known: Vec<String> = scuffed_types::known_rank_queue_wires()
                .into_iter()
                .map(str::to_string)
                .collect();
            q.bind(("known_queues", known))
        }
        StatsQueueScope::Only(queue) if queue.is_known() => {
            q.bind(("queue", queue.as_str().to_string()))
        }
        StatsQueueScope::Only(_) => q,
    }
}

pub(super) fn bind_season(
    q: surrealdb::method::Query<'_, Any>,
    season: Option<SeasonWindow>,
) -> surrealdb::method::Query<'_, Any> {
    if let Some((start, end)) = season {
        q.bind(("season_start", SurrealDatetime::from(start)))
            .bind(("season_end", SurrealDatetime::from(end)))
    } else {
        q
    }
}

/// Elims stay in an aggregate at or under `$max_elims`
/// ([`scuffed_types::PLAUSIBLE_ELIMS_MAX`]) when `e` is not in
/// `suspect_fields`. `NONE` is a row from before that column existed.
///
/// Fixed literals, not request data. Hero and role means use this on its
/// own. Leaderboard K/D requires it together with [`DEATHS_PLAUSIBLE_SQL`].
const ELIMS_PLAUSIBLE_SQL: &str =
    "elims <= $max_elims AND (suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'e'))";

/// Deaths stay in an aggregate at or under `$max_deaths`
/// ([`scuffed_types::PLAUSIBLE_DEATHS_MAX`]) when `d` is not in
/// `suspect_fields`. `NONE` is a row from before that column existed.
///
/// Fixed literals, not request data. See [`ELIMS_PLAUSIBLE_SQL`].
const DEATHS_PLAUSIBLE_SQL: &str =
    "deaths <= $max_deaths AND (suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'd'))";

/// Both counters of one game. Leaderboard K/D adds the game's elims and its
/// deaths only when this is true, so one bad side drops both sums.
fn kd_pair_plausible_sql() -> String {
    format!("({ELIMS_PLAUSIBLE_SQL}) AND ({DEATHS_PLAUSIBLE_SQL})")
}

/// Per-field means shared by hero and role aggregates.
///
/// A counter is left out when it is past the tracker upload ceiling
/// (`$max_elims` = [`scuffed_types::PLAUSIBLE_ELIMS_MAX`], `$max_deaths` =
/// [`scuffed_types::PLAUSIBLE_DEATHS_MAX`]) or its flat name is in
/// `suspect_fields`. Damage and healing have no ceiling on upload, so only
/// `dmg` / `h` in `suspect_fields` drops them. `NONE` `suspect_fields` is a
/// row from before that column existed: it is not a suspect list, and an
/// absurd number on it is still dropped by the ceiling. The value at the
/// ceiling is included. An empty included set averages to 0 (`math::mean` of
/// no numbers is NaN, so this is a sum divided by a count). Match and
/// win/loss/draw counts are not filtered, and this expression does not write.
///
/// Column names and suspect names are fixed literals, not request data.
fn stat_averages_sql() -> String {
    fn one(alias: &str, column: &str, predicate: &str) -> String {
        format!(
            "(IF math::sum(IF {predicate} THEN 1 ELSE 0 END) = 0 THEN 0.0 ELSE (<float>math::sum(IF {predicate} THEN {column} ELSE 0 END)) / (<float>math::sum(IF {predicate} THEN 1 ELSE 0 END)) END) AS {alias}"
        )
    }
    [
        one("avg_elims", "elims", ELIMS_PLAUSIBLE_SQL),
        one("avg_deaths", "deaths", DEATHS_PLAUSIBLE_SQL),
        one(
            "avg_damage",
            "damage",
            "suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'dmg')",
        ),
        one(
            "avg_healing",
            "healing",
            "suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'h')",
        ),
    ]
    .join(", ")
}

/// Sums and included counts behind each mean in [`stat_averages_sql`], same
/// predicates. Hero stats fold case variants together before dividing, so
/// they need the parts rather than the per-group mean.
fn stat_sums_sql() -> String {
    fn one(name: &str, column: &str, predicate: &str) -> String {
        format!(
            "<float>math::sum(IF {predicate} THEN {column} ELSE 0 END) AS sum_{name}, \
             math::sum(IF {predicate} THEN 1 ELSE 0 END) AS n_{name}"
        )
    }
    [
        one("elims", "elims", ELIMS_PLAUSIBLE_SQL),
        one("deaths", "deaths", DEATHS_PLAUSIBLE_SQL),
        one(
            "damage",
            "damage",
            "suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'dmg')",
        ),
        one(
            "healing",
            "healing",
            "suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'h')",
        ),
    ]
    .join(",\n")
}

/// One stored hero spelling from [`Database::get_hero_stats_in`].
#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct HeroSumRow {
    hero: String,
    matches: u32,
    wins: u32,
    losses: u32,
    sum_elims: f64,
    n_elims: u32,
    sum_deaths: f64,
    n_deaths: u32,
    sum_damage: f64,
    n_damage: u32,
    sum_healing: f64,
    n_healing: u32,
}

/// Read-time key for grouping hero spellings: Unicode lowercase only.
/// Whitespace, punctuation and pack keys (`wrecking-ball`) are not folded.
fn hero_case_key(hero: &str) -> String {
    hero.to_lowercase()
}

/// Name shown for a group of case variants. A canonical display name
/// ([`scuffed_types::HERO_NAMES`] or `Unknown`) in the group wins. Otherwise
/// the spelling with the most matches, ties to the smallest string.
fn hero_group_label(variants: &[(String, u32)]) -> String {
    let canonical = variants.iter().find(|(hero, _)| {
        scuffed_types::HERO_NAMES
            .iter()
            .any(|h| h.display == hero.as_str())
            || hero == scuffed_types::UPLOAD_HERO_UNKNOWN
    });
    if let Some((hero, _)) = canonical {
        return hero.clone();
    }
    variants
        .iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(hero, _)| hero.clone())
        .unwrap_or_default()
}

/// Folds per-spelling rows into one [`HeroStats`] per case-insensitive hero.
///
/// Counts add up. Each mean is the folded sum over the folded included
/// count, so a merged hero averages exactly as if its rows had one spelling.
/// An empty included set is 0. Draws stay `matches - wins - losses`.
fn fold_hero_case(rows: Vec<HeroSumRow>) -> Vec<HeroStats> {
    struct Group {
        variants: Vec<(String, u32)>,
        total: HeroSumRow,
    }
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Group> = HashMap::new();
    for row in rows {
        let key = hero_case_key(&row.hero);
        match groups.get_mut(&key) {
            Some(g) => {
                g.variants.push((row.hero.clone(), row.matches));
                let t = &mut g.total;
                t.matches = t.matches.saturating_add(row.matches);
                t.wins = t.wins.saturating_add(row.wins);
                t.losses = t.losses.saturating_add(row.losses);
                t.sum_elims += row.sum_elims;
                t.n_elims = t.n_elims.saturating_add(row.n_elims);
                t.sum_deaths += row.sum_deaths;
                t.n_deaths = t.n_deaths.saturating_add(row.n_deaths);
                t.sum_damage += row.sum_damage;
                t.n_damage = t.n_damage.saturating_add(row.n_damage);
                t.sum_healing += row.sum_healing;
                t.n_healing = t.n_healing.saturating_add(row.n_healing);
            }
            None => {
                order.push(key.clone());
                groups.insert(
                    key,
                    Group {
                        variants: vec![(row.hero.clone(), row.matches)],
                        total: row,
                    },
                );
            }
        }
    }
    fn mean(sum: f64, n: u32) -> f64 {
        if n == 0 {
            0.0
        } else {
            sum / f64::from(n)
        }
    }
    let mut out: Vec<HeroStats> = order
        .into_iter()
        .filter_map(|key| groups.remove(&key))
        .map(|g| {
            let t = g.total;
            HeroStats {
                hero: hero_group_label(&g.variants),
                matches: t.matches,
                wins: t.wins,
                losses: t.losses,
                draws: t.matches.saturating_sub(t.wins).saturating_sub(t.losses),
                avg_elims: mean(t.sum_elims, t.n_elims),
                avg_deaths: mean(t.sum_deaths, t.n_deaths),
                avg_damage: mean(t.sum_damage, t.n_damage),
                avg_healing: mean(t.sum_healing, t.n_healing),
            }
        })
        .collect();
    out.sort_by(hero_stats_order);
    out
}

/// Display order for hero stats: most matches first, then the name
/// case-insensitively (Unicode lowercase), then the raw string so the order
/// is total and stable across runs.
fn hero_stats_order(a: &HeroStats, b: &HeroStats) -> std::cmp::Ordering {
    b.matches
        .cmp(&a.matches)
        .then_with(|| a.hero.to_lowercase().cmp(&b.hero.to_lowercase()))
        .then_with(|| a.hero.cmp(&b.hero))
}

fn bind_stat_caps(q: surrealdb::method::Query<'_, Any>) -> surrealdb::method::Query<'_, Any> {
    q.bind(("max_elims", scuffed_types::PLAUSIBLE_ELIMS_MAX))
        .bind(("max_deaths", scuffed_types::PLAUSIBLE_DEATHS_MAX))
}

const UPSERT_BY_ID_SQL: &str = r#"UPSERT $rid SET
    member_id = $mid, session_id = $sid,
    hero = $hero, map_name = $map, game_mode = $mode,
    role = $role, outcome = $outcome,
    elims = $elims, deaths = $deaths, assists = $assists,
    damage = $damage, healing = $healing, mitigation = $mit,
    edited = $edited, recognizer = $recognizer, name_recognizer = $name_recognizer,
    suspect_fields = $suspect_fields, bans_picks = $bans_picks, rank = $rank,
    played_at = $played, uploaded_at = time::now()
    RETURN AFTER"#;

const UPSERT_BY_ID_ACCOUNT_SQL: &str = r#"UPSERT $rid SET
    member_id = $mid, session_id = $sid,
    hero = $hero, map_name = $map, game_mode = $mode,
    role = $role, outcome = $outcome,
    elims = $elims, deaths = $deaths, assists = $assists,
    damage = $damage, healing = $healing, mitigation = $mit,
    edited = $edited, recognizer = $recognizer, name_recognizer = $name_recognizer,
    suspect_fields = $suspect_fields, bans_picks = $bans_picks, rank = $rank,
    account_id = $account_id,
    played_at = $played, uploaded_at = time::now()
    RETURN AFTER"#;

const UPDATE_BY_SESSION_SQL: &str = r#"UPDATE personal_match SET
    hero = $hero, map_name = $map, game_mode = $mode,
    role = $role, outcome = $outcome,
    elims = $elims, deaths = $deaths, assists = $assists,
    damage = $damage, healing = $healing, mitigation = $mit,
    edited = $edited, recognizer = $recognizer, name_recognizer = $name_recognizer,
    suspect_fields = $suspect_fields, bans_picks = $bans_picks, rank = $rank,
    played_at = $played, uploaded_at = time::now()
    WHERE member_id = $mid AND session_id = $sid
    RETURN AFTER"#;

const UPDATE_BY_SESSION_ACCOUNT_SQL: &str = r#"UPDATE personal_match SET
    hero = $hero, map_name = $map, game_mode = $mode,
    role = $role, outcome = $outcome,
    elims = $elims, deaths = $deaths, assists = $assists,
    damage = $damage, healing = $healing, mitigation = $mit,
    edited = $edited, recognizer = $recognizer, name_recognizer = $name_recognizer,
    suspect_fields = $suspect_fields, bans_picks = $bans_picks, rank = $rank,
    account_id = $account_id,
    played_at = $played, uploaded_at = time::now()
    WHERE member_id = $mid AND session_id = $sid
    RETURN AFTER"#;

/// How an upload without a session id picks its legacy row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyIdReuse {
    /// Reuse the member's `legacy-*` row at the same `played_at`, so an edit
    /// of hero or map updates that row (alpha.3 item 22).
    ByPlayedAt,
    /// Only the content-derived id: an edited game adds a row and the
    /// original stays (behaviour before alpha.3).
    Off,
}

impl Database {
    /// Upsert uploaded matches, one server row per (member, session).
    ///
    /// Capture snapshots of one game share a session id, so re-uploads and
    /// outcome/map corrections update the existing row in place — a game can
    /// never count more than once no matter how many Tab snapshots it produced
    /// or how often the client retries. Entries without a session id get a
    /// stable content-derived legacy id (see [`legacy_session_id`]), unless
    /// the member already has a `legacy-*` row at the same `played_at`: then
    /// that row's id is reused (the row with this upload's own content id if
    /// present, else the newest), so an edit of an old
    /// game's hero or map updates the row in place instead of adding one
    /// (alpha.3 item 22).
    ///
    /// Each row is stored at [`personal_match_record_key`], derived from
    /// `(member_id, session_id)`. A concurrent insert that loses the unique
    /// index race is retried as an update of the row that won, so a daemon
    /// retry does not surface as a 500.
    ///
    /// Returns the number of rows upserted. The HTTP layer reports that count
    /// as `inserted` (updates included) and `skipped = submitted - inserted`.
    pub async fn upsert_personal_matches(
        &self,
        member_id: &str,
        matches: &[crate::types::PersonalMatch],
    ) -> DbResult<u32> {
        self.upsert_personal_matches_with(member_id, matches, LegacyIdReuse::ByPlayedAt)
            .await
    }

    /// [`Self::upsert_personal_matches`] with the legacy id rule chosen by the
    /// caller. The upload route passes [`LegacyIdReuse::Off`] for trackers
    /// older than `0.6.0-alpha.3` (or with no readable version), which keeps
    /// the pre-alpha.3 behaviour: an edited legacy game is a new row and the
    /// original row is never overwritten.
    pub async fn upsert_personal_matches_with(
        &self,
        member_id: &str,
        matches: &[crate::types::PersonalMatch],
        reuse: LegacyIdReuse,
    ) -> DbResult<u32> {
        let mut upserted = 0u32;
        for m in matches {
            let session_id = if m.session_id.is_empty() {
                let exact = legacy_session_id(member_id, &m.hero, &m.map_name, &m.played_at);
                match reuse {
                    LegacyIdReuse::ByPlayedAt => self
                        .existing_legacy_session_id(member_id, &m.played_at, &exact)
                        .await?
                        .unwrap_or(exact),
                    LegacyIdReuse::Off => exact,
                }
            } else {
                m.session_id.clone()
            };
            self.upsert_personal_match(member_id, &session_id, m)
                .await?;
            upserted += 1;
        }
        Ok(upserted)
    }

    async fn upload_session_id(
        &self,
        member_id: &str,
        m: &crate::types::PersonalMatch,
        reuse: LegacyIdReuse,
    ) -> DbResult<String> {
        if m.session_id.is_empty() {
            let exact = legacy_session_id(member_id, &m.hero, &m.map_name, &m.played_at);
            match reuse {
                LegacyIdReuse::ByPlayedAt => Ok(self
                    .existing_legacy_session_id(member_id, &m.played_at, &exact)
                    .await?
                    .unwrap_or(exact)),
                LegacyIdReuse::Off => Ok(exact),
            }
        } else {
            Ok(m.session_id.clone())
        }
    }

    async fn get_personal_match_by_session(
        &self,
        member_id: &str,
        session_id: &str,
    ) -> DbResult<Option<PersonalMatch>> {
        with_timeout(async {
            let mut result = self
                .client
                .query(
                    "SELECT * FROM personal_match
                     WHERE member_id = $mid AND session_id = $sid LIMIT 1",
                )
                .bind(("mid", member_id.to_string()))
                .bind(("sid", session_id.to_string()))
                .await?;
            let rows: Vec<DbPersonalMatch> = result.take(0)?;
            Ok(rows.into_iter().next().map(db_to_personal_match))
        })
        .await
    }

    /// True when this upload retags an already stored, crew-visible game onto
    /// an account crew cannot see. New games and ordinary retags that stay
    /// visible do not count. Call after account ingest and before the upsert.
    pub async fn upload_left_crew_view(
        &self,
        member_id: &str,
        matches: &[crate::types::PersonalMatch],
        reuse: LegacyIdReuse,
    ) -> DbResult<bool> {
        for m in matches {
            let session_id = self.upload_session_id(member_id, m, reuse).await?;
            let Some(existing) = self
                .get_personal_match_by_session(member_id, &session_id)
                .await?
            else {
                continue;
            };
            let old_visible = self
                .crew_may_see_match(member_id, existing.account_id.as_deref())
                .await?;
            if !old_visible {
                continue;
            }
            let new_account = m.account_id.as_deref().or(existing.account_id.as_deref());
            let new_visible = self.crew_may_see_match(member_id, new_account).await?;
            if !new_visible {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Session id of the member's stored `legacy-*` row at `played_at`.
    ///
    /// Clients without session ids identify a game only by `played_at`, which
    /// edits never change. A row whose id is `exact` (the content-derived id
    /// of this upload) wins, so a plain retry updates its own row even when
    /// older duplicates share the `played_at`. Otherwise the newest row wins.
    /// Served by `pm_member_idx (member_id, played_at)`.
    async fn existing_legacy_session_id(
        &self,
        member_id: &str,
        played_at: &DateTime<Utc>,
        exact: &str,
    ) -> DbResult<Option<String>> {
        #[derive(Deserialize, SurrealValue)]
        struct Row {
            session_id: String,
        }
        let rows: Vec<Row> = with_timeout(async {
            let mut res = self
                .client
                .query(
                    "SELECT session_id, uploaded_at FROM personal_match \
                     WHERE member_id = $mid AND played_at = $played \
                     AND string::starts_with(session_id, 'legacy-') \
                     ORDER BY uploaded_at DESC, session_id DESC",
                )
                .bind(("mid", member_id.to_string()))
                .bind(("played", SurrealDatetime::from(*played_at)))
                .await?
                .check()?;
            Ok(res.take(0)?)
        })
        .await?;
        if rows.iter().any(|r| r.session_id == exact) {
            return Ok(Some(exact.to_string()));
        }
        Ok(rows.into_iter().next().map(|r| r.session_id))
    }

    async fn upsert_personal_match(
        &self,
        member_id: &str,
        session_id: &str,
        m: &crate::types::PersonalMatch,
    ) -> DbResult<()> {
        let mut last_conflict: Option<surrealdb::Error> = None;
        for _attempt in 0..3 {
            match self
                .write_personal_match(true, member_id, session_id, m)
                .await
            {
                Ok(_) => return Ok(()),
                Err(DbError::Surreal(e)) if session_index_conflict(&e) => {
                    match self
                        .write_personal_match(false, member_id, session_id, m)
                        .await
                    {
                        Ok(n) if n > 0 => return Ok(()),
                        Ok(_) => last_conflict = Some(e),
                        Err(DbError::Surreal(e2)) if session_index_conflict(&e2) => {
                            last_conflict = Some(e2);
                        }
                        Err(err) => return Err(err),
                    }
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_conflict.map(DbError::Surreal).unwrap_or_else(|| {
            DbError::Conflict("personal match session upsert conflicted".into())
        }))
    }

    /// `by_id` upserts the deterministic record. Otherwise update the existing
    /// `(member_id, session_id)` row (a random id left over from before the
    /// migration, or the winner of a concurrent insert).
    async fn write_personal_match(
        &self,
        by_id: bool,
        member_id: &str,
        session_id: &str,
        m: &crate::types::PersonalMatch,
    ) -> DbResult<u32> {
        let sql = match (by_id, m.account_id.is_some()) {
            (true, true) => UPSERT_BY_ID_ACCOUNT_SQL,
            (true, false) => UPSERT_BY_ID_SQL,
            (false, true) => UPDATE_BY_SESSION_ACCOUNT_SQL,
            (false, false) => UPDATE_BY_SESSION_SQL,
        };
        with_timeout(async {
            let mut q = self.client.query(sql);
            if by_id {
                q = q.bind(("rid", personal_match_rid(member_id, session_id)));
            }
            let mut res = q
                .bind(("mid", member_id.to_string()))
                .bind(("sid", session_id.to_string()))
                .bind(("hero", m.hero.clone()))
                .bind(("map", m.map_name.clone()))
                .bind(("mode", m.game_mode.clone()))
                .bind(("role", m.role.clone()))
                .bind(("outcome", m.outcome.clone()))
                .bind(("elims", m.elims))
                .bind(("deaths", m.deaths))
                .bind(("assists", m.assists))
                .bind(("damage", m.damage))
                .bind(("healing", m.healing))
                .bind(("mit", m.mitigation))
                .bind(("edited", m.edited))
                .bind((
                    "recognizer",
                    scuffed_types::effective_recognizer(&m.recognizer).to_string(),
                ))
                .bind((
                    "name_recognizer",
                    stored_name_recognizer(m.name_recognizer.clone()),
                ))
                .bind(("suspect_fields", m.suspect_fields.clone()))
                .bind(("bans_picks", bans_picks_value(m.bans_picks.as_ref())))
                .bind(("rank", rank_value(m.rank.as_ref())))
                .bind(("account_id", m.account_id.clone()))
                .bind(("played", SurrealDatetime::from(m.played_at)))
                .await?
                .check()?;
            let rows: Vec<DbPersonalMatch> = res.take(0)?;
            Ok(rows.len() as u32)
        })
        .await
    }

    /// Remove a member's rows for locally-deleted sessions (client tombstones).
    /// Scoped to the member — a daemon token can only delete its own games.
    /// Returns the number of rows removed.
    pub async fn delete_personal_matches_by_sessions(
        &self,
        member_id: &str,
        session_ids: &[String],
    ) -> DbResult<u32> {
        if session_ids.is_empty() {
            return Ok(0);
        }
        let mut result = with_timeout(async {
            Ok(self
                .client
                .query(
                    "DELETE personal_match WHERE member_id = $mid AND session_id IN $sids RETURN BEFORE",
                )
                .bind(("mid", member_id.to_string()))
                .bind(("sids", session_ids.to_vec()))
                .await?
                .check()?)
        })
        .await?;
        let deleted: Vec<DbPersonalMatch> = result.take(0)?;
        Ok(deleted.len() as u32)
    }

    pub async fn list_personal_matches(
        &self,
        member_id: &str,
        limit: u32,
        offset: u32,
    ) -> DbResult<Vec<PersonalMatch>> {
        self.list_personal_matches_in(member_id, limit, offset, None)
            .await
    }

    /// Match history, optionally restricted to a season window.
    ///
    /// No queue or role filter. `GET /api/stats/member/{id}/matches` uses
    /// this. `GET /api/stats/me/matches` uses
    /// [`Database::list_personal_matches_scoped`], which is the same query
    /// plus those filters. Omitting both filters returns this list.
    pub async fn list_personal_matches_in(
        &self,
        member_id: &str,
        limit: u32,
        offset: u32,
        season: Option<SeasonWindow>,
    ) -> DbResult<Vec<PersonalMatch>> {
        self.list_personal_matches_scoped(
            member_id,
            limit,
            offset,
            season,
            StatsQueueScope::All,
            None,
        )
        .await
    }

    /// One of `member_id`'s games by its record key (the `id` on the match
    /// list). `None` when no row has that key or the row belongs to another
    /// member, so callers can answer both the same way. Read-only.
    ///
    /// The lookup is by string record key only: `id` is always bound as a
    /// string key of `personal_match`, never parsed as a number or a full
    /// record id. The ownership check is part of the query, so another
    /// member's row never leaves the database.
    pub async fn get_personal_match_for_member(
        &self,
        member_id: &str,
        id: &str,
    ) -> DbResult<Option<PersonalMatch>> {
        with_timeout(async {
            let mut result = self
                .client
                .query("SELECT * FROM $rid WHERE member_id = $mid")
                .bind(("rid", RecordId::new("personal_match", id)))
                .bind(("mid", member_id.to_string()))
                .await?;
            let rows: Vec<DbPersonalMatch> = result.take(0)?;
            Ok(rows.into_iter().next().map(db_to_personal_match))
        })
        .await
    }

    /// `SELECT count() FROM personal_match WHERE member_id = $mid {extra} {season} {queue}`.
    /// `extra` is a fixed fragment chosen by the caller (never user input);
    /// the season window and queue scope are bound.
    async fn count_matches(
        &self,
        member_id: &str,
        extra: &'static str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
        accounts: &StatsAccountScope,
    ) -> DbResult<u32> {
        #[derive(Deserialize, SurrealValue)]
        struct CountResult {
            count: u32,
        }
        let mut q = self
            .client
            .query(format!(
                "SELECT count() FROM personal_match WHERE member_id = $mid{extra}{}{}{} GROUP ALL",
                season_filter(season),
                queue_scope_sql(scope),
                account_scope_sql(accounts)
            ))
            .bind(("mid", member_id.to_string()));
        q = bind_season(q, season);
        q = bind_queue_scope(q, scope);
        q = bind_account_scope(q, accounts);
        let mut result = q.await?;
        let rows: Vec<CountResult> = result.take(0)?;
        Ok(rows.first().map(|c| c.count).unwrap_or(0))
    }

    pub async fn get_personal_stats(&self, member_id: &str) -> DbResult<PersonalStats> {
        self.get_personal_stats_in(member_id, None, StatsQueueScope::All)
            .await
    }

    /// W/L/D totals, optionally restricted to a season window and queue scope.
    pub async fn get_personal_stats_in(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
    ) -> DbResult<PersonalStats> {
        self.get_personal_stats_scoped(member_id, season, scope, &StatsAccountScope::All)
            .await
    }

    pub async fn get_personal_stats_scoped(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
        accounts: &StatsAccountScope,
    ) -> DbResult<PersonalStats> {
        with_timeout(async {
            let total = self
                .count_matches(member_id, "", season, scope, accounts)
                .await?;
            let wins = self
                .count_matches(
                    member_id,
                    " AND outcome = 'victory'",
                    season,
                    scope,
                    accounts,
                )
                .await?;
            let losses = self
                .count_matches(
                    member_id,
                    " AND outcome = 'defeat'",
                    season,
                    scope,
                    accounts,
                )
                .await?;
            let draws = self
                .count_matches(member_id, " AND outcome = 'draw'", season, scope, accounts)
                .await?;
            Ok(PersonalStats {
                member_id: member_id.to_string(),
                total_matches: total,
                wins,
                losses,
                draws,
            })
        })
        .await
    }

    pub async fn get_hero_stats(&self, member_id: &str) -> DbResult<Vec<HeroStats>> {
        self.get_hero_stats_in(member_id, None, StatsQueueScope::All)
            .await
    }

    pub async fn get_hero_stats_scoped(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
        accounts: &StatsAccountScope,
    ) -> DbResult<Vec<HeroStats>> {
        self.get_hero_stats_in_scoped(member_id, season, scope, accounts)
            .await
    }

    /// Per-hero aggregates, optionally restricted to a season window.
    ///
    /// Match and win/loss/draw counts include every row in the window. The
    /// averages use the same filters as [`stat_averages_sql`]: elims above
    /// [`scuffed_types::PLAUSIBLE_ELIMS_MAX`] and deaths above
    /// [`scuffed_types::PLAUSIBLE_DEATHS_MAX`] are left out, and so is any
    /// counter named in `suspect_fields`. Stored rows are not updated.
    ///
    /// Heroes are grouped case-insensitively at read time (see
    /// [`fold_hero_case`]), so `sombra` and `Sombra` are one entry. Stored
    /// hero strings are left exactly as uploaded. Order: `matches`
    /// descending, then `hero` ascending.
    pub async fn get_hero_stats_in(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
    ) -> DbResult<Vec<HeroStats>> {
        self.get_hero_stats_in_scoped(member_id, season, scope, &StatsAccountScope::All)
            .await
    }

    pub async fn get_hero_stats_in_scoped(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
        accounts: &StatsAccountScope,
    ) -> DbResult<Vec<HeroStats>> {
        with_timeout(async {
            let sums = stat_sums_sql();
            let mut q = self
                .client
                .query(format!(
                    r#"
                    SELECT
                        hero,
                        count() AS matches,
                        math::sum(IF outcome = 'victory' THEN 1 ELSE 0 END) AS wins,
                        math::sum(IF outcome = 'defeat' THEN 1 ELSE 0 END) AS losses,
                        {sums}
                    FROM personal_match
                    WHERE member_id = $mid{}{}{}
                    GROUP BY hero
                "#,
                    season_filter(season),
                    queue_scope_sql(scope),
                    account_scope_sql(accounts)
                ))
                .bind(("mid", member_id.to_string()));
            q = bind_stat_caps(q);
            q = bind_season(q, season);
            q = bind_queue_scope(q, scope);
            q = bind_account_scope(q, accounts);
            let mut result = q.await?;
            let rows: Vec<HeroSumRow> = result.take(0)?;
            Ok(fold_hero_case(rows))
        })
        .await
    }

    pub async fn get_role_stats(&self, member_id: &str) -> DbResult<Vec<RoleStats>> {
        self.get_role_stats_in(member_id, None, StatsQueueScope::All)
            .await
    }

    /// Per-role aggregates from the stored `role` column only.
    ///
    /// One `GROUP BY role` over `personal_match` for this member. The column
    /// is the role the tracker uploaded: its manual correction if made, else
    /// the detected role. The schema type is `string` (a `NONE` write is
    /// rejected), so an empty role is `""` and is its own group — the value
    /// is not defaulted when decoding via SurrealValue.
    /// Optional season window matches [`Self::get_hero_stats_in`]
    /// (`played_at >= start AND played_at < end`). Order: `matches`
    /// descending, then `role` ascending.
    pub async fn get_role_stats_in(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
    ) -> DbResult<Vec<RoleStats>> {
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct RoleRow {
                role: String,
                matches: u32,
                wins: u32,
                losses: u32,
                draws: u32,
                avg_elims: f64,
                avg_deaths: f64,
                avg_damage: f64,
                avg_healing: f64,
            }

            let averages = stat_averages_sql();
            let mut q = self
                .client
                .query(format!(
                    r#"
                    SELECT
                        role,
                        count() AS matches,
                        math::sum(IF outcome = 'victory' THEN 1 ELSE 0 END) AS wins,
                        math::sum(IF outcome = 'defeat' THEN 1 ELSE 0 END) AS losses,
                        math::sum(IF outcome = 'draw' THEN 1 ELSE 0 END) AS draws,
                        {averages}
                    FROM personal_match
                    WHERE member_id = $mid{}{}
                    GROUP BY role
                    ORDER BY matches DESC, role ASC
                "#,
                    season_filter(season),
                    queue_scope_sql(scope)
                ))
                .bind(("mid", member_id.to_string()));
            q = bind_stat_caps(q);
            q = bind_season(q, season);
            q = bind_queue_scope(q, scope);
            let mut result = q.await?;
            let mut rows: Vec<RoleRow> = result.take(0)?;
            // The query orders the same way. Sort again so a tie-break in the
            // engine cannot change the response contract.
            rows.sort_by(|a, b| b.matches.cmp(&a.matches).then_with(|| a.role.cmp(&b.role)));

            Ok(rows
                .into_iter()
                .map(|row| RoleStats {
                    role: row.role,
                    matches: row.matches,
                    wins: row.wins,
                    losses: row.losses,
                    draws: row.draws,
                    avg_elims: row.avg_elims,
                    avg_deaths: row.avg_deaths,
                    avg_damage: row.avg_damage,
                    avg_healing: row.avg_healing,
                })
                .collect())
        })
        .await
    }

    /// Top heroes for a member, ranked by games then winrate.
    ///
    /// `limit == 0` returns **all** heroes (no truncation). Non-zero limits
    /// take the first `limit` rows after ranking (hero-stats W2 B4).
    pub async fn top_heroes(&self, member_id: &str, limit: u32) -> DbResult<Vec<HeroStats>> {
        let mut all = self
            .get_hero_stats_in_scoped(
                member_id,
                None,
                StatsQueueScope::All,
                &StatsAccountScope::CrewVisible,
            )
            .await?;
        if limit > 0 {
            all.truncate(limit as usize);
        }
        Ok(all)
    }

    /// Signed-in member leaderboard from personal_match aggregates.
    ///
    /// - `metric`: `"winrate"` | `"kd"` | `"games"`
    /// - optional `season_window` `(starts_at, ends_at)` filters via
    ///   `played_at >= starts AND played_at < ends` (bound params only)
    /// - optional `hero`: when `Some`, adds `AND hero = $hero` (bound param;
    ///   canonical `scuffed_types::HEROES` string, validated at the HTTP layer)
    /// - inactive / missing members are omitted (banned stay off public boards)
    /// - `stats_visibility = private` is omitted for every caller
    /// - `stats_visibility = members` is included here (the crew board). The
    ///   anonymous HTTP board passes `crew = false` to [`leaderboard_snapshot`]
    /// - winrate/kd require ≥ [`LEADERBOARD_MIN_GAMES`] matches (per-hero games
    ///   when `hero` is set); kd also requires that many K/D-plausible games
    ///   (`kd_games`), since only those feed the K/D sums
    /// - `games` and `wins` count every row. K/D sums a game's elims and
    ///   deaths only when both are plausible (see [`leaderboard_snapshot`])
    pub async fn member_leaderboard(
        &self,
        metric: &str,
        limit: u32,
        season_window: Option<(DateTime<Utc>, DateTime<Utc>)>,
        hero: Option<&str>,
    ) -> DbResult<Vec<MemberLeaderboardRow>> {
        let snapshot = self.leaderboard_snapshot(season_window, true).await?;
        Ok(snapshot.project(metric, hero.unwrap_or(""), limit))
    }

    /// One grouped scan for every hero in the season window.
    ///
    /// `crew` keeps `stats_visibility = members`. The anonymous board passes
    /// false. `private` is dropped either way. Metric, limit, and hero are
    /// not part of the query. Callers sort and truncate with
    /// [`LeaderboardSnapshot::project`].
    ///
    /// `games` and `wins` count every row with a victory, defeat, or draw.
    /// `losses` and `draws` split the rest, so `wins + losses + draws == games`.
    /// The elims and deaths sums that feed K/D include a game only when both
    /// counters pass [`kd_pair_plausible_sql`]: elims at or under
    /// [`scuffed_types::PLAUSIBLE_ELIMS_MAX`], deaths at or under
    /// [`scuffed_types::PLAUSIBLE_DEATHS_MAX`], and neither `e` nor `d` is in
    /// `suspect_fields`. A missing `suspect_fields` column counts as none.
    /// If either counter fails, that game is left out of both sums. Stored
    /// rows are not updated.
    pub async fn leaderboard_snapshot(
        &self,
        season_window: Option<(DateTime<Utc>, DateTime<Utc>)>,
        crew: bool,
    ) -> DbResult<LeaderboardSnapshot> {
        let (members_with_accounts, visible_account_ids, members_main_visible) =
            self.crew_visible_board_binds().await?;
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct AggRow {
                member_id: String,
                hero: String,
                games: u32,
                wins: u32,
                losses: u32,
                draws: u32,
                elims: u32,
                deaths: u32,
                kd_games: u32,
            }

            let season_filter = if season_window.is_some() {
                " AND played_at >= $season_start AND played_at < $season_end"
            } else {
                ""
            };
            let kd_pair = kd_pair_plausible_sql();
            let crew_filter = CREW_VISIBLE_GLOBAL_SQL;
            let sql = format!(
                r#"
                    SELECT
                        member_id,
                        hero,
                        count() AS games,
                        math::sum(IF outcome = 'victory' THEN 1 ELSE 0 END) AS wins,
                        math::sum(IF outcome = 'defeat' THEN 1 ELSE 0 END) AS losses,
                        math::sum(IF outcome = 'draw' THEN 1 ELSE 0 END) AS draws,
                        math::sum(IF {kd_pair} THEN elims ELSE 0 END) AS elims,
                        math::sum(IF {kd_pair} THEN deaths ELSE 0 END) AS deaths,
                        math::sum(IF {kd_pair} THEN 1 ELSE 0 END) AS kd_games
                    FROM personal_match
                    WHERE outcome IN ['victory', 'defeat', 'draw']{season_filter}{crew_filter}
                    GROUP BY member_id, hero
                    "#
            );

            let mut q = bind_stat_caps(self.client.query(sql));
            q = q
                .bind(("members_with_accounts", members_with_accounts.clone()))
                .bind(("visible_account_ids", visible_account_ids.clone()))
                .bind(("members_main_visible", members_main_visible.clone()));
            if let Some((start, end)) = season_window {
                q = q
                    .bind(("season_start", SurrealDatetime::from(start)))
                    .bind(("season_end", SurrealDatetime::from(end)));
            }
            let mut result = q.await?;
            let rows: Vec<AggRow> = result.take(0)?;

            // One active-member map instead of get_member_safe N+1 (HS-DR P1).
            #[derive(Deserialize, SurrealValue)]
            struct ActiveName {
                id: Option<RecordId>,
                display_name: String,
            }
            let mut active_q = self
                .client
                .query("SELECT id, display_name FROM member WHERE is_active = true")
                .await?;
            let active_rows: Vec<ActiveName> = active_q.take(0)?;
            let active: HashMap<String, String> = active_rows
                .into_iter()
                .filter_map(|r| {
                    let id = r.id.map(|rid| crate::record_id_key_to_string(rid.key))?;
                    Some((id, r.display_name))
                })
                .collect();

            // Rows with no settings record stay public and are not in this map.
            #[derive(Deserialize, SurrealValue)]
            struct VisRow {
                member_id: String,
                stats_visibility: String,
            }
            let mut vis_q = self
                .client
                .query(
                    "SELECT member_id, stats_visibility FROM member_settings WHERE stats_visibility IN ['members', 'private']",
                )
                .await?;
            let vis_rows: Vec<VisRow> = vis_q.take(0)?;
            let restricted: HashMap<String, StatsVisibility> = vis_rows
                .into_iter()
                .filter_map(|row| {
                    let vis = match row.stats_visibility.as_str() {
                        "members" => StatsVisibility::Members,
                        "private" => StatsVisibility::Private,
                        _ => return None,
                    };
                    Some((row.member_id, vis))
                })
                .collect();

            let mut aggs = Vec::with_capacity(rows.len());
            for row in rows {
                if row.games == 0 {
                    continue;
                }
                // Normalize member_id in case the aggregate returns table-prefixed keys.
                let mid = row
                    .member_id
                    .strip_prefix("member:")
                    .unwrap_or(&row.member_id)
                    .to_string();
                let Some(display_name) = active.get(&mid).cloned() else {
                    continue;
                };
                if restricted
                    .get(&mid)
                    .is_some_and(|vis| !vis.on_leaderboard(crew))
                {
                    continue;
                }
                aggs.push((
                    row.hero,
                    LeaderboardHeroAgg {
                        member_id: mid,
                        display_name,
                        games: row.games,
                        wins: row.wins,
                        losses: row.losses,
                        draws: row.draws,
                        elims: row.elims,
                        deaths: row.deaths,
                        kd_games: row.kd_games,
                    },
                ));
            }
            Ok(LeaderboardSnapshot::from_rows(aggs))
        })
        .await
    }

    /// Page-scoped per-hero aggregates for a known set of member ids (HS-DR P1).
    ///
    /// Single `GROUP BY` over `personal_match` filtered to `member_id IN $ids`
    /// and `hero = $hero` — no full-table leaderboard and no per-row member fetch.
    pub async fn hero_scoped_for_members(
        &self,
        member_ids: &[String],
        hero: &str,
    ) -> DbResult<Vec<MemberHeroScopedAgg>> {
        if member_ids.is_empty() {
            return Ok(Vec::new());
        }
        let (members_with_accounts, visible_account_ids, members_main_visible) =
            self.crew_visible_board_binds().await?;
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct AggRow {
                member_id: String,
                games: u32,
                wins: u32,
                losses: u32,
                draws: u32,
            }

            let sql = format!(
                r#"
                    SELECT
                        member_id,
                        count() AS games,
                        math::sum(IF outcome = 'victory' THEN 1 ELSE 0 END) AS wins,
                        math::sum(IF outcome = 'defeat' THEN 1 ELSE 0 END) AS losses,
                        math::sum(IF outcome = 'draw' THEN 1 ELSE 0 END) AS draws
                    FROM personal_match
                    WHERE member_id IN $ids
                      AND hero = $hero
                      AND outcome IN ['victory', 'defeat', 'draw']
                      {CREW_VISIBLE_GLOBAL_SQL}
                    GROUP BY member_id
                    "#
            );
            let mut result = self
                .client
                .query(sql)
                .bind(("ids", member_ids.to_vec()))
                .bind(("hero", hero.to_owned()))
                .bind(("members_with_accounts", members_with_accounts.clone()))
                .bind(("visible_account_ids", visible_account_ids.clone()))
                .bind(("members_main_visible", members_main_visible.clone()))
                .await?;
            let rows: Vec<AggRow> = result.take(0)?;
            Ok(rows
                .into_iter()
                .filter(|r| r.games > 0)
                .map(|r| {
                    let mid = r
                        .member_id
                        .strip_prefix("member:")
                        .unwrap_or(&r.member_id)
                        .to_string();
                    MemberHeroScopedAgg {
                        member_id: mid,
                        games: r.games,
                        wins: r.wins,
                        losses: r.losses,
                        draws: r.draws,
                        winrate: r.wins as f32 / r.games as f32,
                    }
                })
                .collect())
        })
        .await
    }

    pub async fn get_map_stats(&self, member_id: &str) -> DbResult<Vec<MapStats>> {
        self.get_map_stats_in(member_id, None, StatsQueueScope::All)
            .await
    }

    /// Per-map aggregates, optionally restricted to a season window.
    ///
    /// Maps have no stat averages. Every row counts toward matches and
    /// win/loss/draw, including a row whose elims or deaths are past the
    /// upload ceiling or marked in `suspect_fields`.
    pub async fn get_map_stats_in(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
    ) -> DbResult<Vec<MapStats>> {
        self.get_map_stats_scoped(member_id, season, scope, &StatsAccountScope::All)
            .await
    }

    pub async fn get_map_stats_scoped(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
        accounts: &StatsAccountScope,
    ) -> DbResult<Vec<MapStats>> {
        with_timeout(async {
            #[derive(Deserialize, SurrealValue)]
            struct MapRow {
                map_name: String,
                matches: u32,
                wins: u32,
            }
            #[derive(Deserialize, SurrealValue)]
            struct Cnt {
                count: u32,
            }

            let mut q = self
                .client
                .query(format!(
                    r#"
                    SELECT
                        map_name,
                        count() AS matches,
                        math::sum(IF outcome = 'victory' THEN 1 ELSE 0 END) AS wins
                    FROM personal_match
                    WHERE member_id = $mid{}{}{}
                    GROUP BY map_name
                    ORDER BY matches DESC
                "#,
                    season_filter(season),
                    queue_scope_sql(scope),
                    account_scope_sql(accounts)
                ))
                .bind(("mid", member_id.to_string()));
            q = bind_season(q, season);
            q = bind_queue_scope(q, scope);
            q = bind_account_scope(q, accounts);
            let mut result = q.await?;
            let rows: Vec<MapRow> = result.take(0)?;

            let mut map_stats = Vec::with_capacity(rows.len());
            for row in rows {
                let mut lq = self
                    .client
                    .query(format!(
                        "SELECT count() FROM personal_match WHERE member_id = $mid AND map_name = $map AND outcome = 'defeat'{}{}{} GROUP ALL",
                        season_filter(season),
                        queue_scope_sql(scope),
                        account_scope_sql(accounts)
                    ))
                    .bind(("mid", member_id.to_string()))
                    .bind(("map", row.map_name.clone()));
                lq = bind_season(lq, season);
                lq = bind_account_scope(lq, accounts);
                lq = bind_queue_scope(lq, scope);
                let mut losses_result = lq.await?;
                let losses_vec: Vec<Cnt> = losses_result.take(0)?;
                let losses = losses_vec.first().map(|c| c.count).unwrap_or(0);
                let draws = row.matches.saturating_sub(row.wins).saturating_sub(losses);

                map_stats.push(MapStats {
                    map_name: row.map_name,
                    matches: row.matches,
                    wins: row.wins,
                    losses,
                    draws,
                });
            }

            Ok(map_stats)
        })
        .await
    }
}

/// Rows per SurrealDB response while the session-index migration still has
/// work to do. A single `SELECT * FROM personal_match` resets the WebSocket
/// once the table is about 60k rows (SurrealDB 3.0.5; 58k still fit). 2000
/// narrow rows stay well under that frame, and steady-state boot does not
/// read the table at all.
const PERSONAL_MATCH_MIGRATION_BATCH: u32 = 2_000;

const PERSONAL_MATCH_MIGRATION_COLS: &str =
    "id, member_id, session_id, hero, map_name, game_mode, \
     role, outcome, elims, deaths, assists, damage, healing, mitigation, edited, recognizer, name_recognizer, suspect_fields, bans_picks, rank, played_at, \
     uploaded_at";

#[cfg(test)]
thread_local! {
    static DATA_PASS_SELECTS: Cell<u64> = const { Cell::new(0) };
    static MIGRATION_BATCH_OVERRIDE: Cell<Option<u32>> = const { Cell::new(None) };
}

fn note_data_pass_select() {
    #[cfg(test)]
    DATA_PASS_SELECTS.with(|n| n.set(n.get().saturating_add(1)));
}

fn migration_batch_size() -> u32 {
    #[cfg(test)]
    {
        if let Some(n) = MIGRATION_BATCH_OVERRIDE.with(|c| c.get()) {
            return n.max(1);
        }
    }
    PERSONAL_MATCH_MIGRATION_BATCH
}

#[cfg(test)]
struct MigrationBatchGuard;

#[cfg(test)]
impl Drop for MigrationBatchGuard {
    fn drop(&mut self) {
        MIGRATION_BATCH_OVERRIDE.with(|c| c.set(None));
    }
}

#[cfg(test)]
#[must_use]
fn set_migration_batch_size(n: u32) -> MigrationBatchGuard {
    MIGRATION_BATCH_OVERRIDE.with(|c| c.set(Some(n)));
    MigrationBatchGuard
}

#[cfg(test)]
fn reset_data_pass_selects() {
    DATA_PASS_SELECTS.with(|n| n.set(0));
}

#[cfg(test)]
fn data_pass_selects() -> u64 {
    DATA_PASS_SELECTS.with(|n| n.get())
}

/// Keeper rule for one `(member_id, session_id)` group.
///
/// Newest `uploaded_at` wins. An equal timestamp keeps the lexicographically
/// greatest record-id key (`"id-z"` beats `"id-a"`).
fn prefer_personal_match_keeper(
    uploaded_at: DateTime<Utc>,
    record_key: &str,
    best_uploaded_at: DateTime<Utc>,
    best_record_key: &str,
) -> bool {
    uploaded_at > best_uploaded_at
        || (uploaded_at == best_uploaded_at && record_key > best_record_key)
}

pub(crate) fn sql_token(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
}

/// Column names after `FIELDS` / `COLUMNS`, stopping at `UNIQUE`.
/// The index name `pm_session_idx` contains the letters of `session_id`, so
/// a substring search is not a column check.
pub(crate) fn define_column_names(define: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_columns = false;
    for word in define.split_whitespace() {
        let token = sql_token(word);
        if token.is_empty() {
            continue;
        }
        if !in_columns {
            if token.eq_ignore_ascii_case("fields") || token.eq_ignore_ascii_case("columns") {
                in_columns = true;
            }
            continue;
        }
        if token.eq_ignore_ascii_case("unique") {
            break;
        }
        names.push(token.to_ascii_lowercase());
    }
    names
}

fn columns_are_member_and_session(names: &[String]) -> bool {
    names.iter().any(|name| name == "member_id") && names.iter().any(|name| name == "session_id")
}

fn pm_session_define_is_unique(define: &str) -> bool {
    let has_unique = define
        .split_whitespace()
        .any(|word| sql_token(word).eq_ignore_ascii_case("UNIQUE"));
    has_unique && columns_are_member_and_session(&define_column_names(define))
}

fn info_pm_session_index_is_unique(info: &serde_json::Value) -> bool {
    let Some(indexes) = info.get("indexes").or_else(|| info.get("indices")) else {
        return false;
    };
    let Some(defn) = indexes.get("pm_session_idx") else {
        return false;
    };
    match defn {
        serde_json::Value::String(define) => pm_session_define_is_unique(define),
        serde_json::Value::Object(map) => {
            let columns_ok = map.values().any(|value| {
                value
                    .as_str()
                    .is_some_and(|text| columns_are_member_and_session(&define_column_names(text)))
                    || value.as_array().is_some_and(|cols| {
                        let names = cols
                            .iter()
                            .filter_map(|col| col.as_str().map(|name| name.to_ascii_lowercase()))
                            .collect::<Vec<_>>();
                        columns_are_member_and_session(&names)
                    })
            });
            let unique_flag = matches!(map.get("unique"), Some(serde_json::Value::Bool(true)));
            let unique_text = map
                .values()
                .any(|value| value.as_str().is_some_and(pm_session_define_is_unique));
            (unique_flag && columns_ok) || unique_text
        }
        _ => false,
    }
}

async fn pm_session_index_is_unique(client: &Surreal<Any>) -> DbResult<bool> {
    let mut res = client
        .query("INFO FOR TABLE personal_match")
        .await?
        .check()?;
    let info: Option<serde_json::Value> = res.take(0)?;
    Ok(info.as_ref().is_some_and(info_pm_session_index_is_unique))
}

#[derive(Debug, Deserialize, SurrealValue)]
struct DupSessionGroup {
    member_id: String,
    session_id: String,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct BlankSessionRow {
    id: RecordId,
    member_id: String,
    hero: String,
    map_name: String,
    played_at: SurrealDatetime,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct GroupCount {
    n: u64,
}

/// Make `(member_id, session_id)` unique without collapsing distinct
/// pre-session games.
///
/// Steady state (Contabo and any database that already finished this
/// migration): `INFO FOR TABLE personal_match` shows `pm_session_idx` as a
/// UNIQUE index on `(member_id, session_id)`. This returns without reading
/// `personal_match`. Boot stays O(1) in table size.
///
/// First boot, or a database whose index is still the non-unique placeholder
/// (or missing): page through the table. Never `SELECT *` the whole table —
/// that single WebSocket frame panics startup around 60k rows.
///
/// Which row survives:
/// 1. An empty session id (`''` or NONE) is rewritten to
///    [`legacy_session_id`] (member, hero, map, `played_at`) before grouping.
///    Distinct pre-session games therefore do not share `''`, and a later
///    content-identical upload matches the rewritten row.
/// 2. Each `(member_id, session_id)` group keeps the newest `uploaded_at`.
/// 3. Timestamp ties keep the lexicographically greatest record-id key.
/// 4. That keeper is moved to [`personal_match_record_key`] when its id is
///    not already that key, so the next UPSERT updates it instead of
///    inserting a second row the unique index would reject. Losers are
///    deleted first, including a loser that already sits on the deterministic
///    id (a partial earlier run).
/// 5. `REMOVE INDEX IF EXISTS pm_session_idx` then `DEFINE INDEX ... UNIQUE`.
///    `DEFINE INDEX IF NOT EXISTS` cannot turn the non-unique placeholder
///    into a unique index, so the remove is required.
///
/// Operator pre-check (read-only), non-empty session ids only:
///
/// ```surql
/// SELECT count() AS duplicate_groups FROM (
///     SELECT member_id, session_id, count() AS n
///     FROM personal_match
///     WHERE session_id != ''
///     GROUP BY member_id, session_id
/// ) WHERE n > 1 GROUP ALL;
/// ```
pub(crate) async fn migrate_personal_match_session_index(client: &Surreal<Any>) -> DbResult<()> {
    if pm_session_index_is_unique(client).await? {
        tracing::info!("pm_session_idx already UNIQUE; skipping personal_match data pass");
        return Ok(());
    }

    let blank_session_ids = rewrite_blank_session_ids(client).await?;
    let (deleted, rekeyed_dups) = collapse_duplicate_sessions(client).await?;
    let rekeyed_rest = rekey_personal_matches(client).await?;

    client
        .query(
            r#"
            REMOVE INDEX IF EXISTS pm_session_idx ON personal_match;
            DEFINE INDEX pm_session_idx ON personal_match COLUMNS member_id, session_id UNIQUE;
            "#,
        )
        .await?
        .check()?;

    tracing::info!(
        deleted,
        rekeyed = rekeyed_dups + rekeyed_rest,
        blank_session_ids,
        "personal_match session index is UNIQUE on (member_id, session_id)"
    );
    Ok(())
}

async fn rewrite_blank_session_ids(client: &Surreal<Any>) -> DbResult<u64> {
    let mut rewritten = 0u64;
    let mut previous_first: Option<String> = None;
    loop {
        note_data_pass_select();
        let mut res = client
            .query(
                "SELECT id, member_id, hero, map_name, played_at FROM personal_match \
                 WHERE session_id = '' OR session_id IS NONE \
                 ORDER BY id LIMIT $lim",
            )
            .bind(("lim", migration_batch_size()))
            .await?
            .check()?;
        let rows: Vec<BlankSessionRow> = res.take(0)?;
        if rows.is_empty() {
            break;
        }
        let first_key = record_key_of(&rows[0].id);
        if previous_first.as_deref() == Some(first_key.as_str()) {
            return Err(DbError::Conflict(
                "blank personal_match session_id rewrite made no progress".into(),
            ));
        }
        previous_first = Some(first_key);
        for row in rows {
            let played: DateTime<Utc> = row.played_at.into();
            let sid = legacy_session_id(&row.member_id, &row.hero, &row.map_name, &played);
            client
                .query("UPDATE $rid SET session_id = $sid")
                .bind(("rid", row.id))
                .bind(("sid", sid))
                .await?
                .check()?;
            rewritten += 1;
        }
    }
    Ok(rewritten)
}

async fn collapse_duplicate_sessions(client: &Surreal<Any>) -> DbResult<(u64, u64)> {
    let mut deleted = 0u64;
    let mut rekeyed = 0u64;
    let mut previous_first: Option<(String, String)> = None;
    loop {
        note_data_pass_select();
        let mut res = client
            .query(
                "SELECT member_id, session_id FROM ( \
                     SELECT member_id, session_id, count() AS n \
                     FROM personal_match \
                     WHERE session_id != '' \
                     GROUP BY member_id, session_id \
                 ) WHERE n > 1 \
                 LIMIT $lim",
            )
            .bind(("lim", migration_batch_size()))
            .await?
            .check()?;
        let groups: Vec<DupSessionGroup> = res.take(0)?;
        if groups.is_empty() {
            break;
        }
        let first = (groups[0].member_id.clone(), groups[0].session_id.clone());
        if previous_first.as_ref() == Some(&first) {
            return Err(DbError::Conflict(
                "personal_match duplicate collapse made no progress".into(),
            ));
        }
        previous_first = Some(first);
        for group in groups {
            let (group_deleted, group_rekeyed) =
                collapse_one_session_group(client, &group.member_id, &group.session_id).await?;
            deleted += group_deleted;
            rekeyed += group_rekeyed;
        }
    }
    Ok((deleted, rekeyed))
}

async fn collapse_one_session_group(
    client: &Surreal<Any>,
    member_id: &str,
    session_id: &str,
) -> DbResult<(u64, u64)> {
    let batch = migration_batch_size();
    let mut start = 0u32;
    let mut best: Option<DbPersonalMatch> = None;
    let mut best_uploaded_at: Option<DateTime<Utc>> = None;
    let mut best_record_key = String::new();

    loop {
        note_data_pass_select();
        let sql = format!(
            "SELECT {PERSONAL_MATCH_MIGRATION_COLS} FROM personal_match \
             WHERE member_id = $mid AND session_id = $sid \
             ORDER BY id LIMIT $lim START $off"
        );
        let mut res = client
            .query(sql)
            .bind(("mid", member_id.to_string()))
            .bind(("sid", session_id.to_string()))
            .bind(("lim", batch))
            .bind(("off", start))
            .await?
            .check()?;
        let rows: Vec<DbPersonalMatch> = res.take(0)?;
        if rows.is_empty() {
            break;
        }
        let page_len = rows.len() as u32;
        for row in rows {
            let uploaded_at: DateTime<Utc> = row.uploaded_at.into();
            let record_key = row.id.as_ref().map(record_key_of).unwrap_or_default();
            let better = match best_uploaded_at {
                None => true,
                Some(current) => prefer_personal_match_keeper(
                    uploaded_at,
                    &record_key,
                    current,
                    &best_record_key,
                ),
            };
            if better {
                best_uploaded_at = Some(uploaded_at);
                best_record_key = record_key;
                best = Some(row);
            }
        }
        if page_len < batch {
            break;
        }
        start = start.saturating_add(batch);
    }

    let winner = best.ok_or_else(|| {
        DbError::Conflict(format!(
            "duplicate personal_match group ({member_id}, {session_id}) disappeared"
        ))
    })?;
    let winner_id = winner.id.clone().ok_or_else(|| {
        DbError::Conflict(format!(
            "duplicate personal_match group ({member_id}, {session_id}) keeper has no id"
        ))
    })?;

    let mut counted = client
        .query(
            "SELECT count() AS n FROM personal_match \
             WHERE member_id = $mid AND session_id = $sid GROUP ALL",
        )
        .bind(("mid", member_id.to_string()))
        .bind(("sid", session_id.to_string()))
        .await?
        .check()?;
    let counts: Vec<GroupCount> = counted.take(0)?;
    let deleted = counts.first().map(|c| c.n).unwrap_or(0).saturating_sub(1);

    // RETURN NONE: a plain DELETE ships every removed row back on the
    // WebSocket, which is the failure this migration is fixing.
    client
        .query(
            "DELETE personal_match WHERE member_id = $mid AND session_id = $sid \
             AND id != $keep RETURN NONE",
        )
        .bind(("mid", member_id.to_string()))
        .bind(("sid", session_id.to_string()))
        .bind(("keep", winner_id.clone()))
        .await?
        .check()?;

    let desired_key = personal_match_record_key(member_id, session_id);
    let mut rekeyed = 0u64;
    if best_record_key != desired_key {
        let desired = personal_match_rid(member_id, session_id);
        // Losers, including one that already held `desired`, were deleted above.
        relocate_personal_match(client, desired, &winner, session_id).await?;
        delete_personal_match_record(client, winner_id).await?;
        rekeyed = 1;
    } else if winner.session_id != session_id {
        let desired = personal_match_rid(member_id, session_id);
        client
            .query("UPDATE $rid SET session_id = $sid")
            .bind(("rid", desired))
            .bind(("sid", session_id.to_string()))
            .await?
            .check()?;
    }
    Ok((deleted, rekeyed))
}

async fn rekey_personal_matches(client: &Surreal<Any>) -> DbResult<u64> {
    let batch = migration_batch_size();
    let mut rekeyed = 0u64;
    let mut cursor: Option<RecordId> = None;
    let first_page = format!(
        "SELECT {PERSONAL_MATCH_MIGRATION_COLS} FROM personal_match ORDER BY id LIMIT $lim"
    );
    let later_page = format!(
        "SELECT {PERSONAL_MATCH_MIGRATION_COLS} FROM personal_match \
         WHERE id > $cursor ORDER BY id LIMIT $lim"
    );

    loop {
        note_data_pass_select();
        let mut res = if let Some(cursor_id) = cursor.clone() {
            client
                .query(later_page.as_str())
                .bind(("lim", batch))
                .bind(("cursor", cursor_id))
                .await?
                .check()?
        } else {
            client
                .query(first_page.as_str())
                .bind(("lim", batch))
                .await?
                .check()?
        };
        let rows: Vec<DbPersonalMatch> = res.take(0)?;
        if rows.is_empty() {
            break;
        }
        let page_len = rows.len() as u32;
        let last_id = rows.last().and_then(|row| row.id.clone());
        let last_key = last_id.as_ref().map(record_key_of).unwrap_or_default();
        if cursor
            .as_ref()
            .is_some_and(|id| record_key_of(id) == last_key)
        {
            return Err(DbError::Conflict(
                "personal_match rekey scan made no progress".into(),
            ));
        }

        for row in rows {
            let record_key = row.id.as_ref().map(record_key_of).unwrap_or_default();
            let session_id = if row.session_id.is_empty() {
                let played: DateTime<Utc> = row.played_at.into();
                legacy_session_id(&row.member_id, &row.hero, &row.map_name, &played)
            } else {
                row.session_id.clone()
            };
            let desired_key = personal_match_record_key(&row.member_id, &session_id);
            if record_key == desired_key {
                if row.session_id != session_id {
                    let desired = personal_match_rid(&row.member_id, &session_id);
                    client
                        .query("UPDATE $rid SET session_id = $sid")
                        .bind(("rid", desired))
                        .bind(("sid", session_id))
                        .await?
                        .check()?;
                }
                continue;
            }
            let desired = personal_match_rid(&row.member_id, &session_id);
            relocate_personal_match(client, desired, &row, &session_id).await?;
            if let Some(id) = row.id.clone() {
                delete_personal_match_record(client, id).await?;
            }
            rekeyed += 1;
        }

        cursor = last_id;
        if page_len < batch {
            break;
        }
    }
    Ok(rekeyed)
}

async fn delete_personal_match_record(client: &Surreal<Any>, rid: RecordId) -> DbResult<()> {
    client
        .query("DELETE $rid")
        .bind(("rid", rid))
        .await?
        .check()?;
    Ok(())
}

async fn relocate_personal_match(
    client: &Surreal<Any>,
    rid: RecordId,
    row: &DbPersonalMatch,
    session_id: &str,
) -> DbResult<()> {
    client
        .query(
            r#"UPSERT $rid SET
                member_id = $mid, session_id = $sid,
                hero = $hero, map_name = $map, game_mode = $mode,
                role = $role, outcome = $outcome,
                elims = $elims, deaths = $deaths, assists = $assists,
                damage = $damage, healing = $healing, mitigation = $mit,
                edited = $edited, recognizer = $recognizer, name_recognizer = $name_recognizer,
                suspect_fields = $suspect_fields, bans_picks = $bans_picks, rank = $rank,
                played_at = $played, uploaded_at = $uploaded"#,
        )
        .bind(("rid", rid))
        .bind(("mid", row.member_id.clone()))
        .bind(("sid", session_id.to_string()))
        .bind(("hero", row.hero.clone()))
        .bind(("map", row.map_name.clone()))
        .bind(("mode", row.game_mode.clone()))
        .bind(("role", row.role.clone()))
        .bind(("outcome", row.outcome.clone()))
        .bind(("elims", row.elims))
        .bind(("deaths", row.deaths))
        .bind(("assists", row.assists))
        .bind(("damage", row.damage))
        .bind(("healing", row.healing))
        .bind(("mit", row.mitigation))
        .bind(("edited", row.edited))
        .bind((
            "recognizer",
            scuffed_types::effective_recognizer(row.recognizer.as_deref().unwrap_or(""))
                .to_string(),
        ))
        .bind((
            "name_recognizer",
            stored_name_recognizer(row.name_recognizer.clone()),
        ))
        .bind((
            "suspect_fields",
            row.suspect_fields.clone().unwrap_or_default(),
        ))
        .bind(("bans_picks", row.bans_picks.clone()))
        .bind(("rank", row.rank.clone()))
        .bind(("played", row.played_at))
        .bind(("uploaded", row.uploaded_at))
        .await?
        .check()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{legacy_session_id, personal_match_record_key, LegacyIdReuse, StatsQueueScope};
    use crate::migrations::run_migrations;
    use crate::Database;
    use chrono::{TimeZone, Utc};

    async fn test_db() -> Database {
        let db = Database::connect_memory().await.unwrap();
        run_migrations(&db.client).await.unwrap();
        db
    }

    fn entry(session_id: &str, outcome: &str, elims: u32) -> crate::types::PersonalMatch {
        crate::types::PersonalMatch {
            id: String::new(),
            member_id: "m1".into(),
            session_id: session_id.into(),
            hero: "Ana".into(),
            map_name: "Oasis".into(),
            game_mode: "control".into(),
            role: "Support".into(),
            outcome: outcome.into(),
            elims,
            deaths: 2,
            assists: 8,
            damage: 3000,
            healing: 9000,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank: None,
            account_id: None,
            account: None,
        }
    }

    #[tokio::test]
    async fn snapshots_of_one_session_collapse_to_one_row() {
        let db = test_db().await;
        // Three capture snapshots of the same game, uploaded over two batches
        // (simulates mid-game sync + retry after the game).
        db.upsert_personal_matches("m1", &[entry("s1", "victory", 10)])
            .await
            .unwrap();
        db.upsert_personal_matches(
            "m1",
            &[entry("s1", "victory", 15), entry("s1", "victory", 22)],
        )
        .await
        .unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1, "one game must be one server row");
        assert_eq!(rows[0].elims, 22, "last snapshot wins");
        assert_eq!(
            rows[0].id,
            personal_match_record_key("m1", "s1"),
            "row is stored at the deterministic record id"
        );
        let stats = db.get_personal_stats("m1").await.unwrap();
        assert_eq!((stats.total_matches, stats.wins), (1, 1));
    }

    #[tokio::test]
    async fn corrections_update_in_place() {
        let db = test_db().await;
        db.upsert_personal_matches("m1", &[entry("s1", "victory", 10)])
            .await
            .unwrap();
        // Outcome + map corrected after the fact (manual edit / accolade read).
        let mut fixed = entry("s1", "defeat", 10);
        fixed.map_name = "Circuit Royal".into();
        db.upsert_personal_matches("m1", &[fixed]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1, "correction must not create a second row");
        assert_eq!(rows[0].outcome, "defeat");
        assert_eq!(rows[0].map_name, "Circuit Royal");
        let stats = db.get_personal_stats("m1").await.unwrap();
        assert_eq!((stats.wins, stats.losses), (0, 1));
    }

    #[tokio::test]
    async fn edited_flag_persists_and_corrected_values_count() {
        let db = test_db().await;
        // An OCR'd row, then a manual correction: the effective (corrected)
        // values are uploaded with edited=true and must survive the round-trip
        // and feed aggregates (leaderboard policy v1).
        let mut m = entry("s1", "victory", 12);
        m.edited = true;
        m.elims = 30; // effective value the daemon uploaded
        db.upsert_personal_matches("m1", &[m]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].edited, "edited flag must persist for the badge");
        assert_eq!(rows[0].elims, 30, "corrected value stored");

        // A plain upload defaults edited=false.
        db.upsert_personal_matches("m1", &[entry("s2", "defeat", 4)])
            .await
            .unwrap();
        let s2 = db.list_personal_matches("m1", 10, 0).await.unwrap();
        let s2 = s2.iter().find(|r| r.session_id == "s2").unwrap();
        assert!(!s2.edited);
        assert_eq!(s2.recognizer, scuffed_types::RECOGNIZER_OCR_V1);
    }

    /// A row inserted the way a pre-column server wrote it (no recognizer in
    /// the SET clause) reads back as ocr-v1. An explicit cv-v1 upload stores
    /// cv-v1. Leaderboard totals still count the row.
    #[tokio::test]
    async fn missing_recognizer_reads_as_ocr_v1_and_cv_v1_round_trips() {
        let db = test_db().await;
        db.client
            .query(
                r#"REMOVE FIELD IF EXISTS recognizer ON personal_match;
                   CREATE personal_match SET
                       member_id = 'm-legacy',
                       session_id = 'legacy-rec',
                       hero = 'Ana',
                       map_name = 'Oasis',
                       game_mode = 'control',
                       role = 'Support',
                       outcome = 'victory',
                       elims = 7,
                       deaths = 1,
                       assists = 1,
                       damage = 1,
                       healing = 1,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE recognizer ON personal_match TYPE string DEFAULT 'ocr-v1';"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();

        let legacy = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].recognizer, scuffed_types::RECOGNIZER_OCR_V1);
        assert_eq!(legacy[0].elims, 7);

        let mut uploaded = entry("s-cv", "victory", 9);
        uploaded.member_id = "m-legacy".into();
        uploaded.recognizer = "cv-v1".into();
        db.upsert_personal_matches("m-legacy", &[uploaded])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        let cv = rows.iter().find(|r| r.session_id == "s-cv").unwrap();
        assert_eq!(cv.recognizer, "cv-v1");
        let stats = db.get_personal_stats("m-legacy").await.unwrap();
        assert_eq!(stats.total_matches, 2);
        assert_eq!(stats.wins, 2);
    }

    /// A row written before `bans_picks` existed reads back as None, and a
    /// full object (null entries included) round trips through the
    /// SCHEMAFULL table.
    #[tokio::test]
    async fn bans_picks_legacy_none_and_full_object_round_trip() {
        let db = test_db().await;
        db.client
            .query(
                r#"REMOVE FIELD IF EXISTS bans_picks ON personal_match;
                   CREATE personal_match SET
                       member_id = 'm-bp',
                       session_id = 'legacy-bp',
                       hero = 'Ana',
                       map_name = 'Oasis',
                       game_mode = 'control',
                       role = 'Support',
                       outcome = 'victory',
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE bans_picks ON personal_match TYPE option<object> FLEXIBLE;"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();
        let legacy = db.list_personal_matches("m-bp", 10, 0).await.unwrap();
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].bans_picks, None);

        let full = scuffed_types::BansPicks {
            bans: vec![
                scuffed_types::HeroBan {
                    hero: Some("mauga".into()),
                    team: Some(scuffed_types::BanTeam::Own),
                },
                scuffed_types::HeroBan {
                    hero: None,
                    team: None,
                },
            ],
            lobby_ban: Some("ana".into()),
            picks: vec![
                Some("wrecking-ball".into()),
                None,
                Some("no_preference".into()),
            ],
            ban_vote: vec![
                Some("dva".into()),
                Some("no_preference".into()),
                None,
                Some("ana".into()),
            ],
            recognizer: Some("cv-v1".into()),
        };
        let mut uploaded = entry("s-bp", "victory", 9);
        uploaded.member_id = "m-bp".into();
        uploaded.bans_picks = Some(full.clone());
        db.upsert_personal_matches("m-bp", &[uploaded])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-bp", 10, 0).await.unwrap();
        let row = rows.iter().find(|r| r.session_id == "s-bp").unwrap();
        assert_eq!(row.bans_picks.as_ref(), Some(&full));

        let cleared = entry("s-bp", "victory", 4);
        db.upsert_personal_matches("m-bp", &[cleared])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-bp", 10, 0).await.unwrap();
        let row = rows.iter().find(|r| r.session_id == "s-bp").unwrap();
        assert_eq!(row.bans_picks, None);
        assert_eq!(row.elims, 4);
    }

    /// A row written before `rank` existed reads back as None. A full read
    /// round trips, a re-upload without it clears it, and the session-index
    /// migration keeps it when it moves a row to its deterministic key.
    #[tokio::test]
    async fn rank_legacy_none_round_trip_and_kept_by_rekey() {
        let db = test_db().await;
        drop_session_index(&db).await;
        db.client
            .query(
                r#"REMOVE FIELD IF EXISTS rank ON personal_match;
                   CREATE personal_match:legacy_rank SET
                       member_id = 'm-rk', session_id = 'legacy-rk',
                       hero = 'Ana', map_name = 'Oasis', game_mode = 'control',
                       role = 'Support', outcome = 'victory',
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE rank ON personal_match TYPE option<object> FLEXIBLE;
                   CREATE personal_match:moved_rank SET
                       member_id = 'm-rk', session_id = 'moved-rk',
                       hero = 'Ana', map_name = 'Oasis', game_mode = 'control',
                       role = 'Support', outcome = 'victory',
                       played_at = d'2026-07-02T20:00:00Z',
                       uploaded_at = d'2026-07-02T21:00:00Z',
                       rank = { division: { value: 3, confidence: 0.5 },
                                rank_recognizer: 'rank-v1' };"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();
        run_migrations(&db.client).await.unwrap();

        let rows = db.list_personal_matches("m-rk", 10, 0).await.unwrap();
        let legacy = rows.iter().find(|r| r.session_id == "legacy-rk").unwrap();
        assert_eq!(legacy.rank, None);
        let moved = rows.iter().find(|r| r.session_id == "moved-rk").unwrap();
        assert_eq!(moved.id, personal_match_record_key("m-rk", "moved-rk"));
        let kept = moved.rank.as_ref().expect("rank kept by rekey");
        assert_eq!(kept.division.value, Some(3));
        assert_eq!(kept.division.confidence, Some(0.5));
        assert_eq!(kept.rank_recognizer.as_deref(), Some("rank-v1"));

        let full = scuffed_types::MatchRank {
            role: scuffed_types::RankField {
                value: Some(scuffed_types::RankRole::Support),
                confidence: Some(0.9),
            },
            role_rank: scuffed_types::RankField {
                value: Some("Diamond".into()),
                confidence: Some(0.8),
            },
            change_tags: scuffed_types::RankField {
                value: Some(vec!["WIN".into(), "UPHILL BATTLE".into()]),
                confidence: Some(0.7),
            },
            hero_sr_change: scuffed_types::RankField {
                value: Some(-17),
                confidence: Some(1.0),
            },
            queue_title: scuffed_types::RankField {
                value: Some("COMPETITIVE: ROLE QUEUE".into()),
                confidence: Some(0.95),
            },
            rank_recognizer: Some("rank-v1".into()),
            ..Default::default()
        };
        let mut uploaded = entry("s-rk", "victory", 9);
        uploaded.member_id = "m-rk".into();
        uploaded.rank = Some(full.clone());
        db.upsert_personal_matches("m-rk", &[uploaded])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-rk", 10, 0).await.unwrap();
        let row = rows.iter().find(|r| r.session_id == "s-rk").unwrap();
        assert_eq!(row.rank.as_ref(), Some(&full));

        db.upsert_personal_matches("m-rk", &[entry("s-rk", "victory", 4)])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-rk", 10, 0).await.unwrap();
        let row = rows.iter().find(|r| r.session_id == "s-rk").unwrap();
        assert_eq!(row.rank, None);
        assert_eq!(row.elims, 4);
    }

    /// A row inserted before `name_recognizer` existed reads back as None.
    /// An explicit id round-trips. A later upload that omits it stores NONE.
    #[tokio::test]
    async fn missing_name_recognizer_reads_as_none_and_ids_round_trip() {
        let db = test_db().await;
        db.client
            .query(
                r#"REMOVE FIELD IF EXISTS name_recognizer ON personal_match;
                   CREATE personal_match SET
                       member_id = 'm-legacy',
                       session_id = 'legacy-name',
                       hero = 'Ana',
                       map_name = 'Oasis',
                       game_mode = 'control',
                       role = 'Support',
                       outcome = 'victory',
                       elims = 7,
                       deaths = 1,
                       assists = 1,
                       damage = 1,
                       healing = 1,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE name_recognizer ON personal_match TYPE option<string> DEFAULT NONE;"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();

        let legacy = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].name_recognizer, None);
        assert_eq!(legacy[0].recognizer, scuffed_types::RECOGNIZER_OCR_V1);

        let mut uploaded = entry("s-names", "victory", 9);
        uploaded.member_id = "m-legacy".into();
        uploaded.name_recognizer = Some("names-v1".into());
        db.upsert_personal_matches("m-legacy", &[uploaded])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        let named = rows.iter().find(|r| r.session_id == "s-names").unwrap();
        assert_eq!(named.name_recognizer.as_deref(), Some("names-v1"));

        let mut again = entry("s-names", "victory", 9);
        again.member_id = "m-legacy".into();
        again.name_recognizer = Some("ocr-v1".into());
        db.upsert_personal_matches("m-legacy", &[again])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        let named = rows.iter().find(|r| r.session_id == "s-names").unwrap();
        assert_eq!(named.name_recognizer.as_deref(), Some("ocr-v1"));

        let cleared = entry("s-names", "victory", 4);
        db.upsert_personal_matches("m-legacy", &[cleared])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        let named = rows.iter().find(|r| r.session_id == "s-names").unwrap();
        assert_eq!(named.name_recognizer, None);
        assert_eq!(named.elims, 4);
    }

    /// A row inserted before `suspect_fields` existed reads back as [].
    /// An explicit list round-trips in the order it was stored.
    #[tokio::test]
    async fn missing_suspect_fields_reads_as_empty_and_values_round_trip() {
        let db = test_db().await;
        db.client
            .query(
                r#"REMOVE FIELD IF EXISTS suspect_fields ON personal_match;
                   CREATE personal_match SET
                       member_id = 'm-legacy',
                       session_id = 'legacy-sus',
                       hero = 'Ana',
                       map_name = 'Oasis',
                       game_mode = 'control',
                       role = 'Support',
                       outcome = 'victory',
                       elims = 7,
                       deaths = 1,
                       assists = 1,
                       damage = 1,
                       healing = 1,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE suspect_fields ON personal_match TYPE array<string> DEFAULT [];"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();

        let legacy = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        assert_eq!(legacy.len(), 1);
        assert!(legacy[0].suspect_fields.is_empty());
        assert_eq!(legacy[0].recognizer, scuffed_types::RECOGNIZER_OCR_V1);

        let mut uploaded = entry("s-sus", "victory", 9);
        uploaded.member_id = "m-legacy".into();
        uploaded.suspect_fields = vec!["mit".into(), "map".into(), "hero".into()];
        db.upsert_personal_matches("m-legacy", &[uploaded])
            .await
            .unwrap();
        let rows = db.list_personal_matches("m-legacy", 10, 0).await.unwrap();
        let stored = rows.iter().find(|r| r.session_id == "s-sus").unwrap();
        assert_eq!(
            stored.suspect_fields,
            vec!["mit".to_string(), "map".to_string(), "hero".to_string()]
        );
        let stats = db.get_personal_stats("m-legacy").await.unwrap();
        assert_eq!(stats.total_matches, 2);
        assert_eq!(stats.wins, 2);
    }

    #[tokio::test]
    async fn distinct_sessions_stay_distinct() {
        let db = test_db().await;
        db.upsert_personal_matches(
            "m1",
            &[entry("s1", "victory", 10), entry("s2", "defeat", 5)],
        )
        .await
        .unwrap();
        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 2);
    }

    #[tokio::test]
    async fn tombstones_delete_only_that_members_session() {
        let db = test_db().await;
        db.upsert_personal_matches(
            "m1",
            &[entry("s1", "victory", 10), entry("s2", "defeat", 5)],
        )
        .await
        .unwrap();
        db.upsert_personal_matches("m2", &[entry("s1", "victory", 9)])
            .await
            .unwrap();

        let deleted = db
            .delete_personal_matches_by_sessions("m1", &["s1".to_string()])
            .await
            .unwrap();
        assert_eq!(deleted, 1);
        let m1_rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(m1_rows.len(), 1);
        assert_eq!(m1_rows[0].session_id, "s2");
        // Another member's identically-named session is untouched.
        assert_eq!(
            db.list_personal_matches("m2", 10, 0).await.unwrap().len(),
            1
        );
        // Empty tombstone list is a no-op.
        assert_eq!(
            db.delete_personal_matches_by_sessions("m1", &[])
                .await
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn legacy_entries_dedup_by_content() {
        let db = test_db().await;
        // Pre-session daemon retries the same row → still one row.
        db.upsert_personal_matches("m1", &[entry("", "victory", 10)])
            .await
            .unwrap();
        db.upsert_personal_matches("m1", &[entry("", "victory", 10)])
            .await
            .unwrap();
        // A different game (different played_at) is a new row.
        let mut other = entry("", "defeat", 3);
        other.played_at = Utc.with_ymd_and_hms(2026, 7, 2, 21, 0, 0).unwrap();
        db.upsert_personal_matches("m1", &[other]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 2, "legacy dedup by content, not by batch");
        assert!(
            rows.iter().all(|r| r.session_id.starts_with("legacy-")),
            "empty client session ids are stored as legacy-* ids"
        );
        assert_ne!(rows[0].session_id, rows[1].session_id);
        for r in &rows {
            assert_eq!(r.id, personal_match_record_key(&r.member_id, &r.session_id));
        }
    }

    /// alpha.3 item 22: editing an old (no session id) game's hero updates
    /// the stored row instead of adding a second one.
    #[tokio::test]
    async fn legacy_hero_edit_updates_same_row() {
        let db = test_db().await;
        db.upsert_personal_matches("m1", &[entry("", "victory", 10)])
            .await
            .unwrap();
        let before = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(before.len(), 1);

        let mut edited = entry("", "victory", 10);
        edited.hero = "Kiriko".into();
        edited.edited = true;
        db.upsert_personal_matches("m1", &[edited]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1, "hero edit must not add a row");
        assert_eq!(rows[0].hero, "Kiriko");
        assert!(rows[0].edited);
        assert_eq!(rows[0].id, before[0].id);
        assert_eq!(rows[0].session_id, before[0].session_id);
    }

    /// Blocker 1 gate: with reuse off (trackers older than 0.6.0-alpha.3),
    /// a hero edit keeps the pre-alpha.3 behaviour. The original row stays
    /// untouched and the edit is a second row.
    #[tokio::test]
    async fn legacy_edit_with_reuse_off_adds_row_and_keeps_original() {
        let db = test_db().await;
        db.upsert_personal_matches_with("m1", &[entry("", "victory", 10)], LegacyIdReuse::Off)
            .await
            .unwrap();
        let before = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(before.len(), 1);

        let mut edited = entry("", "victory", 10);
        edited.hero = "Kiriko".into();
        edited.edited = true;
        db.upsert_personal_matches_with("m1", &[edited], LegacyIdReuse::Off)
            .await
            .unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 2, "old tracker edit adds a row");
        let original = rows
            .iter()
            .find(|r| r.id == before[0].id)
            .expect("original kept");
        assert_eq!(original.hero, before[0].hero);
        assert!(!original.edited, "original row is not overwritten");
        assert!(rows.iter().any(|r| r.hero == "Kiriko" && r.edited));

        // A plain retry with reuse off still dedupes by content.
        db.upsert_personal_matches_with("m1", &[entry("", "victory", 10)], LegacyIdReuse::Off)
            .await
            .unwrap();
        assert_eq!(
            db.list_personal_matches("m1", 10, 0).await.unwrap().len(),
            2
        );
    }

    #[tokio::test]
    async fn legacy_map_edit_updates_same_row() {
        let db = test_db().await;
        db.upsert_personal_matches("m1", &[entry("", "victory", 10)])
            .await
            .unwrap();
        let before = db.list_personal_matches("m1", 10, 0).await.unwrap();

        let mut edited = entry("", "victory", 10);
        edited.map_name = "Ilios".into();
        db.upsert_personal_matches("m1", &[edited]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1, "map edit must not add a row");
        assert_eq!(rows[0].map_name, "Ilios");
        assert_eq!(rows[0].id, before[0].id);
    }

    #[tokio::test]
    async fn legacy_different_played_at_stays_separate() {
        let db = test_db().await;
        db.upsert_personal_matches("m1", &[entry("", "victory", 10)])
            .await
            .unwrap();
        let mut other = entry("", "victory", 10);
        other.hero = "Kiriko".into();
        other.played_at = Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 1).unwrap();
        db.upsert_personal_matches("m1", &[other]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].session_id, rows[1].session_id);
    }

    #[tokio::test]
    async fn legacy_lookup_ignores_real_session_rows() {
        let db = test_db().await;
        db.upsert_personal_matches("m1", &[entry("s-real", "victory", 10)])
            .await
            .unwrap();
        let mut legacy = entry("", "defeat", 3);
        legacy.hero = "Kiriko".into();
        db.upsert_personal_matches("m1", &[legacy]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 2);
        let real = rows.iter().find(|r| r.session_id == "s-real").unwrap();
        assert_eq!(real.hero, "Ana");
        assert_eq!(real.outcome, "victory");
        assert_eq!(real.elims, 10);
        let other = rows.iter().find(|r| r.session_id != "s-real").unwrap();
        assert!(other.session_id.starts_with("legacy-"));
        assert_eq!(other.hero, "Kiriko");
    }

    #[tokio::test]
    async fn legacy_lookup_is_scoped_per_member() {
        let db = test_db().await;
        db.upsert_personal_matches("m1", &[entry("", "victory", 10)])
            .await
            .unwrap();
        let mut m2 = entry("", "defeat", 4);
        m2.member_id = "m2".into();
        m2.hero = "Kiriko".into();
        db.upsert_personal_matches("m2", &[m2]).await.unwrap();

        let m1_rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(m1_rows.len(), 1);
        assert_eq!(m1_rows[0].hero, "Ana");
        assert_eq!(m1_rows[0].outcome, "victory");
        let m2_rows = db.list_personal_matches("m2", 10, 0).await.unwrap();
        assert_eq!(m2_rows.len(), 1);
        assert_eq!(m2_rows[0].hero, "Kiriko");
        assert_ne!(m1_rows[0].session_id, m2_rows[0].session_id);
    }

    /// Two `legacy-*` rows for one m1 game at the same `played_at`, as the
    /// old behaviour left them: `older` (Ana) and the newer `newer` (Kiriko).
    async fn seed_legacy_duplicates(db: &Database) -> (String, String) {
        let played = entry("", "victory", 10).played_at;
        let older = legacy_session_id("m1", "Ana", "Oasis", &played);
        let newer = legacy_session_id("m1", "Kiriko", "Oasis", &played);
        for (sid, hero, uploaded) in [
            (&older, "Ana", "2026-07-01T21:00:00Z"),
            (&newer, "Kiriko", "2026-07-02T21:00:00Z"),
        ] {
            db.client
                .query(
                    r#"CREATE personal_match SET
                       member_id = 'm1', session_id = $sid, hero = $hero,
                       map_name = 'Oasis', game_mode = 'control', role = 'Support',
                       outcome = 'victory', elims = 10, deaths = 2, assists = 8,
                       damage = 3000, healing = 9000, mitigation = 0, edited = false,
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = <datetime>$uploaded"#,
                )
                .bind(("sid", sid.clone()))
                .bind(("hero", hero.to_string()))
                .bind(("uploaded", uploaded.to_string()))
                .await
                .unwrap()
                .check()
                .unwrap();
        }
        assert_eq!(
            db.list_personal_matches("m1", 10, 0).await.unwrap().len(),
            2
        );

        (older, newer)
    }

    /// Duplicates left by the old behaviour: the newest is reused and the
    /// edit does not create a third row.
    #[tokio::test]
    async fn legacy_existing_duplicates_reuse_newest() {
        let db = test_db().await;
        let (older, newer) = seed_legacy_duplicates(&db).await;
        let mut edited = entry("", "defeat", 12);
        edited.hero = "Lucio".into();
        db.upsert_personal_matches("m1", &[edited]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 2, "no third row");
        let updated = rows.iter().find(|r| r.session_id == newer).unwrap();
        assert_eq!(updated.hero, "Lucio");
        assert_eq!(updated.outcome, "defeat");
        let untouched = rows.iter().find(|r| r.session_id == older).unwrap();
        assert_eq!(untouched.hero, "Ana");
        assert_eq!(untouched.outcome, "victory");
    }

    /// With duplicates stored, a plain retry of the older game's content
    /// updates its own row (exact legacy id first), not the newest one.
    #[tokio::test]
    async fn legacy_retry_prefers_exact_content_match_over_newest() {
        let db = test_db().await;
        let (older, newer) = seed_legacy_duplicates(&db).await;

        db.upsert_personal_matches("m1", &[entry("", "defeat", 11)])
            .await
            .unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 2, "no third row");
        let retried = rows.iter().find(|r| r.session_id == older).unwrap();
        assert_eq!(retried.hero, "Ana");
        assert_eq!(retried.outcome, "defeat");
        let other = rows.iter().find(|r| r.session_id == newer).unwrap();
        assert_eq!(other.hero, "Kiriko");
        assert_eq!(other.outcome, "victory");
    }

    /// Two empty-session entries with the same `played_at` in one request
    /// are one game (documented on `legacy_session_id`).
    #[tokio::test]
    async fn legacy_same_played_at_in_one_request_is_one_game() {
        let db = test_db().await;
        let first = entry("", "victory", 10);
        let mut second = entry("", "defeat", 3);
        second.hero = "Kiriko".into();
        let n = db
            .upsert_personal_matches("m1", &[first, second])
            .await
            .unwrap();
        assert_eq!(n, 2, "both entries are counted as upserted");
        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hero, "Kiriko", "the later entry wins");
    }

    /// A mass edit of N old games (each its own played_at) leaves N rows,
    /// each updated in place.
    #[tokio::test]
    async fn legacy_mass_edit_of_n_games_leaves_n_rows() {
        let db = test_db().await;
        let base = entry("", "victory", 10).played_at;
        let games: Vec<_> = (0..5)
            .map(|i| {
                let mut e = entry("", "victory", 10);
                e.played_at = base + chrono::Duration::minutes(20 * i);
                e
            })
            .collect();
        db.upsert_personal_matches("m1", &games).await.unwrap();
        let before = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(before.len(), 5);
        let mut ids: Vec<_> = before.iter().map(|r| r.session_id.clone()).collect();
        ids.sort();

        let edited: Vec<_> = games
            .iter()
            .map(|g| {
                let mut e = g.clone();
                e.hero = "Lucio".into();
                e.edited = true;
                e
            })
            .collect();
        db.upsert_personal_matches("m1", &edited).await.unwrap();

        let after = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(after.len(), 5, "N edits leave N rows");
        assert!(after.iter().all(|r| r.hero == "Lucio" && r.edited));
        let mut after_ids: Vec<_> = after.iter().map(|r| r.session_id.clone()).collect();
        after_ids.sort();
        assert_eq!(after_ids, ids, "ids are unchanged");
        for b in &before {
            let a = after.iter().find(|r| r.id == b.id).expect("row kept");
            assert_eq!(a.played_at, b.played_at, "each row keeps its own played_at");
        }
    }

    /// A row stored with an empty session id before the unique-index
    /// migration (random record id) gets a `legacy-*` id from the migration;
    /// a later edit of that game updates the row in place.
    #[tokio::test]
    async fn legacy_blank_row_from_before_migration_updates_in_place() {
        let db = test_db().await;
        db.client
            .query(
                r#"CREATE personal_match:pre_migration SET
                   member_id = 'm1', session_id = '', hero = 'Ana',
                   map_name = 'Oasis', game_mode = 'control', role = 'Support',
                   outcome = 'victory', elims = 10, deaths = 2, assists = 8,
                   damage = 3000, healing = 9000, mitigation = 0, edited = false,
                   played_at = d'2026-07-01T20:00:00Z',
                   uploaded_at = d'2026-07-01T21:00:00Z'"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();
        assert_eq!(
            super::rewrite_blank_session_ids(&db.client).await.unwrap(),
            1
        );
        let before = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].id, "pre_migration");
        assert!(before[0].session_id.starts_with("legacy-"));

        let mut edited = entry("", "victory", 10);
        edited.hero = "Kiriko".into();
        db.upsert_personal_matches("m1", &[edited]).await.unwrap();

        let rows = db.list_personal_matches("m1", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1, "edit must update the migrated row");
        assert_eq!(rows[0].id, "pre_migration");
        assert_eq!(rows[0].hero, "Kiriko");
        assert_eq!(rows[0].session_id, before[0].session_id);
    }

    #[tokio::test]
    async fn sessions_are_scoped_per_member() {
        let db = test_db().await;
        db.upsert_personal_matches("m1", &[entry("s1", "victory", 10)])
            .await
            .unwrap();
        let mut m2 = entry("s1", "defeat", 4);
        m2.member_id = "m2".into();
        db.upsert_personal_matches("m2", &[m2]).await.unwrap();

        assert_eq!(
            db.list_personal_matches("m1", 10, 0).await.unwrap().len(),
            1
        );
        assert_eq!(
            db.list_personal_matches("m2", 10, 0).await.unwrap().len(),
            1
        );
        assert_eq!(
            db.list_personal_matches("m1", 10, 0).await.unwrap()[0].outcome,
            "victory",
            "another member's upload must not touch m1's row"
        );
    }

    /// W2 B1 owed: `member_leaderboard(..., hero: Some)` must narrow rows to
    /// matches on that hero only (bound `AND hero = $hero`). Uses metric
    /// `"games"` so LEADERBOARD_MIN_GAMES does not mask the filter.
    #[tokio::test]
    async fn member_leaderboard_hero_filter_narrows_rows() {
        use crate::types::OrgRole;

        let db = test_db().await;
        let ana_main = db
            .create_member("u-ana", "AnaMain", OrgRole::Member)
            .await
            .unwrap();
        let tracer_only = db
            .create_member("u-tr", "TracerOnly", OrgRole::Member)
            .await
            .unwrap();

        // ana_main: 2 Ana + 1 Tracer. tracer_only: 3 Tracer (no Ana).
        let mut ana_g1 = entry("a1", "victory", 5);
        ana_g1.member_id = ana_main.id.clone();
        ana_g1.hero = "Ana".into();
        let mut ana_g2 = entry("a2", "defeat", 3);
        ana_g2.member_id = ana_main.id.clone();
        ana_g2.hero = "Ana".into();
        ana_g2.played_at = Utc.with_ymd_and_hms(2026, 7, 2, 20, 0, 0).unwrap();
        let mut ana_tr = entry("a3", "victory", 8);
        ana_tr.member_id = ana_main.id.clone();
        ana_tr.hero = "Tracer".into();
        ana_tr.played_at = Utc.with_ymd_and_hms(2026, 7, 3, 20, 0, 0).unwrap();
        db.upsert_personal_matches(&ana_main.id, &[ana_g1, ana_g2, ana_tr])
            .await
            .unwrap();

        for (i, sid) in ["t1", "t2", "t3"].iter().enumerate() {
            let mut m = entry(sid, "victory", 4 + i as u32);
            m.member_id = tracer_only.id.clone();
            m.hero = "Tracer".into();
            m.played_at = Utc
                .with_ymd_and_hms(2026, 7, 1 + i as u32, 21, 0, 0)
                .unwrap();
            db.upsert_personal_matches(&tracer_only.id, &[m])
                .await
                .unwrap();
        }

        let all = db
            .member_leaderboard("games", 50, None, None)
            .await
            .unwrap();
        assert_eq!(all.len(), 2, "unfiltered LB includes both members");
        let all_ids: Vec<_> = all.iter().map(|r| r.member_id.as_str()).collect();
        assert!(all_ids.contains(&ana_main.id.as_str()));
        assert!(all_ids.contains(&tracer_only.id.as_str()));
        let ana_all = all.iter().find(|r| r.member_id == ana_main.id).unwrap();
        assert_eq!(ana_all.games, 3, "unfiltered counts all heroes");

        let ana_lb = db
            .member_leaderboard("games", 50, None, Some("Ana"))
            .await
            .unwrap();
        assert_eq!(ana_lb.len(), 1, "hero=Ana must drop Tracer-only members");
        assert_eq!(ana_lb[0].member_id, ana_main.id);
        assert_eq!(
            ana_lb[0].games, 2,
            "hero filter must count only Ana matches"
        );

        let tr_lb = db
            .member_leaderboard("games", 50, None, Some("Tracer"))
            .await
            .unwrap();
        assert_eq!(tr_lb.len(), 2, "both members have Tracer games");
        let tr_ana = tr_lb.iter().find(|r| r.member_id == ana_main.id).unwrap();
        let tr_only = tr_lb
            .iter()
            .find(|r| r.member_id == tracer_only.id)
            .unwrap();
        assert_eq!(tr_ana.games, 1);
        assert_eq!(tr_only.games, 3);
    }

    /// W2 B1 owed test (plan mandate): hero filter narrows leaderboard rows;
    /// per-hero games drive LEADERBOARD_MIN_GAMES for rate metrics.
    #[tokio::test]
    async fn member_leaderboard_hero_filter_narrows_and_min_games_is_per_hero() {
        use crate::types::OrgRole;

        let db = test_db().await;
        let member = db
            .create_member("u-lb1", "HeroFilter", OrgRole::Member)
            .await
            .unwrap();
        let mid = member.id.as_str();

        // 6 Genji wins (≥ min_games) + 3 Ana wins (< min_games for rate metrics).
        let mut batch = Vec::new();
        for i in 0..6u32 {
            let mut m = entry(&format!("g{i}"), "victory", 10 + i);
            m.member_id = mid.into();
            m.hero = "Genji".into();
            m.played_at = Utc.with_ymd_and_hms(2026, 7, 1, 12, i, 0).unwrap();
            batch.push(m);
        }
        for i in 0..3u32 {
            let mut m = entry(&format!("a{i}"), "victory", 5 + i);
            m.member_id = mid.into();
            m.hero = "Ana".into();
            m.played_at = Utc.with_ymd_and_hms(2026, 7, 2, 12, i, 0).unwrap();
            batch.push(m);
        }
        db.upsert_personal_matches(mid, &batch).await.unwrap();

        // All-heroes board (metric=games): 9 total.
        let all = db
            .member_leaderboard("games", 25, None, None)
            .await
            .unwrap();
        let row = all.iter().find(|r| r.member_id == mid).expect("on board");
        assert_eq!(row.games, 9);

        // Hero=Genji narrows to 6.
        let genji = db
            .member_leaderboard("games", 25, None, Some("Genji"))
            .await
            .unwrap();
        let g = genji
            .iter()
            .find(|r| r.member_id == mid)
            .expect("genji board");
        assert_eq!(g.games, 6, "hero filter must narrow games");

        // Hero=Ana narrows to 3.
        let ana = db
            .member_leaderboard("games", 25, None, Some("Ana"))
            .await
            .unwrap();
        let a = ana.iter().find(|r| r.member_id == mid).expect("ana board");
        assert_eq!(a.games, 3);

        // Unknown hero → empty (no rows for this member).
        let none = db
            .member_leaderboard("games", 25, None, Some("NotAHero"))
            .await
            .unwrap();
        assert!(
            none.iter().all(|r| r.member_id != mid),
            "unknown hero must not surface the member"
        );

        // winrate: Genji (6≥5) included; Ana-only (3<5) dropped from rate board.
        let wr_genji = db
            .member_leaderboard("winrate", 25, None, Some("Genji"))
            .await
            .unwrap();
        assert!(
            wr_genji.iter().any(|r| r.member_id == mid),
            "per-hero min_games: Genji 6 should pass"
        );
        let wr_ana = db
            .member_leaderboard("winrate", 25, None, Some("Ana"))
            .await
            .unwrap();
        assert!(
            wr_ana.iter().all(|r| r.member_id != mid),
            "per-hero min_games: Ana 3 should fail rate metric gate"
        );

        // B4: top=0 returns all heroes (Genji + Ana).
        let tops = db.top_heroes(mid, 0).await.unwrap();
        assert!(tops.len() >= 2, "top_heroes(0) must not truncate");
        let names: Vec<_> = tops.iter().map(|h| h.hero.as_str()).collect();
        assert!(names.contains(&"Genji") && names.contains(&"Ana"));
        let tops3 = db.top_heroes(mid, 1).await.unwrap();
        assert_eq!(tops3.len(), 1, "non-zero limit still truncates");
    }

    #[test]
    fn record_key_does_not_collide_across_splits_or_members() {
        assert_ne!(
            personal_match_record_key("ab", "c"),
            personal_match_record_key("a", "bc")
        );
        assert_ne!(
            personal_match_record_key("m1", "s1"),
            personal_match_record_key("m2", "s1")
        );
        assert!(personal_match_record_key("m1", "s1").starts_with("pm"));
    }

    async fn insert_raw(
        db: &Database,
        id: &str,
        member_id: &str,
        session_id: &str,
        map_name: &str,
        played_at: chrono::DateTime<Utc>,
        uploaded_at: chrono::DateTime<Utc>,
        elims: u32,
    ) {
        let rid = surrealdb_types::RecordId::new("personal_match", id);
        db.client
            .query(
                r#"CREATE $rid SET
                    member_id = $mid,
                    session_id = $sid,
                    hero = 'Ana',
                    map_name = $map,
                    game_mode = 'control',
                    role = 'Support',
                    outcome = 'victory',
                    elims = $elims,
                    deaths = 1,
                    assists = 1,
                    damage = 1,
                    healing = 1,
                    mitigation = 0,
                    edited = false,
                    played_at = $played,
                    uploaded_at = $uploaded"#,
            )
            .bind(("rid", rid))
            .bind(("mid", member_id.to_string()))
            .bind(("sid", session_id.to_string()))
            .bind(("map", map_name.to_string()))
            .bind(("elims", elims))
            .bind(("played", surrealdb::types::Datetime::from(played_at)))
            .bind(("uploaded", surrealdb::types::Datetime::from(uploaded_at)))
            .await
            .unwrap()
            .check()
            .unwrap();
    }

    /// Operator pre-check: non-empty `(member_id, session_id)` groups with
    /// more than one row. Blank session ids are not counted here.
    async fn count_duplicate_session_groups(db: &Database) -> u64 {
        let mut res = db
            .client
            .query(
                r#"SELECT count() AS duplicate_groups FROM (
                       SELECT member_id, session_id, count() AS n
                       FROM personal_match
                       WHERE session_id != ''
                       GROUP BY member_id, session_id
                   ) WHERE n > 1 GROUP ALL"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();
        use serde::Deserialize;
        use surrealdb_types::SurrealValue;
        #[derive(Deserialize, SurrealValue)]
        struct Counted {
            duplicate_groups: u64,
        }
        let rows: Vec<Counted> = res.take(0).unwrap();
        rows.first().map(|c| c.duplicate_groups).unwrap_or(0)
    }

    async fn drop_session_index(db: &Database) {
        db.client
            .query("REMOVE INDEX IF EXISTS pm_session_idx ON personal_match")
            .await
            .unwrap()
            .check()
            .unwrap();
    }

    #[tokio::test]
    async fn migration_dedupes_keeps_newest_and_is_rerunnable() {
        let db = test_db().await;
        // One row per page, so the keeper is chosen across batches rather than
        // from a single in-memory group.
        let _batch = super::set_migration_batch_size(1);
        drop_session_index(&db).await;

        let play = Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap();
        let older = Utc.with_ymd_and_hms(2026, 7, 4, 1, 0, 0).unwrap();
        let newer = Utc.with_ymd_and_hms(2026, 7, 4, 2, 0, 0).unwrap();
        let tied = Utc.with_ymd_and_hms(2026, 7, 4, 3, 0, 0).unwrap();

        insert_raw(
            &db, "new-old", "keep-new", "sess-new", "Oasis", play, older, 1,
        )
        .await;
        insert_raw(
            &db, "new-new", "keep-new", "sess-new", "Oasis", play, newer, 9,
        )
        .await;
        // Same uploaded_at: greatest record-id key wins (`id-z` > `id-a`).
        insert_raw(&db, "id-a", "keep-tie", "sess-tie", "Oasis", play, tied, 1).await;
        insert_raw(&db, "id-z", "keep-tie", "sess-tie", "Oasis", play, tied, 6).await;

        assert_eq!(
            count_duplicate_session_groups(&db).await,
            2,
            "operator query counts non-empty duplicate groups before migration"
        );

        run_migrations(&db.client).await.unwrap();

        let newest = db.list_personal_matches("keep-new", 10, 0).await.unwrap();
        assert_eq!(newest.len(), 1, "duplicate session collapses to one row");
        assert_eq!(newest[0].elims, 9, "newest uploaded_at is kept");
        assert_eq!(newest[0].session_id, "sess-new");
        assert_eq!(
            newest[0].id,
            personal_match_record_key("keep-new", "sess-new")
        );

        let tied_rows = db.list_personal_matches("keep-tie", 10, 0).await.unwrap();
        assert_eq!(tied_rows.len(), 1);
        assert_eq!(tied_rows[0].elims, 6, "tie breaks by greatest record id");

        assert_eq!(count_duplicate_session_groups(&db).await, 0);

        // Re-run must not drop the keeper or fail on the already-unique index.
        run_migrations(&db.client).await.unwrap();
        let again = db.list_personal_matches("keep-new", 10, 0).await.unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].elims, 9);
        assert_eq!(
            db.list_personal_matches("keep-tie", 10, 0)
                .await
                .unwrap()
                .len(),
            1
        );

        let rejected = db
            .client
            .query(
                r#"CREATE personal_match SET
                    member_id = 'keep-new',
                    session_id = 'sess-new',
                    hero = 'Ana',
                    map_name = 'Oasis',
                    game_mode = 'control',
                    role = 'Support',
                    outcome = 'victory',
                    elims = 3,
                    deaths = 1,
                    assists = 1,
                    damage = 1,
                    healing = 1,
                    mitigation = 0,
                    played_at = time::now(),
                    uploaded_at = time::now()"#,
            )
            .await
            .unwrap()
            .check();
        let err = rejected.expect_err("duplicate (member, session) insert must fail");
        let msg = err.to_string().to_ascii_lowercase();
        assert!(
            msg.contains("pm_session_idx")
                || msg.contains("already contains")
                || msg.contains("indexexists"),
            "unique index rejected the duplicate, got {err}"
        );
        assert_eq!(
            db.list_personal_matches("keep-new", 10, 0)
                .await
                .unwrap()
                .len(),
            1,
            "failed insert must not leave a second row"
        );
    }

    #[tokio::test]
    async fn migration_rewrites_blank_sessions_without_collapsing_distinct_games() {
        let db = test_db().await;
        let _batch = super::set_migration_batch_size(1);
        drop_session_index(&db).await;

        let oasis_at = Utc.with_ymd_and_hms(2026, 6, 1, 18, 0, 0).unwrap();
        let busan_at = Utc.with_ymd_and_hms(2026, 6, 2, 18, 0, 0).unwrap();
        let same_at = Utc.with_ymd_and_hms(2026, 6, 3, 18, 0, 0).unwrap();
        let older = Utc.with_ymd_and_hms(2026, 6, 4, 1, 0, 0).unwrap();
        let newer = Utc.with_ymd_and_hms(2026, 6, 4, 2, 0, 0).unwrap();

        // Two historical games, both stored with session_id '' (pre-session
        // daemon). They must both survive the unique index.
        insert_raw(
            &db,
            "blank-oasis",
            "blank-distinct",
            "",
            "Oasis",
            oasis_at,
            older,
            3,
        )
        .await;
        insert_raw(
            &db,
            "blank-busan",
            "blank-distinct",
            "",
            "Busan",
            busan_at,
            older,
            4,
        )
        .await;

        // Same content uploaded twice with '': keep the newest only.
        insert_raw(
            &db,
            "same-old",
            "blank-same",
            "",
            "Lijiang",
            same_at,
            older,
            2,
        )
        .await;
        insert_raw(
            &db,
            "same-new",
            "blank-same",
            "",
            "Lijiang",
            same_at,
            newer,
            8,
        )
        .await;

        // A '' row plus a later write that already stored the legacy-* id for
        // that content. Read back through the same datetime conversion the
        // migration uses, then insert the legacy twin.
        insert_raw(
            &db,
            "merge-old",
            "blank-merge",
            "",
            "Oasis",
            oasis_at,
            older,
            1,
        )
        .await;
        let stored = db
            .list_personal_matches("blank-merge", 10, 0)
            .await
            .unwrap();
        assert_eq!(stored.len(), 1);
        let legacy = legacy_session_id(
            "blank-merge",
            &stored[0].hero,
            &stored[0].map_name,
            &stored[0].played_at,
        );
        insert_raw(
            &db,
            "merge-new",
            "blank-merge",
            &legacy,
            "Oasis",
            oasis_at,
            newer,
            42,
        )
        .await;

        run_migrations(&db.client).await.unwrap();

        let distinct = db
            .list_personal_matches("blank-distinct", 10, 0)
            .await
            .unwrap();
        assert_eq!(
            distinct.len(),
            2,
            "distinct blank-session games both survive"
        );
        assert!(distinct.iter().all(|r| r.session_id.starts_with("legacy-")));
        assert_ne!(distinct[0].session_id, distinct[1].session_id);
        let maps: Vec<_> = distinct.iter().map(|r| r.map_name.as_str()).collect();
        assert!(maps.contains(&"Oasis") && maps.contains(&"Busan"));

        let same = db.list_personal_matches("blank-same", 10, 0).await.unwrap();
        assert_eq!(same.len(), 1, "identical blank-session content collapses");
        assert_eq!(same[0].elims, 8, "newest blank duplicate is kept");
        assert_eq!(
            same[0].session_id,
            legacy_session_id(
                "blank-same",
                &same[0].hero,
                &same[0].map_name,
                &same[0].played_at
            ),
            "blank session id was rewritten to the content-derived legacy id"
        );

        let merged = db
            .list_personal_matches("blank-merge", 10, 0)
            .await
            .unwrap();
        assert_eq!(merged.len(), 1, "'' row merges with its legacy-* twin");
        assert_eq!(merged[0].elims, 42);
        assert_eq!(merged[0].session_id, legacy);

        run_migrations(&db.client).await.unwrap();
        assert_eq!(
            db.list_personal_matches("blank-distinct", 10, 0)
                .await
                .unwrap()
                .len(),
            2,
            "re-running the migration must not collapse distinct legacy games"
        );
        assert_eq!(
            db.list_personal_matches("blank-same", 10, 0)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.list_personal_matches("blank-merge", 10, 0)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn keeper_prefers_newest_upload_then_greatest_record_key() {
        let older = Utc.with_ymd_and_hms(2026, 7, 4, 1, 0, 0).unwrap();
        let newer = Utc.with_ymd_and_hms(2026, 7, 4, 2, 0, 0).unwrap();
        assert!(super::prefer_personal_match_keeper(
            newer, "id-a", older, "id-z"
        ));
        assert!(!super::prefer_personal_match_keeper(
            older, "id-z", newer, "id-a"
        ));
        assert!(super::prefer_personal_match_keeper(
            newer, "id-z", newer, "id-a"
        ));
        assert!(!super::prefer_personal_match_keeper(
            newer, "id-a", newer, "id-z"
        ));
    }

    #[test]
    fn unique_index_define_string_requires_both_columns() {
        assert!(super::pm_session_define_is_unique(
            "DEFINE INDEX pm_session_idx ON personal_match FIELDS member_id, session_id UNIQUE"
        ));
        assert!(!super::pm_session_define_is_unique(
            "DEFINE INDEX pm_session_idx ON personal_match FIELDS member_id, session_id"
        ));
        assert!(!super::pm_session_define_is_unique(
            "DEFINE INDEX pm_session_idx ON personal_match FIELDS member_id UNIQUE"
        ));
    }

    #[tokio::test]
    async fn migration_with_unique_index_does_not_select_personal_match_rows() {
        let db = test_db().await;
        let mut info_res = db
            .client
            .query("INFO FOR TABLE personal_match")
            .await
            .unwrap()
            .check()
            .unwrap();
        let info: Option<serde_json::Value> = info_res.take(0).unwrap();
        let info = info.expect("INFO FOR TABLE personal_match");
        assert!(
            super::info_pm_session_index_is_unique(&info),
            "fresh migrations must leave pm_session_idx UNIQUE, INFO FOR TABLE was {info}"
        );
        db.upsert_personal_matches("skip-scan", &[entry("already-unique", "victory", 4)])
            .await
            .unwrap();
        let before = db.list_personal_matches("skip-scan", 10, 0).await.unwrap();
        assert_eq!(before.len(), 1);

        super::reset_data_pass_selects();
        run_migrations(&db.client).await.unwrap();
        assert_eq!(
            super::data_pass_selects(),
            0,
            "boot migration must not select personal_match rows when pm_session_idx is UNIQUE"
        );
        let after = db.list_personal_matches("skip-scan", 10, 0).await.unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, before[0].id);
        assert_eq!(after[0].elims, 4);

        // Non-unique and missing indexes still take the data pass.
        drop_session_index(&db).await;
        super::reset_data_pass_selects();
        run_migrations(&db.client).await.unwrap();
        assert!(
            super::data_pass_selects() > 0,
            "dropping pm_session_idx must run the paged data pass"
        );
        assert!(super::pm_session_index_is_unique(&db.client).await.unwrap());
    }

    /// A few thousand already-unique rows, read in small id-ordered pages.
    /// Proves the not-yet-migrated path pages instead of one `SELECT *`.
    #[tokio::test]
    async fn migration_pages_a_few_thousand_rows_with_a_small_batch() {
        let db = test_db().await;
        drop_session_index(&db).await;

        const ROWS: u32 = 2_000;
        const BATCH: u32 = 100;
        let mut sql = String::new();
        for i in 0..ROWS {
            sql.push_str(&format!(
                "CREATE personal_match SET member_id = 'bulk', session_id = '{i}', \
                 hero = 'Ana', map_name = 'Oasis', game_mode = 'control', role = 'Support', \
                 outcome = 'victory', elims = {i}, deaths = 1, assists = 1, damage = 1, \
                 healing = 1, mitigation = 0, edited = false, \
                 played_at = d'2026-04-01T00:00:00Z', uploaded_at = d'2026-04-02T00:00:00Z' \
                 RETURN NONE;\n"
            ));
        }
        db.client.query(sql).await.unwrap().check().unwrap();

        let play = Utc.with_ymd_and_hms(2026, 4, 3, 12, 0, 0).unwrap();
        let older = Utc.with_ymd_and_hms(2026, 4, 4, 1, 0, 0).unwrap();
        let newer = Utc.with_ymd_and_hms(2026, 4, 4, 2, 0, 0).unwrap();
        insert_raw(
            &db,
            "page-old",
            "paged-dup",
            "sess-dup",
            "Oasis",
            play,
            older,
            1,
        )
        .await;
        insert_raw(
            &db,
            "page-new",
            "paged-dup",
            "sess-dup",
            "Oasis",
            play,
            newer,
            7,
        )
        .await;

        let _batch = super::set_migration_batch_size(BATCH);
        super::reset_data_pass_selects();
        run_migrations(&db.client).await.unwrap();
        let selects = super::data_pass_selects();
        assert!(
            selects > u64::from(ROWS / BATCH),
            "expected more than one page of selects, got {selects}"
        );
        assert!(super::pm_session_index_is_unique(&db.client).await.unwrap());

        use serde::Deserialize;
        use surrealdb_types::SurrealValue;
        #[derive(Deserialize, SurrealValue)]
        struct IdSid {
            id: surrealdb_types::RecordId,
            member_id: String,
            session_id: String,
        }
        let mut offset = 0u32;
        let mut seen = 0u32;
        loop {
            let mut res = db
                .client
                .query(
                    "SELECT id, member_id, session_id FROM personal_match \
                     WHERE member_id = 'bulk' ORDER BY id LIMIT 400 START $off",
                )
                .bind(("off", offset))
                .await
                .unwrap()
                .check()
                .unwrap();
            let page: Vec<IdSid> = res.take(0).unwrap();
            if page.is_empty() {
                break;
            }
            for row in &page {
                assert_eq!(
                    super::record_key_of(&row.id),
                    personal_match_record_key(&row.member_id, &row.session_id),
                    "every paged row is moved onto its deterministic id"
                );
            }
            let n = u32::try_from(page.len()).unwrap();
            seen += n;
            offset += n;
        }
        assert_eq!(
            seen, ROWS,
            "pagination must not drop or duplicate bulk rows"
        );

        let dup = db.list_personal_matches("paged-dup", 10, 0).await.unwrap();
        assert_eq!(dup.len(), 1);
        assert_eq!(dup[0].elims, 7, "newest duplicate survives the paged pass");

        super::reset_data_pass_selects();
        run_migrations(&db.client).await.unwrap();
        assert_eq!(
            super::data_pass_selects(),
            0,
            "the following boot sees the UNIQUE index and skips the table"
        );
        assert_eq!(
            db.list_personal_matches("paged-dup", 10, 0)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn concurrent_retried_upsert_is_one_row() {
        let db = std::sync::Arc::new(test_db().await);
        let mut handles = Vec::new();
        for i in 0..8u32 {
            let db = std::sync::Arc::clone(&db);
            handles.push(tokio::spawn(async move {
                let mut m = entry("race-1", "victory", i);
                m.elims = i;
                db.upsert_personal_matches("m-race", &[m]).await
            }));
        }
        for handle in handles {
            let upserted = handle.await.unwrap().expect("concurrent upsert succeeds");
            assert_eq!(upserted, 1);
        }
        let rows = db.list_personal_matches("m-race", 10, 0).await.unwrap();
        assert_eq!(
            rows.len(),
            1,
            "concurrent uploads of one session are one row"
        );
        assert!(rows[0].elims < 8);
        assert_eq!(rows[0].id, personal_match_record_key("m-race", "race-1"));

        // A later retry still succeeds and still does not insert.
        let again = db
            .upsert_personal_matches("m-race", &[entry("race-1", "defeat", 40)])
            .await
            .unwrap();
        assert_eq!(again, 1);
        let rows = db.list_personal_matches("m-race", 10, 0).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].outcome, "defeat");
        assert_eq!(rows[0].elims, 40);
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }

    /// Sombra stored as Damage and as Support, plus Doctrine stored as Support
    /// and one empty-role row. Counts follow the stored role, not the hero name
    /// (Doctrine and Sombra would both land in Damage if the role were guessed).
    #[tokio::test]
    async fn role_stats_group_by_stored_role_including_empty() {
        let db = test_db().await;

        let played =
            |day: u32, month: u32| Utc.with_ymd_and_hms(2026, month, day, 20, 0, 0).unwrap();
        let game = |sid: &str,
                    hero: &str,
                    role: &str,
                    outcome: &str,
                    day: u32,
                    month: u32,
                    elims: u32,
                    deaths: u32,
                    damage: u32,
                    healing: u32| {
            let mut m = entry(sid, outcome, elims);
            m.hero = hero.into();
            m.role = role.into();
            m.deaths = deaths;
            m.damage = damage;
            m.healing = healing;
            m.played_at = played(day, month);
            m
        };

        db.upsert_personal_matches(
            "m1",
            &[
                game("d1", "Sombra", "Damage", "victory", 15, 1, 10, 4, 8000, 0),
                game("d2", "Sombra", "Damage", "defeat", 16, 1, 6, 8, 4000, 100),
                game(
                    "s1", "Sombra", "Support", "victory", 17, 1, 4, 2, 2000, 9000,
                ),
                game("s2", "Doctrine", "Support", "draw", 18, 1, 2, 2, 1000, 5000),
                game("e1", "Reaper", "", "defeat", 19, 1, 1, 6, 500, 0),
                // Outside the Jan–Jun window. Support all-time, not in-season.
                game("s3", "Ana", "Support", "victory", 15, 7, 20, 1, 100, 10000),
            ],
        )
        .await
        .unwrap();

        // Another member's Sombra Support must not leak into m1.
        let mut other = entry("o1", "victory", 9);
        other.member_id = "m2".into();
        other.hero = "Sombra".into();
        other.role = "Support".into();
        db.upsert_personal_matches("m2", &[other]).await.unwrap();

        let all = db.get_role_stats("m1").await.unwrap();
        assert_eq!(
            all.iter().map(|r| r.role.as_str()).collect::<Vec<_>>(),
            vec!["Support", "Damage", ""],
            "matches desc, then role asc; empty role is its own row"
        );
        let support = all.iter().find(|r| r.role == "Support").unwrap();
        assert_eq!(
            (support.matches, support.wins, support.losses, support.draws),
            (3, 2, 0, 1)
        );
        let damage = all.iter().find(|r| r.role == "Damage").unwrap();
        assert_eq!(
            (damage.matches, damage.wins, damage.losses, damage.draws),
            (2, 1, 1, 0),
            "Sombra Support must not count as Damage"
        );
        let empty = all.iter().find(|r| r.role.is_empty()).unwrap();
        assert_eq!(
            (empty.matches, empty.wins, empty.losses, empty.draws),
            (1, 0, 1, 0)
        );

        let window = (
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap(),
        );
        let season = db
            .get_role_stats_in("m1", Some(window), StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(
            season.iter().map(|r| r.role.as_str()).collect::<Vec<_>>(),
            vec!["Damage", "Support", ""]
        );
        let s_support = season.iter().find(|r| r.role == "Support").unwrap();
        assert_eq!(
            (
                s_support.matches,
                s_support.wins,
                s_support.losses,
                s_support.draws
            ),
            (2, 1, 0, 1),
            "Doctrine Support + Sombra Support; July Ana is outside the window"
        );
        close(s_support.avg_elims, 3.0);
        close(s_support.avg_deaths, 2.0);
        close(s_support.avg_damage, 1500.0);
        close(s_support.avg_healing, 7000.0);
        let s_damage = season.iter().find(|r| r.role == "Damage").unwrap();
        close(s_damage.avg_elims, 8.0);
        close(s_damage.avg_deaths, 6.0);
        close(s_damage.avg_damage, 6000.0);
        close(s_damage.avg_healing, 50.0);
        let s_empty = season.iter().find(|r| r.role.is_empty()).unwrap();
        close(s_empty.avg_elims, 1.0);
        close(s_empty.avg_deaths, 6.0);
        close(s_empty.avg_damage, 500.0);
        close(s_empty.avg_healing, 0.0);

        let other_roles = db.get_role_stats("m2").await.unwrap();
        assert_eq!(other_roles.len(), 1);
        assert_eq!(other_roles[0].role, "Support");
        assert_eq!(other_roles[0].matches, 1);

        // All-time Support is three games whose elims are 4 + 2 + 20 = 26.
        close(support.avg_elims, 26.0 / 3.0);
    }

    /// Half-open season window `[start, end)`, same predicate as hero stats.
    /// Three in-window games have elims 8 + 9 + 9 = 26.
    #[tokio::test]
    async fn role_stats_fractional_mean_and_season_bounds() {
        let db = test_db().await;
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let end = Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap();
        let just_before_start = start - chrono::Duration::seconds(1);
        let just_inside_end = end - chrono::Duration::seconds(1);

        let row = |sid: &str, at: chrono::DateTime<Utc>, elims: u32| {
            let mut m = entry(sid, "victory", elims);
            m.hero = "Boundary".into();
            m.role = "Tank".into();
            m.played_at = at;
            m
        };
        db.upsert_personal_matches(
            "bounds",
            &[
                row("before-start", just_before_start, 100),
                row("at-start", start, 8),
                row("inside", start + chrono::Duration::hours(1), 9),
                row("before-end", just_inside_end, 9),
                row("at-end", end, 100),
                row("after-end", end + chrono::Duration::seconds(1), 100),
            ],
        )
        .await
        .unwrap();

        let window = Some((start, end));
        let roles = db
            .get_role_stats_in("bounds", window, StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(roles.len(), 1);
        assert_eq!(roles[0].role, "Tank");
        assert_eq!(
            roles[0].matches, 3,
            "start is included; one second before start, end, and after are not"
        );
        close(roles[0].avg_elims, 26.0 / 3.0);

        let heroes = db
            .get_hero_stats_in("bounds", window, StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(heroes.len(), 1);
        assert_eq!(heroes[0].matches, 3, "role window matches the hero window");
    }

    /// `personal_match.role` is `TYPE string`. NONE is not a stored value, so
    /// the aggregate must not paper over a missing role when decoding via
    /// SurrealValue. The same insert with `role = ''` succeeds.
    #[tokio::test]
    async fn role_none_is_rejected_and_empty_string_still_groups() {
        let db = test_db().await;

        async fn insert_role(db: &Database, role_expr: &str) -> Result<(), String> {
            let sql = format!(
                r#"CREATE personal_match SET
                    member_id = 'none-probe',
                    hero = 'Sombra',
                    map_name = 'Oasis',
                    game_mode = 'control',
                    role = {role_expr},
                    outcome = 'victory',
                    elims = 1,
                    deaths = 0,
                    assists = 0,
                    damage = 0,
                    healing = 0,
                    mitigation = 0,
                    played_at = d'2026-03-01T00:00:00Z',
                    uploaded_at = time::now(),
                    session_id = 'none-probe-sid',
                    edited = false"#
            );
            match db.client.query(sql).await {
                Ok(response) => response.check().map(|_| ()).map_err(|err| err.to_string()),
                Err(err) => Err(err.to_string()),
            }
        }

        let none_error = insert_role(&db, "NONE").await.expect_err("role = NONE");
        insert_role(&db, "''")
            .await
            .expect("the same insert with role = '' succeeds");
        assert!(
            none_error.to_lowercase().contains("role"),
            "NONE rejection should name the role field: {none_error}"
        );

        let roles = db.get_role_stats("none-probe").await.unwrap();
        assert_eq!(roles.len(), 1);
        assert_eq!(roles[0].role, "");
        assert_eq!(roles[0].matches, 1);
    }

    /// Absurd counters and suspect fields stay out of the averages. The same
    /// rows still count toward hero, role, and map win/loss, and the stored
    /// numbers are left as uploaded.
    #[tokio::test]
    async fn averages_skip_implausible_and_suspect_counters() {
        let db = test_db().await;
        let played = Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap();

        let game = |sid: &str,
                    hero: &str,
                    role: &str,
                    map_name: &str,
                    outcome: &str,
                    elims: u32,
                    deaths: u32,
                    damage: u32,
                    healing: u32,
                    suspect: &[&str]| {
            let mut m = entry(sid, outcome, elims);
            m.member_id = "avg-m".into();
            m.hero = hero.into();
            m.role = role.into();
            m.map_name = map_name.into();
            m.deaths = deaths;
            m.damage = damage;
            m.healing = healing;
            m.played_at = played;
            m.suspect_fields = suspect.iter().map(|s| (*s).to_string()).collect();
            m
        };

        db.upsert_personal_matches(
            "avg-m",
            &[
                game(
                    "s-ok-1",
                    "Sierra",
                    "Damage",
                    "Oasis",
                    "victory",
                    10,
                    2,
                    1000,
                    4000,
                    &[],
                ),
                game(
                    "s-ok-2",
                    "Sierra",
                    "Damage",
                    "Oasis",
                    "defeat",
                    30,
                    6,
                    3000,
                    8000,
                    &[],
                ),
                // Uploaded before the ceilings and suspect_fields existed.
                game(
                    "s-absurd",
                    "Sierra",
                    "Damage",
                    "Oasis",
                    "draw",
                    3503,
                    3179,
                    5000,
                    1000,
                    &[],
                ),
                game(
                    "s-suspect",
                    "Sierra",
                    "Damage",
                    "Oasis",
                    "victory",
                    8,
                    5,
                    9000,
                    2000,
                    &["d", "dmg"],
                ),
                game(
                    "s-elim-suspect",
                    "Sierra",
                    "Damage",
                    "Oasis",
                    "draw",
                    12,
                    3,
                    1500,
                    500,
                    &["e"],
                ),
                game(
                    "edge-in",
                    "Edge",
                    "Tank",
                    "Busan",
                    "victory",
                    99,
                    50,
                    10,
                    10,
                    &[],
                ),
                game(
                    "edge-out",
                    "Edge",
                    "Tank",
                    "Busan",
                    "defeat",
                    100,
                    51,
                    30,
                    30,
                    &["h"],
                ),
                game(
                    "ghost",
                    "Ghost",
                    "Support",
                    "Ilios",
                    "defeat",
                    3503,
                    3179,
                    1,
                    1,
                    &[],
                ),
            ],
        )
        .await
        .unwrap();

        // A row with the column missing entirely, the way a pre-column write
        // stored it. Plausible elims stay in. Absurd deaths stay out.
        db.client
            .query(
                r#"REMOVE FIELD IF EXISTS suspect_fields ON personal_match;
                   CREATE personal_match SET
                       member_id = 'avg-m',
                       session_id = 'legacy-absurd-d',
                       hero = 'Legacy',
                       map_name = 'Junkertown',
                       game_mode = 'escort',
                       role = '',
                       outcome = 'victory',
                       elims = 7,
                       deaths = 3179,
                       assists = 0,
                       damage = 100,
                       healing = 200,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   CREATE personal_match SET
                       member_id = 'avg-m',
                       session_id = 'legacy-ok',
                       hero = 'Legacy',
                       map_name = 'Junkertown',
                       game_mode = 'escort',
                       role = '',
                       outcome = 'defeat',
                       elims = 9,
                       deaths = 4,
                       assists = 0,
                       damage = 300,
                       healing = 600,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:05:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE suspect_fields ON personal_match TYPE array<string> DEFAULT [];"#,
            )
            .await
            .unwrap()
            .check()
            .unwrap();

        let mut other = entry("other-sierra", "victory", 1);
        other.member_id = "avg-other".into();
        other.hero = "Sierra".into();
        other.role = "Damage".into();
        other.deaths = 1;
        db.upsert_personal_matches("avg-other", &[other])
            .await
            .unwrap();

        let heroes = db.get_hero_stats("avg-m").await.unwrap();
        let sierra = heroes.iter().find(|h| h.hero == "Sierra").unwrap();
        assert_eq!(
            (sierra.matches, sierra.wins, sierra.losses, sierra.draws),
            (5, 2, 1, 2),
            "implausible and suspect rows still count as games"
        );
        // elims 10, 30, 8. 3503 is past the ceiling. 12 is suspect `e`.
        close(sierra.avg_elims, 16.0);
        // deaths 2, 6, 3. 3179 is past the ceiling. 5 is suspect `d`.
        close(sierra.avg_deaths, 11.0 / 3.0);
        // damage 1000, 3000, 5000, 1500. 9000 is suspect `dmg`.
        close(sierra.avg_damage, 2625.0);
        close(sierra.avg_healing, 3100.0);

        let edge = heroes.iter().find(|h| h.hero == "Edge").unwrap();
        assert_eq!(
            (edge.matches, edge.wins, edge.losses, edge.draws),
            (2, 1, 1, 0)
        );
        // 99 and 50 are the ceilings and stay in. 100 and 51 do not.
        close(edge.avg_elims, 99.0);
        close(edge.avg_deaths, 50.0);
        close(edge.avg_damage, 20.0);
        // healing 30 is suspect `h`.
        close(edge.avg_healing, 10.0);

        let ghost = heroes.iter().find(|h| h.hero == "Ghost").unwrap();
        assert_eq!(
            (ghost.matches, ghost.wins, ghost.losses, ghost.draws),
            (1, 0, 1, 0)
        );
        close(ghost.avg_elims, 0.0);
        close(ghost.avg_deaths, 0.0);
        close(ghost.avg_damage, 1.0);
        close(ghost.avg_healing, 1.0);

        let legacy = heroes.iter().find(|h| h.hero == "Legacy").unwrap();
        assert_eq!(
            (legacy.matches, legacy.wins, legacy.losses, legacy.draws),
            (2, 1, 1, 0)
        );
        close(legacy.avg_elims, 8.0);
        close(legacy.avg_deaths, 4.0);
        close(legacy.avg_damage, 200.0);
        close(legacy.avg_healing, 400.0);

        let roles = db.get_role_stats("avg-m").await.unwrap();
        let damage = roles.iter().find(|r| r.role == "Damage").unwrap();
        assert_eq!(
            (damage.matches, damage.wins, damage.losses, damage.draws),
            (sierra.matches, sierra.wins, sierra.losses, sierra.draws)
        );
        close(damage.avg_elims, sierra.avg_elims);
        close(damage.avg_deaths, sierra.avg_deaths);
        close(damage.avg_damage, sierra.avg_damage);
        close(damage.avg_healing, sierra.avg_healing);
        let tank = roles.iter().find(|r| r.role == "Tank").unwrap();
        close(tank.avg_elims, edge.avg_elims);
        close(tank.avg_deaths, edge.avg_deaths);
        close(tank.avg_healing, edge.avg_healing);
        assert_eq!((tank.matches, tank.wins, tank.losses), (2, 1, 1));

        let maps = db.get_map_stats("avg-m").await.unwrap();
        let oasis = maps.iter().find(|m| m.map_name == "Oasis").unwrap();
        assert_eq!(
            (oasis.matches, oasis.wins, oasis.losses, oasis.draws),
            (5, 2, 1, 2),
            "map win/loss keeps the game whose stats were left out of the hero averages"
        );
        let junkertown = maps.iter().find(|m| m.map_name == "Junkertown").unwrap();
        assert_eq!(
            (
                junkertown.matches,
                junkertown.wins,
                junkertown.losses,
                junkertown.draws
            ),
            (2, 1, 1, 0)
        );

        let stored = db.list_personal_matches("avg-m", 20, 0).await.unwrap();
        let absurd = stored.iter().find(|m| m.session_id == "s-absurd").unwrap();
        assert_eq!(absurd.elims, 3503);
        assert_eq!(absurd.deaths, 3179);
        let legacy_row = stored
            .iter()
            .find(|m| m.session_id == "legacy-absurd-d")
            .unwrap();
        assert_eq!(legacy_row.deaths, 3179);
        assert_eq!(legacy_row.elims, 7);

        let other_heroes = db.get_hero_stats("avg-other").await.unwrap();
        assert_eq!(other_heroes.len(), 1);
        close(other_heroes[0].avg_elims, 1.0);
        assert_eq!(other_heroes[0].matches, 1);
    }

    /// Public K/D drops a game from both sums when either counter is past the
    /// shared ceilings or named in `suspect_fields`. Games and wins still
    /// count every row. Stored numbers stay as uploaded. Same Sierra shape
    /// as [`averages_skip_implausible_and_suspect_counters`].
    #[tokio::test]
    async fn leaderboard_kd_skips_implausible_games() {
        use crate::types::OrgRole;

        let db = test_db().await;
        let member = db
            .create_member("u-sierra", "Sierra", OrgRole::Member)
            .await
            .unwrap();
        let mid = member.id.clone();
        let played = Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap();

        let game =
            |sid: &str, hero: &str, outcome: &str, elims: u32, deaths: u32, suspect: &[&str]| {
                let mut m = entry(sid, outcome, elims);
                m.member_id = mid.clone();
                m.hero = hero.into();
                m.role = "Damage".into();
                m.map_name = "Oasis".into();
                m.deaths = deaths;
                m.played_at = played;
                m.suspect_fields = suspect.iter().map(|s| (*s).to_string()).collect();
                m
            };

        db.upsert_personal_matches(
            &mid,
            &[
                game("s-ok-1", "Sierra", "victory", 10, 2, &[]),
                game("s-ok-2", "Sierra", "defeat", 30, 6, &[]),
                // Good elims, absurd deaths: both sums drop this game.
                game("s-absurd-d", "Sierra", "victory", 20, 3179, &[]),
                // Absurd elims, good deaths: both sums drop this game.
                game("s-absurd-e", "Sierra", "victory", 3503, 4, &[]),
                game("s-suspect-d", "Sierra", "victory", 8, 5, &["d", "dmg"]),
                game("s-suspect-e", "Sierra", "draw", 12, 3, &["e"]),
                // `h` is not a K/D field. Plausible numbers stay in both sums.
                game("s-suspect-h", "Sierra", "victory", 11, 7, &["h"]),
                // 99 and 50 are the ceilings and stay in.
                game("edge-in", "Edge", "victory", 99, 50, &[]),
                // One past each ceiling. Both sums drop this game.
                game("edge-out", "Edge", "defeat", 100, 51, &["h"]),
            ],
        )
        .await
        .unwrap();

        // A row with the column missing entirely. Plausible numbers stay in.
        // Absurd deaths drop both sums even though elims are in range.
        db.client
            .query(
                r#"REMOVE FIELD IF EXISTS suspect_fields ON personal_match;
                   CREATE personal_match SET
                       member_id = $mid,
                       session_id = 'legacy-ok',
                       hero = 'Sierra',
                       map_name = 'Junkertown',
                       game_mode = 'escort',
                       role = 'Damage',
                       outcome = 'victory',
                       elims = 7,
                       deaths = 1,
                       assists = 0,
                       damage = 100,
                       healing = 200,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   CREATE personal_match SET
                       member_id = $mid,
                       session_id = 'legacy-absurd-d',
                       hero = 'Sierra',
                       map_name = 'Junkertown',
                       game_mode = 'escort',
                       role = 'Damage',
                       outcome = 'victory',
                       elims = 6,
                       deaths = 3179,
                       assists = 0,
                       damage = 100,
                       healing = 200,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:05:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE suspect_fields ON personal_match TYPE array<string> DEFAULT [];"#,
            )
            .bind(("mid", mid.clone()))
            .await
            .unwrap()
            .check()
            .unwrap();

        let snap = db.leaderboard_snapshot(None, true).await.unwrap();
        let sierra = snap
            .by_hero
            .get("Sierra")
            .and_then(|rows| rows.iter().find(|row| row.member_id == mid))
            .expect("Sierra hero bucket");
        // Included: 10+30+11+7 elims, 2+6+7+1 deaths.
        // Dropped from both: 20/3179, 3503/4, 8/5 (`d`), 12/3 (`e`), 6/3179.
        assert_eq!((sierra.elims, sierra.deaths), (58, 16));
        assert_eq!(
            (sierra.games, sierra.wins),
            (9, 7),
            "games and wins still count rows left out of the K/D sums"
        );

        let edge = snap
            .by_hero
            .get("Edge")
            .and_then(|rows| rows.iter().find(|row| row.member_id == mid))
            .expect("Edge hero bucket");
        assert_eq!((edge.elims, edge.deaths), (99, 50));
        assert_eq!((edge.games, edge.wins), (2, 1));

        let all = snap
            .all
            .iter()
            .find(|row| row.member_id == mid)
            .expect("all-heroes rollup");
        assert_eq!((all.elims, all.deaths), (157, 66));
        assert_eq!((all.games, all.wins), (11, 8));

        let board = db.member_leaderboard("kd", 50, None, None).await.unwrap();
        let row = board.iter().find(|row| row.member_id == mid).unwrap();
        assert_eq!(row.games, 11);
        close(row.kd, 157.0 / 66.0);
        assert!(
            (f64::from(row.winrate) - (8.0 / 11.0)).abs() < 1e-5,
            "winrate uses every row, including games dropped from K/D: {}",
            row.winrate
        );

        assert_eq!(sierra.kd_games, 4, "10/2, 30/6, 11/7 and legacy 7/1");
        assert_eq!(edge.kd_games, 1, "only edge-in");
        assert_eq!(all.kd_games, 5);

        // Sierra has 9 games but only 4 that feed K/D: below the floor, so
        // the Sierra K/D board leaves it out (DB3). Winrate still ranks it.
        let sierra_kd = db
            .member_leaderboard("kd", 50, None, Some("Sierra"))
            .await
            .unwrap();
        assert!(sierra_kd.is_empty(), "{sierra_kd:?}");
        let sierra_wr = db
            .member_leaderboard("winrate", 50, None, Some("Sierra"))
            .await
            .unwrap();
        assert_eq!(sierra_wr.len(), 1);
        assert_eq!(sierra_wr[0].games, 9);
        close(sierra_wr[0].kd, 58.0 / 16.0);

        let edge_games = db
            .member_leaderboard("games", 50, None, Some("Edge"))
            .await
            .unwrap();
        assert_eq!(edge_games.len(), 1);
        assert_eq!(edge_games[0].games, 2);
        assert!(
            (f64::from(edge_games[0].winrate) - 0.5).abs() < 1e-5,
            "Edge winrate keeps the game past both ceilings: {}",
            edge_games[0].winrate
        );

        let stored = db.list_personal_matches(&mid, 20, 0).await.unwrap();
        let absurd_e = stored
            .iter()
            .find(|m| m.session_id == "s-absurd-e")
            .unwrap();
        assert_eq!((absurd_e.elims, absurd_e.deaths), (3503, 4));
        let absurd_d = stored
            .iter()
            .find(|m| m.session_id == "s-absurd-d")
            .unwrap();
        assert_eq!((absurd_d.elims, absurd_d.deaths), (20, 3179));
        let legacy = stored
            .iter()
            .find(|m| m.session_id == "legacy-absurd-d")
            .unwrap();
        assert_eq!((legacy.elims, legacy.deaths), (6, 3179));
    }

    /// DB3: four games with suspect counters plus one clean 30-0 game used to
    /// pass the 5-game floor (it counted every row) while K/D summed only the
    /// clean game, ranking the member first at 30.00. The floor now counts the
    /// games that feed K/D.
    #[tokio::test]
    async fn leaderboard_kd_floor_counts_only_kd_games() {
        use crate::types::OrgRole;

        let db = test_db().await;
        let played = Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap();
        let game = |mid: &str, sid: &str, elims: u32, deaths: u32, suspect: &[&str]| {
            let mut m = entry(sid, "victory", elims);
            m.member_id = mid.to_string();
            m.hero = "Tracer".into();
            m.role = "Damage".into();
            m.map_name = "Oasis".into();
            m.deaths = deaths;
            m.played_at = played;
            m.suspect_fields = suspect.iter().map(|s| (*s).to_string()).collect();
            m
        };

        let gamer = db
            .create_member("u-kd-gamer", "Gamer", OrgRole::Member)
            .await
            .unwrap()
            .id;
        db.upsert_personal_matches(
            &gamer,
            &[
                game(&gamer, "g-sus-1", 5, 9, &["e"]),
                game(&gamer, "g-sus-2", 5, 9, &["d"]),
                game(&gamer, "g-sus-3", 5, 9, &["e", "d"]),
                game(&gamer, "g-sus-4", 500, 9, &[]),
                game(&gamer, "g-clean", 30, 0, &[]),
            ],
        )
        .await
        .unwrap();

        let honest = db
            .create_member("u-kd-honest", "Honest", OrgRole::Member)
            .await
            .unwrap()
            .id;
        let honest_games: Vec<_> = (0..5)
            .map(|i| game(&honest, &format!("h-{i}"), 20, 10, &[]))
            .collect();
        db.upsert_personal_matches(&honest, &honest_games)
            .await
            .unwrap();

        let snap = db.leaderboard_snapshot(None, true).await.unwrap();
        let gamer_agg = snap.all.iter().find(|r| r.member_id == gamer).unwrap();
        assert_eq!((gamer_agg.games, gamer_agg.kd_games), (5, 1));

        let board = db.member_leaderboard("kd", 50, None, None).await.unwrap();
        let ids: Vec<&str> = board.iter().map(|r| r.member_id.as_str()).collect();
        assert_eq!(ids, vec![honest.as_str()], "{board:?}");
        close(board[0].kd, 2.0);

        let hero_board = db
            .member_leaderboard("kd", 50, None, Some("Tracer"))
            .await
            .unwrap();
        assert_eq!(hero_board.len(), 1);
        assert_eq!(hero_board[0].member_id, honest);

        // Winrate and games keep counting every decided row.
        let winrate = db
            .member_leaderboard("winrate", 50, None, None)
            .await
            .unwrap();
        assert_eq!(winrate.len(), 2);
    }

    #[test]
    fn hero_group_label_prefers_canonical_then_most_played() {
        let v = |xs: &[(&str, u32)]| -> Vec<(String, u32)> {
            xs.iter().map(|(h, n)| (h.to_string(), *n)).collect()
        };
        assert_eq!(
            super::hero_group_label(&v(&[("sombra", 5), ("Sombra", 1), ("SOMBRA", 2)])),
            "Sombra"
        );
        assert_eq!(
            super::hero_group_label(&v(&[("unknown", 4), ("Unknown", 1)])),
            "Unknown"
        );
        assert_eq!(
            super::hero_group_label(&v(&[("mystery", 1), ("MYSTERY", 2)])),
            "MYSTERY"
        );
        assert_eq!(super::hero_group_label(&v(&[("b", 1), ("B", 1)])), "B");
    }

    /// Ties on matches sort by the lowercased name, not raw bytes, so
    /// `alpha` no longer lands after `Zeta`. Raw string breaks a full tie.
    #[test]
    fn hero_stats_ties_sort_case_insensitively() {
        let row = |hero: &str, matches: u32| super::HeroSumRow {
            hero: hero.to_string(),
            matches,
            wins: 0,
            losses: 0,
            sum_elims: 0.0,
            n_elims: 0,
            sum_deaths: 0.0,
            n_deaths: 0,
            sum_damage: 0.0,
            n_damage: 0,
            sum_healing: 0.0,
            n_healing: 0,
        };
        let folded = super::fold_hero_case(vec![
            row("Zeta", 2),
            row("beta", 2),
            row("ALPHA", 2),
            row("gamma", 2),
            row("Delta", 2),
            row("omega", 5),
            row("Echo", 1),
            row("alpha", 1),
        ]);
        let names: Vec<(&str, u32)> = folded
            .iter()
            .map(|h| (h.hero.as_str(), h.matches))
            .collect();
        // ALPHA and alpha fold into one 3-match hero labelled ALPHA.
        assert_eq!(
            names,
            [
                ("omega", 5),
                ("ALPHA", 3),
                ("beta", 2),
                ("Delta", 2),
                ("gamma", 2),
                ("Zeta", 2),
                ("Echo", 1),
            ]
        );

        let stat = |hero: &str, matches: u32| super::HeroStats {
            hero: hero.to_string(),
            matches,
            wins: 0,
            losses: 0,
            draws: 0,
            avg_elims: 0.0,
            avg_deaths: 0.0,
            avg_damage: 0.0,
            avg_healing: 0.0,
        };
        let mut direct = [
            stat("zed", 1),
            stat("Bob", 1),
            stat("Zed", 1),
            stat("ann", 1),
            stat("ZED", 1),
            stat("Ann", 4),
        ];
        direct.sort_by(super::hero_stats_order);
        let order: Vec<&str> = direct.iter().map(|h| h.hero.as_str()).collect();
        assert_eq!(order, ["Ann", "ann", "Bob", "ZED", "Zed", "zed"]);
    }

    /// Hero stats fold case variants into one hero at read time. Counts add,
    /// means are taken over the merged included rows, and the stored hero
    /// strings stay exactly as uploaded.
    #[tokio::test]
    async fn hero_stats_group_case_variants_without_touching_rows() {
        let db = test_db().await;
        let mid = "case-m";
        let mut rows = Vec::new();
        let mut push = |sid: &str, hero: &str, outcome: &str, elims: u32, suspect: &[&str]| {
            let mut m = entry(sid, outcome, elims);
            m.member_id = mid.into();
            m.hero = hero.into();
            m.role = "Damage".into();
            m.suspect_fields = suspect.iter().map(|s| s.to_string()).collect();
            rows.push(m);
        };
        push("c1", "Sombra", "victory", 10, &[]);
        push("c2", "sombra", "defeat", 20, &["e"]);
        push("c3", "SOMBRA", "draw", 30, &[]);
        push("c4", "Ana", "victory", 5, &[]);
        push("c5", "ana", "defeat", 7, &[]);
        push("c6", "mystery", "victory", 1, &[]);
        push("c7", "MYSTERY", "victory", 3, &[]);
        push("c8", "MYSTERY", "defeat", 5, &[]);
        push("c9", "wrecking-ball", "victory", 2, &[]);
        push("c10", "Wrecking Ball", "victory", 4, &[]);
        db.upsert_personal_matches(mid, &rows).await.unwrap();
        let before = db.list_personal_matches(mid, 50, 0).await.unwrap();

        let heroes = db.get_hero_stats(mid).await.unwrap();
        let names: Vec<&str> = heroes.iter().map(|h| h.hero.as_str()).collect();
        assert_eq!(
            names,
            ["MYSTERY", "Sombra", "Ana", "Wrecking Ball", "wrecking-ball"],
            "matches desc, then name; only case variants merge"
        );
        assert_eq!(heroes.iter().map(|h| h.matches).sum::<u32>(), 10);

        let sombra = &heroes[1];
        assert_eq!(
            (sombra.matches, sombra.wins, sombra.losses, sombra.draws),
            (3, 1, 1, 1)
        );
        // elims 10 and 30. 20 is suspect `e` on the lowercase row.
        close(sombra.avg_elims, 20.0);
        close(sombra.avg_deaths, 2.0);
        close(sombra.avg_damage, 3000.0);

        let mystery = &heroes[0];
        assert_eq!(
            (mystery.matches, mystery.wins, mystery.losses, mystery.draws),
            (3, 2, 1, 0)
        );
        close(mystery.avg_elims, 3.0);

        let ana = &heroes[2];
        assert_eq!((ana.matches, ana.wins, ana.losses), (2, 1, 1));
        close(ana.avg_elims, 6.0);

        // Same answer through the season-window path.
        let window = Some((
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap(),
        ));
        let in_season = db
            .get_hero_stats_in(mid, window, StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(in_season.len(), heroes.len());
        assert_eq!(in_season[1].hero, "Sombra");
        assert_eq!(in_season[1].matches, 3);

        // Read-time only: every stored spelling is unchanged.
        let after = db.list_personal_matches(mid, 50, 0).await.unwrap();
        assert_eq!(before.len(), after.len());
        for b in &before {
            let a = after.iter().find(|a| a.session_id == b.session_id).unwrap();
            assert_eq!((&a.hero, &a.role), (&b.hero, &b.role), "{}", b.session_id);
        }
        let mut stored: Vec<&str> = after.iter().map(|m| m.hero.as_str()).collect();
        stored.sort_unstable();
        assert!(stored.contains(&"sombra") && stored.contains(&"SOMBRA"));
    }

    #[tokio::test]
    async fn leaderboard_omits_private_and_hides_members_only_from_the_public_board() {
        use crate::types::OrgRole;
        use scuffed_types::StatsVisibility;

        let db = test_db().await;
        let public_m = db
            .create_member("u-pub", "PubVis", OrgRole::Member)
            .await
            .unwrap();
        let members_m = db
            .create_member("u-mem", "MemVis", OrgRole::Member)
            .await
            .unwrap();
        let private_m = db
            .create_member("u-priv", "PrivVis", OrgRole::Member)
            .await
            .unwrap();
        db.upsert_member_settings(&members_m.id, None, Some(StatsVisibility::Members))
            .await
            .unwrap();
        db.upsert_member_settings(&private_m.id, None, Some(StatsVisibility::Private))
            .await
            .unwrap();

        for (id, sid) in [
            (public_m.id.as_str(), "vis-pub"),
            (members_m.id.as_str(), "vis-mem"),
            (private_m.id.as_str(), "vis-priv"),
        ] {
            let mut game = entry(sid, "victory", 4);
            game.member_id = id.to_string();
            db.upsert_personal_matches(id, &[game]).await.unwrap();
        }

        let crew = db.leaderboard_snapshot(None, true).await.unwrap();
        let crew_ids: Vec<_> = crew
            .project("games", "", 50)
            .into_iter()
            .map(|row| row.member_id)
            .collect();
        assert!(crew_ids.contains(&public_m.id));
        assert!(crew_ids.contains(&members_m.id));
        assert!(!crew_ids.contains(&private_m.id));

        let public_board = db.leaderboard_snapshot(None, false).await.unwrap();
        let public_ids: Vec<_> = public_board
            .project("games", "", 50)
            .into_iter()
            .map(|row| row.member_id)
            .collect();
        assert_eq!(public_ids, vec![public_m.id.clone()]);

        let via_helper = db
            .member_leaderboard("games", 50, None, None)
            .await
            .unwrap();
        let helper_ids: Vec<_> = via_helper.into_iter().map(|row| row.member_id).collect();
        assert!(helper_ids.contains(&members_m.id));
        assert!(!helper_ids.contains(&private_m.id));
    }
}
