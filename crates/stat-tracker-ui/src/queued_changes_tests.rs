//! The result and hero swap buttons with the tracker stopped and running.

use super::*;
use crate::app::Message;
use crate::fixtures::{dt, pm};
use stat_tracker::storage::{HeroSegment, Snapshot};

fn segment(hero: &str, snapshots: u32) -> HeroSegment {
    HeroSegment {
        hero: hero.into(),
        role: "Support".into(),
        first_seen: dt(2026, 9, 2, 21, 0),
        last_seen: dt(2026, 9, 2, 21, 10),
        snapshots,
        confirmed: snapshots >= 2,
        resolution: None,
    }
}

/// An app whose saved game list has one loss, with Ana and a lone Mercy read.
fn app_with_a_loss() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    let at = dt(2026, 9, 2, 21, 14);
    let mut m = pm(
        "s1", "Ana", "Ilios", "Support", "defeat", 14, 5, 16, 4200, 11200, 0, at,
    );
    m.heroes_played = vec![segment("Ana", 5), segment("Mercy", 1)];
    let snap = Snapshot {
        matches: vec![m],
        ..Snapshot::default()
    };
    let file = app.data_dir.join("live_snapshot.json");
    std::fs::write(file, serde_json::to_vec(&snap).unwrap()).unwrap();
    app.reload_games();
    assert_eq!(app.games[0].outcome, Outcome::Loss);
    (dir, app)
}

fn set_win(app: &mut TrackerApp) {
    let _ = app.update(Message::SetOutcome {
        session_id: "s1".into(),
        outcome: Outcome::Win,
    });
}

fn resolve(app: &mut TrackerApp, step: SegmentStep) {
    let _ = app.update(Message::ResolveSegment {
        session_id: "s1".into(),
        segment: 1,
        step,
    });
}

#[test]
fn a_result_set_while_the_tracker_is_stopped_shows_and_survives_a_reload() {
    let (_dir, mut app) = app_with_a_loss();
    set_win(&mut app);
    assert_eq!(app.games[0].outcome, Outcome::Win);
    assert_eq!(app.games[0].edited_fields, ["outcome"]);
    assert_eq!(
        app.toast.as_deref(),
        Some("Outcome set to victory. The tracker saves it the next time it runs.")
    );
    assert!(app.toast_action.is_some(), "the training report is offered");
    app.reload_games();
    assert_eq!(app.games[0].outcome, Outcome::Win);
}

#[test]
fn a_hero_swap_decision_shows_at_once() {
    let (_dir, mut app) = app_with_a_loss();
    let state = |app: &TrackerApp| {
        let s = &app.games[0].segments[1];
        (s.confirmed, s.dismissed)
    };
    assert_eq!(state(&app), (false, false));
    resolve(&mut app, SegmentStep::Dismiss);
    assert_eq!(state(&app), (false, true));
    assert_eq!(
        app.toast.as_deref(),
        Some("Hero swap dismissed. The tracker saves it the next time it runs.")
    );
    resolve(&mut app, SegmentStep::Undo);
    assert_eq!(state(&app), (false, false));
    resolve(&mut app, SegmentStep::Confirm);
    assert_eq!(state(&app), (true, false));
    app.reload_games();
    assert_eq!(state(&app), (true, false));
}

#[test]
fn a_running_tracker_needs_no_note() {
    let (_dir, mut app) = app_with_a_loss();
    app.daemon.pid = Some(4242);
    set_win(&mut app);
    assert_eq!(app.toast.as_deref(), Some("Outcome set to victory"));
    resolve(&mut app, SegmentStep::Confirm);
    assert_eq!(app.toast.as_deref(), Some("Hero swap confirmed"));
}
