//! A sign-in that goes on after the guide closed, and the restart offer for
//! new reader packs.

use std::time::{Duration, Instant};

use super::super::*;
use super::*;

fn waiting_for_approval(guide: &mut GuideUi) {
    assert!(guide.open);
    guide.link_started(Ok(LinkStartOutcome::Ready(LinkStart {
        machine: LinkMachine::start(
            "device".into(),
            "ABCD-EFGH".into(),
            "https://crew.example".into(),
            5,
            600,
        ),
    })));
}

fn guide() -> GuideUi {
    GuideUi::startup(true, &Config::default(), Some("0.8.0"))
}

fn approved() -> Result<PollUpdate, String> {
    Ok(PollUpdate::Outcome(PollOutcome::Approved {
        token: "from-site".into(),
    }))
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(6)
}

/// Approved on the site, and the guide closed before the next poll, or
/// while that poll was on its way.
#[test]
fn closing_the_guide_does_not_drop_an_approved_sign_in() {
    for poll_first in [false, true] {
        let mut guide = guide();
        waiting_for_approval(&mut guide);
        if poll_first {
            assert!(guide.poll_request_if_due(soon()).is_some());
        }
        guide.skip();
        assert!(!guide.open);
        if !poll_first {
            assert!(guide.poll_request_if_due(soon()).is_some());
        }
        let patch = guide.poll_ready(approved()).expect("the token is saved");
        assert_eq!(
            patch.sync,
            Some(SyncConfig::new("https://crew.example", "from-site"))
        );
        assert!(guide.poll_request_if_due(soon()).is_none(), "done");
    }
}

#[test]
fn a_sign_in_nobody_approves_stops_by_itself() {
    let mut guide = guide();
    waiting_for_approval(&mut guide);
    guide.skip();
    let late = Instant::now() + Duration::from_secs(601);
    assert!(guide.poll_request_if_due(late).is_none());
    assert!(guide.poll_request_if_due(soon()).is_none(), "expired");
}

#[test]
fn a_code_that_comes_after_closing_is_not_polled() {
    let mut guide = guide();
    guide.set_sync_url("https://crew.example".into());
    assert!(guide.begin_sign_in().is_some());
    guide.skip();
    guide.link_started(Ok(LinkStartOutcome::Ready(LinkStart {
        machine: LinkMachine::start(
            "device".into(),
            "ABCD-EFGH".into(),
            "https://crew.example".into(),
            5,
            600,
        ),
    })));
    assert!(guide.poll_request_if_due(soon()).is_none());
}

#[test]
fn opening_the_guide_again_keeps_the_waiting_code() {
    let mut guide = guide();
    waiting_for_approval(&mut guide);
    guide.skip();
    // Another website may be saved. The code is not valid there.
    guide.reopen(&Config {
        sync: Some(SyncConfig::new("https://other.example", "tok")),
        ..Config::default()
    });
    assert!(guide.open);
    assert_eq!(guide.code_to_copy().as_deref(), Some("ABCD-EFGH"));
    assert_eq!(
        guide.prepare_site_url(),
        site_link_url("https://crew.example").ok()
    );
    assert!(guide.poll_request_if_due(soon()).is_some());
    assert!(guide.poll_ready(approved()).is_some());
    // A finished one is not carried over.
    guide.reopen(&Config::default());
    assert_eq!(guide.code_to_copy(), None);
}

/// The answer to a check belongs to the pair it asked about, also when the
/// guide was closed and opened again meanwhile.
#[test]
fn opening_the_guide_again_keeps_the_running_check() {
    let mut guide = guide();
    guide.set_sync_url("https://crew.example".into());
    guide.set_paste_token("first".into());
    assert!(guide.begin_check().is_some());
    guide.skip();
    guide.reopen(&Config::default());
    guide.set_sync_url("https://crew.example".into());
    guide.set_paste_token("second".into());
    assert!(guide.begin_check().is_none(), "one check at a time");
    let patch = guide
        .token_checked(Ok(TokenCheckResult::Connected {
            display_name: "FrozenTear".into(),
        }))
        .expect("the checked token is saved");
    assert_eq!(
        patch.sync,
        Some(SyncConfig::new("https://crew.example", "first"))
    );
    assert!(guide.begin_check().is_some(), "now the second one");
}

#[test]
fn a_sign_in_that_ends_after_closing_says_so() {
    let (_dir, mut app) = crate::fixtures::test_app();
    app.setup = guide();
    waiting_for_approval(&mut app.setup);
    let _ = app.update(Message::Setup(SetupMessage::Skip));
    app.toast = None;
    let _ = app.update(Message::Setup(SetupMessage::PollReady(approved())));
    assert_eq!(app.toast.as_deref(), Some(SIGNED_IN));
}

fn done(installed: bool) -> PackDone {
    PackDone {
        message: Ok(PACK_SAVED.to_string()),
        installed,
    }
}

fn at_packs() -> GuideUi {
    let mut guide = guide();
    while guide.flow.current() != GuideStep::ReaderPack {
        guide.flow.advance();
    }
    guide
}

#[test]
fn new_packs_offer_a_restart_only_while_a_tracker_runs() {
    for (installed, running, offered) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let mut guide = at_packs();
        guide.download_ready(done(installed), running);
        let texts = crate::chrome::texts_of(view(&guide));
        assert_eq!(
            texts.iter().any(|t| t == FINISH_AND_RESTART),
            offered,
            "{installed} {running}: {texts:?}"
        );
    }
    // A second press finds nothing new. The tracker still has the old packs.
    let mut guide = at_packs();
    guide.download_ready(done(true), true);
    guide.download_ready(done(false), true);
    assert!(guide.restart_offer);
}

#[test]
fn the_restart_button_closes_the_guide_and_restarts() {
    let (_dir, mut app) = crate::fixtures::test_app();
    // A demo app restarts nothing. The unreadable file keeps this one from
    // writing a config.toml.
    app.fixture = None;
    app.config_unreadable = true;
    app.daemon.pid = Some(4242);
    app.games.clear();
    app.setup = at_packs();
    let _ = app.update(Message::Setup(SetupMessage::PackReady(done(true))));
    assert!(app.setup.restart_offer);
    let _ = app.update(Message::Setup(SetupMessage::FinishAndRestart));
    assert!(!app.setup.open);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Restart));
}
