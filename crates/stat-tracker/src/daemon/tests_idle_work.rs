//! Where the daemon's idle work runs: the command tick's turn next to back
//! to back polls, and the process and input scans off the async threads.

use std::time::Duration;

use super::command_turn::{COMMAND_EVERY, CommandTurn};
use crate::main_tests::fn_source;

const POLL_EVERY: Duration = Duration::from_millis(1500);

/// The longest wait from the start of one pass to the start of the next, or
/// `None` when fewer than two came within ten minutes.
#[derive(Debug, PartialEq)]
struct LongestWait {
    command: Option<Duration>,
    poll: Option<Duration>,
}

/// The run loop's two timers, with polls and command passes that each take
/// as long as given.
async fn longest_wait(poll_takes: Duration, command_takes: Duration, turns: bool) -> LongestWait {
    let skip = tokio::time::MissedTickBehavior::Skip;
    let mut poll_timer = tokio::time::interval(POLL_EVERY);
    poll_timer.set_missed_tick_behavior(skip);
    let mut cmd_timer = tokio::time::interval(COMMAND_EVERY);
    cmd_timer.set_missed_tick_behavior(skip);
    let mut cmd_turn = CommandTurn::new();
    let started = tokio::time::Instant::now();
    let mut longest = LongestWait {
        command: None,
        poll: None,
    };
    let (mut last_command, mut last_poll) = (None, None);
    while started.elapsed() < Duration::from_secs(600) {
        tokio::select! {
            biased;
            _ = poll_timer.tick(), if !(turns && cmd_turn.due()) => {
                let now = tokio::time::Instant::now();
                longest.poll = longest.poll.max(last_poll.map(|last| now - last));
                last_poll = Some(now);
                tokio::time::sleep(poll_takes).await;
            }
            _ = cmd_timer.tick() => {
                let now = tokio::time::Instant::now();
                longest.command = longest.command.max(last_command.map(|last| now - last));
                last_command = Some(now);
                tokio::time::sleep(command_takes).await;
                cmd_turn.taken();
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
        longest_wait(slow, Duration::ZERO, false).await.command,
        None,
        "without the turn no command tick ever runs"
    );
    let wait = longest_wait(slow, Duration::ZERO, true).await;
    let wait = wait.command.expect("ticks");
    assert!(wait <= COMMAND_EVERY + slow, "{wait:?}");
    // A quick poll leaves room either way: the turn changes nothing.
    let quick = Duration::from_millis(400);
    assert_eq!(
        longest_wait(quick, Duration::ZERO, true).await,
        longest_wait(quick, Duration::ZERO, false).await
    );
}

/// The turn must not starve the other side: a command pass longer than its
/// interval still leaves each next turn to a waiting poll.
#[tokio::test(start_paused = true)]
async fn polls_get_a_turn_between_slow_command_passes() {
    let command = Duration::from_millis(3200);
    for poll in [Duration::from_millis(400), Duration::from_millis(1600)] {
        let wait = longest_wait(poll, command, true).await;
        let between = wait.poll.expect("polls");
        assert!(between <= command + poll.max(POLL_EVERY), "{wait:?}");
        let between = wait.command.expect("commands");
        assert!(between <= command + COMMAND_EVERY + poll, "{wait:?}");
    }
}

#[test]
fn the_run_loop_uses_the_command_turn() {
    let body = fn_source("run_loop");
    assert!(
        body.contains("poll_timer.tick(), if auto_detect.enabled && !cmd_turn.due() =>"),
        "the poll arm stands back for a due command tick"
    );
    let arm = &body[body.find("cmd_timer.tick() =>").expect("command arm")..];
    let (pass, after) = arm.split_once("cmd_turn.taken();").expect("turn taken");
    assert!(
        after.chars().all(|c| c.is_whitespace() || c == '}'),
        "the turn is counted from the end of the command pass: {after}"
    );
    assert!(!pass.contains("continue"), "no way around it");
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
