//! Where the daemon's idle work runs: the process and input scans stay off
//! the async threads.

use crate::main_tests::fn_source;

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
