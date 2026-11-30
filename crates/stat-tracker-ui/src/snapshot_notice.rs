//! The warning when `live_snapshot.json` is on disk but cannot be read.
//! Shown on every page. A missing file is a first run and draws nothing.

use iced::widget::{container, text};
use iced::{Element, Fill, Padding, Theme};

use crate::app::{Message, TrackerApp};
use crate::theme::{self, FONT_MEDIUM, SIZE_BODY};

/// The card copy. Kept as one sentence so every page says the same thing.
pub const GAMES_LIST_WARNING: &str =
    "Can't read your game list. Restart the tracker; if this stays, use Report a problem.";

/// The warning card, or nothing when the game list read.
pub fn view(app: &TrackerApp) -> Option<Element<'static, Message>> {
    app.games_list_unreadable().then(card)
}

fn card() -> Element<'static, Message> {
    container(
        text(GAMES_LIST_WARNING)
            .size(SIZE_BODY)
            .font(FONT_MEDIUM)
            .color(theme::WARN),
    )
    .padding(Padding::from([14, 16]))
    .width(Fill)
    .style(|theme: &Theme| {
        let mut style = theme::surface_panel(theme);
        style.border.color = iced::Color {
            a: 0.6,
            ..theme::WARN
        };
        style
    })
    .into()
}
