//! Queue filter tests for personal stats reads.

use super::{SeasonWindow, StatsQueueScope};
use crate::migrations::run_migrations;
use crate::types::PersonalMatch;
use crate::Database;
use chrono::{TimeZone, Utc};
use scuffed_types::{BreakdownGroupBy, BreakdownQueue, MatchRank, RankField, RankQueue};

async fn test_db() -> Database {
    let db = Database::connect_memory().await.unwrap();
    run_migrations(&db.client).await.unwrap();
    db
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

#[allow(clippy::too_many_arguments)]
fn game(
    member: &str,
    sid: &str,
    hero: &str,
    map_name: &str,
    role: &str,
    outcome: &str,
    elims: u32,
    played: chrono::DateTime<Utc>,
    rank: Option<MatchRank>,
) -> PersonalMatch {
    PersonalMatch {
        id: String::new(),
        member_id: member.into(),
        session_id: sid.into(),
        hero: hero.into(),
        map_name: map_name.into(),
        game_mode: "control".into(),
        role: role.into(),
        outcome: outcome.into(),
        elims,
        deaths: 2,
        assists: 0,
        damage: 1000,
        healing: 500,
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

fn in_season() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 3, 15, 20, 0, 0).unwrap()
}

fn outside_season() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2025, 12, 1, 20, 0, 0).unwrap()
}

fn window() -> SeasonWindow {
    (
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap(),
    )
}

async fn seed(db: &Database, member: &str) {
    db.upsert_personal_matches(
        member,
        &[
            game(
                member,
                "comp",
                "Ana",
                "Oasis",
                "Support",
                "victory",
                10,
                in_season(),
                Some(queue_rank(RankQueue::Role5v5)),
            ),
            game(
                member,
                "qp",
                "Reaper",
                "Ilios",
                "Damage",
                "defeat",
                8,
                in_season(),
                Some(queue_rank(RankQueue::QuickPlayRole6v6)),
            ),
            game(
                member,
                "qp-fallback",
                "Cassidy",
                "Lijiang Tower",
                "Damage",
                "draw",
                4,
                in_season(),
                Some(queue_rank(RankQueue::QuickPlay)),
            ),
            game(
                member,
                "stadium",
                "Winston",
                "Busan",
                "Tank",
                "victory",
                20,
                in_season(),
                Some(queue_rank(RankQueue::Stadium)),
            ),
            game(
                member,
                "stadium-comp",
                "D.Va",
                "Nepal",
                "Tank",
                "defeat",
                6,
                in_season(),
                Some(queue_rank(RankQueue::StadiumComp)),
            ),
            game(
                member,
                "none",
                "Mercy",
                "Oasis",
                "Support",
                "victory",
                3,
                in_season(),
                None,
            ),
            game(
                member,
                "raw-unknown",
                "Kiriko",
                "Oasis",
                "Support",
                "defeat",
                5,
                in_season(),
                None,
            ),
            game(
                member,
                "old-comp",
                "Ana",
                "Oasis",
                "Support",
                "victory",
                40,
                outside_season(),
                Some(queue_rank(RankQueue::Role5v5)),
            ),
            game(
                member,
                "old-stadium",
                "Winston",
                "Busan",
                "Tank",
                "victory",
                30,
                outside_season(),
                Some(queue_rank(RankQueue::StadiumQp)),
            ),
        ],
    )
    .await
    .unwrap();
    set_queue_value(db, "raw-unknown", "role_7v7").await;
}

fn hero_matches(rows: &[crate::types::HeroStats], hero: &str) -> u32 {
    rows.iter()
        .find(|row| row.hero == hero)
        .map(|row| row.matches)
        .unwrap_or(0)
}

fn role_matches(rows: &[scuffed_types::RoleStats], role: &str) -> u32 {
    rows.iter()
        .find(|row| row.role == role)
        .map(|row| row.matches)
        .unwrap_or(0)
}

fn map_matches(rows: &[crate::types::MapStats], map_name: &str) -> u32 {
    rows.iter()
        .find(|row| row.map_name == map_name)
        .map(|row| row.matches)
        .unwrap_or(0)
}

/// Omitted queue on main averages drops Stadium. Explicit Stadium, Comp,
/// Quick Play, unknown, and none each keep only that bucket. Season still
/// applies on top of the queue filter.
#[tokio::test]
async fn queue_filter_covers_overview_heroes_roles_maps_and_breakdown() {
    let db = test_db().await;
    let member = "qf";
    seed(&db, member).await;
    let season = Some(window());

    let all = db
        .get_personal_stats_in(member, season, StatsQueueScope::All)
        .await
        .unwrap();
    assert_eq!(all.total_matches, 7);

    let main = db
        .get_personal_stats_in(member, season, StatsQueueScope::Main)
        .await
        .unwrap();
    assert_eq!(
        main.total_matches, 5,
        "Stadium games stay out of main averages"
    );
    assert_eq!((main.wins, main.losses, main.draws), (2, 2, 1));

    let stadium = db
        .get_personal_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::Stadium),
        )
        .await
        .unwrap();
    assert_eq!(stadium.total_matches, 1);
    assert_eq!(stadium.wins, 1);

    let stadium_comp = db
        .get_personal_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::StadiumComp),
        )
        .await
        .unwrap();
    assert_eq!(stadium_comp.total_matches, 1);

    let comp = db
        .get_personal_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::Role5v5),
        )
        .await
        .unwrap();
    assert_eq!(comp.total_matches, 1);

    let qp = db
        .get_personal_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::QuickPlayRole6v6),
        )
        .await
        .unwrap();
    assert_eq!(qp.total_matches, 1);

    let qp_fallback = db
        .get_personal_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::QuickPlay),
        )
        .await
        .unwrap();
    assert_eq!(qp_fallback.total_matches, 1);

    let unknown = db
        .get_personal_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::Unknown),
        )
        .await
        .unwrap();
    assert_eq!(unknown.total_matches, 1);

    let none = db
        .get_personal_stats_in(member, season, StatsQueueScope::Only(BreakdownQueue::None))
        .await
        .unwrap();
    assert_eq!(none.total_matches, 1);

    let all_time_main = db
        .get_personal_stats_in(member, None, StatsQueueScope::Main)
        .await
        .unwrap();
    assert_eq!(all_time_main.total_matches, 6);

    let heroes_main = db
        .get_hero_stats_in(member, season, StatsQueueScope::Main)
        .await
        .unwrap();
    assert_eq!(hero_matches(&heroes_main, "Winston"), 0);
    assert_eq!(hero_matches(&heroes_main, "D.Va"), 0);
    assert_eq!(hero_matches(&heroes_main, "Ana"), 1);
    assert_eq!(hero_matches(&heroes_main, "Reaper"), 1);

    let heroes_stadium = db
        .get_hero_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::Stadium),
        )
        .await
        .unwrap();
    assert_eq!(hero_matches(&heroes_stadium, "Winston"), 1);
    assert_eq!(heroes_stadium.len(), 1);

    let heroes_qp = db
        .get_hero_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::QuickPlayRole6v6),
        )
        .await
        .unwrap();
    assert_eq!(hero_matches(&heroes_qp, "Reaper"), 1);

    let roles_main = db
        .get_filled_role_stats_in(member, season, StatsQueueScope::Main)
        .await
        .unwrap();
    assert_eq!(role_matches(&roles_main, "Tank"), 0);
    assert_eq!(role_matches(&roles_main, "Support"), 3);
    assert_eq!(role_matches(&roles_main, "Damage"), 2);

    let roles_plain_main = db
        .get_role_stats_in(member, season, StatsQueueScope::Main)
        .await
        .unwrap();
    assert_eq!(role_matches(&roles_plain_main, "Tank"), 0);

    let roles_stadium = db
        .get_filled_role_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::Stadium),
        )
        .await
        .unwrap();
    assert_eq!(role_matches(&roles_stadium, "Tank"), 1);

    let maps_main = db
        .get_map_stats_in(member, season, StatsQueueScope::Main)
        .await
        .unwrap();
    assert_eq!(map_matches(&maps_main, "Busan"), 0);
    assert_eq!(map_matches(&maps_main, "Nepal"), 0);
    assert_eq!(map_matches(&maps_main, "Oasis"), 3);

    let maps_stadium = db
        .get_map_stats_in(
            member,
            season,
            StatsQueueScope::Only(BreakdownQueue::Stadium),
        )
        .await
        .unwrap();
    assert_eq!(map_matches(&maps_stadium, "Busan"), 1);
    assert_eq!(maps_stadium[0].wins, 1);
    assert_eq!(maps_stadium[0].losses, 0);

    let maps_none = db
        .get_map_stats_in(member, season, StatsQueueScope::Only(BreakdownQueue::None))
        .await
        .unwrap();
    assert_eq!(map_matches(&maps_none, "Oasis"), 1);

    let breakdown_all = db
        .get_stats_breakdown_in(
            member,
            season,
            BreakdownGroupBy::Queue,
            StatsQueueScope::All,
        )
        .await
        .unwrap();
    assert!(breakdown_all
        .iter()
        .any(|row| row.queue == Some(BreakdownQueue::Stadium)));
    assert!(breakdown_all
        .iter()
        .any(|row| row.queue == Some(BreakdownQueue::StadiumComp)));
    assert!(breakdown_all
        .iter()
        .any(|row| row.queue == Some(BreakdownQueue::QuickPlay)));
    assert_eq!(breakdown_all.iter().map(|row| row.matches).sum::<u32>(), 7);

    let breakdown_stadium = db
        .get_stats_breakdown_in(
            member,
            season,
            BreakdownGroupBy::Queue,
            StatsQueueScope::Only(BreakdownQueue::Stadium),
        )
        .await
        .unwrap();
    assert_eq!(breakdown_stadium.len(), 1);
    assert_eq!(breakdown_stadium[0].queue, Some(BreakdownQueue::Stadium));
    assert_eq!(breakdown_stadium[0].matches, 1);

    let listed = db
        .list_personal_matches_scoped(member, 20, 0, season, StatsQueueScope::All, None)
        .await
        .unwrap();
    assert_eq!(
        listed.len(),
        7,
        "omitted queue on the match list keeps Stadium"
    );
}

/// `?queue=competitive` keeps the four Competitive wires and drops Quick
/// Play, Stadium, unknown, and missing queue rows. Omitted `?queue=` on
/// main averages still drops Stadium.
#[tokio::test]
async fn competitive_queue_filter_keeps_four_comp_queues_only() {
    let db = test_db().await;
    let member = "cq";
    db.upsert_personal_matches(
        member,
        &[
            game(
                member,
                "role-5",
                "Ana",
                "Oasis",
                "Support",
                "victory",
                10,
                in_season(),
                Some(queue_rank(RankQueue::Role5v5)),
            ),
            game(
                member,
                "open-5",
                "Mercy",
                "Ilios",
                "Support",
                "defeat",
                8,
                in_season(),
                Some(queue_rank(RankQueue::Open5v5)),
            ),
            game(
                member,
                "role-6",
                "Reaper",
                "Lijiang Tower",
                "Damage",
                "victory",
                12,
                in_season(),
                Some(queue_rank(RankQueue::Role6v6)),
            ),
            game(
                member,
                "open-6",
                "Cassidy",
                "Nepal",
                "Damage",
                "draw",
                6,
                in_season(),
                Some(queue_rank(RankQueue::Open6v6)),
            ),
            game(
                member,
                "qp-role",
                "Tracer",
                "Oasis",
                "Damage",
                "victory",
                9,
                in_season(),
                Some(queue_rank(RankQueue::QuickPlayRole5v5)),
            ),
            game(
                member,
                "qp-open",
                "Genji",
                "Ilios",
                "Damage",
                "defeat",
                7,
                in_season(),
                Some(queue_rank(RankQueue::QuickPlayOpen5v5)),
            ),
            game(
                member,
                "qp-role-6",
                "Soldier: 76",
                "Busan",
                "Damage",
                "victory",
                11,
                in_season(),
                Some(queue_rank(RankQueue::QuickPlayRole6v6)),
            ),
            game(
                member,
                "qp-open-6",
                "Pharah",
                "Nepal",
                "Damage",
                "defeat",
                5,
                in_season(),
                Some(queue_rank(RankQueue::QuickPlayOpen6v6)),
            ),
            game(
                member,
                "qp",
                "Junkrat",
                "Oasis",
                "Damage",
                "victory",
                4,
                in_season(),
                Some(queue_rank(RankQueue::QuickPlay)),
            ),
            game(
                member,
                "stadium",
                "Winston",
                "Busan",
                "Tank",
                "victory",
                20,
                in_season(),
                Some(queue_rank(RankQueue::Stadium)),
            ),
            game(
                member,
                "stadium-comp",
                "D.Va",
                "Nepal",
                "Tank",
                "defeat",
                6,
                in_season(),
                Some(queue_rank(RankQueue::StadiumComp)),
            ),
            game(
                member,
                "stadium-qp",
                "Roadhog",
                "Ilios",
                "Tank",
                "victory",
                3,
                in_season(),
                Some(queue_rank(RankQueue::StadiumQp)),
            ),
            game(
                member,
                "stored-unknown",
                "Kiriko",
                "Oasis",
                "Support",
                "defeat",
                5,
                in_season(),
                Some(queue_rank(RankQueue::Unknown)),
            ),
            game(
                member,
                "none",
                "Lucio",
                "Oasis",
                "Support",
                "victory",
                3,
                in_season(),
                None,
            ),
            game(
                member,
                "raw-unknown",
                "Baptiste",
                "Oasis",
                "Support",
                "defeat",
                2,
                in_season(),
                None,
            ),
        ],
    )
    .await
    .unwrap();
    set_queue_value(&db, "raw-unknown", "role_7v7").await;
    let season = Some(window());

    let competitive = db
        .get_personal_stats_in(member, season, StatsQueueScope::Competitive)
        .await
        .unwrap();
    assert_eq!(competitive.total_matches, 4);
    assert_eq!(
        (competitive.wins, competitive.losses, competitive.draws),
        (2, 1, 1)
    );

    let main = db
        .get_personal_stats_in(member, season, StatsQueueScope::Main)
        .await
        .unwrap();
    assert_eq!(
        main.total_matches, 12,
        "omitted queue on main averages still drops Stadium"
    );

    let heroes = db
        .get_hero_stats_in(member, season, StatsQueueScope::Competitive)
        .await
        .unwrap();
    assert_eq!(hero_matches(&heroes, "Ana"), 1);
    assert_eq!(hero_matches(&heroes, "Mercy"), 1);
    assert_eq!(hero_matches(&heroes, "Reaper"), 1);
    assert_eq!(hero_matches(&heroes, "Cassidy"), 1);
    assert_eq!(hero_matches(&heroes, "Tracer"), 0);
    assert_eq!(hero_matches(&heroes, "Winston"), 0);
    assert_eq!(hero_matches(&heroes, "Kiriko"), 0);
    assert_eq!(hero_matches(&heroes, "Lucio"), 0);
    assert_eq!(heroes.len(), 4);

    let roles = db
        .get_filled_role_stats_in(member, season, StatsQueueScope::Competitive)
        .await
        .unwrap();
    assert_eq!(role_matches(&roles, "Support"), 2);
    assert_eq!(role_matches(&roles, "Damage"), 2);
    assert_eq!(role_matches(&roles, "Tank"), 0);

    let maps = db
        .get_map_stats_in(member, season, StatsQueueScope::Competitive)
        .await
        .unwrap();
    assert_eq!(map_matches(&maps, "Oasis"), 1);
    assert_eq!(map_matches(&maps, "Ilios"), 1);
    assert_eq!(map_matches(&maps, "Lijiang Tower"), 1);
    assert_eq!(map_matches(&maps, "Nepal"), 1);
    assert_eq!(map_matches(&maps, "Busan"), 0);

    let breakdown = db
        .get_stats_breakdown_in(
            member,
            season,
            BreakdownGroupBy::Queue,
            StatsQueueScope::Competitive,
        )
        .await
        .unwrap();
    let queues: Vec<_> = breakdown.iter().map(|row| row.queue).collect();
    assert_eq!(breakdown.iter().map(|row| row.matches).sum::<u32>(), 4);
    assert!(queues.contains(&Some(BreakdownQueue::Role5v5)));
    assert!(queues.contains(&Some(BreakdownQueue::Open5v5)));
    assert!(queues.contains(&Some(BreakdownQueue::Role6v6)));
    assert!(queues.contains(&Some(BreakdownQueue::Open6v6)));
    assert!(!queues.contains(&Some(BreakdownQueue::QuickPlay)));
    assert!(!queues.contains(&Some(BreakdownQueue::Stadium)));
    assert!(!queues.contains(&Some(BreakdownQueue::Unknown)));
    assert!(!queues.contains(&Some(BreakdownQueue::None)));

    let listed = db
        .list_personal_matches_scoped(member, 20, 0, season, StatsQueueScope::Competitive, None)
        .await
        .unwrap();
    let mut sids: Vec<_> = listed.iter().map(|row| row.session_id.as_str()).collect();
    sids.sort_unstable();
    assert_eq!(sids, vec!["open-5", "open-6", "role-5", "role-6"]);
}
