//! Off-by-default switch for the Tab board teammate hero reader.
//!
//! Config `board_hero_reader` turns it on. [`ENV`], set and not blank,
//! overrides the file for one run and is never stored.

/// Environment override of config `board_hero_reader`.
pub const ENV: &str = "STAT_TRACKER_BOARD_HERO_RECOGNIZER";

/// Whether an [`ENV`] value turns the reader on: `on`, `1`, `true` or `yes`
/// after trimming, in any case. `None` and anything else is off.
pub fn enabled_from(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        ["on", "1", "true", "yes"]
            .iter()
            .any(|o| v.eq_ignore_ascii_case(o))
    })
}

/// Whether the reader runs. Off unless config `board_hero_reader` or
/// [`ENV`] turns it on ([`Self::for_config`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoardHeroSetting {
    #[default]
    Off,
    On,
}

impl BoardHeroSetting {
    /// [`enabled_from`] of `s`: on or off.
    pub fn parse(s: &str) -> Self {
        if enabled_from(Some(s)) {
            Self::On
        } else {
            Self::Off
        }
    }

    /// An [`ENV`] value as an override: `None` when it is unset or blank,
    /// else [`Self::parse`] of it.
    pub fn override_of(value: Option<&str>) -> Option<Self> {
        value.filter(|v| !v.trim().is_empty()).map(Self::parse)
    }

    /// [`ENV`] of this process as an override ([`Self::override_of`]).
    pub fn env_override() -> Option<Self> {
        Self::override_of(std::env::var(ENV).ok().as_deref())
    }

    /// The setting the tracker runs: `env` when set, else config
    /// `board_hero_reader`.
    pub fn for_config(board_hero_reader: bool, env: Option<Self>) -> Self {
        env.unwrap_or(if board_hero_reader {
            Self::On
        } else {
            Self::Off
        })
    }

    pub fn is_on(self) -> bool {
        self == Self::On
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn default_is_off_and_old_configs_load() {
        assert!(!Config::default().board_hero_reader);
        let old = Config::parse_file_contents("data_dir = \"/tmp/x\"\n").unwrap();
        assert!(!old.board_hero_reader);
        let on = Config::parse_file_contents("data_dir = \"/tmp/x\"\nboard_hero_reader = true\n")
            .unwrap();
        assert!(on.board_hero_reader);
    }

    #[test]
    fn env_override_matches_the_hud_reader_pattern() {
        assert_eq!(ENV, "STAT_TRACKER_BOARD_HERO_RECOGNIZER");
        assert!(
            BoardHeroSetting::for_config(false, BoardHeroSetting::override_of(Some("on"))).is_on()
        );
        assert!(
            !BoardHeroSetting::for_config(true, BoardHeroSetting::override_of(Some("off"))).is_on()
        );
        assert!(
            BoardHeroSetting::for_config(true, BoardHeroSetting::override_of(Some("  "))).is_on()
        );
        assert!(!BoardHeroSetting::for_config(false, None).is_on());
    }
}
