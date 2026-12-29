//! Demo snapshots so Overview can be shown empty and with data.
//!
//! Written to a temp (or `--data-dir`) `live_snapshot.json` and re-read through
//! `stat_tracker::storage::read_snapshot` so the spike exercises the real API.

use chrono::{TimeZone, Utc};
use stat_tracker::model::{RankNumber, RankText, RankUpdate};
use stat_tracker::storage::{HeroSegment, MatchSession, PersonalMatch, Snapshot};
use surrealdb_types::Datetime as SurrealDatetime;

use crate::cli::FixtureKind;

pub fn snapshot(kind: FixtureKind) -> Snapshot {
    match kind {
        FixtureKind::Empty => Snapshot::default(),
        FixtureKind::Sample => sample_snapshot(),
        FixtureKind::Games => crate::fixtures_games::snapshot(),
        FixtureKind::Full => crate::fixtures_full::snapshot(),
    }
}

/// The season list a fixture starts with, when it has one.
pub fn seasons_json(kind: FixtureKind) -> Option<&'static str> {
    match kind {
        FixtureKind::Empty => None,
        FixtureKind::Sample | FixtureKind::Games => Some(sample_seasons_json()),
        FixtureKind::Full => Some(crate::fixtures_full::seasons_json()),
    }
}

/// The command line of a demo window on the empty fixture in `data_dir`,
/// for tests ([`test_app`]).
#[cfg(test)]
pub(crate) fn test_cli(data_dir: &std::path::Path) -> crate::cli::Cli {
    crate::cli::Cli {
        data_dir: data_dir.to_path_buf(),
        fixture: Some(FixtureKind::Empty),
        seasons_url: None,
        companion: false,
        help: false,
        version: false,
        replace: false,
    }
}

/// A demo app on the empty fixture in a fresh temp dir, for tests. A
/// fixture never reads the host's config.toml or its env overlay, and a
/// test app starts on the 0.6 layout whatever `SCUFFED_TRACKER_LAYOUT`
/// says. It still reads the desktop and session variables, the installed
/// tracker's version and the systemd unit, so a test must not depend on
/// those.
#[cfg(test)]
pub(crate) fn test_app() -> (tempfile::TempDir, crate::app::TrackerApp) {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = crate::app::TrackerApp::new(test_cli(dir.path())).0;
    (dir, app)
}

/// The demo clock: the newest game's time on a fixture with games.
pub fn clock(fixture: Option<FixtureKind>, games: &[crate::model::Game]) -> chrono::DateTime<Utc> {
    match fixture {
        Some(FixtureKind::Sample | FixtureKind::Games | FixtureKind::Full) => {
            games.first().map(|g| g.played_at).unwrap_or_else(Utc::now)
        }
        _ => Utc::now(),
    }
}

pub fn sample_seasons_json() -> &'static str {
    r#"[
  {
    "id": "season-16",
    "name": "Season 16",
    "starts_at": "2026-06-24T00:00:00Z",
    "ends_at": "2026-09-01T00:00:00Z",
    "is_current": false
  },
  {
    "id": "season-17",
    "name": "Season 17",
    "starts_at": "2026-09-01T00:00:00Z",
    "ends_at": "2026-12-10T00:00:00Z",
    "is_current": true
  }
]"#
}

pub(crate) fn dt(y: i32, m: u32, d: u32, hh: u32, mm: u32) -> SurrealDatetime {
    SurrealDatetime::from(Utc.with_ymd_and_hms(y, m, d, hh, mm, 0).unwrap())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pm(
    session_id: &str,
    hero: &str,
    map: &str,
    role: &str,
    outcome: &str,
    elims: u32,
    deaths: u32,
    assists: u32,
    damage: u32,
    healing: u32,
    mitigation: u32,
    played_at: SurrealDatetime,
) -> PersonalMatch {
    PersonalMatch {
        id: None,
        hero: hero.into(),
        map_name: map.into(),
        game_mode: "competitive".into(),
        role: role.into(),
        outcome: outcome.into(),
        elims,
        deaths,
        assists,
        damage,
        healing,
        mitigation,
        played_at,
        synced: false,
        sync_rev: 0,
        upload_reject: None,
        session_id: session_id.into(),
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
        recognizer: String::new(),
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

/// A rank update screen read, every value at 0.9 confidence.
fn rank(
    role: &str,
    tier: &str,
    division: Option<i64>,
    progress: Option<i64>,
    change: Option<i64>,
) -> RankUpdate {
    let word = |value: &str| {
        Some(RankText {
            value: value.into(),
            confidence: 0.9,
        })
    };
    let num = |value: Option<i64>| {
        value.map(|value| RankNumber {
            value,
            confidence: 0.9,
        })
    };
    RankUpdate {
        role: word(role),
        role_rank: word(tier),
        division: num(division),
        progress_pct: num(progress),
        progress_change: num(change),
        ..RankUpdate::default()
    }
}

fn sample_snapshot() -> Snapshot {
    // Newest first, matching `get_all_matches` / live_snapshot.json.
    // Each session_id is one game (latest_per_game). Tonight is the local day.
    // The first four have a rank for the Games table's Rank column: full
    // and up, Champion full and down, tier only, and Grandmaster 5 at
    // -100% -100% (the widest rank text, which the column must fit). The
    // widest second line, measured in `every_rank_line_fits_the_rank_column`,
    // is "+100% this game" (change alone, 81.7 px); the widest with both
    // numbers is "-100% +100%" (61.7 px). The last has none.
    let matches = vec![
        {
            let mut m = pm(
                "sess-t1",
                "Junker Queen",
                "King's Row",
                "Tank",
                "victory",
                28,
                7,
                9,
                12400,
                0,
                18600,
                dt(2026, 9, 2, 21, 14),
            );
            m.rank_update = Some(rank("Tank", "DIAMOND", Some(2), Some(45), Some(23)));
            m
        },
        {
            let mut m = pm(
                "sess-t2",
                "Ashe",
                "Busan",
                "Damage",
                "defeat",
                19,
                11,
                4,
                9800,
                0,
                0,
                dt(2026, 9, 2, 20, 51),
            );
            m.corrected_elims = Some(21);
            m.edited_fields = vec!["elims".into()];
            m.rank_update = Some(rank("Damage", "CHAMPION", Some(3), Some(80), Some(-15)));
            m
        },
        {
            let mut m = pm(
                "sess-t3",
                "Ana",
                "Ilios",
                "Support",
                "victory",
                14,
                5,
                16,
                4200,
                11200,
                0,
                dt(2026, 9, 2, 20, 28),
            );
            m.heroes_played = vec![
                HeroSegment {
                    hero: "Ana".into(),
                    role: "Support".into(),
                    first_seen: dt(2026, 9, 2, 20, 20),
                    last_seen: dt(2026, 9, 2, 20, 26),
                    snapshots: 3,
                    confirmed: true,
                    resolution: None,
                },
                HeroSegment {
                    hero: "Kiriko".into(),
                    role: "Support".into(),
                    first_seen: dt(2026, 9, 2, 20, 27),
                    last_seen: dt(2026, 9, 2, 20, 28),
                    snapshots: 1,
                    confirmed: false,
                    resolution: None,
                },
            ];
            m.rank_update = Some(rank("Support", "GOLD", None, None, None));
            m
        },
        {
            let mut m = pm(
                "sess-s16-1",
                "Reinhardt",
                "Numbani",
                "Tank",
                "victory",
                22,
                8,
                11,
                8100,
                0,
                24100,
                dt(2026, 8, 18, 19, 40),
            );
            m.rank_update = Some(rank("Tank", "GRANDMASTER", Some(5), Some(-100), Some(-100)));
            m
        },
        pm(
            "sess-s16-2",
            "Soldier: 76",
            "Havana",
            "Damage",
            "defeat",
            16,
            9,
            5,
            10200,
            800,
            0,
            dt(2026, 8, 18, 19, 12),
        ),
    ];
    let sessions = vec![
        MatchSession {
            session_id: "sess-t1".into(),
            hero: "Junker Queen".into(),
            map_name: "King's Row".into(),
            role: "Tank".into(),
            started_at: dt(2026, 9, 2, 21, 14),
            last_capture_at: dt(2026, 9, 2, 21, 14),
            capture_count: 1,
            final_outcome: "victory".into(),
            outcome_source: None,
        },
        MatchSession {
            session_id: "sess-s16-1".into(),
            hero: "Reinhardt".into(),
            map_name: "Numbani".into(),
            role: "Tank".into(),
            started_at: dt(2026, 8, 18, 19, 40),
            last_capture_at: dt(2026, 8, 18, 19, 40),
            capture_count: 1,
            final_outcome: "victory".into(),
            outcome_source: None,
        },
    ];
    Snapshot {
        matches,
        sessions,
        ..Snapshot::default()
    }
}
