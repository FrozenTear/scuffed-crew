//! Save enemy heroes from the Tab board (`save_enemy_heroes`): the opt-in
//! switch under READERS in Capture and reading, beside Read teammate
//! heroes from the Tab board. Off by default. Saving needs the teammate
//! board reader on, because the enemy slots come from that board read.
//! The tracker reads the key once at start, so the row is tagged After
//! restart while a change waits.

use iced::Element;
use stat_tracker::board_hero_setting::BoardHeroSetting;
use stat_tracker::enemy_hero_setting::blocked_without_board_reader;

use crate::app::{Message, TrackerApp};
use crate::form_widgets::hint;
use crate::settings_model::ConfigEdit;
use crate::settings_rows::{setting_row, title_line};

/// The config key the switch writes.
pub(crate) const KEY: &str = "save_enemy_heroes";

/// The switch's label.
pub(crate) const ENEMY_HERO_LABEL: &str = "Save enemy heroes from the Tab board";

/// Help under [`ENEMY_HERO_LABEL`].
pub(crate) const ENEMY_HERO_HELP: &str = "Saves which enemy heroes were on the Tab board, on this computer. Heroes only, never names. Needs Read teammate heroes from the Tab board. Starts off.";

/// Shown when saving is on in the file but the board reader is off.
pub(crate) const ENEMY_HERO_NEEDS_BOARD: &str =
    "Turn on Read teammate heroes from the Tab board first. Until then enemy heroes are not saved.";

impl TrackerApp {
    /// The stored `save_enemy_heroes` value, and whether the board reader
    /// is off while that value is on. The switch shows the stored value so
    /// the member can turn it off even when the board reader is off.
    pub(crate) fn enemy_hero_switch(&self) -> (bool, bool) {
        let (board_on, _) = self.board_hero_switch();
        let board = if board_on {
            BoardHeroSetting::On
        } else {
            BoardHeroSetting::Off
        };
        let save = self.saved_config.save_enemy_heroes;
        (save, blocked_without_board_reader(save, board))
    }
}

/// The READERS row, next to the teammate heroes switch.
pub(crate) fn enemy_hero_row(app: &TrackerApp, demo: bool) -> Element<'_, Message> {
    let (on, blocked) = app.enemy_hero_switch();
    let mut help = vec![hint(ENEMY_HERO_HELP)];
    if blocked {
        help.push(hint(ENEMY_HERO_NEEDS_BOARD));
    }
    setting_row(
        title_line(
            ENEMY_HERO_LABEL,
            false,
            crate::settings_bar::restart_tag(app, KEY),
        ),
        help,
        crate::settings_keys::edit_switch(on, demo, ConfigEdit::SaveEnemyHeroes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_model::{AdvancedSection, needs_restart};
    use stat_tracker::config::Config;

    #[test]
    fn the_switch_maps_to_its_config_key_both_ways() {
        let defaults = Config::default();
        assert!(!defaults.save_enemy_heroes, "off by default");
        assert!(AdvancedSection::CaptureReading.keys().contains(&KEY));
        assert!(needs_restart(KEY));
        let first = Config::text_for_save(None, &defaults).expect("save default");
        assert!(!first.contains(KEY), "{first}");

        let mut on = defaults.clone();
        ConfigEdit::SaveEnemyHeroes(true).apply(&mut on);
        assert!(on.save_enemy_heroes);
        assert_eq!(crate::settings_model::changes_waiting(&defaults, &on), 1);
        let text = Config::text_for_save(None, &on).expect("save on");
        assert!(text.contains("save_enemy_heroes = true"), "{text}");
        let read = Config::parse_file_contents(&text).expect("parse on");
        assert!(read.save_enemy_heroes);

        let mut off = read.clone();
        ConfigEdit::SaveEnemyHeroes(false).apply(&mut off);
        let text = Config::text_for_save(Some(&text), &off).expect("save off");
        assert!(!text.contains(KEY), "back to the default: {text}");
        let read = Config::parse_file_contents(&text).expect("parse off");
        assert_eq!(read, defaults, "only the switch changed");
    }

    #[test]
    fn the_switch_shows_the_stored_value_when_the_board_reader_is_off() {
        let (_dir, mut app) = crate::fixtures::test_app();
        let fixture = app.fixture.take();
        app.saved_config.save_enemy_heroes = true;
        app.saved_config.board_hero_reader = false;
        // Stored on, so the switch is on and the member can turn it off.
        // The warning stays: saving does not run until the board reader is on.
        assert_eq!(app.enemy_hero_switch(), (true, true));
        assert!(!stat_tracker::enemy_hero_setting::saving_on(
            true,
            BoardHeroSetting::Off
        ));
        app.saved_config.save_enemy_heroes = false;
        assert_eq!(app.enemy_hero_switch(), (false, false));
        app.saved_config.board_hero_reader = true;
        app.saved_config.save_enemy_heroes = true;
        assert_eq!(app.enemy_hero_switch(), (true, false));
        app.fixture = fixture;
        app.saved_config.save_enemy_heroes = false;
        app.saved_config.board_hero_reader = false;
    }

    #[test]
    fn the_copy_is_plain() {
        for copy in [ENEMY_HERO_LABEL, ENEMY_HERO_HELP, ENEMY_HERO_NEEDS_BOARD] {
            assert!(
                !copy.contains('\u{2014}') && !copy.contains('\u{2013}'),
                "{copy}"
            );
            assert!(!copy.contains(concat!("Overwatch", " 2")), "{copy}");
        }
        assert!(ENEMY_HERO_HELP.contains("which enemy heroes were on the Tab board"));
        assert!(ENEMY_HERO_HELP.contains("Heroes only, never names"));
        assert!(ENEMY_HERO_HELP.contains("Needs Read teammate heroes from the Tab board"));
        assert!(ENEMY_HERO_HELP.ends_with("Starts off."));
    }
}
