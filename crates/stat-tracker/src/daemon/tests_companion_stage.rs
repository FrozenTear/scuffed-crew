//! Tests for `daemon/companion_stage.rs`.

use super::companion_stage::{match_ended, publish, stage_of, tick_stage};
use crate::daemon::ResolvedWordTick;
use crate::main_tests::fn_source;
use stat_tracker::companion_stage::{CompanionStage, StageKind};
use stat_tracker::detect::GamePhase;
use stat_tracker::detect::MatchOutcome;
use stat_tracker::detect::match_end::OutcomeSource;

fn no_word() -> ResolvedWordTick {
    word(None, false)
}

fn word(signal: Option<MatchOutcome>, signal_confirmed: bool) -> ResolvedWordTick {
    ResolvedWordTick {
        signal,
        signal_confirmed,
        accolade_map: None,
        source: signal.map(|_| OutcomeSource::ResultWord),
    }
}

fn written(dir: &std::path::Path) -> Option<CompanionStage> {
    stat_tracker::ocr_status::read_status(dir)?.companion_stage
}

#[test]
fn each_game_phase_maps_to_its_stage() {
    let raw = vec![
        "HAVANA".to_string(),
        "KING'S ROW".into(),
        "KINGS ROW".into(),
        "ILIOS".into(),
    ];
    let vote = stage_of(&GamePhase::MapVote { maps: raw }, 10).unwrap();
    assert_eq!(
        vote,
        CompanionStage::new(
            StageKind::MapVote,
            vec!["Havana".into(), "King's Row".into(), "Ilios".into()],
            10
        )
    );
    // A vote read with no names is still the vote, with no maps.
    let blank = stage_of(&GamePhase::MapVote { maps: Vec::new() }, 11).unwrap();
    assert_eq!(blank.kind, StageKind::MapVote);
    assert!(blank.maps.is_empty());
    for (phase, kind) in [
        (GamePhase::PreferredHero, StageKind::HeroSelect),
        (GamePhase::HeroSelect, StageKind::HeroSelect),
        (GamePhase::HeroBan, StageKind::HeroBan),
        (GamePhase::InGame, StageKind::InGame),
    ] {
        assert_eq!(
            stage_of(&phase, 12),
            Some(CompanionStage::new(kind, Vec::new(), 12))
        );
    }
    assert_eq!(stage_of(&GamePhase::Unknown, 13), None);
}

#[test]
fn vote_maps_are_canonical_display_names_deduped() {
    let watchpoint = stage_of(
        &GamePhase::MapVote {
            maps: vec!["WATCHPOINT".into(), "GIBRALTAR".into()],
        },
        1,
    )
    .unwrap();
    assert_eq!(watchpoint.maps, vec!["Watchpoint: Gibraltar"]);

    // Circuit Royal (not "Royale"), Esperanca (ascii and accented), and
    // a split Throne of Anubis, all from a real detector list.
    let throne = stage_of(
        &GamePhase::MapVote {
            maps: vec![
                "CIRCUIT ROYAL".into(),
                "ESPERANCA".into(),
                "ESPERANÇA".into(),
                "THRONE".into(),
                "ANUBIS".into(),
            ],
        },
        2,
    )
    .unwrap();
    assert_eq!(
        throne.maps,
        vec![
            "Circuit Royal".to_string(),
            "Esperanca".into(),
            "Throne of Anubis".into(),
        ]
    );
}

#[test]
fn an_unknown_phase_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), &GamePhase::Unknown, &no_word());
    assert!(!stat_tracker::ocr_status::status_path(dir.path()).exists());
}

#[test]
fn publish_stamps_unix_seconds_from_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    let before = chrono::Utc::now().timestamp();
    publish(dir.path(), &GamePhase::HeroBan, &no_word());
    let after = chrono::Utc::now().timestamp();
    let held = stat_tracker::ocr_status::read_status(dir.path())
        .unwrap()
        .companion_stage
        .unwrap();
    assert_eq!(held.kind, StageKind::HeroBan);
    assert!(
        before <= held.since && held.since == held.seen && held.seen <= after,
        "before={before} since={} seen={} after={after}",
        held.since,
        held.seen
    );
}

#[test]
fn run_loop_publishes_the_companion_stage_before_the_boundary_tick() {
    let body = fn_source("run_loop");
    let publish = body
        .find("daemon::companion_stage::publish(data_dir, &phase, &tick)")
        .expect("run_loop publishes the companion stage");
    let tick = body
        .find("apply_poll_tick(")
        .expect("run_loop calls apply_poll_tick");
    assert!(
        publish < tick,
        "the companion publish must come before apply_poll_tick"
    );
}

#[test]
fn only_a_confirmed_decided_result_is_a_match_end() {
    assert!(!match_ended(&no_word()));
    // A first read is a streak, not a result.
    assert!(!match_ended(&word(Some(MatchOutcome::Victory), false)));
    assert!(!match_ended(&word(Some(MatchOutcome::Unknown), true)));
    for outcome in [
        MatchOutcome::Victory,
        MatchOutcome::Defeat,
        MatchOutcome::Draw,
    ] {
        assert!(match_ended(&word(Some(outcome), true)), "{outcome:?}");
    }
}

#[test]
fn a_known_phase_wins_over_a_match_end_on_the_same_tick() {
    assert_eq!(
        tick_stage(&GamePhase::Unknown, true, 20),
        Some(CompanionStage::new(StageKind::MatchEnd, Vec::new(), 20))
    );
    assert_eq!(tick_stage(&GamePhase::Unknown, false, 20), None);
    let vote = tick_stage(&GamePhase::MapVote { maps: Vec::new() }, true, 21).unwrap();
    assert_eq!(vote.kind, StageKind::MapVote);
    let ban = tick_stage(&GamePhase::HeroBan, true, 22).unwrap();
    assert_eq!(ban.kind, StageKind::HeroBan);
}

#[test]
fn a_confirmed_result_publishes_match_end_over_the_last_lock() {
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), &GamePhase::HeroSelect, &no_word());
    assert_eq!(written(dir.path()).unwrap().kind, StageKind::HeroSelect);
    // One unconfirmed read leaves the lock in the file.
    publish(
        dir.path(),
        &GamePhase::Unknown,
        &word(Some(MatchOutcome::Defeat), false),
    );
    assert_eq!(written(dir.path()).unwrap().kind, StageKind::HeroSelect);
    let before = chrono::Utc::now().timestamp();
    publish(
        dir.path(),
        &GamePhase::Unknown,
        &word(Some(MatchOutcome::Defeat), true),
    );
    let after = chrono::Utc::now().timestamp();
    let end = written(dir.path()).unwrap();
    assert_eq!(end.kind, StageKind::MatchEnd);
    assert!(end.maps.is_empty());
    assert!(before <= end.since && end.since <= after);
    // The rest of the file still parses for a reader with a live pid.
    assert_eq!(
        stat_tracker::companion_stage::read_companion_stage(dir.path(), 0),
        Some(end)
    );
}

#[test]
fn publish_into_an_unwritable_data_dir_does_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not_a_dir");
    std::fs::write(&file, b"x").unwrap();
    publish(
        &file,
        &GamePhase::Unknown,
        &word(Some(MatchOutcome::Victory), true),
    );
    publish(&file, &GamePhase::HeroBan, &no_word());
}
