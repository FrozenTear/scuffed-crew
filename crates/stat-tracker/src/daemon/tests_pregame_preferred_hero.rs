//! Tests for `PregamePhase::PreferredHero` state handling in `pregame_dump`.

use super::pregame_dump::*;
use super::tests_pregame_dump::Run;
use crate::detect;
use std::time::{Duration, Instant};

const VOTE: Seen = Seen::Phase(PregamePhase::MapVote);
const PREFERRED: Seen = Seen::Phase(PregamePhase::PreferredHero);
const BAN: Seen = Seen::Phase(PregamePhase::HeroBan);
const RESULTS: Seen = Seen::BanResults;
const ROSTER: Seen = Seen::Roster;
const SELECT: Seen = Seen::Phase(PregamePhase::HeroSelect);

#[test]
fn preferred_hero_preserves_heroselect_slots_and_roster_gate() {
    let mut run = Run::new();

    // 1. Map vote.
    run.tick(0, VOTE, 1);
    run.tick(1_500, VOTE, 2);

    // 2. Pre-ban "SELECT A PREFERRED HERO" screen.
    run.tick(3_000, PREFERRED, 3);
    run.tick(4_500, PREFERRED, 4);

    // 3. Hero ban -> ban results -> roster.
    //    `Run::tick` only accepts `Seen::Roster` when `want.roster` is true, so
    //    capturing `roster.png` here proves PreferredHero did not turn off the
    //    roster gate early.
    run.tick(8_000, BAN, 5);
    run.tick(9_500, BAN, 6);
    run.tick(11_000, RESULTS, 7);
    run.tick(12_500, Seen::Other, 8);
    run.tick(15_000, ROSTER, 9);
    run.tick(16_500, ROSTER, 10);

    // 4. Real post-ban HeroSelect arrives >12s (PHASE_FLICKER) after
    //    PreferredHero. Because PreferredHero has its own phase slot, real
    //    HeroSelect is NOT skipped as "back long after it ended".
    run.tick(25_000, SELECT, 11);
    run.tick(26_500, SELECT, 12);
    run.tick(28_000, Seen::Other, 13);

    assert_eq!(
        run.games, 1,
        "all pregame screens belong to one game folder"
    );
    assert!(
        run.shots
            .iter()
            .any(|(_, name, f)| *name == "preferredhero_first.png" && *f == 3),
        "preferredhero_first.png missing: {:?}",
        run.shots
    );
    assert!(
        run.shots
            .iter()
            .any(|(_, name, f)| *name == "preferredhero_last.png" && *f == 4),
        "preferredhero_last.png missing: {:?}",
        run.shots
    );
    assert!(
        run.shots
            .iter()
            .any(|(_, name, f)| *name == "heroselect_first.png" && *f == 11),
        "post-ban heroselect_first.png must be captured from frame 11: {:?}",
        run.shots
    );
    assert!(
        run.shots
            .iter()
            .any(|(_, name, f)| *name == "heroselect_last.png" && *f == 12),
        "post-ban heroselect_last.png must be captured from frame 12: {:?}",
        run.shots
    );
    assert!(
        run.shots.iter().any(|(_, name, _)| *name == ROSTER_NAME),
        "roster.png must still be captured after PreferredHero: {:?}",
        run.shots
    );
}

#[test]
fn want_roster_stays_true_after_preferred_hero_and_turns_off_after_hero_select() {
    let mut tracker = PregameTracker::<u32>::new(Duration::from_millis(1_500));
    let start = Instant::now();
    let mut n = 0usize;
    let mut next_folder = || {
        n += 1;
        format!("game{n}")
    };

    tracker.observe(start, VOTE, Some(1), &mut next_folder);
    tracker.observe(
        start + Duration::from_secs(2),
        PREFERRED,
        Some(2),
        &mut next_folder,
    );
    assert!(
        tracker.want(start + Duration::from_secs(3)).roster,
        "want.roster must stay true during/after PreferredHero"
    );

    tracker.observe(
        start + Duration::from_secs(6),
        BAN,
        Some(3),
        &mut next_folder,
    );
    assert!(
        tracker.want(start + Duration::from_secs(7)).roster,
        "want.roster must stay true during/after HeroBan"
    );

    tracker.observe(
        start + Duration::from_secs(12),
        SELECT,
        Some(4),
        &mut next_folder,
    );
    assert!(
        !tracker.want(start + Duration::from_secs(13)).roster,
        "want.roster turns off once post-ban HeroSelect is seen"
    );
}

#[test]
fn preferred_hero_opens_game_folder_when_map_vote_is_missed() {
    let mut run = Run::new();

    run.tick(0, PREFERRED, 1);
    run.tick(1_500, PREFERRED, 2);
    run.tick(4_500, BAN, 3);
    run.tick(6_000, Seen::Other, 4);

    assert_eq!(run.games, 1, "PreferredHero opens a game folder");
    assert!(
        run.shots
            .iter()
            .any(|(_, name, f)| *name == "preferredhero_first.png" && *f == 1)
    );
    assert!(
        run.shots
            .iter()
            .any(|(_, name, f)| *name == "preferredhero_last.png" && *f == 2)
    );
    assert!(
        run.shots
            .iter()
            .any(|(_, name, f)| *name == "heroban_first.png" && *f == 3)
    );
}

#[test]
fn map_vote_after_preferred_hero_starts_next_game_folder() {
    let mut run = Run::new();

    run.tick(0, VOTE, 1);
    run.tick(1_500, PREFERRED, 2);
    // Lobby cancelled / requeued: a fresh MapVote opens a second folder.
    run.tick(4_500, VOTE, 3);

    assert_eq!(
        run.games, 2,
        "a new MapVote after PreferredHero must open a new game folder"
    );
}

#[test]
fn classify_maps_preferred_hero_to_pregame_phase() {
    let rgb = image::RgbImage::from_pixel(64, 36, image::Rgb([0, 0, 0]));
    let want = PregameWant::default();
    let examples = crate::daemon::pregame_ban_title::BanTitleExamples::default();
    assert_eq!(
        classify(want, &detect::GamePhase::PreferredHero, &rgb, &examples),
        Seen::Phase(PregamePhase::PreferredHero)
    );
}

#[test]
fn preferred_hero_settles_pending_map_vote_end() {
    // When the map vote moves on to PreferredHero without having seen the
    // SELECTING MAP result, vote_end settles and emits the incomplete marker.
    let mut tracker = PregameTracker::<u32>::new(Duration::from_millis(1_500));
    let start = Instant::now();
    let mut n = 0usize;
    let mut next_folder = || {
        n += 1;
        format!("g{n}")
    };

    let vote_checked = Classified {
        seen: VOTE,
        rejects: Rejects::default(),
        vote: VoteRead::Open,
        ban_slots: None,
    };
    let s1 = tracker.observe_checked(start, vote_checked, Some(1), &mut next_folder);
    assert!(s1.iter().any(|op| matches!(
        op,
        PregameOp::Save(shot) if shot.name == PregamePhase::MapVote.first_name()
    )));

    let pref_checked = Classified {
        seen: PREFERRED,
        rejects: Rejects::default(),
        vote: VoteRead::Unread,
        ban_slots: None,
    };
    let s2 = tracker.observe_checked(
        start + Duration::from_secs(3),
        pref_checked,
        Some(2),
        &mut next_folder,
    );
    assert!(
        s2.iter().any(|op| matches!(
            op,
            PregameOp::Mark { name, .. } if *name == MAPVOTE_INCOMPLETE_NAME
        )),
        "moving from MapVote to PreferredHero should settle vote_end: {s2:?}"
    );
}
