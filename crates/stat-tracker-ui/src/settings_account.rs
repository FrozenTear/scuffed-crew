//! Main account and "playing on" rows on Settings, Player and sessions.

use iced::Element;
use stat_tracker::account::{resolved_main, resolved_playing_on};

use crate::app::{Message, TrackerApp};
use crate::form_widgets::hint;
use crate::settings_model::ConfigEdit;
use crate::settings_rows::{dropdown, setting_row, title_line};
use crate::settings_update::Msg;

const MAIN_HELP: &str =
    "Games with no account count toward this name. The first saved name is the default.";
const PLAYING_HELP: &str = "Automatic tags each new game from the name on your scoreboard row. A chosen name tags every new game with that name. A change applies after the tracker restarts.";

#[derive(Debug, Clone, PartialEq, Eq)]
struct NamePick(String);

impl std::fmt::Display for NamePick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlayingPick(Option<String>);

impl std::fmt::Display for PlayingPick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            None => f.write_str("Automatic"),
            Some(name) => f.write_str(name),
        }
    }
}

pub(crate) fn main_row(app: &TrackerApp, demo: bool) -> Element<'_, Message> {
    let names = app.saved_config.own_player_names();
    let selected = resolved_main(&app.saved_config).map(NamePick);
    let options: Vec<NamePick> = names.into_iter().map(NamePick).collect();
    let _ = demo;
    let control = dropdown(options, selected, move |pick: NamePick| {
        Message::SettingsPage(Msg::Edit(ConfigEdit::MainAccount(pick.0)))
    });
    setting_row(
        title_line("Main account", false, &[]),
        vec![hint(MAIN_HELP)],
        control,
    )
}

pub(crate) fn playing_row(app: &TrackerApp, demo: bool) -> Element<'_, Message> {
    let names = app.saved_config.own_player_names();
    let mut options = vec![PlayingPick(None)];
    options.extend(names.into_iter().map(|n| PlayingPick(Some(n))));
    let selected = PlayingPick(resolved_playing_on(&app.saved_config));
    let _ = demo;
    let control = dropdown(options, Some(selected), move |pick: PlayingPick| {
        Message::SettingsPage(Msg::Edit(ConfigEdit::PlayingOn(pick.0)))
    });
    setting_row(
        title_line("Playing on", false, &[]),
        vec![hint(PLAYING_HELP)],
        control,
    )
}
