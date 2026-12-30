//! Queue and role breakdown for `GET /api/stats/me/breakdown`.
//!
//! The query groups by stored role, hero, and `rank.queue.value` (the queue
//! string inside the `{value, confidence}` object). Rust then folds those
//! groups by queue bucket and filled role. `group_by=queue` and
//! `group_by=role` fold once more, adding sums and counts before dividing,
//! so the averages are means of games.
//!
//! `list_personal_matches_scoped` is the match list with the same buckets
//! applied in SQL, so paging stays on the filtered set.

use std::collections::BTreeMap;

use serde::Deserialize;
use surrealdb_types::SurrealValue;

use super::{
    bind_queue_scope, bind_season, bind_stat_caps, queue_scope_sql, season_filter, SeasonWindow,
    StatsQueueScope, DEATHS_PLAUSIBLE_SQL, ELIMS_PLAUSIBLE_SQL,
};
use crate::queries::ow_accounts::{account_scope_sql, bind_account_scope, StatsAccountScope};
use crate::{with_timeout, Database, DbResult};
use scuffed_types::{
    filled_role_hero_keys, BreakdownGroupBy, BreakdownQueue, BreakdownStats, HeroRole,
};

const DAMAGE_INCLUDED_SQL: &str = "suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'dmg')";
const HEALING_INCLUDED_SQL: &str = "suspect_fields IS NONE OR NOT (suspect_fields CONTAINS 'h')";

/// Filled role: a recognized stored role, or an empty/unrecognized one whose
/// hero is currently that role. The three labels and the hero list are bound,
/// never interpolated.
const ROLE_FILTER_SQL: &str = " AND (string::lowercase(string::trim(role)) = $role_label OR (string::lowercase(string::trim(role)) NOT IN ['tank', 'damage', 'support'] AND string::lowercase(string::trim(hero)) IN $role_heroes))";

fn sum_and_count(column: &str, predicate: &str) -> String {
    format!(
        "<float>math::sum(IF {predicate} THEN {column} ELSE 0 END) AS {column}_sum, \
         math::sum(IF {predicate} THEN 1 ELSE 0 END) AS {column}_n"
    )
}

fn mean(sum: f64, n: u32) -> f64 {
    if n == 0 {
        0.0
    } else {
        sum / f64::from(n)
    }
}

fn role_label(role: HeroRole) -> &'static str {
    match role {
        HeroRole::Tank => "tank",
        HeroRole::Damage => "damage",
        HeroRole::Support => "support",
    }
}

/// One (stored role, hero, raw queue value) group. Sums and counts only
/// cover values the plain role averages include, so folding groups gives
/// the same means.
#[derive(Debug, Clone, Default, Deserialize, SurrealValue)]
struct BreakdownSourceRow {
    #[serde(default)]
    role: String,
    #[serde(default)]
    hero: String,
    /// `rank.queue.value`. Missing when the game has no queue string.
    #[serde(default)]
    #[surreal(default)]
    queue_raw: Option<serde_json::Value>,
    matches: u32,
    wins: u32,
    losses: u32,
    draws: u32,
    elims_sum: f64,
    elims_n: u32,
    deaths_sum: f64,
    deaths_n: u32,
    damage_sum: f64,
    damage_n: u32,
    healing_sum: f64,
    healing_n: u32,
}

#[derive(Default)]
struct Totals {
    matches: u32,
    wins: u32,
    losses: u32,
    draws: u32,
    elims_sum: f64,
    elims_n: u32,
    deaths_sum: f64,
    deaths_n: u32,
    damage_sum: f64,
    damage_n: u32,
    healing_sum: f64,
    healing_n: u32,
}

impl Totals {
    fn add(&mut self, row: &BreakdownSourceRow) {
        self.matches += row.matches;
        self.wins += row.wins;
        self.losses += row.losses;
        self.draws += row.draws;
        self.elims_sum += row.elims_sum;
        self.elims_n += row.elims_n;
        self.deaths_sum += row.deaths_sum;
        self.deaths_n += row.deaths_n;
        self.damage_sum += row.damage_sum;
        self.damage_n += row.damage_n;
        self.healing_sum += row.healing_sum;
        self.healing_n += row.healing_n;
    }

    fn into_stats(self, queue: Option<BreakdownQueue>, role: Option<String>) -> BreakdownStats {
        BreakdownStats {
            queue,
            role,
            matches: self.matches,
            wins: self.wins,
            losses: self.losses,
            draws: self.draws,
            avg_elims: mean(self.elims_sum, self.elims_n),
            avg_deaths: mean(self.deaths_sum, self.deaths_n),
            avg_damage: mean(self.damage_sum, self.damage_n),
            avg_healing: mean(self.healing_sum, self.healing_n),
        }
    }
}

/// Inner row carries `queue_raw` as its own field so the outer `GROUP BY`
/// key is that field. SurrealDB 3.2 collects a bare `rank.queue.value`
/// projection into an array when it is not itself the group key.
fn breakdown_sql(
    season: Option<SeasonWindow>,
    scope: StatsQueueScope,
    accounts: &StatsAccountScope,
) -> String {
    let sums = [
        sum_and_count("elims", ELIMS_PLAUSIBLE_SQL),
        sum_and_count("deaths", DEATHS_PLAUSIBLE_SQL),
        sum_and_count("damage", DAMAGE_INCLUDED_SQL),
        sum_and_count("healing", HEALING_INCLUDED_SQL),
    ]
    .join(", ");
    format!(
        r#"
        SELECT
            role,
            hero,
            queue_raw,
            count() AS matches,
            math::sum(IF outcome = 'victory' THEN 1 ELSE 0 END) AS wins,
            math::sum(IF outcome = 'defeat' THEN 1 ELSE 0 END) AS losses,
            math::sum(IF outcome = 'draw' THEN 1 ELSE 0 END) AS draws,
            {sums}
        FROM (
            SELECT
                role,
                hero,
                outcome,
                elims,
                deaths,
                damage,
                healing,
                suspect_fields,
                rank.queue.value AS queue_raw
            FROM personal_match
            WHERE member_id = $mid{season}{queue}{account}
        )
        GROUP BY role, hero, queue_raw
        "#,
        season = season_filter(season),
        queue = queue_scope_sql(scope),
        account = account_scope_sql(accounts),
    )
}

fn fold_key(
    row: &BreakdownSourceRow,
    group_by: BreakdownGroupBy,
) -> (Option<BreakdownQueue>, Option<String>) {
    let queue = group_by
        .includes_queue()
        .then(|| BreakdownQueue::from_stored_queue_value(row.queue_raw.as_ref()));
    let role = group_by
        .includes_role()
        .then(|| scuffed_types::filled_role_label(&row.role, &row.hero));
    (queue, role)
}

fn fold_breakdown(
    rows: Vec<BreakdownSourceRow>,
    group_by: BreakdownGroupBy,
) -> Vec<BreakdownStats> {
    let mut by_key: BTreeMap<(Option<BreakdownQueue>, Option<String>), Totals> = BTreeMap::new();
    for row in rows {
        let key = fold_key(&row, group_by);
        by_key.entry(key).or_default().add(&row);
    }
    let mut out: Vec<BreakdownStats> = by_key
        .into_iter()
        .map(|((queue, role), totals)| totals.into_stats(queue, role))
        .collect();
    out.sort_by(|a, b| {
        b.matches
            .cmp(&a.matches)
            .then_with(|| {
                a.queue
                    .map(BreakdownQueue::as_str)
                    .unwrap_or("")
                    .cmp(b.queue.map(BreakdownQueue::as_str).unwrap_or(""))
            })
            .then_with(|| {
                a.role
                    .as_deref()
                    .unwrap_or("")
                    .cmp(b.role.as_deref().unwrap_or(""))
            })
    });
    out
}

fn list_sql(
    season: Option<SeasonWindow>,
    scope: StatsQueueScope,
    role: Option<HeroRole>,
    accounts: &StatsAccountScope,
) -> String {
    format!(
        "SELECT * FROM personal_match WHERE member_id = $mid{season}{queue}{role}{account} ORDER BY played_at DESC LIMIT $lim START $off",
        season = season_filter(season),
        queue = queue_scope_sql(scope),
        role = if role.is_some() { ROLE_FILTER_SQL } else { "" },
        account = account_scope_sql(accounts),
    )
}

impl Database {
    /// Per queue and filled role for one member. Read only.
    ///
    /// `group_by` chooses the fold. Season window matches
    /// [`Database::get_filled_role_stats_in`]. `group_by` of role, over the
    /// same window, is that query: queues are summed into the filled role.
    pub async fn get_stats_breakdown_in(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        group_by: BreakdownGroupBy,
        scope: StatsQueueScope,
    ) -> DbResult<Vec<BreakdownStats>> {
        self.get_stats_breakdown_scoped(member_id, season, group_by, scope, &StatsAccountScope::All)
            .await
    }

    pub async fn get_stats_breakdown_scoped(
        &self,
        member_id: &str,
        season: Option<SeasonWindow>,
        group_by: BreakdownGroupBy,
        scope: StatsQueueScope,
        accounts: &StatsAccountScope,
    ) -> DbResult<Vec<BreakdownStats>> {
        with_timeout(async {
            let mut q = self
                .client
                .query(breakdown_sql(season, scope, accounts))
                .bind(("mid", member_id.to_string()));
            q = bind_stat_caps(q);
            q = bind_season(q, season);
            q = bind_queue_scope(q, scope);
            q = bind_account_scope(q, accounts);
            let mut result = q.await?;
            let rows: Vec<BreakdownSourceRow> = result.take(0)?;
            Ok(fold_breakdown(rows, group_by))
        })
        .await
    }

    /// [`Database::list_personal_matches_in`] plus a queue scope and an
    /// optional filled role filter. [`StatsQueueScope::All`] with no role is
    /// that query, including the extra row used for paging. Filters are
    /// fixed SQL fragments with bound values, applied before `LIMIT` /
    /// `START`.
    pub async fn list_personal_matches_scoped(
        &self,
        member_id: &str,
        limit: u32,
        offset: u32,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
        role: Option<HeroRole>,
    ) -> DbResult<Vec<crate::types::PersonalMatch>> {
        self.list_personal_matches_account_scoped(
            member_id,
            limit,
            offset,
            season,
            scope,
            role,
            &StatsAccountScope::All,
        )
        .await
    }

    pub async fn list_personal_matches_account_scoped(
        &self,
        member_id: &str,
        limit: u32,
        offset: u32,
        season: Option<SeasonWindow>,
        scope: StatsQueueScope,
        role: Option<HeroRole>,
        accounts: &StatsAccountScope,
    ) -> DbResult<Vec<crate::types::PersonalMatch>> {
        with_timeout(async {
            let fetch = limit + 1;
            let mut q = self
                .client
                .query(list_sql(season, scope, role, accounts))
                .bind(("mid", member_id.to_string()))
                .bind(("lim", fetch))
                .bind(("off", offset));
            q = bind_season(q, season);
            q = bind_queue_scope(q, scope);
            q = bind_account_scope(q, accounts);
            if let Some(role) = role {
                q = q
                    .bind(("role_label", role_label(role).to_string()))
                    .bind(("role_heroes", filled_role_hero_keys(role)));
            }
            let mut result = q.await?;
            let matches: Vec<super::DbPersonalMatch> = result.take(0)?;
            Ok(matches
                .into_iter()
                .map(super::db_to_personal_match)
                .collect())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::run_migrations;
    use crate::types::PersonalMatch;
    use chrono::{TimeZone, Utc};
    use scuffed_types::{BreakdownGroupBy, BreakdownQueue, MatchRank, RankField, RankQueue};

    async fn test_db() -> Database {
        let db = Database::connect_memory().await.unwrap();
        run_migrations(&db.client).await.unwrap();
        db
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }

    fn queue_rank(queue: RankQueue) -> MatchRank {
        MatchRank {
            queue: RankField {
                value: Some(queue),
                confidence: Some(1.0),
            },
            ..MatchRank::default()
        }
    }

    fn null_queue_rank() -> MatchRank {
        MatchRank {
            rank_recognizer: Some("rank-v1".into()),
            ..MatchRank::default()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn game(
        member: &str,
        sid: &str,
        hero: &str,
        role: &str,
        outcome: &str,
        elims: u32,
        deaths: u32,
        damage: u32,
        healing: u32,
        played: chrono::DateTime<Utc>,
        rank: Option<MatchRank>,
    ) -> PersonalMatch {
        PersonalMatch {
            id: String::new(),
            member_id: member.into(),
            session_id: sid.into(),
            hero: hero.into(),
            map_name: "Oasis".into(),
            game_mode: "control".into(),
            role: role.into(),
            outcome: outcome.into(),
            elims,
            deaths,
            assists: 0,
            damage,
            healing,
            mitigation: 0,
            played_at: played,
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank,
            account_id: None,
            account: None,
        }
    }

    async fn set_queue_value(db: &Database, sid: &str, value: &str) {
        db.client
            .query(
                "UPDATE personal_match SET rank = { queue: { value: $q, confidence: 1.0 } } WHERE session_id = $sid",
            )
            .bind(("q", value.to_string()))
            .bind(("sid", sid.to_string()))
            .await
            .unwrap()
            .check()
            .unwrap();
    }

    async fn set_queue_numeric(db: &Database, sid: &str, value: i64) {
        db.client
            .query(
                "UPDATE personal_match SET rank = { queue: { value: $q, confidence: 1.0 } } WHERE session_id = $sid",
            )
            .bind(("q", value))
            .bind(("sid", sid.to_string()))
            .await
            .unwrap()
            .check()
            .unwrap();
    }

    fn window() -> SeasonWindow {
        (
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap(),
        )
    }

    fn in_season() -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 3, 15, 20, 0, 0).unwrap()
    }

    fn row<'a>(
        rows: &'a [BreakdownStats],
        queue: Option<&str>,
        role: Option<&str>,
    ) -> &'a BreakdownStats {
        rows.iter()
            .find(|r| r.queue.map(BreakdownQueue::as_str) == queue && r.role.as_deref() == role)
            .unwrap_or_else(|| panic!("missing queue={queue:?} role={role:?} in {rows:?}"))
    }

    fn keys(rows: &[BreakdownStats]) -> Vec<(Option<&str>, Option<&str>, u32)> {
        rows.iter()
            .map(|r| {
                (
                    r.queue.map(BreakdownQueue::as_str),
                    r.role.as_deref(),
                    r.matches,
                )
            })
            .collect()
    }

    /// Queues stay split, including 5v5 versus 6v6, none, and unknown.
    /// Empty and garbage roles fill from the hero. A recognized stored role
    /// is kept. The role fold matches `/me/roles` inside the season window.
    #[tokio::test]
    async fn breakdown_folds_queue_and_filled_role() {
        let db = test_db().await;
        let at = in_season();
        let member = "bd";
        let rows = vec![
            game(
                member,
                "d5a",
                "Cassidy",
                "Damage",
                "victory",
                10,
                2,
                1000,
                0,
                at,
                Some(queue_rank(RankQueue::Role5v5)),
            ),
            game(
                member,
                "d5b",
                "Sombra",
                "Damage",
                "defeat",
                6,
                4,
                2000,
                0,
                at,
                Some(queue_rank(RankQueue::Role5v5)),
            ),
            game(
                member,
                "d6",
                "Reaper",
                "",
                "victory",
                8,
                1,
                800,
                0,
                at,
                Some(queue_rank(RankQueue::Role6v6)),
            ),
            game(
                member,
                "t6",
                "Reaper",
                "tank",
                "draw",
                2,
                2,
                400,
                0,
                at,
                Some(queue_rank(RankQueue::Role6v6)),
            ),
            game(
                member,
                "topen",
                "Reinhardt",
                "dps",
                "defeat",
                4,
                3,
                1500,
                0,
                at,
                Some(queue_rank(RankQueue::Open5v5)),
            ),
            game(
                member,
                "sopen",
                "Ana",
                "Support",
                "victory",
                9,
                1,
                900,
                7000,
                at,
                Some(queue_rank(RankQueue::Open6v6)),
            ),
            game(
                member,
                "sunk",
                "Ana",
                "Support",
                "draw",
                3,
                1,
                300,
                1000,
                at,
                Some(queue_rank(RankQueue::Unknown)),
            ),
            game(
                member, "sraw", "Kiriko", "Support", "victory", 5, 2, 500, 2000, at, None,
            ),
            game(
                member, "tnone", "Winston", "Tank", "defeat", 7, 5, 2500, 0, at, None,
            ),
            game(
                member,
                "tnull",
                "Winston",
                "Tank",
                "victory",
                1,
                1,
                100,
                0,
                at,
                Some(null_queue_rank()),
            ),
            game(
                member, "uhero", "Unknown", "", "draw", 1, 1, 50, 0, at, None,
            ),
            game(
                member,
                "outside",
                "Ana",
                "Support",
                "victory",
                40,
                1,
                4000,
                4000,
                Utc.with_ymd_and_hms(2025, 12, 1, 20, 0, 0).unwrap(),
                Some(queue_rank(RankQueue::Role5v5)),
            ),
        ];
        db.upsert_personal_matches(member, &rows).await.unwrap();
        set_queue_value(&db, "sraw", "role_7v7").await;

        let both = db
            .get_stats_breakdown_in(
                member,
                Some(window()),
                BreakdownGroupBy::QueueAndRole,
                StatsQueueScope::All,
            )
            .await
            .unwrap();
        assert_eq!(
            keys(&both),
            vec![
                (Some("none"), Some("Tank"), 2),
                (Some("role_5v5"), Some("Damage"), 2),
                (Some("unknown"), Some("Support"), 2),
                (Some("none"), Some(""), 1),
                (Some("open_5v5"), Some("Tank"), 1),
                (Some("open_6v6"), Some("Support"), 1),
                (Some("role_6v6"), Some("Damage"), 1),
                (Some("role_6v6"), Some("Tank"), 1),
            ]
        );
        let role_5 = row(&both, Some("role_5v5"), Some("Damage"));
        assert_eq!((role_5.wins, role_5.losses, role_5.draws), (1, 1, 0));
        close(role_5.avg_elims, 8.0);
        let unknown = row(&both, Some("unknown"), Some("Support"));
        assert_eq!((unknown.wins, unknown.draws), (1, 1));
        close(unknown.avg_elims, 4.0);
        let none_tank = row(&both, Some("none"), Some("Tank"));
        assert_eq!((none_tank.wins, none_tank.losses), (1, 1));
        close(none_tank.avg_elims, 4.0);
        assert_eq!(row(&both, Some("role_6v6"), Some("Damage")).matches, 1);
        assert_eq!(row(&both, Some("role_6v6"), Some("Tank")).draws, 1);

        let by_queue = db
            .get_stats_breakdown_in(
                member,
                Some(window()),
                BreakdownGroupBy::Queue,
                StatsQueueScope::All,
            )
            .await
            .unwrap();
        assert!(by_queue.iter().all(|r| r.role.is_none()));
        assert_eq!(
            keys(&by_queue),
            vec![
                (Some("none"), None, 3),
                (Some("role_5v5"), None, 2),
                (Some("role_6v6"), None, 2),
                (Some("unknown"), None, 2),
                (Some("open_5v5"), None, 1),
                (Some("open_6v6"), None, 1),
            ]
        );

        let by_role = db
            .get_stats_breakdown_in(
                member,
                Some(window()),
                BreakdownGroupBy::Role,
                StatsQueueScope::All,
            )
            .await
            .unwrap();
        assert!(by_role.iter().all(|r| r.queue.is_none()));
        let plain = db
            .get_filled_role_stats_in(member, Some(window()), StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(by_role.len(), plain.len());
        for (got, expect) in by_role.iter().zip(plain.iter()) {
            assert_eq!(got.role.as_deref(), Some(expect.role.as_str()));
            assert_eq!(
                (got.matches, got.wins, got.losses, got.draws),
                (expect.matches, expect.wins, expect.losses, expect.draws)
            );
            close(got.avg_elims, expect.avg_elims);
            close(got.avg_deaths, expect.avg_deaths);
            close(got.avg_damage, expect.avg_damage);
            close(got.avg_healing, expect.avg_healing);
        }
        assert_eq!(
            keys(&by_role),
            vec![
                (None, Some("Tank"), 4),
                (None, Some("Damage"), 3),
                (None, Some("Support"), 3),
                (None, Some(""), 1),
            ]
        );

        let all_time = db
            .get_stats_breakdown_in(member, None, BreakdownGroupBy::Role, StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(row(&all_time, None, Some("Support")).matches, 4);
        let empty = Some((
            Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2024, 6, 1, 0, 0, 0).unwrap(),
        ));
        assert!(db
            .get_stats_breakdown_in(
                member,
                empty,
                BreakdownGroupBy::QueueAndRole,
                StatsQueueScope::All,
            )
            .await
            .unwrap()
            .is_empty());
    }

    /// Suspect and implausible counters stay out of the averages. Folding
    /// to one queue adds the sums and counts, then divides, so the mean is
    /// not the mean of the per-role means.
    #[tokio::test]
    async fn breakdown_true_means_skip_suspect_and_implausible() {
        let db = test_db().await;
        let at = in_season();
        let member = "mean";
        let rank = Some(queue_rank(RankQueue::Role5v5));
        let mut bad = game(
            member,
            "bad",
            "Cassidy",
            "Damage",
            "victory",
            200,
            9,
            4000,
            800,
            at,
            rank.clone(),
        );
        bad.suspect_fields = vec!["h".into(), "d".into()];
        let mut outside = game(
            member,
            "old",
            "Cassidy",
            "Damage",
            "victory",
            10,
            1,
            10,
            10,
            Utc.with_ymd_and_hms(2025, 6, 1, 0, 0, 0).unwrap(),
            rank.clone(),
        );
        outside.suspect_fields.clear();
        db.upsert_personal_matches(
            member,
            &[
                game(
                    member,
                    "d1",
                    "Cassidy",
                    "Damage",
                    "victory",
                    10,
                    2,
                    1000,
                    100,
                    at,
                    rank.clone(),
                ),
                game(
                    member,
                    "d2",
                    "Cassidy",
                    "Damage",
                    "defeat",
                    30,
                    4,
                    3000,
                    300,
                    at,
                    rank.clone(),
                ),
                game(
                    member,
                    "s1",
                    "Ana",
                    "Support",
                    "draw",
                    0,
                    6,
                    500,
                    9000,
                    at,
                    rank.clone(),
                ),
                bad,
                outside,
            ],
        )
        .await
        .unwrap();

        let season = Some(window());
        let both = db
            .get_stats_breakdown_in(
                member,
                season,
                BreakdownGroupBy::QueueAndRole,
                StatsQueueScope::All,
            )
            .await
            .unwrap();
        let damage = row(&both, Some("role_5v5"), Some("Damage"));
        assert_eq!(damage.matches, 3);
        close(damage.avg_elims, 20.0);
        close(damage.avg_deaths, 3.0);
        close(damage.avg_healing, 200.0);
        close(damage.avg_damage, 8000.0 / 3.0);
        let support = row(&both, Some("role_5v5"), Some("Support"));
        assert_eq!(support.matches, 1);
        close(support.avg_elims, 0.0);

        let by_queue = db
            .get_stats_breakdown_in(
                member,
                season,
                BreakdownGroupBy::Queue,
                StatsQueueScope::All,
            )
            .await
            .unwrap();
        assert_eq!(by_queue.len(), 1);
        let queue = &by_queue[0];
        assert_eq!(queue.queue, Some(BreakdownQueue::Role5v5));
        assert!(queue.role.is_none());
        assert_eq!(
            (queue.matches, queue.wins, queue.losses, queue.draws),
            (4, 2, 1, 1)
        );
        close(queue.avg_elims, 40.0 / 3.0);
        close(queue.avg_deaths, 4.0);
        close(queue.avg_damage, 2125.0);
        close(queue.avg_healing, 9400.0 / 3.0);
        let averaged_averages = (damage.avg_elims + support.avg_elims) / 2.0;
        assert!(
            (queue.avg_elims - averaged_averages).abs() > 1.0,
            "queue mean {0} must not be the mean of role means {averaged_averages}",
            queue.avg_elims
        );

        let by_role = db
            .get_stats_breakdown_in(member, season, BreakdownGroupBy::Role, StatsQueueScope::All)
            .await
            .unwrap();
        let plain = db
            .get_filled_role_stats_in(member, season, StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(by_role.len(), plain.len());
        for (got, expect) in by_role.iter().zip(plain.iter()) {
            assert_eq!(got.role.as_deref(), Some(expect.role.as_str()));
            close(got.avg_elims, expect.avg_elims);
            close(got.avg_deaths, expect.avg_deaths);
            close(got.avg_damage, expect.avg_damage);
            close(got.avg_healing, expect.avg_healing);
            assert_eq!(got.matches, expect.matches);
        }

        let all_time = db
            .get_stats_breakdown_in(member, None, BreakdownGroupBy::Queue, StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(all_time[0].matches, 5);
        close(all_time[0].avg_elims, 12.5);
    }

    fn sids(rows: &[PersonalMatch]) -> Vec<&str> {
        rows.iter().map(|r| r.session_id.as_str()).collect()
    }

    /// Queue and filled-role filters run in SQL. Paging walks the filtered
    /// set. Omitting both filters matches the unfiltered list.
    #[tokio::test]
    async fn match_list_filters_queue_and_filled_role_before_paging() {
        let db = test_db().await;
        let member = "flt";
        let at = |hour: u32| Utc.with_ymd_and_hms(2026, 7, 1, hour, 0, 0).unwrap();
        db.upsert_personal_matches(
            member,
            &[
                game(
                    member,
                    "filled",
                    "Reaper",
                    "",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(20),
                    Some(queue_rank(RankQueue::Role6v6)),
                ),
                game(
                    member,
                    "kept",
                    "Ana",
                    "Damage",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(19),
                    Some(queue_rank(RankQueue::Role6v6)),
                ),
                game(
                    member,
                    "older",
                    "Cassidy",
                    "Damage",
                    "defeat",
                    1,
                    1,
                    1,
                    0,
                    at(16),
                    Some(queue_rank(RankQueue::Role6v6)),
                ),
                game(
                    member,
                    "stored-support",
                    "Reaper",
                    "Support",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(17),
                    Some(queue_rank(RankQueue::Role6v6)),
                ),
                game(
                    member,
                    "spaced-tank",
                    "Ana",
                    " Tank ",
                    "draw",
                    1,
                    1,
                    1,
                    0,
                    at(15),
                    Some(queue_rank(RankQueue::Role6v6)),
                ),
                game(
                    member,
                    "other-queue",
                    "Reaper",
                    "Damage",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(21),
                    Some(queue_rank(RankQueue::Role5v5)),
                ),
                game(
                    member,
                    "no-rank",
                    "Ana",
                    "Damage",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(14),
                    None,
                ),
                game(
                    member,
                    "raw-unknown",
                    "Ana",
                    "Damage",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(13),
                    None,
                ),
            ],
        )
        .await
        .unwrap();
        set_queue_value(&db, "raw-unknown", "role_7v7").await;

        let damage = Some(HeroRole::Damage);
        let queue = StatsQueueScope::Only(BreakdownQueue::Role6v6);
        let page = db
            .list_personal_matches_scoped(member, 2, 0, None, queue, damage)
            .await
            .unwrap();
        assert_eq!(sids(&page), vec!["filled", "kept", "older"]);
        let next = db
            .list_personal_matches_scoped(member, 2, 2, None, queue, damage)
            .await
            .unwrap();
        assert_eq!(sids(&next), vec!["older"]);

        let support = db
            .list_personal_matches_scoped(member, 10, 0, None, queue, Some(HeroRole::Support))
            .await
            .unwrap();
        assert_eq!(sids(&support), vec!["stored-support"]);
        let tank = db
            .list_personal_matches_scoped(member, 10, 0, None, queue, Some(HeroRole::Tank))
            .await
            .unwrap();
        assert_eq!(sids(&tank), vec!["spaced-tank"]);

        let only_5 = db
            .list_personal_matches_scoped(
                member,
                10,
                0,
                None,
                StatsQueueScope::Only(BreakdownQueue::Role5v5),
                None,
            )
            .await
            .unwrap();
        assert_eq!(sids(&only_5), vec!["other-queue"]);
        let none = db
            .list_personal_matches_scoped(
                member,
                10,
                0,
                None,
                StatsQueueScope::Only(BreakdownQueue::None),
                None,
            )
            .await
            .unwrap();
        assert_eq!(sids(&none), vec!["no-rank"]);
        let unknown = db
            .list_personal_matches_scoped(
                member,
                10,
                0,
                None,
                StatsQueueScope::Only(BreakdownQueue::Unknown),
                None,
            )
            .await
            .unwrap();
        assert_eq!(sids(&unknown), vec!["raw-unknown"]);

        let plain = db
            .list_personal_matches_in(member, 20, 0, None)
            .await
            .unwrap();
        let scoped = db
            .list_personal_matches_scoped(member, 20, 0, None, StatsQueueScope::All, None)
            .await
            .unwrap();
        assert_eq!(sids(&plain), sids(&scoped));
        assert_eq!(plain.len(), 8);
    }

    /// Empty stored role plus a folded hero alias still matches `?role=`.
    /// `Soldier 76` fills Damage and `wrecking_ball` fills Tank, the same
    /// way `/me/roles` counts them.
    #[tokio::test]
    async fn match_list_role_filter_matches_folded_hero_aliases() {
        let db = test_db().await;
        let member = "alias";
        let at = |hour: u32| Utc.with_ymd_and_hms(2026, 7, 1, hour, 0, 0).unwrap();
        db.upsert_personal_matches(
            member,
            &[
                game(
                    member,
                    "soldier-alias",
                    "Soldier 76",
                    "",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(20),
                    Some(queue_rank(RankQueue::Role5v5)),
                ),
                game(
                    member,
                    "wrecking-alias",
                    "wrecking_ball",
                    "",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(19),
                    Some(queue_rank(RankQueue::Role5v5)),
                ),
                game(
                    member,
                    "ana-support",
                    "Ana",
                    "",
                    "victory",
                    1,
                    1,
                    1,
                    0,
                    at(18),
                    Some(queue_rank(RankQueue::Role5v5)),
                ),
            ],
        )
        .await
        .unwrap();

        let damage = db
            .list_personal_matches_scoped(
                member,
                10,
                0,
                None,
                StatsQueueScope::All,
                Some(HeroRole::Damage),
            )
            .await
            .unwrap();
        assert_eq!(sids(&damage), vec!["soldier-alias"]);

        let tank = db
            .list_personal_matches_scoped(
                member,
                10,
                0,
                None,
                StatsQueueScope::All,
                Some(HeroRole::Tank),
            )
            .await
            .unwrap();
        assert_eq!(sids(&tank), vec!["wrecking-alias"]);

        let support = db
            .list_personal_matches_scoped(
                member,
                10,
                0,
                None,
                StatsQueueScope::All,
                Some(HeroRole::Support),
            )
            .await
            .unwrap();
        assert_eq!(sids(&support), vec!["ana-support"]);
    }

    /// A numeric `rank.queue.value` is not a queue string, so the
    /// `type::is_string(...) = false` arm puts the game in `none`.
    #[tokio::test]
    async fn numeric_queue_value_lands_in_none() {
        let db = test_db().await;
        let member = "numq";
        let at = in_season();
        db.upsert_personal_matches(
            member,
            &[
                game(
                    member,
                    "numeric-queue",
                    "Ana",
                    "Support",
                    "victory",
                    4,
                    1,
                    100,
                    200,
                    at,
                    None,
                ),
                game(
                    member,
                    "string-queue",
                    "Reaper",
                    "Damage",
                    "defeat",
                    3,
                    2,
                    80,
                    0,
                    at,
                    Some(queue_rank(RankQueue::Role5v5)),
                ),
            ],
        )
        .await
        .unwrap();
        set_queue_numeric(&db, "numeric-queue", 5).await;

        let none = db
            .list_personal_matches_scoped(
                member,
                10,
                0,
                None,
                StatsQueueScope::Only(BreakdownQueue::None),
                None,
            )
            .await
            .unwrap();
        assert_eq!(sids(&none), vec!["numeric-queue"]);

        let both = db
            .get_stats_breakdown_in(member, None, BreakdownGroupBy::Queue, StatsQueueScope::All)
            .await
            .unwrap();
        assert_eq!(row(&both, Some("none"), None).matches, 1);
        assert_eq!(row(&both, Some("role_5v5"), None).matches, 1);
    }
}
