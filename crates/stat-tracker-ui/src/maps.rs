use iced::widget::{Row, column, space};
use iced::{Element, Fill};

use crate::aggregate::{aggregate_games, filter_games};
use crate::app::{Message, TrackerApp};
use crate::layout::maps_columns;
use crate::model::Screen;
use crate::theme::GRID_GAP;
use crate::widgets;

pub const MAPS_EMPTY: &str = "No maps in this window";

pub fn view(app: &TrackerApp, content_width: f32) -> Element<'_, Message> {
    let shown =
        crate::account_filter::filter_games(app, filter_games(&app.games, &app.header_filter()));
    let stats = aggregate_games(&shown);
    let cols = maps_columns(content_width);
    let mut col = column![].spacing(GRID_GAP).width(Fill);
    if let Some(title) = crate::nav::classic_title(app, Screen::Maps) {
        col = col.push(title);
    }
    if let Some(switcher) = crate::account_filter::switcher(app) {
        col = col.push(switcher);
    }

    if stats.maps.is_empty() {
        if !app.games_list_unreadable() {
            col = col.push(widgets::empty_surface(MAPS_EMPTY));
        }
        return col.into();
    }

    for chunk in stats.maps.chunks(cols) {
        let mut row = Row::new().spacing(GRID_GAP).width(Fill);
        for m in chunk {
            row = row.push(widgets::map_card(m));
        }
        for _ in chunk.len()..cols {
            row = row.push(space().width(Fill));
        }
        col = col.push(row);
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, PAGE_PAD_X, PAGE_PAD_Y};
    use scuffed_types::MapName;

    #[test]
    fn live_map_strings_bucket_to_game_mode() {
        // Same six forms the site Maps tab classifies, tracker-ui does not
        // group by mode today, but the shared MapName table must stay aligned.
        let cases = [
            ("Neon Junction", "Hybrid"),
            ("Paraíso", "Hybrid"),
            ("Paraiso", "Hybrid"),
            ("Esperança", "Push"),
            ("Esperanca", "Push"),
            ("neon junction", "Hybrid"),
        ];
        for (name, mode) in cases {
            assert_eq!(MapName::game_mode_label(name), mode, "{name:?}");
        }
    }

    #[test]
    fn empty_copy_stays_user_facing() {
        assert_eq!(MAPS_EMPTY, "No maps in this window");
        assert!(!MAPS_EMPTY.contains("aggregate"));
        assert!(!MAPS_EMPTY.contains("fixture"));
    }

    #[test]
    fn maps_cards_use_redesign_tokens() {
        assert_eq!(PAGE_PAD_Y, 24.0);
        assert_eq!(PAGE_PAD_X, 32.0);
        assert_eq!(theme::RADIUS_CARD, 16.0);
        assert_eq!(theme::HEIGHT_MAP, 148.0);
        assert_eq!(theme::STRIPE, 4.0);
        assert_eq!(theme::ACCENT, {
            iced::Color::from_rgb(
                0x8f as f32 / 255.0,
                0x73 as f32 / 255.0,
                0xff as f32 / 255.0,
            )
        });
    }
}
