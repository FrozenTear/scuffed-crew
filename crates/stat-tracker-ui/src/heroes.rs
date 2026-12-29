use iced::widget::{Row, column};
use iced::{Element, Fill};

use crate::aggregate::{aggregate_games, filter_games};
use crate::app::{Message, TrackerApp};
use crate::layout::heroes_columns;
use crate::model::Screen;
use crate::theme::GRID_GAP;
use crate::widgets;

pub fn view(app: &TrackerApp, content_width: f32) -> Element<'_, Message> {
    if app.nav_style == crate::nav::NavStyle::TopTabs {
        return crate::heroes_page::view(app, content_width);
    }
    let shown =
        crate::account_filter::filter_games(app, filter_games(&app.games, &app.header_filter()));
    let stats = aggregate_games(&shown);
    let cols = heroes_columns(content_width);
    let mut col = column![].spacing(GRID_GAP).width(Fill);
    if let Some(title) = crate::nav::classic_title(app, Screen::Heroes) {
        col = col.push(title);
    }
    if let Some(switcher) = crate::account_filter::switcher(app) {
        col = col.push(switcher);
    }

    if stats.heroes.is_empty() {
        if !app.games_list_unreadable() {
            col = col.push(widgets::empty_surface("No heroes in this window"));
        }
        return col.into();
    }

    for chunk in stats.heroes.chunks(cols) {
        let mut row = Row::new().spacing(GRID_GAP).width(Fill);
        for h in chunk {
            row = row.push(widgets::hero_card(h));
        }
        for _ in chunk.len()..cols {
            row = row.push(iced::widget::space().width(Fill));
        }
        col = col.push(row);
    }
    col.into()
}
