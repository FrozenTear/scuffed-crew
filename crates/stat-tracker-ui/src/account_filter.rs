//! Account switcher and per-account game filter for the local stats pages.
//!
//! Default view is main. Untagged games count toward main. The switcher
//! is hidden when fewer than two names are saved.

use iced::widget::{row, text};
use iced::{Alignment, Element};
use stat_tracker::account::{AccountView, game_in_view, resolved_main, switcher_visible};
use stat_tracker::config::Config;

use crate::app::{Message, TrackerApp};
use crate::model::Game;
use crate::settings_rows::dropdown;
use crate::theme::{SIZE_META, TEXT_2};

/// Dropdown value for the account switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountPick(pub AccountView);

impl std::fmt::Display for AccountPick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            AccountView::Main => f.write_str("Main"),
            AccountView::All => f.write_str("All accounts"),
            AccountView::Named(name) => f.write_str(name),
        }
    }
}

/// Saved names from config, in `own_player_names` order.
pub fn saved_names(config: &Config) -> Vec<String> {
    config.own_player_names()
}

/// Games that belong in the current account view.
pub fn filter_games<'a>(app: &TrackerApp, games: Vec<&'a Game>) -> Vec<&'a Game> {
    let saved = saved_names(&app.saved_config);
    if !switcher_visible(&saved) {
        return games;
    }
    let main = resolved_main(&app.saved_config);
    games
        .into_iter()
        .filter(|g| game_in_view(g.account.as_deref(), &app.account_view, main.as_deref()))
        .collect()
}

/// True when game rows should name the account.
pub fn show_account_on_rows(app: &TrackerApp) -> bool {
    switcher_visible(&saved_names(&app.saved_config))
        && matches!(app.account_view, AccountView::All)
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
    let mut options = vec![AccountPick(AccountView::Main)];
    for name in &saved {
        if main
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case(name))
        {
            continue;
        }
        options.push(AccountPick(AccountView::Named(name.clone())));
    }
    options.push(AccountPick(AccountView::All));
    let selected = AccountPick(app.account_view.clone());
    Some(
        row![
            text("Account").size(SIZE_META).color(TEXT_2),
            dropdown(options, Some(selected), |pick: AccountPick| {
                Message::SelectAccount(pick.0)
            }),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
    )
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
}
