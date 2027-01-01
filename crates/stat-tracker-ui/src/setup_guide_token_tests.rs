//! Enter in the guide's fields, and Continue with a token that is not saved.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Id, Tree};
use iced::advanced::{Shell, clipboard};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::{Event, Point, Rectangle, Size, mouse};

use super::super::*;
use super::*;
use stat_tracker::config::Config;

/// The guide on its sign-in step, with `token` in the open paste field.
fn at_sign_in(token: &str) -> GuideUi {
    let mut guide = GuideUi::startup(true, &Config::default(), Some("0.8.0"));
    guide.flow.advance();
    guide.flow.advance();
    assert_eq!(guide.flow.current(), GuideStep::Sync);
    guide.set_sync_url("https://crew.example/".into());
    guide.paste_open = true;
    guide.set_paste_token(token.into());
    guide
}

/// A site sign-in that waits for its approval.
fn approvable() -> LinkStartOutcome {
    LinkStartOutcome::Ready(LinkStart {
        machine: LinkMachine::start(
            "device".into(),
            "ABCD-EFGH".into(),
            "https://crew.example".into(),
            5,
            600,
        ),
    })
}

struct FocusNth(usize, usize);

impl Operation for FocusNth {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if self.1 == self.0 {
            state.focus();
        }
        self.1 += 1;
    }
}

/// What one Enter does with the `field`th field focused, or none: the
/// messages from the widgets, then the one from the window's own shortcut.
fn enter(guide: &GuideUi, field: Option<usize>) -> Vec<String> {
    let renderer = crate::chrome::headless();
    let size = Size::new(1280.0, 860.0);
    let mut element = view(guide);
    let mut tree = Tree::new(&element);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
    if let Some(n) = field {
        let mut focus = FocusNth(n, 0);
        element
            .as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut focus);
        assert!(focus.1 > n, "only {} fields", focus.1);
    }
    let key = Key::Named(Named::Enter);
    let event = Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key.clone(),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    });
    let mut messages = Vec::new();
    let mut shell = Shell::new(&mut messages);
    element.as_widget_mut().update(
        &mut tree,
        &event,
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &renderer,
        &mut clipboard::Null,
        &mut shell,
        &Rectangle::new(Point::ORIGIN, size),
    );
    let status = if shell.is_event_captured() {
        iced::event::Status::Captured
    } else {
        iced::event::Status::Ignored
    };
    messages.extend(crate::app::guide_shortcut(status, true, false, &key));
    messages.iter().map(|m| format!("{m:?}")).collect()
}

#[test]
fn enter_in_a_field_checks_the_token_and_does_nothing_else() {
    let guide = at_sign_in("tok");
    for field in [0, 1] {
        assert_eq!(enter(&guide, Some(field)), ["Setup(CheckToken)"], "{field}");
    }
    assert_eq!(
        enter(&guide, None),
        ["Setup(Next)"],
        "no field has the keys"
    );
}

#[test]
fn continue_stays_while_the_token_is_not_saved() {
    let mut guide = at_sign_in("tok");
    guide.toggle_paste();
    for _ in 0..2 {
        assert!(guide.continue_step().is_none());
        assert_eq!(guide.flow.current(), GuideStep::Sync);
    }
    assert!(guide.paste_open, "the field it talks about is open");
    let texts = crate::chrome::texts_of(view(&guide));
    assert!(texts.iter().any(|t| t == TOKEN_NOT_SAVED), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Skip this step"), "{texts:?}");

    // A refused token is still not saved.
    assert_eq!(
        guide.begin_check(),
        Some(("https://crew.example".into(), "tok".into()))
    );
    assert!(
        guide
            .token_checked(Ok(TokenCheckResult::Rejected))
            .is_none()
    );
    guide.continue_step();
    assert_eq!(guide.flow.current(), GuideStep::Sync);

    // An accepted one is, and Continue goes on.
    guide.begin_check();
    let patch = guide
        .token_checked(Ok(TokenCheckResult::Connected {
            display_name: "FrozenTear".into(),
        }))
        .expect("saved");
    assert_eq!(
        patch.sync,
        Some(SyncConfig::new("https://crew.example", "tok"))
    );
    let texts = crate::chrome::texts_of(view(&guide));
    assert!(!texts.iter().any(|t| t == TOKEN_NOT_SAVED), "{texts:?}");
    guide.continue_step();
    assert_eq!(guide.flow.current(), GuideStep::ReaderPack);
}

#[test]
fn skip_this_step_leaves_an_unsaved_token_behind() {
    let mut guide = at_sign_in("tok");
    assert!(guide.begin_check().is_some());
    guide.skip_step();
    assert_eq!(
        guide.flow.current(),
        GuideStep::Sync,
        "the check still runs"
    );
    assert!(
        guide
            .token_checked(Ok(TokenCheckResult::Wait { seconds: 3 }))
            .is_none()
    );
    assert!(guide.skip_step().is_none());
    assert_eq!(guide.flow.current(), GuideStep::ReaderPack);
}

#[test]
fn nothing_unsaved_does_not_stop_the_guide() {
    // No token at all.
    let mut guide = at_sign_in("  ");
    assert!(!crate::chrome::texts_of(view(&guide)).contains(&"Skip this step".to_string()));
    guide.continue_step();
    assert_eq!(guide.flow.current(), GuideStep::ReaderPack);

    // The token that is already in config.toml, and one for another site.
    let config = Config {
        sync: Some(SyncConfig::new("https://crew.example", "tok")),
        ..Config::default()
    };
    let mut guide = at_sign_in("tok");
    guide.saved = GuideUi::startup(true, &config, None).saved;
    assert!(!guide.unsaved_token());
    guide.set_sync_url("https://other.example".into());
    assert!(guide.unsaved_token());
}

#[test]
fn enter_in_the_url_field_without_a_token_says_what_to_do() {
    let mut guide = at_sign_in("");
    guide.paste_open = false;
    assert_eq!(enter(&guide, Some(0)), ["Setup(CheckToken)"]);
    assert!(guide.begin_check().is_none());
    assert_eq!(guide.token_message.as_deref(), Some(TOKEN_MISSING));
    assert_eq!(guide.flow.current(), GuideStep::Sync);
}

#[test]
fn a_finished_sign_in_replaces_a_pasted_token() {
    let mut guide = at_sign_in("half-pas");
    guide.link_started(Ok(approvable()));
    guide
        .poll_ready(Ok(PollUpdate::Outcome(PollOutcome::Approved {
            token: "from-site".into(),
        })))
        .expect("saved");
    assert!(!guide.unsaved_token());
    guide.continue_step();
    assert_eq!(guide.flow.current(), GuideStep::ReaderPack);
}

#[test]
fn a_403_gives_the_websites_reason_and_not_the_token() {
    let mut guide = at_sign_in("tok");
    for (body, message) in [
        (
            r#"{"error":"Member is suspended or banned"}"#,
            "The website said: Member is suspended or banned. The token was not saved.",
        ),
        (
            "<html><body>Sorry, you have been blocked</body></html>",
            "The website refused the check and gave no reason. The token was not saved.",
        ),
    ] {
        guide.begin_check().expect("one check");
        let result = map_token_check(403, body, None);
        assert!(guide.token_checked(Ok(result)).is_none(), "not saved");
        let texts = crate::chrome::texts_of(view(&guide));
        assert!(texts.iter().any(|t| t == message), "{texts:?}");
        assert!(!texts.iter().any(|t| t == TOKEN_REJECTED), "{texts:?}");
        assert!(is_refusal(message));
        guide.continue_step();
        assert_eq!(guide.flow.current(), GuideStep::Sync);
    }
}

/// A checked token and a finished sign-in, each with a config.toml that
/// cannot be written.
#[test]
fn a_token_that_could_not_be_written_keeps_the_guide_on_the_step() {
    let checked = SetupMessage::TokenChecked(Ok(TokenCheckResult::Connected {
        display_name: "FrozenTear".into(),
    }));
    let signed_in = SetupMessage::PollReady(Ok(PollUpdate::Outcome(PollOutcome::Approved {
        token: "from-site".into(),
    })));
    for (message, token) in [(checked, "tok"), (signed_in, "from-site")] {
        let (_dir, mut app) = crate::fixtures::test_app();
        // A demo app saves nothing. The unreadable file stops this one's save.
        app.fixture = None;
        app.config_unreadable = true;
        app.setup = at_sign_in("tok");
        if matches!(message, SetupMessage::TokenChecked(_)) {
            app.setup.begin_check().expect("one check");
        }
        app.setup.link_started(Ok(approvable()));
        let _ = app.update(Message::Setup(message));
        assert!(app.toast.is_some());
        assert_eq!(app.setup.paste_token, token);
        let _ = app.update(Message::Setup(SetupMessage::Next));
        assert_eq!(app.setup.flow.current(), GuideStep::Sync, "{token}");
        let texts = crate::chrome::texts_of(view(&app.setup));
        assert!(texts.iter().any(|t| t == TOKEN_NOT_SAVED), "{texts:?}");
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("already saved") || t.starts_with("Connected as")),
            "{texts:?}"
        );
    }
}

#[test]
fn one_check_per_press() {
    let mut guide = at_sign_in("tok");
    assert!(guide.begin_check().is_some());
    assert!(
        guide.begin_check().is_none(),
        "a second press while the check is running does not schedule another request"
    );
    let _ = guide.token_checked(Ok(TokenCheckResult::Wait { seconds: 3 }));
    assert_eq!(
        guide.token_message.as_deref(),
        Some(rate_limit_message(3).as_str())
    );
    assert!(
        guide.begin_check().is_some(),
        "the next press can check once"
    );
}

/// A site that is down says nothing about the token.
#[test]
fn a_site_outage_is_not_a_bad_token() {
    for status in [500, 502, 503, 504, 522] {
        let mut guide = at_sign_in("tok");
        guide.begin_check().expect("one check");
        let result = map_token_check(status, "nope", None);
        assert!(guide.token_checked(Ok(result)).is_none(), "not saved");
        let texts = crate::chrome::texts_of(view(&guide));
        assert!(!texts.iter().any(|t| t == TOKEN_REJECTED), "{texts:?}");
        let message = guide.token_message.as_deref().unwrap();
        assert!(message.contains(&format!("HTTP {status}")), "{message}");
        assert!(is_refusal(message));
    }
    assert_eq!(map_token_check(401, "", None), TokenCheckResult::Rejected);
}

/// The fields can be edited while the check runs. What was checked is saved,
/// and the edit still has to be checked.
#[test]
fn an_edit_during_the_check_is_not_saved_with_it() {
    let edits: [fn(&mut GuideUi); 2] = [
        |guide| guide.set_sync_url("https://other.example".into()),
        |guide| guide.set_paste_token("other".into()),
    ];
    for edit in edits {
        let mut guide = at_sign_in("tok");
        guide.begin_check().expect("one check");
        edit(&mut guide);
        let patch = guide
            .token_checked(Ok(TokenCheckResult::Connected {
                display_name: "FrozenTear".into(),
            }))
            .expect("saved");
        assert_eq!(
            patch.sync,
            Some(SyncConfig::new("https://crew.example", "tok"))
        );
        assert!(guide.unsaved_token());
        guide.continue_step();
        assert_eq!(guide.flow.current(), GuideStep::Sync);
    }
}
