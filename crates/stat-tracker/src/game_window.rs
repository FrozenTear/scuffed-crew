//! Which window ids are the game: the built-in ones, and the ones the
//! member adds in config `game_window_ids`. The focus gate and the mouse
//! capture both ask here, so there is one list.

/// Window ids that count as Overwatch, matched exactly and ignoring ASCII
/// case. Not a `steam_app_` prefix: other Steam games must not count.
///
/// * `overwatch.exe`: Wine's native Wayland driver.
/// * `steam_app_2357570`: Proton under XWayland (Steam app 2357570).
///
/// Battle.net through Lutris may show `steam_app_0` or a umu id. Other
/// games can show those too, so they are not built in: the member adds them.
pub const OVERWATCH_WINDOW_IDS: &[&str] = &["overwatch.exe", "steam_app_2357570"];

/// `game_window_ids` of this run.
static EXTRA_IDS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// Count these ids as the game too. Blank ones are dropped. The daemon calls
/// this once at start, before it reads any window.
pub fn set_extra_ids(ids: &[String]) {
    let ids = ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect();
    *EXTRA_IDS.write().unwrap_or_else(|err| err.into_inner()) = ids;
}

/// True when `id` names the game's window.
pub fn matches_overwatch(id: &str) -> bool {
    OVERWATCH_WINDOW_IDS
        .iter()
        .any(|known| id.eq_ignore_ascii_case(known))
        || EXTRA_IDS
            .read()
            .unwrap_or_else(|err| err.into_inner())
            .iter()
            .any(|known| id.eq_ignore_ascii_case(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids are process-wide, so this test uses ones no other test has.
    #[test]
    fn ids_from_the_config_count_as_the_game() {
        assert!(!matches_overwatch("umu-game-window-test"));
        set_extra_ids(&[" umu-Game-Window-test ".into(), "  ".into(), String::new()]);
        assert!(matches_overwatch("umu-game-window-TEST"));
        assert!(matches_overwatch("overwatch.exe"), "the built-in ids stay");
        assert!(!matches_overwatch(""), "a blank id matches nothing");
        assert!(!matches_overwatch("umu-game-window-test-2"));
        // The mouse capture asks the same list.
        #[cfg(target_os = "linux")]
        assert_eq!(
            crate::mouse::classify_read(&crate::mouse::MouseFocusRead::Window(vec![
                "umu-game-window-test".into()
            ])),
            crate::mouse::MouseFocus::Overwatch
        );
        set_extra_ids(&[]);
        assert!(!matches_overwatch("umu-game-window-test"));
    }
}
