//! The status pill's words, menu, keys, confirm and error state.
//! The verbs' tasks are returned, not run, so nothing touches the host's
//! tracker.

use super::*;
use crate::nav::bar_status;
use crate::nav_fit::{ERROR_GAP, layout, one_line_width, pill_chevron, status_gap};
use crate::settings_model::AdvancedSection;

/// A live (not demo) app on the 0.6 layout, with the tracker down.
fn live() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    app.fixture = None;
    app.nav_style = NavStyle::TopTabs;
    app.daemon.pid = None;
    app.game_running = false;
    app.live_game_session = None;
    app.toast = None;
    (dir, app)
}

/// [`live`] with the tracker up.
fn running() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = live();
    app.daemon.pid = Some(4242);
    (dir, app)
}

fn send(app: &mut TrackerApp, msg: Msg) {
    let _ = app.update(Message::Pill(msg));
}

fn key(app: &mut TrackerApp, k: Key) {
    send(app, Msg::Key(k));
}

fn status(app: &TrackerApp) -> HeaderStatus {
    tracker_status::header_status_for(app)
}

/// The words, time and chevron the bar draws at `width`.
fn drawn(status: HeaderStatus, width: f32) -> (String, Option<String>, bool) {
    let fit = layout(width, status, Some("00:40"), 0);
    let (label, time) = bar_status(status, Some("00:40"), fit.status);
    (label, time, pill_chevron(status, fit.status, width))
}

#[test]
fn the_pill_words_follow_the_spec_at_720_1000_1280_and_1440() {
    use HeaderStatus::*;
    for width in [720.0, 1000.0] {
        assert_eq!(drawn(Waiting, width), ("Ready".into(), None, false));
        assert_eq!(drawn(Down, width), ("Stopped".into(), None, false));
        assert_eq!(drawn(Capturing, width), ("In game".into(), None, false));
        assert_eq!(
            drawn(StartFailed, width),
            ("Couldn't start".into(), None, false)
        );
        assert_eq!(drawn(TokenRejected, width).0, "Token rejected");
        assert_eq!(drawn(FocusUnknown, width), ("?".into(), None, false));
    }
    for width in [1280.0, 1440.0] {
        assert_eq!(
            drawn(Waiting, width),
            (
                "Tracker ready · last game".into(),
                Some("00:40".into()),
                true
            )
        );
        assert_eq!(drawn(Down, width).0, "Tracker stopped · last game");
        assert_eq!(
            drawn(StartFailed, width),
            ("Couldn't start the tracker".into(), None, true)
        );
        assert_eq!(
            drawn(TokenRejected, width).0,
            "Website token rejected · last game"
        );
        let unreadable = drawn(FocusUnknown, width);
        assert_eq!(unreadable.0, "Can't tell which window is in front");
        assert!(unreadable.2, "the unreadable pill's chevron opens the menu");
    }
    assert_eq!(drawn(Capturing, 1280.0).0, "Watching Overwatch ·");
    assert_eq!(drawn(Capturing, 1440.0).0, "Watching Overwatch · last game");
    assert_eq!(
        drawn(CapturingAnyWindow, 1440.0).0,
        "Capturing in any window · last game"
    );
    assert_eq!(
        drawn(Paused, 1280.0).0,
        "Paused while Overwatch isn't in front"
    );
    // A verb in flight says the same at every width, with no time and no
    // chevron.
    for (busy, words) in [
        (Starting, "Starting..."),
        (Restarting, "Restarting..."),
        (Stopping, "Stopping..."),
    ] {
        for width in [720.0, 1000.0, 1280.0, 1440.0] {
            assert_eq!(drawn(busy, width), (words.into(), None, false), "{width}");
        }
    }
}

/// Spec 1.3: at 1000 px the Error pill has no chevron and leaves at least
/// 16 px to the Settings tab.
#[test]
fn the_error_pill_at_1000_px_keeps_its_gap_to_the_settings_tab() {
    for count in [0, 1, 159] {
        let fit = layout(1000.0, HeaderStatus::StartFailed, None, count);
        assert!(fit.one_line, "{count}");
        assert!(!pill_chevron(HeaderStatus::StartFailed, fit.status, 1000.0));
        let need = one_line_width(1000.0, fit, HeaderStatus::StartFailed, None, count);
        let gap = 1000.0 - need + status_gap(HeaderStatus::StartFailed);
        assert!(gap >= ERROR_GAP, "{count}: {gap}");
    }
    assert_eq!(status_gap(HeaderStatus::StartFailed), ERROR_GAP);
}

#[test]
fn the_menu_lists_what_the_tracker_can_do() {
    let (_dir, mut app) = live();
    assert_eq!(items(&app), [Item::Start]);
    app.daemon.pid = Some(4242);
    assert_eq!(items(&app), [Item::Restart, Item::Stop]);
    app.pill.failure = Some(Failure {
        verb: DaemonVerb::Restart,
        reason: "systemctl failed".into(),
    });
    assert_eq!(items(&app), [Item::Troubleshooting, Item::Retry]);
    // The demo, the classic layout and any busy mark have no menu.
    app.pill.failure = None;
    app.fixture = Some(crate::cli::FixtureKind::Empty);
    assert!(items(&app).is_empty());
    app.fixture = None;
    app.nav_style = NavStyle::ClassicSidebar;
    assert!(items(&app).is_empty());
    app.nav_style = NavStyle::TopTabs;
    app.daemon_busy = true;
    assert!(items(&app).is_empty());
}

#[test]
fn a_click_opens_and_closes_the_menu() {
    let (_dir, mut app) = running();
    assert!(menu_layer(&app).is_none());
    send(&mut app, Msg::Toggle);
    assert_eq!(app.pill.menu, Some(0));
    assert!(menu_layer(&app).is_some());
    send(&mut app, Msg::Toggle);
    assert_eq!(app.pill.menu, None);
    send(&mut app, Msg::Toggle);
    send(&mut app, Msg::Close);
    assert_eq!(app.pill.menu, None, "a click outside closes it");
    // Choosing an item closes it too.
    send(&mut app, Msg::Toggle);
    send(&mut app, Msg::Choose(Item::Restart));
    assert_eq!(app.pill.menu, None);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Restart));
}

#[test]
fn the_keys_open_move_choose_and_close_the_menu() {
    let (_dir, mut app) = running();
    // Nothing has the keys until Tab lands on the pill.
    key(&mut app, Key::Enter);
    assert!(!app.pill.focused && app.pill.menu.is_none());
    key(&mut app, Key::Tab);
    assert!(app.pill.focused && owns_keys(&app));
    key(&mut app, Key::Space);
    assert_eq!(app.pill.menu, Some(0));
    key(&mut app, Key::Down);
    assert_eq!(app.pill.menu, Some(1));
    key(&mut app, Key::Down);
    assert_eq!(app.pill.menu, Some(0), "the arrows wrap");
    key(&mut app, Key::Up);
    assert_eq!(app.pill.menu, Some(1));
    key(&mut app, Key::Escape);
    assert_eq!(app.pill.menu, None);
    assert!(
        app.pill.focused,
        "Escape closes the menu, the pill keeps focus"
    );
    key(&mut app, Key::Enter);
    key(&mut app, Key::Down);
    key(&mut app, Key::Enter);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Stop));
    assert_eq!(app.pill.menu, None);
    // Choosing dropped the pill's focus. Tab lands on it, and Tab again leaves.
    assert!(!app.pill.focused && !owns_keys(&app));
    key(&mut app, Key::Tab);
    assert!(app.pill.focused && owns_keys(&app));
    key(&mut app, Key::Tab);
    assert!(!app.pill.focused && !owns_keys(&app));
}

/// Tab, then Enter twice, in a Games edit field. Enter is the field's, and
/// the Tab that leaves the field does not hand the pill the next two
/// Enters: no Start, no Restart, no Troubleshooting, and the typed
/// correction stays.
#[test]
fn tab_enter_enter_in_a_games_edit_field_keeps_the_correction() {
    use crate::model::{EditField, EditForm, Screen};
    use iced::advanced::widget::Tree;
    use iced::advanced::{Layout, Shell, clipboard, layout::Limits};
    use iced::keyboard::key::Named;
    use iced::keyboard::{Key as IcedKey, Modifiers};
    use iced::mouse::Cursor;
    use iced::{Event, Point, Rectangle, Size};

    for (name, running_tracker, failed) in [
        ("stopped", false, false),
        ("running", true, false),
        ("error", false, true),
    ] {
        let (_dir, mut app) = if running_tracker { running() } else { live() };
        if failed {
            app.pill.failure = Some(Failure {
                verb: DaemonVerb::Start,
                reason: "systemctl failed".into(),
            });
        }
        app.screen = Screen::Games;
        app.editing = true;
        app.expanded = Some("game-1".into());
        app.edit = EditForm {
            session_id: "game-1".into(),
            elims: "72".into(),
            ..EditForm::default()
        };
        let edit = app.edit.clone();

        let mut form = crate::widgets::edit_form(&edit, "game-1");
        let renderer = crate::chrome::headless();
        let size = Size::new(1280.0, 900.0);
        let mut tree = Tree::new(&form);
        let node =
            form.as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        form.as_widget_mut().operate(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &mut FocusId {
                id: iced::widget::Id::new("edit-elims"),
            },
        );

        let viewport = Rectangle::new(Point::ORIGIN, size);
        let send_key = |form: &mut iced::Element<'_, crate::app::Message>,
                        tree: &mut Tree,
                        named: Named|
         -> (bool, Vec<crate::app::Message>) {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let event = Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: IcedKey::Named(named),
                modified_key: IcedKey::Named(named),
                physical_key: iced::keyboard::key::Physical::Unidentified(
                    iced::keyboard::key::NativeCode::Unidentified,
                ),
                location: iced::keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: None,
                repeat: false,
            });
            form.as_widget_mut().update(
                tree,
                &event,
                Layout::new(&node),
                Cursor::Unavailable,
                &renderer,
                &mut clipboard::Null,
                &mut shell,
                &viewport,
            );
            (shell.is_event_captured(), messages)
        };

        let (captured, messages) = send_key(&mut form, &mut tree, Named::Enter);
        assert!(captured, "{name}: Enter in the field is captured");
        assert!(
            messages.iter().any(|m| matches!(
                m,
                crate::app::Message::EditField(EditField::Elims, v) if v == "72"
            )),
            "{name}: Enter keeps the typed value, {messages:?}"
        );
        for message in messages {
            let _ = app.update(message);
        }
        assert_eq!(app.edit.elims, "72", "{name}");
        assert_eq!(app.pill.in_flight, None, "{name}");
        assert_eq!(app.screen, Screen::Games, "{name}");

        let (captured, _) = send_key(&mut form, &mut tree, Named::Tab);
        assert!(!captured, "{name}: the field does not take Tab");
        key(&mut app, Key::Tab);
        assert!(
            !app.pill.focused && app.pill.field_tab_released,
            "{name}: Tab leaves the edit field and does not open the pill"
        );
        assert!(!owns_keys(&app), "{name}: a Games row keeps its keys");
        form.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut UnfocusAll);

        for _ in 0..2 {
            let (captured, messages) = send_key(&mut form, &mut tree, Named::Enter);
            assert!(!captured, "{name}: Enter after Tab is not the field's");
            assert!(messages.is_empty(), "{name}: {messages:?}");
            key(&mut app, Key::Enter);
        }
        assert_eq!(app.pill.in_flight, None, "{name}");
        assert_eq!(app.pill.menu, None, "{name}");
        assert_eq!(app.pill.confirm, None, "{name}");
        assert_eq!(app.screen, Screen::Games, "{name}");
        assert!(app.editing, "{name}");
        assert_eq!(app.edit.elims, "72", "{name}");
        assert!(
            !app.page_state.is_open(AdvancedSection::Troubleshooting),
            "{name}"
        );
    }
}

struct FocusId {
    id: iced::widget::Id,
}

impl iced::advanced::widget::Operation for FocusId {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn focusable(
        &mut self,
        id: Option<&iced::widget::Id>,
        _bounds: iced::Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Focusable,
    ) {
        if id == Some(&self.id) {
            state.focus();
        }
    }
}

/// The Tab after the one that left the edit field lands on the pill.
/// Typing in the field again makes the next Tab leave the field.
#[test]
fn the_tab_after_leaving_a_games_edit_field_lands_on_the_pill() {
    let (_dir, mut app) = live();
    app.screen = crate::model::Screen::Games;
    app.editing = true;
    app.edit.elims = "72".into();
    key(&mut app, Key::Tab);
    assert!(!app.pill.focused && app.pill.field_tab_released);
    key(&mut app, Key::Enter);
    key(&mut app, Key::Enter);
    assert_eq!((app.pill.menu, app.pill.in_flight), (None, None));
    assert_eq!(app.edit.elims, "72");
    key(&mut app, Key::Tab);
    assert!(app.pill.focused && !app.pill.field_tab_released);
    // A click back in the field, then more typing: the next Tab leaves
    // the field again instead of opening the pill.
    send(&mut app, Msg::Press);
    assert!(!app.pill.focused);
    let _ = app.update(Message::EditField(
        crate::model::EditField::Elims,
        "723".into(),
    ));
    assert_eq!(app.edit.elims, "723");
    assert!(!app.pill.field_tab_released);
    key(&mut app, Key::Tab);
    assert!(!app.pill.focused && app.pill.field_tab_released);
    assert_eq!(app.edit.elims, "723");
}

/// A mouse press drops the pill's focus, including a press a widget took,
/// and does not close an open menu. The Games row keys come back.
#[test]
fn a_mouse_press_clears_pill_focus() {
    use iced::event::Status;
    use iced::mouse::{Button, Event as Mouse};
    use iced::{Event, Point};

    let (_dir, mut app) = running();
    app.screen = crate::model::Screen::Games;
    app.expanded = Some("game-1".into());
    key(&mut app, Key::Tab);
    assert!(app.pill.focused && owns_keys(&app));
    send(&mut app, Msg::Toggle);
    assert_eq!(app.pill.menu, Some(0));
    for button in [Button::Left, Button::Right, Button::Middle] {
        app.pill.focused = true;
        app.pill.field_tab_released = true;
        let event = Event::Mouse(Mouse::ButtonPressed(button));
        let msg = from_event(event, Status::Captured).expect("a press");
        let _ = app.update(msg);
        assert!(!app.pill.focused, "{button:?}");
        assert!(!app.pill.field_tab_released, "{button:?}");
        assert_eq!(app.pill.menu, Some(0), "{button:?}: the menu stays open");
    }
    app.pill.menu = None;
    app.pill.focused = true;
    send(&mut app, Msg::Press);
    assert!(!app.pill.focused && !owns_keys(&app));
    app.pill.focused = true;
    let moved = Event::Mouse(Mouse::CursorMoved {
        position: Point::ORIGIN,
    });
    assert!(from_event(moved, Status::Ignored).is_none());
    assert!(app.pill.focused);
}

/// Choosing a menu item drops the pill's focus in every menu: Start,
/// Restart and Troubleshooting.
#[test]
fn a_menu_choice_clears_pill_focus() {
    let (_dir, mut app) = live();
    key(&mut app, Key::Tab);
    key(&mut app, Key::Enter);
    key(&mut app, Key::Enter);
    assert!(!app.pill.focused && !owns_keys(&app));
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Start));

    let (_dir, mut app) = running();
    key(&mut app, Key::Tab);
    key(&mut app, Key::Enter);
    key(&mut app, Key::Enter);
    assert!(!app.pill.focused);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Restart));

    let (_dir, mut app) = live();
    app.pill.failure = Some(Failure {
        verb: DaemonVerb::Start,
        reason: "systemctl failed".into(),
    });
    key(&mut app, Key::Tab);
    assert!(app.pill.focused);
    key(&mut app, Key::Enter);
    key(&mut app, Key::Enter);
    assert!(!app.pill.focused && !owns_keys(&app));
    assert_eq!(app.screen, crate::model::Screen::Settings);
    assert!(app.page_state.is_open(AdvancedSection::Troubleshooting));
}

/// The status tooltip, including its menu hint, is not drawn while the
/// menu is open, and it is back when the menu closes.
#[test]
fn the_status_tooltip_is_hidden_while_the_menu_is_open() {
    let (_dir, mut app) = running();
    let closed = crate::nav::pill_tip(&app, status(&app), StatusForm::Long, Some("00:40"));
    assert!(closed.iter().any(|(line, _)| line == MENU_HINT));
    assert!(bar_has_tooltip(&app));
    send(&mut app, Msg::Toggle);
    assert!(app.pill.menu.is_some());
    assert!(crate::nav::pill_tip(&app, status(&app), StatusForm::Long, Some("00:40")).is_empty());
    assert!(!bar_has_tooltip(&app));
    send(&mut app, Msg::Close);
    assert!(app.pill.menu.is_none());
    assert!(bar_has_tooltip(&app));
}

fn bar_has_tooltip(app: &TrackerApp) -> bool {
    use iced::advanced::widget::Tree;
    let bar = crate::nav::top_bar(app, 1280.0);
    let sample: iced::Element<'_, Message> = iced::widget::tooltip(
        iced::widget::text(""),
        iced::widget::text(""),
        iced::widget::tooltip::Position::Top,
    )
    .into();
    let tag = Tree::new(&sample).tag;
    fn walk(tree: &Tree, tag: &iced::advanced::widget::tree::Tag) -> bool {
        tree.tag == *tag || tree.children.iter().any(|child| walk(child, tag))
    }
    walk(&Tree::new(&bar), &tag)
}

struct UnfocusAll;

impl iced::advanced::widget::Operation for UnfocusAll {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn focusable(
        &mut self,
        _id: Option<&iced::widget::Id>,
        _bounds: iced::Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Focusable,
    ) {
        state.unfocus();
    }
}

#[test]
fn the_key_listener_reads_plain_keys_only() {
    use iced::keyboard::key::Named;
    use iced::keyboard::{Key as K, Modifiers};
    let plain = Modifiers::empty();
    assert_eq!(pill_key(&K::Named(Named::Tab), plain), Some(Key::Tab));
    assert_eq!(
        pill_key(&K::Named(Named::Tab), Modifiers::SHIFT),
        Some(Key::Tab)
    );
    assert_eq!(pill_key(&K::Named(Named::Enter), plain), Some(Key::Enter));
    assert_eq!(pill_key(&K::Named(Named::Space), plain), Some(Key::Space));
    assert_eq!(pill_key(&K::Named(Named::ArrowUp), plain), Some(Key::Up));
    assert_eq!(
        pill_key(&K::Named(Named::ArrowDown), plain),
        Some(Key::Down)
    );
    assert_eq!(pill_key(&K::Named(Named::Escape), plain), Some(Key::Escape));
    assert_eq!(pill_key(&K::Named(Named::Tab), Modifiers::CTRL), None);
    assert_eq!(pill_key(&K::Character("a".into()), plain), None);
    let tab = K::Named(Named::Tab);
    assert!(key_message(&tab, plain, iced::event::Status::Ignored).is_some());
    assert!(
        key_message(&tab, plain, iced::event::Status::Captured).is_none(),
        "a field that took the key keeps it"
    );
}

#[test]
fn the_unreadable_pill_keeps_opening_settings_and_down_opens_the_menu() {
    let (_dir, mut app) = running();
    app.game_running = true;
    let unreadable = Some(stat_tracker::ocr_status::FocusGateStatus::Unreadable);
    let now = std::time::Instant::now();
    app.page_state.focus.observe(unreadable, now);
    let later = now + crate::focus_status::UNREADABLE_AFTER;
    app.page_state.focus.observe(unreadable, later);
    assert_eq!(status(&app), HeaderStatus::FocusUnknown);
    key(&mut app, Key::Tab);
    key(&mut app, Key::Enter);
    assert_eq!(app.screen, crate::model::Screen::Settings);
    assert_eq!(app.pill.menu, None);
    key(&mut app, Key::Down);
    assert_eq!(app.pill.menu, Some(0));
    assert_eq!(items(&app), [Item::Restart, Item::Stop]);
}

#[test]
fn stop_and_restart_ask_first_only_mid_game() {
    let (dir, mut app) = running();
    // Overwatch open on a menu is not a match in progress.
    app.game_running = true;
    assert!(!match_in_progress(&app));
    send(&mut app, Msg::Choose(Item::Stop));
    assert_eq!(app.pill.confirm, None);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Stop));

    // A live game on the Games tab asks first; Keep tracking is the default.
    let (_dir2, mut app) = running();
    app.live_game_session = Some("live".into());
    send(&mut app, Msg::Choose(Item::Stop));
    let asked = app.pill.confirm.expect("asks first");
    assert_eq!(asked.verb, DaemonVerb::Stop);
    assert!(!asked.on_action, "Keep tracking has the keyboard");
    assert!(confirm_layer(&app).is_some());
    assert!(owns_keys(&app));
    key(&mut app, Key::Enter);
    assert_eq!(app.pill.confirm, None);
    assert_eq!(app.pill.in_flight, None, "Enter keeps tracking");
    send(&mut app, Msg::Choose(Item::Restart));
    key(&mut app, Key::Escape);
    assert_eq!((app.pill.confirm, app.pill.in_flight), (None, None));
    send(&mut app, Msg::Choose(Item::Restart));
    send(&mut app, Msg::Keep);
    assert_eq!((app.pill.confirm, app.pill.in_flight), (None, None));
    send(&mut app, Msg::Choose(Item::Restart));
    key(&mut app, Key::Tab);
    assert!(app.pill.confirm.unwrap().on_action);
    key(&mut app, Key::Enter);
    assert_eq!(app.pill.confirm, None);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Restart));
    drop(dir);

    // The open game file asks too.
    let (dir, mut app) = running();
    std::fs::write(dir.path().join("active_game.json"), "{}").unwrap();
    assert!(match_in_progress(&app));
    send(&mut app, Msg::Choose(Item::Restart));
    assert_eq!(app.pill.confirm.map(|c| c.verb), Some(DaemonVerb::Restart));
    send(&mut app, Msg::Go);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Restart));
}

#[test]
fn start_retry_and_the_demo_never_ask() {
    let (_dir, mut app) = live();
    app.live_game_session = Some("live".into());
    assert!(!asks_first(&app, DaemonVerb::Start));
    send(&mut app, Msg::Choose(Item::Start));
    assert_eq!(app.pill.confirm, None);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Start));

    let (_dir, mut app) = running();
    app.live_game_session = Some("live".into());
    app.pill.failure = Some(Failure {
        verb: DaemonVerb::Restart,
        reason: "failed".into(),
    });
    send(&mut app, Msg::Choose(Item::Retry));
    assert_eq!(app.pill.confirm, None);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Restart));

    let (_dir, mut demo) = crate::fixtures::test_app();
    demo.live_game_session = Some("live".into());
    assert!(!asks_first(&demo, DaemonVerb::Stop));
    send(&mut demo, Msg::Toggle);
    send(&mut demo, Msg::Choose(Item::Stop));
    assert_eq!(demo.pill.menu, None);
    assert_eq!(demo.pill.confirm, None);
    assert_eq!(demo.pill.in_flight, None);
    assert_eq!(status(&demo), HeaderStatus::Waiting, "the demo shows Ready");
}

#[test]
fn a_failed_start_keeps_the_error_until_the_next_verb() {
    let (_dir, mut app) = live();
    send(&mut app, Msg::Choose(Item::Start));
    assert_eq!(status(&app), HeaderStatus::Starting);
    let _ = app.update(Message::DaemonDone(Err("tracker exited at once".into())));
    assert_eq!(app.pill.in_flight, None);
    assert!(!app.daemon_busy);
    assert_eq!(status(&app), HeaderStatus::StartFailed);
    assert_eq!(app.toast.as_deref(), Some("tracker exited at once"));
    // The error outlives the toast.
    app.toast = None;
    assert_eq!(status(&app), HeaderStatus::StartFailed);
    assert_eq!(
        app.pill.failure,
        Some(Failure {
            verb: DaemonVerb::Start,
            reason: "tracker exited at once".into(),
        })
    );
    // The menu: the reason, Troubleshooting, then Retry. The tooltip,
    // including the menu hint, is hidden while that menu is open.
    let tip = crate::nav::pill_tip(&app, HeaderStatus::StartFailed, StatusForm::Long, None);
    assert!(tip.iter().any(|(line, _)| line == "tracker exited at once"));
    assert!(tip.iter().any(|(line, _)| line == MENU_HINT));
    send(&mut app, Msg::Toggle);
    assert!(menu_layer(&app).is_some());
    assert_eq!(items(&app), [Item::Troubleshooting, Item::Retry]);
    assert!(
        crate::nav::pill_tip(&app, HeaderStatus::StartFailed, StatusForm::Long, None).is_empty()
    );
    send(&mut app, Msg::Choose(Item::Troubleshooting));
    assert_eq!(app.screen, crate::model::Screen::Settings);
    assert!(app.page_state.is_open(AdvancedSection::Troubleshooting));
    assert_eq!(status(&app), HeaderStatus::StartFailed);
    // Retry with the tracker down is Start, and clears the error.
    send(&mut app, Msg::Choose(Item::Retry));
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Start));
    assert_eq!(app.pill.failure, None);
    let _ = app.update(Message::DaemonDone(Ok("Tracker started".into())));
    assert_eq!(app.pill.failure, None);
    assert_eq!(app.toast.as_deref(), Some("Tracker started"));
}

#[test]
fn a_failed_restart_retries_restart_while_the_tracker_runs() {
    let (_dir, mut app) = running();
    app.pill.failure = Some(Failure {
        verb: DaemonVerb::Restart,
        reason: "unit failed".into(),
    });
    assert_eq!(retry_verb(&app), DaemonVerb::Restart);
    app.daemon.pid = None;
    assert_eq!(retry_verb(&app), DaemonVerb::Start);
    // A failed Stop toasts but is not Couldn't start.
    let (_dir, mut app) = running();
    send(&mut app, Msg::Choose(Item::Stop));
    let _ = app.update(Message::DaemonDone(Err("stop timed out".into())));
    assert_eq!(app.pill.failure, None);
    assert_eq!(app.toast.as_deref(), Some("stop timed out"));
}

#[test]
fn while_a_verb_runs_there_is_no_menu_and_clicks_are_ignored() {
    for (verb, words) in [
        (DaemonVerb::Start, "Starting..."),
        (DaemonVerb::Restart, "Restarting..."),
        (DaemonVerb::Stop, "Stopping..."),
    ] {
        let (_dir, mut app) = if verb == DaemonVerb::Start {
            live()
        } else {
            running()
        };
        let _ = app.update(Message::Daemon(verb));
        assert_eq!(app.pill.in_flight, Some(verb));
        assert_eq!(tracker_status::short_label(status(&app)), words);
        assert_eq!(tracker_status::long_label(status(&app)), words);
        assert_eq!(
            tracker_status::header_status_color(status(&app)),
            theme::WARN
        );
        assert!(items(&app).is_empty());
        send(&mut app, Msg::Toggle);
        assert_eq!(app.pill.menu, None);
        key(&mut app, Key::Tab);
        key(&mut app, Key::Enter);
        key(&mut app, Key::Down);
        assert_eq!(app.pill.menu, None);
        // A second verb is ignored; the first stays named.
        let _ = app.update(Message::Daemon(DaemonVerb::Restart));
        send(&mut app, Msg::Choose(Item::Restart));
        assert_eq!(app.pill.in_flight, Some(verb));
        let tip = crate::nav::pill_tip(&app, status(&app), StatusForm::Long, Some("00:40"));
        assert_eq!(tip, vec![(words.to_string(), TEXT)], "no menu line");
    }
}

/// Start on login keeps its own busy mark: the pill names no verb, no
/// verb starts meanwhile, and its answer is no pill error.
#[test]
fn start_on_login_keeps_its_own_busy_mark() {
    let (_dir, mut app) = running();
    app.daemon.service_installed = true;
    let _ = app.update(Message::ToggleAutostart);
    assert!(app.daemon_busy);
    assert_eq!(app.pill.in_flight, None);
    assert_eq!(status(&app), HeaderStatus::Waiting);
    assert!(items(&app).is_empty());
    let _ = app.update(Message::Daemon(DaemonVerb::Stop));
    assert_eq!(app.pill.in_flight, None, "no verb starts meanwhile");
    let _ = app.update(Message::DaemonDone(Err("systemctl failed".into())));
    assert!(!app.daemon_busy);
    assert_eq!(app.pill.failure, None);
    // And no Start on login while a verb runs.
    let _ = app.update(Message::Daemon(DaemonVerb::Restart));
    let _ = app.update(Message::ToggleAutostart);
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Restart));
}

#[test]
fn restart_is_the_primary_item_while_changes_wait() {
    assert_eq!(applies_label(1), "Applies 1 change");
    assert_eq!(applies_label(3), "Applies 3 changes");
    let (_dir, app) = running();
    // Builds with and without waiting changes, open on either item.
    for at in [0, 1] {
        let _ = menu_card(&app, at);
    }
    let _ = menu_item(Item::Restart, true, 2);
    let _ = menu_item(Item::Restart, false, 0);
}

#[test]
fn the_confirm_copy_follows_spec_1_4() {
    assert_eq!(
        confirm_words(DaemonVerb::Stop),
        ("Stop the tracker?", "Stop tracker")
    );
    assert_eq!(
        confirm_words(DaemonVerb::Restart),
        ("Restart the tracker?", "Restart tracker")
    );
    assert_eq!(CONFIRM_BODY, "The current game won't be recorded.");
    assert_eq!(KEEP_TRACKING, "Keep tracking");
}

#[test]
fn the_pill_builds_in_every_state_and_form() {
    let (_dir, mut app) = running();
    for status in tracker_status::ALL {
        for form in [StatusForm::Long, StatusForm::Medium, StatusForm::Short] {
            for chevron in [false, true] {
                for (menu, focused) in [(None, false), (Some(0), false), (None, true)] {
                    app.pill.menu = menu;
                    app.pill.focused = focused;
                    let _ = pill(&app, status, form, "Ready".into(), None, chevron);
                }
            }
        }
    }
}

#[test]
fn the_tracker_service_row_points_to_the_pill() {
    let words = crate::settings_cards::TRACKER_SERVICE_POINTER;
    assert!(words.contains("status at the top"));
    let (_dir, app) = running();
    let _ = crate::settings_cards::tracker_service(&app, false);
}

/// Messages a click on the first `label` in `view` publishes.
fn press_label(view: Element<'_, Message>, label: &str) -> Vec<Message> {
    use iced::advanced::widget::{Operation, Tree};
    use iced::advanced::{Layout, Shell, clipboard, layout::Limits};
    use iced::mouse::{Button, Cursor, Event as Mouse};
    use iced::{Event, Point, Rectangle, Size};

    let renderer = crate::chrome::headless();
    let size = Size::new(1280.0, 2000.0);
    let mut element = view;
    let mut tree = Tree::new(&element);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
    struct Find<'a> {
        needle: &'a str,
        bounds: Option<Rectangle>,
    }
    impl Operation<()> for Find<'_> {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
            operate(self);
        }

        fn text(
            &mut self,
            _id: Option<&iced::advanced::widget::Id>,
            bounds: Rectangle,
            text: &str,
        ) {
            if self.bounds.is_none() && text == self.needle {
                self.bounds = Some(bounds);
            }
        }
    }
    let mut find = Find {
        needle: label,
        bounds: None,
    };
    element
        .as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut find);
    let bounds = find
        .bounds
        .unwrap_or_else(|| panic!("{label} is in the view"));
    let cursor = Cursor::Available(Point::new(
        bounds.x + bounds.width / 2.0,
        bounds.y + bounds.height / 2.0,
    ));
    let viewport = Rectangle::new(Point::ORIGIN, size);
    let mut messages = Vec::new();
    for event in [
        Mouse::ButtonPressed(Button::Left),
        Mouse::ButtonReleased(Button::Left),
    ] {
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            &Event::Mouse(event),
            Layout::new(&node),
            cursor,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &viewport,
        );
    }
    assert!(!messages.is_empty(), "{label} published nothing");
    messages
}

fn click_label(
    app: &mut TrackerApp,
    view: impl FnOnce(&TrackerApp) -> Element<'_, Message>,
    label: &str,
) {
    let messages = press_label(view(app), label);
    for msg in messages {
        let _ = app.update(msg);
    }
}

fn mid_game_live() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = live();
    app.live_game_session = Some("live".into());
    (dir, app)
}

fn mid_game_running() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = running();
    app.live_game_session = Some("live".into());
    (dir, app)
}

/// A saved change waiting for a restart, so the pinned Settings bar shows
/// Start tracker or Restart tracker (#776, where the strip's button went).
/// Page writes go to the temp dir, and nothing is typed, so the bar's
/// button runs the verb alone.
fn with_a_waiting_change(dir: &tempfile::TempDir, app: &mut TrackerApp) {
    app.page_state.config_path = Some(dir.path().join("config.toml"));
    app.saved_config.debug_ocr = !app.saved_config.debug_ocr;
    app.settings.debug_ocr = app.saved_config.debug_ocr;
    assert!(app.changes_waiting() > 0);
    assert!(crate::settings_bar::drafts(app).is_empty());
}

#[test]
fn the_settings_bar_start_does_not_ask_mid_game() {
    let (dir, mut app) = mid_game_live();
    with_a_waiting_change(&dir, &mut app);
    click_label(
        &mut app,
        |app| crate::settings_bar::view(app, 1280.0),
        "Start tracker",
    );
    assert_eq!(app.pill.confirm, None, "the bar's Start never asks");
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Start));
}

#[test]
fn the_settings_bar_restart_asks_first_mid_game() {
    let (dir, mut app) = mid_game_running();
    with_a_waiting_change(&dir, &mut app);
    click_label(
        &mut app,
        |app| crate::settings_bar::view(app, 1280.0),
        "Restart tracker",
    );
    assert_eq!(app.pill.confirm.map(|c| c.verb), Some(DaemonVerb::Restart));
    assert_eq!(app.pill.in_flight, None);
}

#[test]
fn classic_settings_start_does_not_ask_mid_game() {
    let (_dir, mut app) = mid_game_live();
    click_label(
        &mut app,
        |app| crate::settings::service_body(app, false),
        "Start",
    );
    assert_eq!(app.pill.confirm, None, "classic Start never asks");
    assert_eq!(app.pill.in_flight, Some(DaemonVerb::Start));
}

#[test]
fn classic_settings_restart_asks_first_mid_game() {
    let (_dir, mut app) = mid_game_running();
    click_label(
        &mut app,
        |app| crate::settings::service_body(app, false),
        "Restart",
    );
    assert_eq!(app.pill.confirm.map(|c| c.verb), Some(DaemonVerb::Restart));
    assert_eq!(app.pill.in_flight, None);
}

#[test]
fn classic_settings_stop_asks_first_mid_game() {
    let (_dir, mut app) = mid_game_running();
    click_label(
        &mut app,
        |app| crate::settings::service_body(app, false),
        "Stop",
    );
    assert_eq!(app.pill.confirm.map(|c| c.verb), Some(DaemonVerb::Stop));
    assert_eq!(app.pill.in_flight, None);
}
