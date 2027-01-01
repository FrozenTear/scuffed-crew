//! Per-account Overwatch stats on this PC: tag a captured game with the
//! saved in-game name the scoreboard reader matched, pick the local main
//! account, apply a manual "playing on" override, and filter games so
//! untagged rows count toward main.
//!
//! The stored value is always a canonical name from
//! [`crate::config::Config::own_player_names`], never raw OCR text and
//! never another player's name. A missing, tied or disagreeing match
//! leaves the game untagged. The game is still recorded.

use crate::config::{Config, own_name};

/// Longest account name the upload contract accepts after normalization.
pub const ACCOUNT_NAME_MAX_CHARS: usize = 32;

/// How the Games (and Heroes, Maps) pages filter by account.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AccountView {
    /// Main account, plus untagged games.
    #[default]
    Main,
    /// Every account, including untagged games.
    All,
    /// One saved name. When that name is main, untagged games are included.
    Named(String),
}

/// The saved name at `index` in `saved` (`Config::own_player_names` order).
/// `None` when the index is missing or the slot is blank.
pub fn canonical_saved_name(saved: &[String], index: usize) -> Option<&str> {
    saved
        .get(index)
        .map(String::as_str)
        .filter(|n| !n.is_empty())
}

/// Tag one capture.
///
/// A set `playing_on` that still names a saved account wins. Otherwise a
/// clear `matched_index` into `saved` stores that canonical name. A missing
/// or out-of-range match leaves the capture untagged.
pub fn tag_capture(
    saved: &[String],
    matched_index: Option<usize>,
    playing_on: Option<&str>,
) -> Option<String> {
    if let Some(name) = playing_on.and_then(|raw| saved_name(saved, raw)) {
        return Some(name);
    }
    matched_index
        .and_then(|i| canonical_saved_name(saved, i))
        .map(str::to_string)
}

/// One account for a whole game from its captures' tags.
///
/// Missing tags do not vote. One distinct name (ignoring case) wins, with
/// the first display casing kept. Two different names leave the game
/// untagged.
pub fn resolve_game_account<'a, I>(tags: I) -> Option<String>
where
    I: IntoIterator<Item = Option<&'a str>>,
{
    let mut chosen: Option<String> = None;
    for tag in tags.into_iter().flatten() {
        let Some(name) = own_name(tag) else {
            continue;
        };
        match &chosen {
            None => chosen = Some(name.to_string()),
            Some(prev) if prev.to_lowercase() == name.to_lowercase() => {}
            Some(_) => return None,
        }
    }
    chosen
}

/// The name in `PersonalMatch::edited_fields` that marks a row whose account
/// the member set in Edit, "no account" included.
pub const ACCOUNT_FIELD: &str = "account";

/// What one stored row says about its game's account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountTag {
    pub name: Option<String>,
    /// The member set it ([`ACCOUNT_FIELD`]); otherwise a Tab read did.
    pub set_by_member: bool,
}

/// One account for a whole game from its rows. The member's own choice wins
/// over every read, including reads made after it, and may be no account.
/// Without one this is [`resolve_game_account`].
pub fn resolve_account_tags<'a, I>(tags: I) -> Option<String>
where
    I: IntoIterator<Item = &'a AccountTag>,
{
    let tags: Vec<&AccountTag> = tags.into_iter().collect();
    let chosen = tags.iter().any(|t| t.set_by_member);
    resolve_game_account(
        tags.iter()
            .filter(|t| t.set_by_member == chosen)
            .map(|t| t.name.as_deref()),
    )
}

/// The local main account: the saved `main_account` when it still names a
/// saved name, otherwise the first saved name. `None` when no name is saved.
pub fn resolved_main(config: &Config) -> Option<String> {
    let saved = config.own_player_names();
    if saved.is_empty() {
        return None;
    }
    if let Some(chosen) = config
        .main_account
        .as_deref()
        .and_then(|raw| saved_name(&saved, raw))
    {
        return Some(chosen);
    }
    saved.into_iter().next()
}

/// The manual override, when it still names a saved account. `None` is
/// automatic tagging.
pub fn resolved_playing_on(config: &Config) -> Option<String> {
    let saved = config.own_player_names();
    config
        .playing_on
        .as_deref()
        .and_then(|raw| saved_name(&saved, raw))
}

/// True when `game_account` belongs in `view`. Untagged games count toward
/// main, including when `view` names the main account.
pub fn game_in_view(game_account: Option<&str>, view: &AccountView, main: Option<&str>) -> bool {
    match view {
        AccountView::All => true,
        AccountView::Main => counts_as_main(game_account, main),
        AccountView::Named(name) => {
            if main.is_some_and(|m| names_eq(m, name)) {
                counts_as_main(game_account, main)
            } else {
                game_account.is_some_and(|got| names_eq(got, name))
            }
        }
    }
}

/// True when the switcher should show: two or more saved names.
pub fn switcher_visible(saved: &[String]) -> bool {
    saved.len() >= 2
}

/// Normalize a name for upload: trim, drop a trailing `#` plus ASCII
/// digits, keep display casing. `None` when the result is missing, shorter
/// than 3 characters, longer than 32, or holds a control character.
pub fn normalize_upload_account(raw: &str) -> Option<String> {
    let name = own_name(raw)?;
    if name.chars().count() > ACCOUNT_NAME_MAX_CHARS {
        return None;
    }
    if name.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(name.to_string())
}

fn saved_name(saved: &[String], raw: &str) -> Option<String> {
    let want = own_name(raw)?;
    saved.iter().find(|n| names_eq(n, want)).cloned()
}

/// Two account names are the same one: case does not count.
pub fn names_eq(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn counts_as_main(game_account: Option<&str>, main: Option<&str>) -> bool {
    match (game_account, main) {
        (None, _) => true,
        (Some(got), Some(main)) => names_eq(got, main),
        (Some(_), None) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn names() -> Vec<String> {
        vec!["PlayerOne".into(), "PlayerTwo".into()]
    }

    #[test]
    fn the_members_choice_wins_over_reads_before_and_after_it() {
        let tag = |name: Option<&str>, set_by_member| AccountTag {
            name: name.map(str::to_string),
            set_by_member,
        };
        let read = tag(Some("PlayerOne"), false);
        let set = tag(Some("PlayerTwo"), true);
        assert_eq!(
            resolve_account_tags([&read, &set, &read]).as_deref(),
            Some("PlayerTwo")
        );
        // "No account" is a choice too.
        assert_eq!(resolve_account_tags([&read, &tag(None, true)]), None);
        assert_eq!(
            resolve_account_tags([&read, &tag(None, false)]).as_deref(),
            Some("PlayerOne")
        );
        assert_eq!(
            resolve_account_tags([&read, &tag(Some("PlayerTwo"), false)]),
            None
        );
    }

    fn config_with(player: &str, extra: &[&str]) -> Config {
        Config {
            player_name: Some(player.into()),
            player_names: extra.iter().map(|s| (*s).to_string()).collect(),
            ..Config::default()
        }
    }

    #[test]
    fn clear_match_stores_the_canonical_saved_name() {
        let saved = names();
        assert_eq!(
            tag_capture(&saved, Some(0), None).as_deref(),
            Some("PlayerOne")
        );
        assert_eq!(
            tag_capture(&saved, Some(1), None).as_deref(),
            Some("PlayerTwo")
        );
    }

    #[test]
    fn missing_match_leaves_the_capture_untagged() {
        assert_eq!(tag_capture(&names(), None, None), None);
        assert_eq!(tag_capture(&names(), Some(9), None), None);
    }

    #[test]
    fn tied_or_disagreeing_captures_leave_the_game_untagged() {
        assert_eq!(
            resolve_game_account([Some("PlayerOne"), Some("PlayerTwo")]),
            None
        );
        assert_eq!(resolve_game_account([None, None]), None);
    }

    #[test]
    fn agreeing_captures_keep_the_canonical_name() {
        assert_eq!(
            resolve_game_account([Some("PlayerOne"), None, Some("playerone")]).as_deref(),
            Some("PlayerOne")
        );
    }

    #[test]
    fn playing_on_overrides_the_match() {
        let saved = names();
        assert_eq!(
            tag_capture(&saved, Some(0), Some("PlayerTwo")).as_deref(),
            Some("PlayerTwo")
        );
        assert_eq!(
            tag_capture(&saved, None, Some("PlayerTwo")).as_deref(),
            Some("PlayerTwo")
        );
    }

    #[test]
    fn playing_on_that_is_not_saved_falls_back_to_automatic() {
        let saved = names();
        assert_eq!(
            tag_capture(&saved, Some(0), Some("NotSaved")).as_deref(),
            Some("PlayerOne")
        );
    }

    #[test]
    fn main_defaults_to_the_first_saved_name() {
        let c = config_with("PlayerOne", &["PlayerTwo"]);
        assert_eq!(resolved_main(&c).as_deref(), Some("PlayerOne"));
    }

    #[test]
    fn removed_main_falls_back_to_the_first_saved_name() {
        let mut c = config_with("PlayerOne", &["PlayerTwo"]);
        c.main_account = Some("PlayerTwo".into());
        assert_eq!(resolved_main(&c).as_deref(), Some("PlayerTwo"));
        c.player_names.clear();
        assert_eq!(resolved_main(&c).as_deref(), Some("PlayerOne"));
    }

    #[test]
    fn untagged_games_count_toward_main() {
        let main = Some("PlayerOne");
        assert!(game_in_view(None, &AccountView::Main, main));
        assert!(game_in_view(Some("PlayerOne"), &AccountView::Main, main));
        assert!(!game_in_view(Some("PlayerTwo"), &AccountView::Main, main));
        assert!(game_in_view(
            None,
            &AccountView::Named("PlayerOne".into()),
            main
        ));
        assert!(!game_in_view(
            None,
            &AccountView::Named("PlayerTwo".into()),
            main
        ));
        assert!(game_in_view(Some("PlayerTwo"), &AccountView::All, main));
        assert!(game_in_view(None, &AccountView::All, main));
    }

    #[test]
    fn switcher_hides_below_two_accounts() {
        assert!(!switcher_visible(&[]));
        assert!(!switcher_visible(&["PlayerOne".into()]));
        assert!(switcher_visible(&names()));
    }

    #[test]
    fn upload_name_drops_the_battletag_number_and_rejects_invalid() {
        assert_eq!(
            normalize_upload_account("  PlayerOne#1234  ").as_deref(),
            Some("PlayerOne")
        );
        assert_eq!(normalize_upload_account("ab"), None);
        assert_eq!(normalize_upload_account(&"A".repeat(33)), None);
        assert_eq!(normalize_upload_account("Play\u{0007}er"), None);
    }
}
