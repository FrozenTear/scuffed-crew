//! Read teammate heroes from the Tab board (`board_hero_reader`): the
//! opt-in switch under READERS in Capture and reading, beside Read my hero
//! from the HUD. Off by default. The tracker reads the key once at start,
//! so the row is tagged After restart while a change waits.
//! `STAT_TRACKER_BOARD_HERO_RECOGNIZER`, set and not blank, decides
//! whatever the file says.

use iced::Element;
use stat_tracker::board_hero_setting::{BoardHeroSetting, ENV};

use crate::app::{Message, TrackerApp};
use crate::form_widgets::hint;
use crate::settings_model::ConfigEdit;
use crate::settings_rows::{setting_row, title_line};

/// The config key the switch writes.
pub(crate) const KEY: &str = "board_hero_reader";

/// The switch's label.
pub(crate) const BOARD_HERO_LABEL: &str = "Read teammate heroes from the Tab board";

/// Help under [`BOARD_HERO_LABEL`].
pub(crate) const BOARD_HERO_HELP: &str =
    "Reads teammate hero portraits from the Tab board. Portraits only, never names. Starts off.";

impl TrackerApp {
    /// The switch as the tracker runs it: whether the reader is on, and
    /// whether [`ENV`] decides it.
    pub(crate) fn board_hero_switch(&self) -> (bool, bool) {
        let env = BoardHeroSetting::override_of(self.outside_var(ENV).as_deref());
        let on = BoardHeroSetting::for_config(self.saved_config.board_hero_reader, env);
        (on.is_on(), env.is_some())
    }
}

/// The READERS row.
pub(crate) fn board_hero_row(app: &TrackerApp, demo: bool) -> Element<'_, Message> {
    let (on, env) = app.board_hero_switch();
    let mut help = vec![hint(BOARD_HERO_HELP)];
    if env {
        help.push(crate::capture_reading::lock_line(ENV));
        help.push(hint(crate::capture_reading::SERVICE_MAY_DIFFER));
    }
    setting_row(
        title_line(
            BOARD_HERO_LABEL,
            false,
            crate::settings_bar::restart_tag(app, KEY),
        ),
        help,
        crate::settings_keys::edit_switch(on, demo || env, ConfigEdit::BoardHeroReader),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_env::OutsideEnv;
    use crate::settings_model::{AdvancedSection, needs_restart};
    use stat_tracker::config::Config;

    #[test]
    fn the_switch_maps_to_its_config_key_both_ways() {
        let defaults = Config::default();
        assert!(!defaults.board_hero_reader, "off by default");
        assert!(AdvancedSection::CaptureReading.keys().contains(&KEY));
        assert!(needs_restart(KEY));
        let first = Config::text_for_save(None, &defaults).expect("save default");
        assert!(!first.contains(KEY), "{first}");

        let mut on = defaults.clone();
        ConfigEdit::BoardHeroReader(true).apply(&mut on);
        assert!(on.board_hero_reader);
        assert_eq!(crate::settings_model::changes_waiting(&defaults, &on), 1);
        let text = Config::text_for_save(None, &on).expect("save on");
        assert!(text.contains("board_hero_reader = true"), "{text}");
        let read = Config::parse_file_contents(&text).expect("parse on");
        assert!(read.board_hero_reader);

        let mut off = read.clone();
        ConfigEdit::BoardHeroReader(false).apply(&mut off);
        let text = Config::text_for_save(Some(&text), &off).expect("save off");
        assert!(!text.contains(KEY), "back to the default: {text}");
        let read = Config::parse_file_contents(&text).expect("parse off");
        assert_eq!(read, defaults, "only the switch changed");
    }

    #[test]
    fn the_switch_shows_the_reader_in_effect() {
        let (_dir, mut app) = crate::fixtures::test_app();
        let fixture = app.fixture.take();
        assert!(fixture.is_some());
        let mut with = |saved: bool, env: Option<&str>| {
            app.saved_config.board_hero_reader = saved;
            app.outside_env = Some(OutsideEnv {
                vars: env.map(|v| vec![(ENV, v.to_string())]).unwrap_or_default(),
                ..OutsideEnv::default()
            });
            app.board_hero_switch()
        };
        assert_eq!(with(false, None), (false, false));
        assert_eq!(with(true, None), (true, false));
        assert_eq!(with(false, Some("on")), (true, true));
        assert_eq!(with(true, Some("off")), (false, true));
        assert_eq!(with(true, Some("typo")), (false, true));
        assert_eq!(with(true, Some("  ")), (true, false), "blank");
        assert_eq!(ENV, "STAT_TRACKER_BOARD_HERO_RECOGNIZER");
        app.fixture = fixture;
        app.saved_config.board_hero_reader = false;
        assert_eq!(app.board_hero_switch(), (false, false));
    }

    #[test]
    fn the_copy_is_plain() {
        for copy in [BOARD_HERO_LABEL, BOARD_HERO_HELP] {
            assert!(
                !copy.contains('\u{2014}') && !copy.contains('\u{2013}'),
                "{copy}"
            );
            assert!(!copy.contains(concat!("Overwatch", " 2")), "{copy}");
        }
        assert!(BOARD_HERO_HELP.contains("Portraits only, never names"));
        assert!(BOARD_HERO_HELP.ends_with("Starts off."));
    }
}
