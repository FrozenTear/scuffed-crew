//! The account of one game in the Edit form: a pick from the saved names or
//! "No account", sent with Save corrections. The member's pick wins over
//! every Tab read of the game.

use iced::widget::{column, row as line, text};
use iced::{Alignment, Element};
use stat_tracker::account::{resolved_main, switcher_visible};

use crate::account_filter::saved_names;
use crate::app::{Message, TrackerApp};
use crate::commands::{self, Saved};
use crate::form_widgets::hint;
use crate::model::{EditForm, Game};
use crate::settings_model::same_name;
use crate::settings_rows::dropdown;
use crate::theme::{SIZE_META, TEXT_2};

const STAYS: &str = "Your pick stays, whatever a later Tab reads.";
const SITE_KEEPS: &str =
    "The website keeps the account it has for this game. Only this computer shows it without one.";

/// One entry of the list. `None` is no account.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice(Option<String>);

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.as_deref().unwrap_or("No account"))
    }
}

fn same_account(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_name(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// The form's pick, when the game is not under it already.
fn changed(form: &EditForm, g: &Game) -> Option<Option<String>> {
    form.account
        .clone()
        .filter(|to| !same_account(to.as_deref(), g.account.as_deref()))
}

/// The list and what the pick does. Nothing with fewer than two saved names
/// (every game shows then) or on an imported game, which can't be changed.
pub(crate) fn row<'a>(app: &'a TrackerApp, g: &Game) -> Option<Element<'a, Message>> {
    let saved = saved_names(&app.saved_config);
    if !switcher_visible(&saved) || g.session_id.is_empty() {
        return None;
    }
    let mut options = vec![Choice(None)];
    options.extend(saved.into_iter().map(|name| Choice(Some(name))));
    let shown = match &app.edit.account {
        Some(picked) => picked.as_deref(),
        None => g.account.as_deref(),
    };
    // A game under an old name shows it until the member picks another.
    if let Some(now) = g.account.as_deref()
        && !options
            .iter()
            .any(|c| c.0.as_deref().is_some_and(|name| same_name(name, now)))
    {
        options.push(Choice(Some(now.to_string())));
    }
    let selected = options
        .iter()
        .find(|c| same_account(c.0.as_deref(), shown))
        .cloned();
    let mut out = column![
        line![
            text("Account").size(SIZE_META).color(TEXT_2),
            dropdown(options, selected, |c: Choice| Message::EditAccount(c.0)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
    ]
    .spacing(6);
    for note in notes(app, g) {
        out = out.push(hint(note));
    }
    Some(out.into())
}

/// What saving the pick does. Nothing before the member picks.
fn notes(app: &TrackerApp, g: &Game) -> Vec<String> {
    let Some(to) = changed(&app.edit, g) else {
        return Vec::new();
    };
    let mut out = vec![STAYS.to_string()];
    let linked = crate::games_panel::sync_on(app);
    match to {
        None => {
            if let Some(main) = resolved_main(&app.saved_config) {
                out.push(format!("A game with no account counts toward {main}."));
            }
            if linked {
                out.push(SITE_KEEPS.into());
            }
        }
        Some(name) if linked => out.push(format!(
            "On the website it moves to {name} too, and others see it only if {name} is shown there."
        )),
        Some(_) => {}
    }
    out
}

/// Save corrections on the open row `key` ([`Game::row_key`]). `None` with no
/// open row, or when its game is no longer in the list.
pub(crate) fn save(app: &TrackerApp, key: Option<&str>) -> Option<Result<Saved, String>> {
    let key = key?;
    let g = app.games.iter().find(|g| g.row_key() == key)?;
    Some(save_game(app, g))
}

/// Save corrections: the form's other changes as before, then the account.
/// With only the account picked, nothing else is sent, so an unsure stat is
/// not confirmed by it.
fn save_game(app: &TrackerApp, g: &Game) -> Result<Saved, String> {
    let form = &app.edit;
    let Some(account) = changed(form, g) else {
        return commands::save_edit_for(app, g, form);
    };
    let unparsed = form.has_unparsed_stat();
    let rest = if form.diff(g, false).is_empty() && !unparsed {
        None
    } else {
        match commands::save_edit_for(app, g, form) {
            Ok(saved) => Some(saved),
            // A typed name that means the current one is no change.
            Err(e) if e == commands::NO_CHANGES && !unparsed => None,
            Err(e) => return Err(e),
        }
    };
    let done = match &account {
        Some(name) => format!("Account set to {name}"),
        None => "Set to no account".into(),
    };
    commands::set_game_account(&app.data_dir, &g.session_id, account)?;
    Ok(match rest {
        Some(saved) => Saved {
            toast: format!("{}. {done}", saved.toast.trim_end_matches('.')),
            category: saved.category,
        },
        None => Saved {
            toast: done,
            category: None,
        },
    })
}

#[cfg(test)]
#[path = "account_edit_tests.rs"]
mod tests;
