//! Save in Edit while the game moved on under the open form: only the fields
//! the member changed are sent.

use super::*;
use crate::app::{Message, TrackerApp};
use crate::model::EditField;

/// An app with `sample_game` open in Edit.
fn editing() -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    let g = sample_game();
    app.expanded = Some(g.session_id.clone());
    app.games = vec![g];
    let _ = app.update(Message::ToggleEdit);
    assert!(app.editing);
    (dir, app)
}

/// A Tab read after the form opened: every field has a new value.
fn tab(g: &mut Game) {
    g.hero = "Reinhardt".into();
    g.role = Role::Tank;
    g.map_name = "Oasis".into();
    g.elims = 20;
    g.deaths = 7;
    g.assists = 18;
    g.damage = 6100;
    g.healing = 15000;
    g.mitigation = 900;
}

/// Clear a field and type `value`.
fn type_in(app: &mut TrackerApp, field: EditField, value: &str) {
    for text in ["", value] {
        let _ = app.update(Message::EditField(field, text.into()));
    }
}

#[test]
fn a_tab_while_editing_does_not_turn_old_stats_into_corrections() {
    let (_dir, mut app) = editing();
    tab(&mut app.games[0]);
    type_in(&mut app, EditField::Deaths, "4");
    let _ = app.update(Message::SaveEdit);
    assert_eq!(
        queued_edit(&app.data_dir),
        MatchEdit {
            deaths: Some(4),
            ..MatchEdit::default()
        }
    );
    assert_eq!(app.toast.as_deref(), Some("Stats corrected"));
}

/// Nothing changed in the form: nothing is sent, and a Check first stat is
/// confirmed only when the form still shows its current read.
#[test]
fn an_untouched_form_confirms_only_the_reads_it_shows() {
    let (_dir, mut app) = editing();
    tab(&mut app.games[0]);
    app.games[0].suspect_fields = vec!["e".into(), "dmg".into()];
    let _ = app.update(Message::SaveEdit);
    assert!(queued(&app.data_dir).is_empty());
    assert_eq!(app.toast.as_deref(), Some("No changes to save"));

    app.games[0].damage = 4200;
    let _ = app.update(Message::SaveEdit);
    assert_eq!(
        queued_edit(&app.data_dir),
        MatchEdit {
            damage: Some(4200),
            ..MatchEdit::default()
        }
    );
    assert_eq!(app.toast.as_deref(), Some("Damage confirmed"));
}

/// A changed hero, role or map is still sent, and one the tracker has read
/// by then is not.
#[test]
fn changed_names_are_sent_unless_the_game_has_them_now() {
    let (_dir, mut app) = editing();
    tab(&mut app.games[0]);
    app.edit.hero = "Kiriko".into();
    app.edit.map_name = "oasis".into();
    app.edit.elims = "20".into();
    let _ = app.update(Message::SaveEdit);
    assert_eq!(
        queued_edit(&app.data_dir),
        MatchEdit {
            hero: Some("Kiriko".into()),
            ..MatchEdit::default()
        }
    );
}

/// The next Edit starts from the game as it is then.
#[test]
fn a_reopened_form_compares_with_the_new_values() {
    let (_dir, mut app) = editing();
    let _ = app.update(Message::ToggleEdit);
    tab(&mut app.games[0]);
    let _ = app.update(Message::ToggleEdit);
    assert_eq!(app.edit.elims, "20");
    app.edit.elims = "14".into();
    let _ = app.update(Message::SaveEdit);
    assert_eq!(
        queued_edit(&app.data_dir),
        MatchEdit {
            elims: Some(14),
            ..MatchEdit::default()
        }
    );
}

/// The opening value typed again puts back what a later Tab misread, for
/// every field.
#[test]
fn a_retyped_opening_value_is_sent() {
    let (_dir, mut app) = editing();
    let was = sample_game();
    tab(&mut app.games[0]);
    for (field, value) in [
        (EditField::Hero, was.hero.clone()),
        (EditField::Role, was.role.label().to_string()),
        (EditField::Map, was.map_name.clone()),
        (EditField::Elims, was.elims.to_string()),
        (EditField::Deaths, was.deaths.to_string()),
        (EditField::Assists, was.assists.to_string()),
        (EditField::Damage, was.damage.to_string()),
        (EditField::Healing, was.healing.to_string()),
        (EditField::Mitigation, was.mitigation.to_string()),
    ] {
        type_in(&mut app, field, &value);
    }
    let _ = app.update(Message::SaveEdit);
    assert_eq!(
        queued_edit(&app.data_dir),
        MatchEdit {
            hero: Some(was.hero),
            role: Some(was.role.label().into()),
            map_name: Some(was.map_name),
            elims: Some(was.elims),
            deaths: Some(was.deaths),
            assists: Some(was.assists),
            damage: Some(was.damage),
            healing: Some(was.healing),
            mitigation: Some(was.mitigation),
            ..MatchEdit::default()
        }
    );
}

/// Retyped with no Tab in between is no change, and a field that reports
/// the text it already had was not typed in.
#[test]
fn a_retyped_value_the_game_still_has_is_not_sent() {
    let (_dir, mut app) = editing();
    type_in(&mut app, EditField::Elims, "14");
    let _ = app.update(Message::SaveEdit);
    assert!(queued(&app.data_dir).is_empty());
    assert_eq!(app.toast.as_deref(), Some("No changes to save"));

    let _ = app.update(Message::EditField(
        EditField::Deaths,
        app.edit.deaths.clone(),
    ));
    app.games[0].deaths = 41;
    let _ = app.update(Message::SaveEdit);
    assert!(queued(&app.data_dir).is_empty());
}
