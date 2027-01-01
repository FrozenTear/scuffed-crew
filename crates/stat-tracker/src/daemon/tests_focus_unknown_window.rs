//! Naming the window in front when Tabs are ignored and the game was never
//! seen (`focus/unknown_window.rs`). Fake sources only.

use super::focus::*;
use super::tests_focus_gate::{FakeSource, window};
use std::sync::Arc;
use std::time::Instant;

fn guard_on(id: &str) -> (Arc<FakeSource>, FocusGuard) {
    let source = FakeSource::new(window(id));
    let guard = FocusGuard::new(true, Some(source.clone()), None);
    (source, guard)
}

/// One Tab press: the focus check, then the count when it was skipped.
async fn tab(guard: &FocusGuard) -> Option<String> {
    match guard.check_for(Instant::now(), false).await {
        GateDecision::Pause => guard.note_ignored_tab(),
        GateDecision::Read => None,
    }
}

#[tokio::test]
async fn the_window_most_ignored_tabs_went_to_is_named() {
    let (source, guard) = guard_on("steam_app_0");
    assert_eq!(tab(&guard).await, None);
    assert_eq!(tab(&guard).await, None, "an Alt+Tab or two says nothing");
    assert_eq!(tab(&guard).await.as_deref(), Some("steam_app_0"));
    assert_eq!(tab(&guard).await.as_deref(), Some("steam_app_0"));
    source.set(window("firefox"));
    for _ in 0..3 {
        assert_eq!(
            tab(&guard).await.as_deref(),
            Some("steam_app_0"),
            "fewer Tabs in a browser do not replace the game"
        );
    }
}

#[tokio::test]
async fn both_class_strings_give_one_id_and_no_window_gives_none() {
    let (source, guard) = guard_on("x");
    source.set(FocusRead::Window(vec!["wine".into(), "umu-default".into()]));
    tab(&guard).await;
    tab(&guard).await;
    assert_eq!(tab(&guard).await.as_deref(), Some("umu-default"));
    for read in [FocusRead::NoWindow, FocusRead::Window(vec![String::new()])] {
        let (source, guard) = guard_on("x");
        source.set(read);
        for _ in 0..5 {
            assert_eq!(tab(&guard).await, None);
        }
    }
}

#[tokio::test]
async fn nothing_is_named_once_overwatch_was_in_front() {
    let (source, guard) = guard_on("overwatch.exe");
    assert_eq!(tab(&guard).await, None);
    source.set(window("discord"));
    for _ in 0..5 {
        assert_eq!(tab(&guard).await, None, "the game's id is known");
    }
    // The game stopped: a change of state, not a new game.
    game_edge_with(Some(&guard), true, false);
    for _ in 0..5 {
        assert_eq!(tab(&guard).await, None);
    }
    // A new game may come up under another id.
    game_edge_with(Some(&guard), false, true);
    tab(&guard).await;
    tab(&guard).await;
    assert_eq!(tab(&guard).await.as_deref(), Some("discord"));
}

/// The Tab arm counts each press it skips, and the daemon takes the
/// config's ids before the gate is set up.
#[test]
fn the_daemon_counts_skipped_tabs_and_takes_the_config_ids() {
    let squash = |text: &str| -> String { text.split_whitespace().collect() };
    let event_loop = squash(include_str!("event_loop.rs"));
    assert!(event_loop.contains(
        "ifdaemon::focus::tab_skip(Instant::now()).await{daemon::focus::note_ignored_tab();"
    ));
    let lifecycle = squash(include_str!("lifecycle.rs"));
    let ids = lifecycle
        .find("stat_tracker::game_window::set_extra_ids(&config.game_window_ids);")
        .expect("the config ids are set");
    assert!(ids < lifecycle.find("daemon::focus::install(").expect("gate"));
}
