//! Cache-only compact snapshot loop: match count stays one row per game
//! (plus keep-rule extras) and does not grow across thousands of rebuilds
//! with no store writes.

use stat_tracker::storage::{LocalStore, MatchSession, PersonalMatch};
use surrealdb_types::Datetime as SurrealDatetime;

const GAMES: usize = 40;
const ROWS_PER_GAME: usize = 8;
const LOOPS: usize = 2_000;

fn row(game: usize, capture: usize) -> PersonalMatch {
    PersonalMatch {
        id: None,
        hero: "Tracer".into(),
        map_name: "Busan".into(),
        game_mode: "Control".into(),
        role: "Damage".into(),
        outcome: "victory".into(),
        elims: (game + capture) as u32,
        deaths: 1,
        assists: 2,
        damage: 100,
        healing: 0,
        mitigation: 0,
        played_at: SurrealDatetime::from(
            chrono::DateTime::from_timestamp(1_800_000_000 + (game * 100 + capture) as i64, 0)
                .unwrap(),
        ),
        synced: false,
        sync_rev: 0,
        upload_reject: None,
        session_id: format!("g{game}"),
        corrected_hero: None,
        corrected_role: None,
        corrected_map_name: None,
        corrected_outcome: None,
        corrected_elims: None,
        corrected_deaths: None,
        corrected_assists: None,
        corrected_damage: None,
        corrected_healing: None,
        corrected_mitigation: None,
        edited_fields: Vec::new(),
        edited_at: None,
        heroes_played: Vec::new(),
        segment_resolutions: Vec::new(),
        recognizer: "ocr-v1".into(),
        suspect_fields: Vec::new(),
        name_recognizer: None,
        bans_picks: None,
        bans_picks_status: None,
        queue_title: None,
        rank_update: None,
        match_times: None,
        team_size: None,
        outcome_source: None,
        teammate_heroes: None,
        account: None,
        enemy_heroes: None,
    }
}

fn rss_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

/// Ignored: thousands of cache-only compact snapshots. Match count must
/// stay stable; RSS of the cache itself should not climb.
#[tokio::test]
#[ignore = "cache-only loop: thousands of compact snapshots"]
async fn cache_only_loop_keeps_match_count_stable() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    for game in 0..GAMES {
        for capture in 0..ROWS_PER_GAME {
            store.insert_match(row(game, capture)).await.unwrap();
        }
        let first = row(game, 0);
        store
            .create_session(&MatchSession {
                session_id: format!("g{game}"),
                hero: "Tracer".into(),
                map_name: "Busan".into(),
                role: "Damage".into(),
                started_at: first.played_at,
                last_capture_at: row(game, ROWS_PER_GAME - 1).played_at,
                capture_count: ROWS_PER_GAME as u32,
                final_outcome: "victory".into(),
                outcome_source: None,
            })
            .await
            .unwrap();
    }
    store.export_snapshot(dir.path()).await.unwrap();
    let first = store.compact_snapshot().await.unwrap();
    assert_eq!(first.matches.len(), GAMES, "one kept row per game");
    let rss_before = rss_kb();
    for _ in 0..LOOPS {
        let snap = store.compact_snapshot().await.unwrap();
        assert_eq!(snap.matches.len(), GAMES);
        let json = serde_json::to_vec(&snap).unwrap();
        std::hint::black_box(json);
    }
    let rss_after = rss_kb();
    println!("cache-only {LOOPS} loops, {GAMES} games: RSS {rss_before} KB -> {rss_after} KB");
    // Allocator slack can move RSS a little; a leak that appends kept rows
    // would show up as match-count growth, already asserted. Cap RSS climb
    // well above noise and well below appending the snapshot each loop.
    if rss_before > 0 && rss_after > rss_before {
        let grew = rss_after - rss_before;
        assert!(
            grew < 32 * 1024,
            "RSS grew {grew} KB over {LOOPS} cache-only loops"
        );
    }
}
