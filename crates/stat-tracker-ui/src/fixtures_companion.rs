//! Extra games for `--companion --fixture sample` so the Bans and picks
//! page has a locked map, pick pills and ban hints. The GUI sample
//! snapshot stays unchanged: these rows are merged only in the companion
//! process.

use chrono::{TimeZone, Utc};

use crate::model::{Game, Outcome, Role};

/// Locked map the sample companion uses on Bans and picks.
pub const LOCKED_MAP: &str = "Circuit Royal";

fn bans_json(slots: &[(&str, &str)]) -> String {
    let list: Vec<String> = slots
        .iter()
        .map(|(hero, team)| format!(r#"{{"value":"{hero}","confidence":0.9,"team":"{team}"}}"#))
        .collect();
    format!(
        r#"{{"layout":"plain","bans":[{}],"lobby_ban":null,"picks":[],"ban_vote":[],"ban_votes":null,"bans_picks_recognizer":"cv-v1"}}"#,
        list.join(",")
    )
}

fn game(
    id: &str,
    hero: &str,
    map: &str,
    role: Role,
    outcome: Outcome,
    day: u32,
    bans: Option<String>,
) -> Game {
    Game {
        session_id: id.into(),
        hero: hero.into(),
        map_name: map.into(),
        role,
        outcome,
        elims: 10,
        deaths: 5,
        assists: 5,
        damage: 1000,
        healing: 0,
        mitigation: 0,
        played_at: Utc.with_ymd_and_hms(2026, 10, day, 18, 0, 0).unwrap(),
        edited: false,
        edited_fields: Vec::new(),
        ocr: crate::model::GameOcr::default(),
        segments: Vec::new(),
        upload_reject: None,
        suspect_fields: Vec::new(),
        synced: false,
        recognizer: String::new(),
        bans_picks: bans,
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

fn outcome_at(i: usize, wins: usize, draws: usize) -> Outcome {
    if i < wins {
        Outcome::Win
    } else if i < wins + draws {
        Outcome::Draw
    } else {
        Outcome::Loss
    }
}

struct PlaySpec<'a> {
    prefix: &'a str,
    hero: &'a str,
    map: &'a str,
    role: Role,
    wins: usize,
    losses: usize,
    draws: usize,
    day: u32,
}

struct BanSpec<'a> {
    prefix: &'a str,
    map: &'a str,
    banned: &'a str,
    own: usize,
    wins: usize,
    losses: usize,
    draws: usize,
    day: u32,
}

fn play_games(spec: PlaySpec<'_>) -> Vec<Game> {
    let n = spec.wins + spec.losses + spec.draws;
    (0..n)
        .map(|i| {
            game(
                &format!("{}-{i}", spec.prefix),
                spec.hero,
                spec.map,
                spec.role,
                outcome_at(i, spec.wins, spec.draws),
                spec.day,
                None,
            )
        })
        .collect()
}

fn ban_games(spec: BanSpec<'_>) -> Vec<Game> {
    let n = spec.wins + spec.losses + spec.draws;
    (0..n)
        .map(|i| {
            let team = if i < spec.own { "own" } else { "enemy" };
            game(
                &format!("{}-{i}", spec.prefix),
                "Mercy",
                spec.map,
                Role::Support,
                outcome_at(i, spec.wins, spec.draws),
                spec.day,
                Some(bans_json(&[(spec.banned, team)])),
            )
        })
        .collect()
}

/// History the sample companion merges in: Circuit Royal picks and bans,
/// plus other maps so Elsewhere and More maps have a list.
pub fn sample_games() -> Vec<Game> {
    let mut games = Vec::new();
    games.extend(play_games(PlaySpec {
        prefix: "cr-widow",
        hero: "Widowmaker",
        map: LOCKED_MAP,
        role: Role::Damage,
        wins: 5,
        losses: 3,
        draws: 0,
        day: 1,
    }));
    games.extend(play_games(PlaySpec {
        prefix: "cr-ashe",
        hero: "Ashe",
        map: LOCKED_MAP,
        role: Role::Damage,
        wins: 7,
        losses: 5,
        draws: 0,
        day: 2,
    }));
    games.extend(play_games(PlaySpec {
        prefix: "cr-cassidy",
        hero: "Cassidy",
        map: LOCKED_MAP,
        role: Role::Damage,
        wins: 11,
        losses: 9,
        draws: 0,
        day: 3,
    }));
    games.extend(ban_games(BanSpec {
        prefix: "cr-kiriko",
        map: LOCKED_MAP,
        banned: "kiriko",
        own: 6,
        wins: 8,
        losses: 5,
        draws: 0,
        day: 4,
    }));
    games.extend(ban_games(BanSpec {
        prefix: "cr-ana",
        map: LOCKED_MAP,
        banned: "ana",
        own: 3,
        wins: 6,
        losses: 4,
        draws: 0,
        day: 5,
    }));
    games.extend(ban_games(BanSpec {
        prefix: "cr-widow-ban",
        map: LOCKED_MAP,
        banned: "widowmaker",
        own: 2,
        wins: 5,
        losses: 4,
        draws: 1,
        day: 6,
    }));
    games.extend(ban_games(BanSpec {
        prefix: "hav-kiriko",
        map: "Havana",
        banned: "kiriko",
        own: 2,
        wins: 5,
        losses: 2,
        draws: 0,
        day: 7,
    }));
    games.extend(ban_games(BanSpec {
        prefix: "kr-kiriko",
        map: "King's Row",
        banned: "kiriko",
        own: 1,
        wins: 7,
        losses: 5,
        draws: 0,
        day: 8,
    }));
    games.extend(ban_games(BanSpec {
        prefix: "num-kiriko",
        map: "Numbani",
        banned: "kiriko",
        own: 1,
        wins: 6,
        losses: 5,
        draws: 0,
        day: 9,
    }));
    games.extend(ban_games(BanSpec {
        prefix: "ilio-kiriko",
        map: "Ilios",
        banned: "kiriko",
        own: 0,
        wins: 2,
        losses: 1,
        draws: 0,
        day: 10,
    }));
    games
}
