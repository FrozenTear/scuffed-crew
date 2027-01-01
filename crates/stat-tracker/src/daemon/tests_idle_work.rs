//! Where the daemon's idle work runs: the command tick's turn next to back
//! to back polls, and the process and input scans off the async threads.

use std::time::Duration;

use super::command_turn::{COMMAND_EVERY, CommandTurn};
use crate::main_tests::fn_source;

/// The run loop's two timers, with polls that each take `poll_takes`.
/// Returns the longest wait between two command ticks, or `None` when fewer
/// than two came within ten minutes.
async fn longest_command_wait(poll_takes: Duration, turns: bool) -> Option<Duration> {
    let skip = tokio::time::MissedTickBehavior::Skip;
    let mut poll_timer = tokio::time::interval(Duration::from_millis(1500));
    poll_timer.set_missed_tick_behavior(skip);
    let mut cmd_timer = tokio::time::interval(COMMAND_EVERY);
    cmd_timer.set_missed_tick_behavior(skip);
    let mut cmd_turn = CommandTurn::new();
    let started = tokio::time::Instant::now();
    let (mut last, mut longest) = (None, None);
    while started.elapsed() < Duration::from_secs(600) {
        tokio::select! {
            biased;
            _ = poll_timer.tick(), if !(turns && cmd_turn.due()) => {
                tokio::time::sleep(poll_takes).await;
            }
            _ = cmd_timer.tick() => {
                cmd_turn.taken();
                let now = tokio::time::Instant::now();
                longest = longest.max(last.map(|last| now - last));
                last = Some(now);
            }
        }
    }
    longest
}

/// P25: a poll as long as its interval left the command timer no turn.
#[tokio::test(start_paused = true)]
async fn commands_get_a_turn_between_back_to_back_polls() {
    let slow = Duration::from_millis(1600);
    assert_eq!(
        longest_command_wait(slow, false).await,
        None,
        "without the turn no command tick ever runs"
    );
    let wait = longest_command_wait(slow, true).await.expect("ticks");
    assert!(wait <= COMMAND_EVERY + slow, "{wait:?}");
    // A quick poll leaves room either way: the turn changes nothing.
    let quick = Duration::from_millis(400);
    assert_eq!(
        longest_command_wait(quick, true).await,
        longest_command_wait(quick, false).await
    );
}

#[test]
fn the_run_loop_uses_the_command_turn() {
    let body = fn_source("run_loop");
    assert!(
        body.contains("poll_timer.tick(), if auto_detect.enabled && !cmd_turn.due() =>"),
        "the poll arm stands back for a due command tick"
    );
    let arm = &body[body.find("cmd_timer.tick() =>").expect("command arm")..];
    assert!(arm.find("cmd_turn.taken();").expect("turn taken") < 80);
    let timer = body.find("let mut cmd_timer").expect("command timer");
    assert!(timer < body.find("CommandTurn::new()").expect("turn"));
}

/// P16: the daemon's `/proc` walk and the keyboard rescan run on blocking
/// threads, and the Companion memory takes the game gate's own process.
#[test]
fn the_scans_stay_off_the_async_threads() {
    let body = fn_source("run_loop");
    assert!(
        !body.contains(".is_running()"),
        "the blocking check is the app's"
    );
    assert_eq!(body.matches("game_gate.running().await").count(), 3);
    assert!(body.contains("game_gate.process().await"));
    let input = include_str!("../input.rs");
    let scanner = &input[input.find("async fn hotplug_scanner(").expect("scanner")..];
    assert!(scanner.contains("spawn_blocking(move || scan_and_open("));
}
