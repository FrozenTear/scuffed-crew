//! Enemy heroes stay out of game report bundles.

use super::bundle::{GameCategory, GameReportInput, build_game_report};
use super::kit::{self};
use super::tests::game::{frame, reads, unzip};
use crate::capture::CaptureBackend;
use chrono::{DateTime, Utc};

fn t(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// A game report built from a snapshot that holds enemy heroes does not
/// put `enemy_heroes` in the zip.
#[test]
fn a_game_report_does_not_include_enemy_heroes() {
    let tmp = tempfile::tempdir().unwrap();
    kit::record_scoreboard(tmp.path(), "sess-1", &frame(), Some(6), &reads(Some(6))).unwrap();
    let mut played: crate::storage::PersonalMatch = serde_json::from_str(
        r#"{"hero":"Ana","map_name":"Ilios","game_mode":"Control","role":"Support","outcome":"defeat","elims":7,"deaths":3,"assists":4,"damage":1000,"healing":2000,"mitigation":0,"played_at":"2026-10-09T12:05:00Z","session_id":"sess-1"}"#,
    )
    .unwrap();
    played.enemy_heroes = Some(crate::teammate_heroes::BoardHeroes {
        reader: crate::teammate_heroes::BOARD_V1.into(),
        slots: (0..6)
            .map(|_| crate::teammate_heroes::BoardHeroSlot {
                hero: Some("ana".into()),
                confidence: 0.9,
                reads: 1,
                frames: 1,
            })
            .collect(),
    });
    let snapshot = crate::storage::Snapshot {
        matches: vec![played],
        ..crate::storage::Snapshot::default()
    };
    std::fs::write(
        tmp.path().join("live_snapshot.json"),
        serde_json::to_vec(&snapshot).unwrap(),
    )
    .unwrap();
    let config = crate::config::Config {
        data_dir: tmp.path().to_path_buf(),
        ..crate::config::Config::default()
    };
    let input = GameReportInput::from_config(
        &config,
        "sess-1",
        GameCategory::WrongResult,
        String::new(),
        CaptureBackend::None,
        false,
        Vec::new(),
        t("2026-10-09T13:00:00Z"),
    )
    .unwrap();
    let zip = build_game_report(&input).unwrap();
    let files = unzip(&zip.bytes);
    for (name, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        assert!(
            !text.contains("enemy_heroes"),
            "{name} must not carry enemy_heroes"
        );
    }
    assert!(!zip.bytes.windows(12).any(|w| w == b"enemy_heroes"));
}
