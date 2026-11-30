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
    use iced::advanced::widget::operation::focusable::Count;

    let (_dir, mut app) = games();
    app.daemon.pid = Some(4242);
    app.expanded = Some(NORMAL.into());
    assert!(crate::games_panel::listens(&app));
    assert!(!app.editing);
    let task = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(task.units() > 0, "N1: Tab asks for the focus count");
    assert!(!app.pill.focused);
    let seq = app.pill.tab_seq;
    let task = app.update(Message::Pill(Msg::TabFocus {
        count: Count {
            focused: None,
            total: 0,
        },
        seq,
    }));
    assert_eq!(task.units(), 0);
    assert_eq!(app.games_tab.focus, Focus::DeleteButton);
    assert!(!app.pill.focused && !owns_keys(&app));
    let _ = app.update(Message::Games(crate::games_table::Msg::Enter));
    let _ = app.update(Message::Games(crate::games_table::Msg::Enter));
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

/// A second Tab before the count returns does not land as well. A press
/// cancels the count already in flight.
#[test]
fn a_second_tab_while_the_count_is_pending_is_dropped() {
    use iced::advanced::widget::operation::focusable::Count;
    let (_dir, mut app) = live();
    let first = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert!(first.units() > 0 && app.pill.tab_wait);
    let second = app.update(Message::Pill(Msg::Key(Key::Tab)));
    assert_eq!(second.units(), 0);
    let seq = app.pill.tab_seq;
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq,
    }));
    assert!(app.pill.focused);
    assert!(!app.pill.tab_wait);

    let (_dir, mut app) = live();
    let _ = app.update(Message::Pill(Msg::Key(Key::Tab)));
    let seq = app.pill.tab_seq;
    send(&mut app, Msg::Press);
    let _ = app.update(Message::Pill(Msg::TabFocus {
        count: Count::default(),
        seq,
    }));
    assert!(!app.pill.focused, "a press cancels the pending count");
}
