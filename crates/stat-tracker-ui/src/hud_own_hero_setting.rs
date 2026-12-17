//! Read my hero from the HUD (`hud_own_hero_reader`): the opt-in switch
//! for the HUD hero portrait reader, under READERS in Capture and reading
//! with the other reader switches. Off by default. The tracker reads the
//! key once at start, so the row is tagged After restart while a change
//! waits. `STAT_TRACKER_HUD_OWN_HERO_RECOGNIZER`, set and not blank,
//! decides whatever the file says: the row then shows what the tracker
//! runs, a lock line, and cannot be switched. A problem the reader hits
//! shows in Tracker health (the status file's `hud_own_hero_notice`).

use iced::Element;
use stat_tracker::detect::hud_own_hero::{ENV, HudOwnHeroSetting};

use crate::app::{Message, TrackerApp};
use crate::form_widgets::hint;
use crate::settings_model::ConfigEdit;
use crate::settings_rows::{setting_row, title_line};

/// The config key the switch writes.
pub(crate) const KEY: &str = "hud_own_hero_reader";

/// The switch's label.
pub(crate) const HUD_HERO_LABEL: &str = "Read my hero from the HUD";

/// Help under [`HUD_HERO_LABEL`].
pub(crate) const HUD_HERO_HELP: &str = "Experimental. Learns the hero portrait in the bottom-left corner of your screen from the heroes your scoreboard shows, then follows hero switches. For now it only writes to the tracker log. Its pictures stay on this PC and are never uploaded. Starts off.";

impl TrackerApp {
    /// The switch as the tracker runs it: whether the reader is on, and
    /// whether [`ENV`] decides it (on or off, whatever the file says, as
    /// the tracker does).
    pub(crate) fn hud_own_hero_switch(&self) -> (bool, bool) {
        let env = HudOwnHeroSetting::override_of(self.outside_var(ENV).as_deref());
        let on = HudOwnHeroSetting::for_config(self.saved_config.hud_own_hero_reader, env);
        (on.is_on(), env.is_some())
    }
}

/// The READERS row.
pub(crate) fn hud_hero_row(app: &TrackerApp, demo: bool) -> Element<'_, Message> {
    let (on, env) = app.hud_own_hero_switch();
    let mut help = vec![hint(HUD_HERO_HELP)];
    if env {
        help.push(crate::capture_reading::lock_line(ENV));
        help.push(hint(crate::capture_reading::SERVICE_MAY_DIFFER));
    }
    setting_row(
        title_line(
            HUD_HERO_LABEL,
            false,
            crate::settings_bar::restart_tag(app, KEY),
        ),
        help,
        crate::settings_keys::edit_switch(on, demo || env, ConfigEdit::HudOwnHeroReader),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_env::OutsideEnv;
    use crate::settings_model::{AdvancedSection, needs_restart};
    use stat_tracker::config::Config;

    /// Off by default and not written while off; the switch writes the key
    /// both ways through the saved text, and the tracker reads it at start.
    #[test]
    fn the_switch_maps_to_its_config_key_both_ways() {
        let defaults = Config::default();
        assert!(!defaults.hud_own_hero_reader, "off by default");
        assert!(AdvancedSection::CaptureReading.keys().contains(&KEY));
        assert!(needs_restart(KEY));
        let first = Config::text_for_save(None, &defaults).expect("save default");
        assert!(!first.contains(KEY), "{first}");

        let mut on = defaults.clone();
        ConfigEdit::HudOwnHeroReader(true).apply(&mut on);
        assert!(on.hud_own_hero_reader);
        assert_eq!(crate::settings_model::changes_waiting(&defaults, &on), 1);
        let text = Config::text_for_save(None, &on).expect("save on");
        assert!(text.contains("hud_own_hero_reader = true"), "{text}");
        let read = Config::parse_file_contents(&text).expect("parse on");
        assert!(read.hud_own_hero_reader);

        let mut off = read.clone();
        ConfigEdit::HudOwnHeroReader(false).apply(&mut off);
        let text = Config::text_for_save(Some(&text), &off).expect("save off");
        assert!(!text.contains(KEY), "back to the default: {text}");
        let read = Config::parse_file_contents(&text).expect("parse off");
        assert_eq!(read, defaults, "only the switch changed");
    }

    /// The variable, set and not blank, decides both ways and locks the
    /// row; blank or unset leaves the saved key in charge. A fixture never
    /// reads the variable.
    #[test]
    fn the_switch_shows_the_reader_in_effect() {
        let (_dir, mut app) = crate::fixtures::test_app();
        let fixture = app.fixture.take();
        assert!(fixture.is_some());
        let mut with = |saved: bool, env: Option<&str>| {
            app.saved_config.hud_own_hero_reader = saved;
            app.outside_env = Some(OutsideEnv {
                vars: env.map(|v| vec![(ENV, v.to_string())]).unwrap_or_default(),
                ..OutsideEnv::default()
            });
            app.hud_own_hero_switch()
        };
        assert_eq!(with(false, None), (false, false));
        assert_eq!(with(true, None), (true, false));
        assert_eq!(with(false, Some("on")), (true, true));
        assert_eq!(with(true, Some("off")), (false, true));
        assert_eq!(with(true, Some("typo")), (false, true));
        assert_eq!(with(true, Some("  ")), (true, false), "blank");
        assert_eq!(ENV, "STAT_TRACKER_HUD_OWN_HERO_RECOGNIZER");
        app.fixture = fixture;
        app.saved_config.hud_own_hero_reader = false;
        assert_eq!(app.hud_own_hero_switch(), (false, false));
    }

    /// The copy rules: short, no dashes the copy rules forbid, and it
    /// says the reader is local and starts off.
    #[test]
    fn the_copy_is_plain() {
        for copy in [HUD_HERO_LABEL, HUD_HERO_HELP] {
            assert!(
                !copy.contains('\u{2014}') && !copy.contains('\u{2013}'),
                "{copy}"
            );
            // The game is called Overwatch, with no number after it.
            assert!(!copy.contains(concat!("Overwatch", " 2")), "{copy}");
        }
        assert!(HUD_HERO_HELP.contains("stay on this PC"));
        assert!(HUD_HERO_HELP.ends_with("Starts off."));
    }
}
