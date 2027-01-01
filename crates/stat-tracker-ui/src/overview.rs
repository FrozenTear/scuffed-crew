use chrono::{DateTime, Local, Utc};
use iced::widget::{Row, button, column, row, space, text};
use iced::{Alignment, Element, Fill};

use crate::aggregate::{aggregate, aggregate_filtered};
use crate::app::{Message, TrackerApp};
use crate::layout::{heroes_columns, tonight_compact_columns};
use crate::model::{Game, Screen, SeasonSel, game_card_in_progress};
use crate::session_bits::day_part;
use crate::theme::{self, FONT_SEMIBOLD, GRID_GAP};
use crate::widgets;

pub const TONIGHT_EMPTY: &str =
    "No games yet tonight. Press Tab in-game to capture the scoreboard.";

pub fn view(app: &TrackerApp, content_width: f32) -> Element<'_, Message> {
    if app.nav_style == crate::nav::NavStyle::TopTabs {
        return crate::overview_page::view(app, content_width);
    }
    let filter = app.header_filter();
    let account_games: Vec<Game> =
        crate::account_filter::filter_games(app, app.games.iter().collect())
            .into_iter()
            .cloned()
            .collect();
    let tonight_all = tonight_games(&account_games, crate::games_state::now(app));
    let tonight: Vec<&Game> = tonight_all
        .into_iter()
        .filter(|g| app.roles.matches(g.role))
        .collect();
    let stats = aggregate_filtered(
        &crate::account_filter::filter_games(app, app.games.iter().collect())
            .into_iter()
            .cloned()
            .collect::<Vec<_>>(),
        &filter,
    );
    let all_time = aggregate(
        &crate::account_filter::filter_games(app, app.games.iter().collect())
            .into_iter()
            .cloned()
            .collect::<Vec<_>>(),
        None,
        None,
    );

    let tonight_shelf = tonight_shelf(
        &tonight,
        tonight_compact_columns(content_width),
        app.live_game_session.as_deref(),
        app.games_list_unreadable(),
    );
    let heroes_shelf = heroes_shelf(
        &stats,
        heroes_columns(content_width),
        app.games_list_unreadable(),
    );
    let bottom = row![
        widgets::season_panel(
            &stats.record,
            &all_time.record,
            !matches!(app.season, SeasonSel::AllTime),
        ),
        widgets::maps_panel(&stats.maps, !app.games_list_unreadable()),
        widgets::health_panel(
            &app.health_status,
            app.hero_pack_hint(),
            app.companion_chip(),
        ),
    ]
    .spacing(GRID_GAP)
    .width(Fill);

    let mut col = column![].spacing(24).width(Fill);
    if let Some(info) = &app.update
        && app.update_banner_visible()
    {
        col = col.push(crate::update::banner(
            info,
            &app.update_progress,
            &app.update_plan,
            &app.update_notes,
            app.update_notes_ui(),
            app.update_notes_expanded,
            app.restart_need(),
            app.package_probe(),
        ));
    }
    if let Some(switcher) = crate::account_filter::switcher(app) {
        col = col.push(switcher);
    }
    col = col.push(tonight_shelf).push(heroes_shelf).push(bottom);
    col.into()
}

fn tonight_shelf(
    games: &[&Game],
    compact_cols: usize,
    live: Option<&str>,
    list_unreadable: bool,
) -> Element<'static, Message> {
    let in_progress = |g: &Game| game_card_in_progress(&g.session_id, g.outcome, live);
    let cols = compact_cols.max(1);
    let mut col = column![widgets::label_text("Tonight")]
        .spacing(GRID_GAP)
        .width(Fill);
    if games.is_empty() {
        if list_unreadable {
            return column![].into();
        }
        col = col.push(widgets::empty_surface(TONIGHT_EMPTY));
        return col.into();
    }
    col = col.push(widgets::featured_game_card(games[0], in_progress(games[0])));
    let rest: Vec<_> = games.iter().skip(1).copied().collect();
    if !rest.is_empty() {
        for chunk in rest.chunks(cols) {
            let mut row = Row::new().spacing(GRID_GAP).width(Fill);
            for g in chunk {
                row = row.push(widgets::compact_game_card(g, in_progress(g)));
            }
            for _ in chunk.len()..cols {
                row = row.push(space().width(Fill));
            }
            col = col.push(row);
        }
    }
    col.into()
}

fn heroes_shelf(
    stats: &crate::aggregate::Aggregates,
    cols: usize,
    list_unreadable: bool,
) -> Element<'static, Message> {
    let header = row![
        widgets::label_text("Heroes"),
        space().width(Fill),
        button(
            text("all heroes →")
                .size(theme::SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(theme::ACCENT),
        )
        .style(|_, _| iced::widget::button::Style {
            background: None,
            text_color: theme::ACCENT,
            border: iced::Border::default(),
            shadow: iced::Shadow::default(),
            snap: false,
        })
        .on_press(Message::Navigate(Screen::Heroes)),
    ]
    .align_y(Alignment::Center);
    if stats.heroes.is_empty() && list_unreadable {
        return column![].into();
    }
    let mut col = column![header].spacing(GRID_GAP).width(Fill);
    if stats.heroes.is_empty() {
        col = col.push(widgets::empty_surface("No heroes in this window"));
        return col.into();
    }
    let mut cards = Row::new().spacing(GRID_GAP).width(Fill);
    let show = cols.max(1);
    let shown = stats.heroes.len().min(show);
    for h in stats.heroes.iter().take(show) {
        cards = cards.push(widgets::hero_card(h));
    }
    for _ in shown..show {
        cards = cards.push(space().width(Fill));
    }
    col.push(cards).into()
}

/// Games of `clock`'s local day, newest first (one row per game). The day
/// ends at 05:00 ([`day_part`]), so an evening that runs past midnight stays
/// whole. Callers in tests should pass a clock on the same instant as a
/// tonight game: a fixed UTC hour is another local day in some time zones.
pub fn tonight_games(games: &[Game], clock: DateTime<Utc>) -> Vec<&Game> {
    let day = |t: DateTime<Utc>| day_part(t.with_timezone(&Local)).0;
    let today = day(clock);
    games.iter().filter(|g| day(g.played_at) == today).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::FixtureKind;
    use crate::fixtures;
    use crate::snapshot::games_from_snapshot;
    use chrono::TimeZone;

    #[test]
    fn tonight_uses_clock_local_day_not_a_fixed_utc_evening() {
        let games = games_from_snapshot(&fixtures::snapshot(FixtureKind::Sample));
        let on_game = tonight_games(&games, games[0].played_at);
        assert_eq!(on_game.len(), 3, "clock = newest game keeps the sitting");
        let next_utc_day = Utc.with_ymd_and_hms(2026, 9, 3, 12, 0, 0).unwrap();
        assert!(
            tonight_games(&games, next_utc_day).is_empty(),
            "a clock on the next UTC noon is not tonight"
        );
    }
}
