//! The input notice while keyboards are open but no Tab can arrive.

use crate::*;
use stat_tracker::input::KeyboardHealth;
use std::time::Duration;

/// A keyboard that opens and never sends a key.
struct Silent;

impl stat_tracker::tab_retry::TabKeySource for Silent {
    async fn next_key(&mut self) -> Result<detect::TabKey, Box<dyn std::error::Error>> {
        std::future::pending().await
    }
}

fn notice(dir: &std::path::Path) -> String {
    stat_tracker::ocr_status::read_status(dir)
        .map(|status| status.input_notice)
        .unwrap_or_default()
}

#[test]
fn each_keyboard_health_has_its_own_sentence() {
    assert_eq!(keyboard_notice(KeyboardHealth::Readable), "");
    let grabbed = keyboard_notice(KeyboardHealth::AllGrabbed);
    assert!(grabbed.contains("taken over every keyboard"), "{grabbed}");
    let gone = keyboard_notice(KeyboardHealth::NoneLeft);
    assert!(gone.contains("No keyboard is connected"), "{gone}");
    // The input group is not the problem in either case.
    for text in [grabbed, gone] {
        assert!(!text.contains("usermod"), "{text}");
    }
}

/// The retry that opens the keyboards finds every one of them grabbed: the
/// notice it published stays. When one can be read, the log says so too.
#[tokio::test(start_paused = true)]
async fn a_reopen_keeps_the_notice_the_open_published() {
    for health in [KeyboardHealth::AllGrabbed, KeyboardHealth::Readable] {
        let log = crate::main_tests::test_log::TestLog::default();
        let sub = tracing_subscriber::fmt()
            .with_writer(log.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .finish();
        let _sub = tracing::subscriber::set_default(sub);
        tracing::callsite::rebuild_interest_cache();
        let dir = tempfile::tempdir().expect("tempdir");
        let open_dir = dir.path().to_path_buf();
        let open = move || {
            // As the real open does before it returns.
            stat_tracker::ocr_status::publish_input_notice(&open_dir, keyboard_notice(health));
            Ok(Silent)
        };
        let retry = Duration::from_secs(30);
        let mut input =
            KeyboardInput::new(Err("denied".into()), open, dir.path().to_path_buf(), retry);
        assert_eq!(notice(dir.path()), NO_KEYBOARD_NOTICE);
        tokio::select! {
            biased;
            _ = input.wait_tab() => panic!("no key was sent"),
            _ = tokio::time::sleep(retry * 2) => {}
        }
        assert!(input.available());
        assert_eq!(notice(dir.path()), keyboard_notice(health));
        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert_eq!(
            log.matches("keyboard input available").count(),
            usize::from(health == KeyboardHealth::Readable),
            "{log}"
        );
    }
}

/// The daemon publishes each health the real keyboards report.
#[test]
fn the_daemon_hands_the_keyboard_health_to_the_input_notice() {
    let open: String = crate::main_tests::source_text::fn_source("open_keyboard_or_shutdown")
        .split_whitespace()
        .collect();
    assert!(
        open.contains("publish_input_notice(&notice_dir,keyboard_notice(health));"),
        "{open}"
    );
}
