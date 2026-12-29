use super::*;
use crate::games::model::{GameOcr, Role};
use chrono::{TimeZone, Utc};

fn rec(wins: usize, losses: usize, draws: usize) -> Record {
    Record {
        games: wins + losses + draws,
        wins,
        losses,
        draws,
    }
}

fn game(map: &str, hero: &str, outcome: Outcome) -> Game {
    Game {
        session_id: format!("s-{map}-{hero}"),
        hero: hero.into(),
        map_name: map.into(),
        role: Role::Damage,
        outcome,
        elims: 0,
        deaths: 0,
        assists: 0,
        damage: 0,
        healing: 0,
        mitigation: 0,
        played_at: Utc.with_ymd_and_hms(2026, 12, 1, 20, 0, 0).unwrap(),
        edited: false,
        edited_fields: Vec::new(),
        ocr: GameOcr::default(),
        segments: Vec::new(),
        upload_reject: None,
        suspect_fields: Vec::new(),
        synced: false,
        recognizer: String::new(),
        bans_picks: None,
        bans_picks_status: None,
        queue_title: None,
        rank_update: None,
        rank_slot: None,
        team_size: None,
        match_times: None,
        teammate_heroes: None,
        account: None,
    }
}

fn hero(name: &str, wins: usize, losses: usize, draws: usize) -> HeroOnMap {
    HeroOnMap {
        hero: name.into(),
        record: rec(wins, losses, draws),
    }
}

#[test]
fn band_edges_are_45_46_54_55() {
    assert_eq!(band(45), Band::Low);
    assert_eq!(band(46), Band::Neutral);
    assert_eq!(band(50), Band::Neutral);
    assert_eq!(band(54), Band::Neutral);
    assert_eq!(band(55), Band::High);
    assert_eq!(band(0), Band::Low);
    assert_eq!(band(100), Band::High);
}

#[test]
fn draws_sit_in_the_denominator() {
    // 5-6-1: 5 of 12 is 42%, not 5 of 11 (45%).
    assert_eq!(straight_pct(&rec(5, 6, 1)), Some(42));
    assert_eq!(straight_pct(&rec(8, 4, 0)), Some(67));
    assert_eq!(straight_pct(&rec(0, 0, 0)), None);
    // Halves round up: 11 of 20 is 55, 9 of 20 is 45.
    assert_eq!(straight_pct(&rec(11, 9, 0)), Some(55));
    assert_eq!(straight_pct(&rec(9, 11, 0)), Some(45));
    // A draw counts toward the floor too.
    assert_eq!(rate_from(&rec(5, 4, 1), RECORD_MIN), Some(50));
    assert_eq!(rate_from(&rec(5, 4, 0), RECORD_MIN), None);
}

#[test]
fn record_floor_is_ten_and_hero_floor_is_five() {
    assert_eq!(RECORD_MIN, 10);
    assert_eq!(HERO_MIN, 5);
    let mut m = MapStats::empty("Dorado");
    m.record = rec(5, 4, 0);
    assert_eq!(m.rate(), None);
    m.record = rec(5, 5, 0);
    assert_eq!(m.rate(), Some(50));
    assert_eq!(hero("Ashe", 2, 2, 0).rate(), None);
    assert_eq!(hero("Ashe", 3, 2, 0).rate(), Some(60));
    // Undecided games do not reach the floor.
    let mut undecided = hero("Ashe", 2, 2, 0);
    undecided.record.games = 9;
    assert_eq!(undecided.rate(), None);
}

#[test]
fn map_stats_group_known_maps_and_hero_names() {
    let games = [
        game("Havana", "Kiriko", Outcome::Win),
        game(" Havana ", "Kiriko", Outcome::Loss),
        game("Havana", "Unknown", Outcome::Draw),
        game("Havana", "Ana", Outcome::Unknown),
        game("Ilio5", "Ana", Outcome::Win),
        game("", "Ana", Outcome::Win),
        game("Dorado", "soldier_76", Outcome::Win),
        game("Dorado", "Soldier: 76", Outcome::Loss),
    ];
    let refs: Vec<&Game> = games.iter().collect();
    let all = map_stats(&refs);
    let maps: Vec<&str> = all.iter().map(|m| m.map.as_str()).collect();
    assert_eq!(maps, ["Havana", "Dorado"]);
    let havana = stats_for(&all, "Havana");
    assert_eq!(havana.record, rec_games(4, 1, 1, 1));
    let names: Vec<&str> = havana.heroes.iter().map(|h| h.hero.as_str()).collect();
    assert_eq!(names, ["Kiriko", "Ana"], "an unread hero is no pill");
    let dorado = stats_for(&all, "Dorado");
    assert_eq!(dorado.heroes.len(), 1);
    assert_eq!(dorado.heroes[0].hero, "Soldier: 76");
    assert_eq!(dorado.heroes[0].record, rec(1, 1, 0));
    // A map with no games reads as empty stats.
    let rialto = stats_for(&all, "Rialto");
    assert_eq!(rialto.map, "Rialto");
    assert_eq!(rialto.record.games, 0);
    assert!(rialto.heroes.is_empty());
}

fn rec_games(games: usize, wins: usize, losses: usize, draws: usize) -> Record {
    Record {
        games,
        wins,
        losses,
        draws,
    }
}

#[test]
fn rank_heroes_is_the_one_order() {
    let heroes = [
        hero("Sojourn", 2, 1, 0),  // under the floor, 3 decided
        hero("Ana", 2, 3, 0),      // 40%
        hero("Kiriko", 5, 3, 0),   // 63%
        hero("Mercy", 1, 0, 0),    // under the floor, 1 decided
        hero("Ashe", 3, 2, 0),     // 60%, 5 decided
        hero("Cassidy", 6, 4, 0),  // 60%, 10 decided
        hero("Baptiste", 1, 3, 0), // under the floor, 4 decided
        hero("Brigitte", 0, 0, 0), // nothing decided
    ];
    let order: Vec<&str> = rank_heroes(&heroes)
        .iter()
        .map(|h| h.hero.as_str())
        .collect();
    assert_eq!(
        order,
        [
            "Kiriko", "Cassidy", "Ashe", "Ana", "Baptiste", "Sojourn", "Mercy", "Brigitte"
        ]
    );
    let stats = MapStats {
        map: "Havana".into(),
        record: rec(0, 0, 0),
        heroes: heroes.to_vec(),
    };
    let best: Vec<&str> = best_heroes(&stats, 3)
        .iter()
        .map(|h| h.hero.as_str())
        .collect();
    assert_eq!(best, ["Kiriko", "Cassidy", "Ashe"]);
    let all: Vec<&str> = best_heroes(&stats, 99)
        .iter()
        .map(|h| h.hero.as_str())
        .collect();
    assert!(!all.contains(&"Brigitte"), "no decided game, no pill");
}

#[test]
fn rank_heroes_breaks_a_full_tie_by_name() {
    // Same rate and same decided count, given in reverse name order, both
    // above the floor and under it.
    let heroes = [
        hero("Zarya", 3, 2, 0),
        hero("Ana", 3, 2, 0),
        hero("Tracer", 1, 1, 0),
        hero("Lucio", 1, 1, 0),
    ];
    let order: Vec<&str> = rank_heroes(&heroes)
        .iter()
        .map(|h| h.hero.as_str())
        .collect();
    assert_eq!(order, ["Ana", "Zarya", "Lucio", "Tracer"]);
}

#[test]
fn straight_pct_can_be_one_over_the_maps_tab_rate_on_a_half() {
    // The documented difference: halves up in integers here, f32 rounding
    // on the Maps tab. Neither side of the pair is on a band edge.
    for (wins, losses) in [(21, 19), (42, 38)] {
        let r = rec(wins, losses, 0);
        assert_eq!(straight_pct(&r), Some(53), "{wins}-{losses}");
        assert_eq!(small_sample::rate(&r), Some(52), "{wins}-{losses}");
        assert_eq!(band(53), band(52));
    }
}
