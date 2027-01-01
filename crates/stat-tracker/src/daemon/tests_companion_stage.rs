//! Tests for `daemon/companion_stage.rs`.

use super::companion_stage::{
    LOCK_SESSION_FILE, associate_after_tick, hold_locked_map, match_ended, note_game_memory,
    publish, stage_of, tick_stage,
};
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
    let vote = stage_of(&GamePhase::MapVote { maps: raw }, 10, None).unwrap();
    assert_eq!(
        vote,
        CompanionStage::new(
            StageKind::MapVote,
            vec!["Havana".into(), "King's Row".into(), "Ilios".into()],
            10
        )
    );
    // A vote read with no names is still the vote, with no maps.
    let blank = stage_of(&GamePhase::MapVote { maps: Vec::new() }, 11, None).unwrap();
    assert_eq!(blank.kind, StageKind::MapVote);
    assert!(blank.maps.is_empty());
    for (phase, kind) in [
        (GamePhase::PreferredHero, StageKind::HeroSelect),
        (GamePhase::HeroSelect, StageKind::HeroSelect),
        (GamePhase::HeroBan, StageKind::HeroBan),
        (GamePhase::InGame, StageKind::InGame),
    ] {
        assert_eq!(
            stage_of(&phase, 12, None),
            Some(CompanionStage::new(kind, Vec::new(), 12))
        );
    }
    assert_eq!(stage_of(&GamePhase::Unknown, 13, None), None);
}

#[test]
fn vote_maps_are_canonical_display_names_deduped() {
    let watchpoint = stage_of(
        &GamePhase::MapVote {
            maps: vec!["WATCHPOINT".into(), "GIBRALTAR".into()],
        },
        1,
        None,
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
        None,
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
    publish(dir.path(), &GamePhase::Unknown, &no_word(), None);
    assert!(!stat_tracker::ocr_status::status_path(dir.path()).exists());
}

#[test]
fn publish_stamps_unix_seconds_from_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    let before = chrono::Utc::now().timestamp();
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), None);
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
        .find("daemon::companion_stage::publish(")
        .expect("run_loop publishes the companion stage");
    let tick = body
        .find("apply_poll_tick(")
        .expect("run_loop calls apply_poll_tick");
    assert!(
        publish < tick,
        "the companion publish must come before apply_poll_tick"
    );
    let memory = body
        .find("daemon::companion_stage::note_game_memory(")
        .expect("run_loop records companion game memory");
    assert!(
        tick < memory,
        "companion game memory must be recorded after apply_poll_tick"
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
        tick_stage(&GamePhase::Unknown, true, 20, None),
        Some(CompanionStage::new(StageKind::MatchEnd, Vec::new(), 20))
    );
    assert_eq!(tick_stage(&GamePhase::Unknown, false, 20, None), None);
    let vote = tick_stage(&GamePhase::MapVote { maps: Vec::new() }, true, 21, None).unwrap();
    assert_eq!(vote.kind, StageKind::MapVote);
    let ban = tick_stage(&GamePhase::HeroBan, true, 22, None).unwrap();
    assert_eq!(ban.kind, StageKind::HeroBan);
}

#[test]
fn a_confirmed_result_publishes_match_end_over_the_last_lock() {
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), &GamePhase::HeroSelect, &no_word(), None);
    assert_eq!(written(dir.path()).unwrap().kind, StageKind::HeroSelect);
    // One unconfirmed read leaves the lock in the file.
    publish(
        dir.path(),
        &GamePhase::Unknown,
        &word(Some(MatchOutcome::Defeat), false),
        None,
    );
    assert_eq!(written(dir.path()).unwrap().kind, StageKind::HeroSelect);
    let before = chrono::Utc::now().timestamp();
    publish(
        dir.path(),
        &GamePhase::Unknown,
        &word(Some(MatchOutcome::Defeat), true),
        None,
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
        None,
    );
    publish(&file, &GamePhase::HeroBan, &no_word(), None);
}

#[test]
fn hero_ban_publishes_the_locked_map_when_it_was_read() {
    let dir = tempfile::tempdir().unwrap();
    publish(
        dir.path(),
        &GamePhase::HeroBan,
        &no_word(),
        Some("CIRCUIT ROYAL"),
    );
    let held = written(dir.path()).unwrap();
    assert_eq!(held.kind, StageKind::HeroBan);
    assert_eq!(held.maps, vec!["Circuit Royal"]);
}

#[test]
fn a_random_vote_winner_is_published_even_when_it_was_not_a_vote_card() {
    let dir = tempfile::tempdir().unwrap();
    publish(
        dir.path(),
        &GamePhase::MapVote {
            maps: vec!["HAVANA".into(), "ILIOS".into(), "BUSAN".into()],
        },
        &no_word(),
        None,
    );
    publish(
        dir.path(),
        &GamePhase::HeroBan,
        &no_word(),
        Some("Circuit Royal"),
    );
    let held = written(dir.path()).unwrap();
    assert_eq!(held.kind, StageKind::HeroBan);
    assert_eq!(held.maps, vec!["Circuit Royal"]);
}

#[test]
fn unread_or_unknown_locked_map_publishes_no_name() {
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), None);
    assert!(written(dir.path()).unwrap().maps.is_empty());
    publish(
        dir.path(),
        &GamePhase::HeroBan,
        &no_word(),
        Some("Atlantis"),
    );
    assert!(written(dir.path()).unwrap().maps.is_empty());
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), Some(""));
    assert!(written(dir.path()).unwrap().maps.is_empty());
}

#[test]
fn a_held_locked_map_survives_a_later_unread_tick_of_the_same_game() {
    let dir = tempfile::tempdir().unwrap();
    publish(
        dir.path(),
        &GamePhase::PreferredHero,
        &no_word(),
        Some("Havana"),
    );
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), None);
    let held = written(dir.path()).unwrap();
    assert_eq!(held.kind, StageKind::HeroBan);
    assert_eq!(held.maps, vec!["Havana"]);
}

#[test]
fn a_previous_game_map_does_not_leak_into_the_next_ban() {
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), Some("Ilios"));
    assert_eq!(written(dir.path()).unwrap().maps, vec!["Ilios"]);
    publish(
        dir.path(),
        &GamePhase::Unknown,
        &word(Some(MatchOutcome::Victory), true),
        None,
    );
    assert_eq!(written(dir.path()).unwrap().kind, StageKind::MatchEnd);
    assert!(written(dir.path()).unwrap().maps.is_empty());
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), None);
    let next = written(dir.path()).unwrap();
    assert_eq!(next.kind, StageKind::HeroBan);
    assert!(
        next.maps.is_empty(),
        "the previous game's map must not leak: {:?}",
        next.maps
    );

    publish(dir.path(), &GamePhase::HeroBan, &no_word(), Some("Busan"));
    publish(
        dir.path(),
        &GamePhase::MapVote { maps: Vec::new() },
        &no_word(),
        None,
    );
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), None);
    let after_vote = written(dir.path()).unwrap();
    assert_eq!(after_vote.kind, StageKind::HeroBan);
    assert!(
        after_vote.maps.is_empty(),
        "a new vote must clear the held map: {:?}",
        after_vote.maps
    );
}

#[test]
fn disagreeing_locked_map_reads_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), Some("Ilios"));
    publish(dir.path(), &GamePhase::HeroBan, &no_word(), Some("Busan"));
    assert!(written(dir.path()).unwrap().maps.is_empty());
}

/// The Bans and picks page falls back to the remembered map, so a dispute
/// has to clear that one too, and a later lone read must not bring it back.
/// The vote names were not disputed and stay.
#[test]
fn a_disputed_locked_map_is_forgotten_until_the_next_game() {
    let dir = tempfile::tempdir().unwrap();
    let tick = |phase: &GamePhase, read: Option<&str>| {
        publish(dir.path(), phase, &no_word(), read);
        note_game_memory(dir.path(), phase, &no_word(), read, &[], None);
        stat_tracker::companion_game::load(dir.path()).and_then(|game| game.locked_map)
    };
    let votes = || stat_tracker::companion_game::load(dir.path()).map(|game| game.vote_maps);
    let maps: Vec<String> = ["Ilios", "Oasis", "Busan"].map(String::from).into();
    let vote = GamePhase::MapVote { maps: maps.clone() };
    let ban = GamePhase::HeroBan;
    assert_eq!(tick(&vote, None), None);
    assert_eq!(tick(&ban, Some("Ilios")).as_deref(), Some("Ilios"));
    assert_eq!(tick(&ban, None).as_deref(), Some("Ilios"), "unread");
    assert_eq!(tick(&ban, Some("Busan")), None, "the reads disagree");
    assert_eq!(tick(&ban, Some("Busan")), None);
    assert_eq!(tick(&GamePhase::InGame, None), None);
    assert_eq!(votes(), Some(maps), "the vote was read before the dispute");

    assert_eq!(tick(&vote, None), None);
    assert_eq!(tick(&ban, Some("Oasis")).as_deref(), Some("Oasis"));

    // Without vote names nothing is left to remember.
    let dir = tempfile::tempdir().unwrap();
    for read in ["Ilios", "Busan"] {
        note_game_memory(dir.path(), &ban, &no_word(), Some(read), &[], None);
    }
    assert!(!stat_tracker::companion_game::path(dir.path()).exists());
}

#[test]
fn a_lock_sighting_gap_clears_the_held_map() {
    let dir = tempfile::tempdir().unwrap();
    let t0 = 1_000;
    assert_eq!(
        hold_locked_map(dir.path(), &GamePhase::HeroBan, false, Some("Ilios"), t0).as_deref(),
        Some("Ilios")
    );
    let gap = stat_tracker::companion_stage::SIGHTING_GAP_SECS;
    assert_eq!(
        hold_locked_map(dir.path(), &GamePhase::HeroBan, false, None, t0 + gap),
        None,
        "a lock screen after the sighting gap starts a new hold"
    );
    assert_eq!(
        hold_locked_map(
            dir.path(),
            &GamePhase::HeroBan,
            false,
            Some("Busan"),
            t0 + gap + 1
        )
        .as_deref(),
        Some("Busan")
    );
}

#[test]
fn daemon_startup_installs_the_locked_map_pack() {
    let lifecycle: String = include_str!("lifecycle.rs").split_whitespace().collect();
    assert_eq!(
        lifecycle.matches("shadow::locked_map::install").count(),
        1,
        "startup loads the locked-map pack once"
    );
    let install = lifecycle
        .find("shadow::locked_map::install(&config.data_dir);")
        .expect("install");
    let new_reader = lifecycle
        .find("ifuse_new_reader{")
        .expect("new reader block");
    assert!(
        install > new_reader,
        "locked-map install is not only inside the new-reader block"
    );
}

#[test]
fn published_lock_association_names_the_session_the_lock_belongs_to() {
    let dir = tempfile::tempdir().unwrap();
    publish(
        dir.path(),
        &GamePhase::MapVote {
            maps: vec!["HAVANA".into(), "ILIOS".into()],
        },
        &no_word(),
        None,
    );
    associate_after_tick(
        dir.path(),
        &GamePhase::MapVote {
            maps: vec!["HAVANA".into()],
        },
        false,
        Some("vote-session"),
    );
    assert!(!dir.path().join(LOCK_SESSION_FILE).exists());

    publish(
        dir.path(),
        &GamePhase::HeroBan,
        &no_word(),
        Some("CIRCUIT ROYAL"),
    );
    associate_after_tick(dir.path(), &GamePhase::HeroBan, false, Some("vote-session"));
    let published: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join(LOCK_SESSION_FILE)).unwrap())
            .unwrap();
    assert_eq!(published["pid"], std::process::id());
    assert_eq!(published["session_id"], "vote-session");
    assert_eq!(published["map"], "Circuit Royal");

    associate_after_tick(dir.path(), &GamePhase::Unknown, false, Some("later-tab"));
    let held: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join(LOCK_SESSION_FILE)).unwrap())
            .unwrap();
    assert_eq!(
        held["session_id"], "vote-session",
        "a leftover lock is not rebound to a later Tab session"
    );

    associate_after_tick(dir.path(), &GamePhase::Unknown, true, Some("vote-session"));
    assert!(!dir.path().join(LOCK_SESSION_FILE).exists());
}

#[test]
fn lock_stage_maps_round_trip_and_old_json_without_maps_loads() {
    let ban = CompanionStage::new(StageKind::HeroBan, vec!["Circuit Royal".into()], 5);
    let text = serde_json::to_string(&ban).unwrap();
    assert_eq!(serde_json::from_str::<CompanionStage>(&text).unwrap(), ban);
    let old: CompanionStage =
        serde_json::from_str(r#"{"kind":"hero_ban","since":5,"seen":5}"#).unwrap();
    assert_eq!(old.kind, StageKind::HeroBan);
    assert!(old.maps.is_empty());
    let status: stat_tracker::ocr_status::Status = serde_json::from_str(
        r#"{"pid": 3, "companion_stage": {"kind": "hero_ban", "since": 5, "seen": 5}}"#,
    )
    .unwrap();
    assert!(status.companion_stage.unwrap().maps.is_empty());
}
