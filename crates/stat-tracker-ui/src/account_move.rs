//! Games saved under an in-game name that is no longer a saved one: the
//! note under the account switcher that says they are left out, and the
//! Settings rows that offer to move them to a saved name. Nothing moves
//! until the member picks a name and presses the button.

use iced::Element;
use iced::widget::{Space, column};
use stat_tracker::account::{AccountView, switcher_visible};
use stat_tracker::storage::StoreCommand;

use crate::account_filter::{effective_view, saved_names};
use crate::app::{Message, TrackerApp};
use crate::form_widgets::{action_btn, hint};
use crate::settings_model::same_name;
use crate::settings_rows::{dropdown, setting_row, title_line};
use crate::settings_update::Msg;

const ROW_TITLE: &str = "Games under an old name";
const RESTART_FIRST: &str =
    "Restart the tracker first, so a game in progress does not go back to the old name.";

/// Where the games of one old name go. `None` leaves them as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target(Option<String>);

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            None => f.write_str("Leave as they are"),
            Some(name) => write!(f, "Move to {name}"),
        }
    }
}

/// The names games are saved under that are not saved names now, with how
/// many games each has. Empty with fewer than two saved names: every game
/// shows then.
pub(crate) fn old_names(app: &TrackerApp) -> Vec<(String, usize)> {
    let saved = saved_names(&app.saved_config);
    let mut out: Vec<(String, usize)> = Vec::new();
    if !switcher_visible(&saved) {
        return out;
    }
    for name in app.games.iter().filter_map(|g| g.account.as_deref()) {
        if saved.iter().any(|s| same_name(s, name)) {
            continue;
        }
        match out.iter_mut().find(|(known, _)| same_name(known, name)) {
            Some((_, count)) => *count += 1,
            None => out.push((name.to_string(), 1)),
        }
    }
    out
}

/// The line under the account switcher while the view leaves games out that
/// no saved name would show.
pub(crate) fn left_out_note(app: &TrackerApp) -> Option<String> {
    if effective_view(app) == AccountView::All {
        return None;
    }
    let mut note = match old_names(app).iter().map(|(_, count)| count).sum() {
        0 => return None,
        1 => "1 game is under a name that is no longer saved. It shows only under All accounts."
            .to_string(),
        n => format!(
            "{n} games are under a name that is no longer saved. They show only under All accounts."
        ),
    };
    // The classic Settings page has no row for this.
    if app.nav_style != crate::nav::NavStyle::ClassicSidebar {
        note.push_str(" To move them to a saved name, see Settings, Player and sessions.");
    }
    Some(note)
}

/// Settings, Player and sessions: one row for each old name.
pub(crate) fn rows(app: &TrackerApp) -> Vec<Element<'_, Message>> {
    // Until it restarts, the tracker still tags games with the names it
    // started with.
    let waiting = crate::settings_bar::key_waiting(app, "player_names");
    old_names(app)
        .into_iter()
        .map(|(from, count)| {
            let mut lines = vec![hint(if count == 1 {
                format!(
                    "1 game is under {from}, which is no longer a saved name. It shows only under All accounts."
                )
            } else {
                format!(
                    "{count} games are under {from}, which is no longer a saved name. They show only under All accounts."
                )
            })];
            let control = if waiting {
                lines.push(hint(RESTART_FIRST));
                Space::new().into()
            } else {
                let to = picked(app, &from);
                if let Some(to) = &to {
                    lines.push(hint(format!(
                        "Once moved, they cannot be told apart from the other games of {to}."
                    )));
                    if app.sync_on() {
                        lines.push(hint(website_line(to)));
                    }
                }
                target_control(app, from, to)
            };
            setting_row(title_line(ROW_TITLE, false, &[]), lines, control)
        })
        .collect()
}

/// The move also changes who can see the games on the website: a name the
/// website has not seen starts hidden there when the member has others.
fn website_line(to: &str) -> String {
    format!(
        "On the website they move to {to} too, and others see them only if {to} is shown there. A new name can start hidden. Check your Overwatch accounts on the website's stats page."
    )
}

/// The name picked for `from`'s games, while it is still a saved one.
fn picked(app: &TrackerApp, from: &str) -> Option<String> {
    let (for_name, to) = app.page_state.account_move.as_ref()?;
    (for_name == from && saved_names(&app.saved_config).contains(to)).then(|| to.clone())
}

fn target_control(app: &TrackerApp, from: String, to: Option<String>) -> Element<'_, Message> {
    let mut options = vec![Target(None)];
    options.extend(
        saved_names(&app.saved_config)
            .into_iter()
            .map(|name| Target(Some(name))),
    );
    let chosen = to.is_some();
    let list = dropdown(options, Some(Target(to)), move |target: Target| {
        Message::SettingsPage(Msg::PickAccountMove(
            target.0.map(|name| (from.clone(), name)),
        ))
    });
    let mut control = column![list].spacing(8).align_x(iced::Alignment::End);
    if chosen {
        control = control.push(action_btn(
            "Move games",
            true,
            Message::SettingsPage(Msg::MoveAccountGames),
        ));
    }
    control.into()
}

/// "Move games" was pressed: queue the picked move and show it at once.
pub(crate) fn move_games(app: &mut TrackerApp) {
    let Some((from, _)) = app.page_state.account_move.clone() else {
        return;
    };
    let to = picked(app, &from);
    app.page_state.account_move = None;
    let (Some(to), Some((_, count))) = (to, old_names(app).into_iter().find(|(n, _)| *n == from))
    else {
        return;
    };
    let cmd = StoreCommand::MoveAccountGames {
        from,
        to: to.clone(),
    };
    if let Err(e) = crate::commands::queue(&app.data_dir, &cmd) {
        app.replace_toast(format!("Could not move the games: {e}"));
        return;
    }
    app.reload_games();
    let games = if count == 1 { "game" } else { "games" };
    let done = format!("{count} {games} moved to {to}");
    app.replace_toast(if app.daemon.running() {
        done
    } else {
        format!("{done}. {}", crate::queued_changes::WHEN_IT_RUNS)
    });
}

#[cfg(test)]
#[path = "account_move_tests.rs"]
mod tests;
