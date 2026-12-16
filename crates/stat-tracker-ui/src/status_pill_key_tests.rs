//! Tab ownership for the status button: one handler, the real focus
//! count, and a count a second Tab or a press can cancel.

use super::super::*;
use super::{games, live, send};
use crate::app::Message;

/// An open Games row that is not in Edit takes Tab for Delete game. The
/// status button does not take that same Tab, so Enter, Enter does not
/// restart the tracker and does not delete the game.
#[test]
fn tab_enter_enter_on_an_open_row_does_not_restart_or_delete() {
    use crate::fixtures_games::NORMAL;
    use crate::games_rows::Focus;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    assert!(crate::games_panel::listens(&app));
    assert!(!app.editing);
    let task = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(task.units(), 0, "the row takes Tab before the focus count");
    assert!(!app.pill.focused);
    assert_eq!(app.games_tab.focus, Focus::DeleteButton);
    assert!(!app.pill.focused && !owns_keys(&app));
    row_enter(&mut app);
    row_enter(&mut app);
    assert_eq!(app.pill.in_flight, None);
    assert_eq!(app.pill.menu, None);
    assert_eq!(app.confirm_delete, None, "Delete is not left armed");
    assert!(app.games.iter().any(|g| g.session_id == NORMAL));
    assert!(crate::commands::queued(&app.data_dir).is_empty());
}

/// N3: the Tab task runs the real focus count, not a hard-coded empty one.
#[test]
fn the_tab_task_counts_the_focused_field() {
    use crate::fixtures_games::NORMAL;
    use crate::model::EditField;
    use iced::advanced::widget::Tree;
    use iced::advanced::{Layout, layout::Limits};
    use iced::futures::StreamExt;

    let (_dir, mut app) = games();
    app.expanded = Some(NORMAL.into());
    let _ = app.update(Message::ToggleEdit);
    let _ = app.update(Message::EditField(EditField::Elims, "72".into()));
    let edit = app.edit.clone();
    let mut form = crate::widgets::edit_form(&edit, NORMAL);
    let renderer = crate::chrome::headless();
    let size = iced::Size::new(1280.0, 900.0);
    let mut tree = Tree::new(&form);
    let node =
        form.as_widget_mut()
            .layout(&mut tree, &renderer, &Limits::new(iced::Size::ZERO, size));
    form.as_widget_mut().operate(
        &mut tree,
        Layout::new(&node),
        &renderer,
        &mut super::FocusId {
            id: iced::widget::Id::new("edit-elims"),
        },
    );
    let task = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        panic!("N3: Tab returned no task");
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let action = runtime.block_on(stream.next()).expect("N3: no action");
    let mut operation = match action {
        iced_runtime::Action::Widget(operation) => operation,
        _ => panic!("N3: Tab did not ask the tree"),
    };
    form.as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, operation.as_mut());
    let _ = operation.finish();
    let action = runtime.block_on(stream.next()).expect("N3: no count");
    let count = match action {
        iced_runtime::Action::Output(Message::Pill(Msg::TabFocus { count, .. })) => count,
        _ => panic!("N3: the count was not the tree's"),
    };
    assert!(
        count.focused.is_some(),
        "N3: a focused edit field is in the count"
    );
}

/// N1, N2, N13: the Tab entry point, not only `TabFocus` fed in by hand.
#[test]
fn tab_asks_for_a_count_and_other_keys_do_not() {
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = live();
    // Before any Tab. A count already in flight would hide a key that
    // started one of its own.
    for k in [Key::Enter, Key::Space, Key::Escape, Key::Up, Key::Down] {
        let task = app.update(Message::Pill(Msg::Key(k)));
        assert_eq!(task.units(), 0, "N2: {k:?}");
        assert!(!app.pill.focused, "N2: {k:?}");
        assert!(!app.pill.tab_wait, "N2: {k:?}");
    }
    let task = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(task.units() > 0, "N1");
    assert!(!app.pill.focused, "N1");
    let task = app.update(Message::Pill(Msg::TabFocus {
        count: Count {
            focused: None,
            total: 7,
        },
        seq: app.pill.tab_seq,
    }));
    assert_eq!(task.units(), 0, "N13");
    assert!(app.pill.focused, "N13");
}

/// Two Tabs in one batch, before the count returns, land and then leave.
/// A press cancels the count already in flight, and the next Tab starts
/// a new one (F10).
#[test]
fn two_tabs_in_one_batch_land_and_then_leave() {
    use iced::advanced::widget::operation::focusable::Count;
    let (_dir, mut app) = live();
    app.daemon.pid = Some(4242);
    let first = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(first.units() > 0 && app.pill.tab_wait);
    let second = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(second.units(), 0);
    assert_eq!(app.pill.tab_after.len(), 1);
    let seq = app.pill.tab_seq;
    let task = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq,
    }));
    assert_eq!(task.units(), 0);
    assert!(!app.pill.focused, "two Tabs land and then leave");
    assert!(!app.pill.tab_wait);
    let _ = app.update(Message::Pill(Msg::Key(Key::Enter)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Enter)));
    assert_eq!(app.pill.in_flight, None);
    assert_eq!(app.pill.menu, None);

    let (_dir, mut app) = live();
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let seq = app.pill.tab_seq;
    send(&mut app, Msg::Press);
    assert!(!app.pill.tab_wait, "F10: a press clears the pending count");
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq,
    }));
    assert!(!app.pill.focused, "a press cancels the pending count");
    let next = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(next.units() > 0, "F10: the next Tab starts a new count");
    assert!(app.pill.tab_wait);
}

/// Tab and Enter in one batch, before any focus count returns. The row
/// has already moved its ring, so Enter does not restart the tracker and
/// does not delete the game.
#[test]
fn tab_and_enter_in_one_batch_follow_the_row() {
    use crate::fixtures_games::NORMAL;
    use crate::games_rows::Focus;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    let tab = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(tab.units(), 0);
    assert_eq!(app.games_tab.focus, Focus::DeleteButton);
    row_enter(&mut app);
    assert_eq!(app.games_tab.focus, Focus::Cancel);
    assert_eq!(app.confirm_delete.as_deref(), Some(NORMAL));
    assert_eq!(app.pill.in_flight, None);
    assert!(!app.pill.focused);
    assert!(app.games.iter().any(|g| g.session_id == NORMAL));
    assert!(crate::commands::queued(&app.data_dir).is_empty());

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    app.games_tab.focus = Focus::DeleteButton;
    let tab = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(tab.units(), 0);
    assert_eq!(app.games_tab.focus, Focus::None);
    row_enter(&mut app);
    assert_eq!(app.expanded, None);
    assert_eq!(app.confirm_delete, None);
    assert_eq!(app.pill.in_flight, None);
    assert!(!app.pill.focused);
    assert!(app.games.iter().any(|g| g.session_id == NORMAL));
    assert!(crate::commands::queued(&app.data_dir).is_empty());
}

/// Set map is open and the search box has no caret. One Tab does not
/// land on the status button, so Enter picks the highlighted name (F3).
#[test]
fn tab_with_the_picker_open_and_no_caret_picks_instead_of_restarting() {
    use crate::fixtures_games::NORMAL;
    use crate::games_picker::{Field, Picker};
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    app.games_tab.picker = Some(Picker {
        sid: NORMAL.into(),
        field: Field::Map,
        query: "Ilios".into(),
        picked: None,
        active: 0,
        top: 0,
    });
    let task = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(
        task.units() > 0,
        "F3: the search box might have the caret, so Tab counts"
    );
    assert!(!app.pill.focused);
    let seq = app.pill.tab_seq;
    let task = app.update(Message::Pill(Msg::TabFocus {
        count: Count {
            focused: None,
            total: 1,
        },
        seq,
    }));
    assert_eq!(task.units(), 0);
    assert!(
        !app.pill.focused,
        "no caret and the picker is open, so the status button does not take Tab"
    );
    row_enter(&mut app);
    row_enter(&mut app);
    assert_eq!(
        app.games_tab
            .picker
            .as_ref()
            .and_then(|p| p.picked.as_deref()),
        Some("Ilios")
    );
    assert_eq!(app.pill.in_flight, None);
    assert_eq!(app.pill.menu, None);
    assert!(app.games.iter().any(|g| g.session_id == NORMAL));
}

/// Edit is open, a value is typed, and no field has the caret. The first
/// Tab lands. Without the editing check the row would swallow it (F2).
#[test]
fn tab_with_edit_open_and_no_caret_lands() {
    use crate::fixtures_games::NORMAL;
    use crate::model::EditField;
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    let _ = app.update(Message::ToggleEdit);
    let _ = app.update(Message::EditField(EditField::Elims, "72".into()));
    assert!(app.editing);
    let task = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(
        task.units() > 0,
        "F2: Edit open still asks for the focus count"
    );
    assert!(!app.pill.focused);
    let seq = app.pill.tab_seq;
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count {
            focused: None,
            total: 4,
        },
        seq,
    }));
    assert!(
        app.pill.focused,
        "F2: no caret, so the status button takes Tab"
    );
    assert!(app.editing);
    assert_eq!(app.edit.elims, "72");
    row_enter(&mut app);
    row_enter(&mut app);
    assert_eq!(app.pill.in_flight, Some(crate::daemon::DaemonVerb::Restart));
    assert!(app.editing);
    assert_eq!(app.edit.elims, "72");
}

/// The Tab task's own answer is what lands. A count stamped with the
/// wrong seq does nothing (F18).
#[test]
fn the_tab_tasks_own_answer_lands() {
    let (_dir, mut app) = live();
    let task = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let message = message_from_tab_task(task);
    let task = app.update(message);
    assert!(app.pill.focused, "F18: the count's own seq lands");
    assert_eq!(task.units(), 0);
    assert!(!app.pill.tab_wait);
}

/// After a keyboard delete the ring sits on the next row. Tab drops
/// that ring. Enter in the same batch does not open the row. The next
/// Tab reaches the status button. Enter while the ring is still there
/// opens the row.
#[test]
fn tab_after_a_keyboard_delete_drops_the_ring() {
    use crate::fixtures_games::NORMAL;
    use crate::games_rows::Focus;
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    let _ = app.update(Message::Games(crate::games_table::Msg::Delete(
        NORMAL.into(),
    )));
    let Focus::Row(sid) = app.games_tab.focus.clone() else {
        panic!("delete left no row ring: {:?}", app.games_tab.focus);
    };
    row_enter(&mut app);
    assert_eq!(
        app.expanded.as_deref(),
        Some(sid.as_str()),
        "Enter while the ring is up opens that row"
    );
    app.expanded = None;
    app.games_tab.focus = Focus::Row(sid);
    let tab = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(tab.units(), 0);
    assert_eq!(app.games_tab.focus, Focus::None);
    assert!(!app.pill.focused);
    row_enter(&mut app);
    assert_eq!(app.expanded, None, "Enter in the same batch opens nothing");
    assert_eq!(app.pill.in_flight, None);
    let next = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(next.units() > 0, "the next Tab asks for the count");
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(app.pill.focused, "the next Tab reaches the status button");
}

/// Two Tabs while a field has the caret leave the field and then land.
#[test]
fn two_tabs_with_a_caret_leave_then_land() {
    use crate::fixtures_games::NORMAL;
    use crate::model::EditField;
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.expanded = Some(NORMAL.into());
    let _ = app.update(Message::ToggleEdit);
    let _ = app.update(Message::EditField(EditField::Elims, "72".into()));
    let first = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(first.units() > 0);
    let second = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(second.units(), 0);
    let task = app.update(Message::Pill(Msg::TabFocus {
        count: Count {
            focused: Some(0),
            total: 4,
        },
        seq: app.pill.tab_seq,
    }));
    assert!(task.units() > 0, "the caret is left");
    assert!(app.pill.focused, "the second Tab lands");
    assert!(app.editing);
    assert_eq!(app.edit.elims, "72");
}

/// Tab and Esc in one batch, with Edit open and no caret. Esc waits for
/// the count, so the correction stays and the status button does not
/// stay focused.
#[test]
fn tab_and_escape_in_one_batch_keep_the_correction() {
    use crate::fixtures_games::NORMAL;
    use crate::model::EditField;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    let _ = app.update(Message::ToggleEdit);
    let _ = app.update(Message::EditField(EditField::Elims, "72".into()));
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Escape)));
    let _ = app.update(Message::Games(crate::games_table::Msg::Escape));
    assert!(app.editing, "Esc waits until the count is answered");
    assert_eq!(app.edit.elims, "72");
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: iced::advanced::widget::operation::focusable::Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(app.editing);
    assert_eq!(app.edit.elims, "72");
    assert!(!app.pill.focused, "Esc then drops the status button");
    assert_eq!(app.pill.in_flight, None);
}

/// A field that takes Esc in the same batch as Tab drops its own caret.
/// The count must not then land.
#[test]
fn a_field_that_takes_escape_keeps_the_status_button_unfocused() {
    let (_dir, mut app) = live();
    app.daemon.pid = Some(4242);
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::FieldTook(Key::Escape)));
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: iced::advanced::widget::operation::focusable::Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(!app.pill.focused);
    let _ = app.update(Message::Pill(Msg::Key(Key::Enter)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Enter)));
    assert_eq!(app.pill.in_flight, None);
    assert_eq!(app.pill.menu, None);
}

/// Tab, Down, Tab in one batch: Down opens the menu after the count
/// lands, and the second Tab closes it. The status button stays focused.
#[test]
fn tab_down_tab_in_one_batch_keeps_the_status_button_focused() {
    use iced::advanced::widget::operation::focusable::Count;
    let (_dir, mut app) = live();
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Down)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(app.pill.focused);
    assert!(app.pill.menu.is_none());
}

/// Three Tabs with nothing focused end focused, the same as one at a
/// time (G7). With the Settings bar up, two Tabs ring Discard and three
/// move to the primary button (G5, G6).
#[test]
fn queued_tabs_follow_one_at_a_time() {
    use crate::settings::SettingsField;
    use crate::settings_bar::BarButton;
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = live();
    for _ in 0..3 {
        let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    }
    let task = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert_eq!(task.units(), 0);
    assert!(app.pill.focused, "G7: the third Tab lands again");
    assert!(app.page_state.bar.focus.is_none());

    let (_dir, mut app) = live();
    app.screen = crate::model::Screen::Settings;
    let _ = app.update(Message::SettingsText(SettingsField::Cooldown, "45".into()));
    app.daemon.pid = Some(4242);
    assert!(crate::settings_bar::shows(&app));
    for _ in 0..2 {
        let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    }
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(!app.pill.focused);
    assert_eq!(
        app.page_state.bar.focus,
        Some(BarButton::Discard),
        "G5: the second Tab rings Discard"
    );

    let (_dir, mut app) = live();
    app.screen = crate::model::Screen::Settings;
    let _ = app.update(Message::SettingsText(SettingsField::Cooldown, "45".into()));
    app.daemon.pid = Some(4242);
    for _ in 0..3 {
        let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    }
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(!app.pill.focused);
    assert_eq!(
        app.page_state.bar.focus,
        Some(BarButton::Primary),
        "G6: the third Tab moves along the bar"
    );
}

/// A count that finds the row wanting the Tab by then does not land (G8).
#[test]
fn a_late_count_yields_to_the_row() {
    use crate::fixtures_games::NORMAL;
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.expanded = Some(NORMAL.into());
    let _ = app.update(Message::ToggleEdit);
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(app.pill.tab_wait);
    app.editing = false;
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(!app.pill.focused, "G8: the row keeps this Tab");
}

/// A Tab that arrives while a count is pending still goes to the row
/// when the row wants it (G12). It is not queued behind the count.
#[test]
fn a_pending_tab_still_goes_to_the_row() {
    use crate::fixtures_games::NORMAL;
    use crate::games_rows::Focus;

    let (_dir, mut app) = games();
    app.expanded = Some(NORMAL.into());
    let _ = app.update(Message::ToggleEdit);
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(app.pill.tab_wait);
    app.editing = false;
    let second = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(second.units(), 0, "G12");
    assert_eq!(app.games_tab.focus, Focus::DeleteButton);
    assert!(!app.pill.focused);
}

/// Both listeners' copies of Enter or Space, between a Tab and its count.
/// The key is handled once: the menu opens, and no menu item runs.
#[test]
fn both_copies_of_a_key_between_tab_and_its_count_run_once() {
    use crate::fixtures_games::NORMAL;
    use crate::model::EditField;
    use iced::advanced::widget::operation::focusable::Count;

    for key in [Key::Enter, Key::Space] {
        for games_first in [false, true] {
            let (_dir, mut app) = games();
            app.daemon.pid = Some(4242);
            app.expanded = Some(NORMAL.into());
            let _ = app.update(Message::ToggleEdit);
            let _ = app.update(Message::EditField(EditField::Elims, "72".into()));
            let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
            let pill = Message::Pill(Msg::Key(key));
            let games = Message::Games(crate::games_table::Msg::Enter);
            let games = if key == Key::Space {
                Message::Games(crate::games_table::Msg::Space)
            } else {
                games
            };
            if games_first {
                let _ = app.update(games);
                let _ = app.update(pill);
            } else {
                let _ = app.update(pill);
                let _ = app.update(games);
            }
            let _ = app.update(Message::Pill(Msg::TabFocus {
                count: Count::default(),
                seq: app.pill.tab_seq,
            }));
            assert_eq!(
                app.pill.in_flight, None,
                "{key:?} games_first={games_first}"
            );
            assert_eq!(app.pill.menu, Some(0), "{key:?} games_first={games_first}");
            assert!(app.editing, "{key:?}");
            assert_eq!(app.edit.elims, "72");
            assert_eq!(app.screen, crate::model::Screen::Games);
        }
    }
}

/// Set map is open with no caret. Tab, Esc, Tab in one batch closes the
/// search and the replayed Tab rings Delete game (H10).
#[test]
fn a_replayed_tab_after_escape_rings_delete_game() {
    use crate::fixtures_games::NORMAL;
    use crate::games_picker::{Field, Picker};
    use crate::games_rows::Focus;
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    app.games_tab.picker = Some(Picker {
        sid: NORMAL.into(),
        field: Field::Map,
        query: "Ilios".into(),
        picked: None,
        active: 0,
        top: 0,
    });
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Escape)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(app.games_tab.picker.is_none(), "Esc closed the search");
    assert_eq!(app.games_tab.focus, Focus::DeleteButton, "H10");
    assert!(!app.pill.focused);
    assert_eq!(app.pill.in_flight, None);
}

/// Two Tabs with Set map open and no caret do not land. Enter picks the
/// highlighted name (H11).
#[test]
fn two_tabs_with_the_picker_open_do_not_land() {
    use crate::fixtures_games::NORMAL;
    use crate::games_picker::{Field, Picker};
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    app.games_tab.picker = Some(Picker {
        sid: NORMAL.into(),
        field: Field::Map,
        query: "Ilios".into(),
        picked: None,
        active: 0,
        top: 0,
    });
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert!(!app.pill.focused, "H11: the second Tab does not land");
    row_enter(&mut app);
    assert_eq!(
        app.games_tab
            .picker
            .as_ref()
            .and_then(|p| p.picked.as_deref()),
        Some("Ilios")
    );
    row_enter(&mut app);
    assert_eq!(app.pill.in_flight, None);
    assert_eq!(app.pill.menu, None);
}

/// A Tab replayed while the mid-game confirm is open moves onto Restart
/// and does not focus the status button (H12).
#[test]
fn a_replayed_tab_moves_the_confirm() {
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = super::running();
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    app.pill.confirm = Some(Confirm {
        verb: crate::daemon::DaemonVerb::Restart,
        on_action: false,
    });
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq: app.pill.tab_seq,
    }));
    assert_eq!(
        app.pill.confirm.map(|c| c.on_action),
        Some(true),
        "H12: the replayed Tab moves onto Restart"
    );
    assert!(!app.pill.focused);
}

/// Enter the way the app sees it: the status button's listener is the
/// only one, and it forwards Enter to an open row.
fn row_enter(app: &mut crate::app::TrackerApp) {
    // The status button is the one listener. It forwards Enter to the row.
    let _ = app.update(Message::Pill(Msg::Key(Key::Enter)));
}

/// Finish the Tab task with no tree. The count is empty and the seq is
/// the one the task captured.
fn message_from_tab_task(task: iced::Task<Message>) -> Message {
    use iced::futures::StreamExt;
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        panic!("F18: Tab returned no task");
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let action = runtime.block_on(stream.next()).expect("F18: no action");
    let operation = match action {
        iced_runtime::Action::Widget(operation) => operation,
        _ => panic!("F18: Tab did not ask the tree"),
    };
    let _ = operation.finish();
    match runtime.block_on(stream.next()) {
        Some(iced_runtime::Action::Output(message)) => message,
        _ => panic!("F18: the count did not answer"),
    }
}

/// The row-key mapping the app runs: [`pill_key`] reads the key, and the
/// status button forwards it to an open row ([`forward_row_key`]). Delete
/// opens the delete strip, Space presses its focused Cancel, and Down and
/// Up move the picker's highlight, each by its own arm.
#[test]
fn the_status_button_forwards_each_row_key_to_its_own_action() {
    use crate::fixtures_games::NORMAL;
    use crate::games_picker::{Field, Picker};
    use crate::games_rows::Focus;
    use iced::event::Status;
    use iced::keyboard::key::Named;
    use iced::keyboard::{Key as K, Modifiers};

    let plain = Modifiers::empty();
    assert_eq!(pill_key(&K::Named(Named::Delete), plain), Some(Key::Delete));
    assert_eq!(pill_key(&K::Character(" ".into()), plain), Some(Key::Space));
    // A focused text input takes Delete and Space: neither reaches a row.
    for taken in [Named::Delete, Named::Space] {
        let message = key_message(&K::Named(taken), plain, Status::Captured);
        assert!(message.is_none(), "{taken:?}: {message:?}");
    }

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    assert!(crate::games_panel::listens(&app));
    let _ = app.update(Message::Pill(Msg::Key(Key::Delete)));
    assert_eq!(
        app.confirm_delete.as_deref(),
        Some(NORMAL),
        "Delete opens the strip"
    );
    assert_eq!(app.games_tab.focus, Focus::Cancel);
    let _ = app.update(Message::Pill(Msg::Key(Key::Space)));
    assert_eq!(app.confirm_delete, None, "Space pressed Cancel");
    assert_eq!(app.games_tab.focus, Focus::DeleteButton);
    assert!(app.games.iter().any(|g| g.session_id == NORMAL));

    app.games_tab.picker = Some(Picker {
        sid: NORMAL.into(),
        field: Field::Map,
        query: String::new(),
        picked: None,
        active: 0,
        top: 0,
    });
    let active = |app: &crate::app::TrackerApp| app.games_tab.picker.as_ref().map(|p| p.active);
    let _ = app.update(Message::Pill(Msg::Key(Key::Down)));
    assert_eq!(active(&app), Some(1), "Down moves the highlight down");
    let _ = app.update(Message::Pill(Msg::Key(Key::Up)));
    assert_eq!(active(&app), Some(0), "Up moves it back up");
    assert_eq!(app.pill.in_flight, None);
    assert_eq!(app.pill.menu, None);
    assert!(!app.pill.focused);
}
