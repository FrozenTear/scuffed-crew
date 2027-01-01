//! Account switcher and per-account game filter for the local stats pages.
//!
//! Default view is main. Untagged games count toward main. The switcher
//! is hidden when fewer than two names are saved.

use iced::widget::{column, row, text};
use iced::{Alignment, Element};
use stat_tracker::account::{AccountView, game_in_view, resolved_main, switcher_visible};
use stat_tracker::config::Config;

use crate::app::{Message, TrackerApp};
use crate::model::Game;
use crate::settings_rows::dropdown;
use crate::theme::{SIZE_META, TEXT_2};

/// Dropdown value for the account switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountPick {
    pub view: AccountView,
    label: String,
}

impl AccountPick {
    fn new(view: AccountView, main: Option<&str>) -> Self {
        let label = match &view {
            AccountView::Main => main.unwrap_or("Account").to_string(),
            AccountView::All => "All accounts".into(),
            AccountView::Named(name) => name.clone(),
        };
        Self { view, label }
    }
}

impl std::fmt::Display for AccountPick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn names_eq(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The view in effect: a Named account that is no longer saved falls back
/// to main.
pub fn effective_view(app: &TrackerApp) -> AccountView {
    match &app.account_view {
        AccountView::Named(name)
            if saved_names(&app.saved_config)
                .iter()
                .any(|saved| names_eq(saved, name)) =>
        {
            AccountView::Named(name.clone())
        }
        AccountView::Named(_) => AccountView::Main,
        other => other.clone(),
    }
}

/// Saved names from config, in `own_player_names` order.
pub fn saved_names(config: &Config) -> Vec<String> {
    config.own_player_names()
}

/// Games on this computer that belong in the current account view.
pub fn visible_games(app: &TrackerApp) -> Vec<&Game> {
    filter_games(app, app.games.iter().collect())
}

/// Games of `game`'s own account, for averages on the Games row.
/// Fewer than two saved names keeps every game. Untagged games count as main.
pub fn same_account_games<'a>(app: &'a TrackerApp, game: &Game) -> Vec<&'a Game> {
    let saved = saved_names(&app.saved_config);
    if !switcher_visible(&saved) {
        return app.games.iter().collect();
    }
    let main = resolved_main(&app.saved_config);
    let view = if game_in_view(game.account.as_deref(), &AccountView::Main, main.as_deref()) {
        AccountView::Main
    } else {
        AccountView::Named(game.account.clone().unwrap_or_default())
    };
    app.games
        .iter()
        .filter(|other| game_in_view(other.account.as_deref(), &view, main.as_deref()))
        .collect()
}

/// Games that belong in the current account view.
pub fn filter_games<'a>(app: &TrackerApp, games: Vec<&'a Game>) -> Vec<&'a Game> {
    let saved = saved_names(&app.saved_config);
    if !switcher_visible(&saved) {
        return games;
    }
    let main = resolved_main(&app.saved_config);
    let view = effective_view(app);
    games
        .into_iter()
        .filter(|g| game_in_view(g.account.as_deref(), &view, main.as_deref()))
        .collect()
}

/// True when game rows should name the account.
pub fn show_account_on_rows(app: &TrackerApp) -> bool {
    switcher_visible(&saved_names(&app.saved_config))
        && matches!(effective_view(app), AccountView::All)
}

/// Label for a row: the tagged name, or the main name when untagged.
pub fn row_account_label(app: &TrackerApp, game: &Game) -> Option<String> {
    if !show_account_on_rows(app) {
        return None;
    }
    game.account
        .clone()
        .or_else(|| resolved_main(&app.saved_config))
}

pub fn select(app: &mut TrackerApp, view: AccountView) -> iced::Task<Message> {
    app.account_view = view;
    iced::Task::none()
}

/// Switcher chips/dropdown. Empty when fewer than two saved names.
pub fn switcher(app: &TrackerApp) -> Option<Element<'_, Message>> {
    let saved = saved_names(&app.saved_config);
    if !switcher_visible(&saved) {
        return None;
    }
    let main = resolved_main(&app.saved_config);
    let main_name = main.as_deref();
    let mut options = vec![AccountPick::new(AccountView::Main, main_name)];
    for name in &saved {
        if main_name.is_some_and(|m| names_eq(m, name)) {
            continue;
        }
        options.push(AccountPick::new(
            AccountView::Named(name.clone()),
            main_name,
        ));
    }
    options.push(AccountPick::new(AccountView::All, main_name));
    let selected = AccountPick::new(effective_view(app), main_name);
    let pick = row![
        text("Account").size(SIZE_META).color(TEXT_2),
        dropdown(options, Some(selected), |pick: AccountPick| {
            Message::SelectAccount(pick.view)
        }),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    Some(match crate::account_move::left_out_note(app) {
        Some(note) => column![pick, crate::form_widgets::hint(note)]
            .spacing(6)
            .into(),
        None => pick.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Game, GameOcr, Outcome, Role};
    use chrono::Utc;
    use stat_tracker::account::AccountView;

    fn game(account: Option<&str>) -> Game {
        Game {
            session_id: "s".into(),
            hero: "Ana".into(),
            map_name: "Ilios".into(),
            role: Role::Support,
            outcome: Outcome::Win,
            elims: 1,
            deaths: 0,
            assists: 0,
            damage: 0,
            healing: 0,
            mitigation: 0,
            played_at: Utc::now(),
            edited: false,
            edited_fields: Vec::new(),
            ocr: GameOcr::default(),
            segments: Vec::new(),
            upload_reject: None,
            suspect_fields: Vec::new(),
            synced: false,
            recognizer: String::new(),
            bans_picks: None,
            bans_picks_status: None,
            queue_title: None,
            rank_update: None,
            rank_slot: None,
            team_size: None,
            match_times: None,
            teammate_heroes: None,
            account: account.map(str::to_string),
        }
    }

    #[test]
    fn untagged_games_count_toward_main() {
        assert!(game_in_view(None, &AccountView::Main, Some("PlayerOne")));
        assert!(!game_in_view(
            Some("PlayerTwo"),
            &AccountView::Main,
            Some("PlayerOne")
        ));
        let untagged = game(None);
        let alt = game(Some("PlayerTwo"));
        assert!(game_in_view(
            untagged.account.as_deref(),
            &AccountView::Named("PlayerOne".into()),
            Some("PlayerOne")
        ));
        assert!(!game_in_view(
            untagged.account.as_deref(),
            &AccountView::Named("PlayerTwo".into()),
            Some("PlayerOne")
        ));
        assert!(game_in_view(
            alt.account.as_deref(),
            &AccountView::All,
            Some("PlayerOne")
        ));
    }

    fn ids(games: &[&Game]) -> Vec<String> {
        games.iter().map(|g| g.session_id.clone()).collect()
    }

    #[test]
    fn averages_keep_the_games_own_account() {
        let (_dir, mut app) = crate::fixtures::test_app();
        let mut main_game = game(Some("PlayerOne"));
        main_game.session_id = "main".into();
        let mut untagged = game(None);
        untagged.session_id = "untagged".into();
        let mut alt = game(Some("PlayerTwo"));
        alt.session_id = "alt".into();
        let mut old = game(Some("OldName"));
        old.session_id = "old".into();
        app.games = vec![main_game, untagged, alt, old];
        app.saved_config.player_name = Some("PlayerOne".into());
        app.saved_config.player_names = vec!["PlayerTwo".into()];

        assert_eq!(
            ids(&same_account_games(&app, &app.games[0])),
            ["main", "untagged"]
        );
        assert_eq!(
            ids(&same_account_games(&app, &app.games[1])),
            ["main", "untagged"]
        );
        assert_eq!(ids(&same_account_games(&app, &app.games[2])), ["alt"]);

        app.saved_config.player_names.clear();
        assert_eq!(
            ids(&same_account_games(&app, &app.games[3])),
            ["main", "untagged", "alt", "old"]
        );
    }

    #[test]
    fn an_empty_selected_account_still_shows_the_switcher() {
        let (_dir, mut app) = crate::fixtures::test_app();
        let mut main_game = game(Some("PlayerOne"));
        main_game.session_id = "main".into();
        app.games = vec![main_game];
        app.saved_config.player_name = Some("PlayerOne".into());
        app.saved_config.player_names = vec!["PlayerTwo".into()];
        app.account_view = AccountView::Named("PlayerTwo".into());
        assert!(crate::overview_page::shows_filters(&app));
        assert!(visible_games(&app).is_empty());
        for view in [
            crate::heroes_page::view(&app, 1300.0),
            crate::heroes_banned_view::view(&app, 1300.0),
            crate::maps_tab::view(&app, 1300.0),
            crate::seasons_tab::view(&app, 1300.0),
            crate::overview_page::view(&app, 1300.0),
            crate::games::view(&app, 1300.0, 1400.0),
        ] {
            let texts = crate::chrome::texts_of(view);
            assert!(
                texts.iter().any(|t| t == "Account"),
                "switcher missing: {texts:?}"
            );
        }
        app.nav_style = crate::nav::NavStyle::ClassicSidebar;
        for view in [
            crate::heroes::view(&app, 1300.0),
            crate::maps::view(&app, 1300.0),
            crate::seasons::view(&app, 1300.0),
            crate::overview::view(&app, 1300.0),
        ] {
            let texts = crate::chrome::texts_of(view);
            assert!(
                texts.iter().any(|t| t == "Account"),
                "classic switcher missing: {texts:?}"
            );
        }
    }
}
