//! Off-by-default switch for saving enemy heroes from the Tab board.
//!
//! Config `save_enemy_heroes` turns saving on. Saving also needs the Tab
//! board hero reader on (`board_hero_reader` or its env override), because
//! the enemy slots come from that board read. If saving is on and the
//! board reader is off, nothing is stored and the game is still recorded.

use crate::board_hero_setting::BoardHeroSetting;

/// Whether enemy heroes are saved for this run.
///
/// Off unless config `save_enemy_heroes` is on and the board reader is on.
pub fn saving_on(save_enemy_heroes: bool, board_reader: BoardHeroSetting) -> bool {
    save_enemy_heroes && board_reader.is_on()
}

/// True when the member asked to save enemy heroes but the board reader
/// is off, so nothing will be stored.
pub fn blocked_without_board_reader(
    save_enemy_heroes: bool,
    board_reader: BoardHeroSetting,
) -> bool {
    save_enemy_heroes && !board_reader.is_on()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn default_is_off_and_old_configs_load() {
        assert!(!Config::default().save_enemy_heroes);
        let old = Config::parse_file_contents("data_dir = \"/tmp/x\"\n").unwrap();
        assert!(!old.save_enemy_heroes);
        let on = Config::parse_file_contents("data_dir = \"/tmp/x\"\nsave_enemy_heroes = true\n")
            .unwrap();
        assert!(on.save_enemy_heroes);
        assert!(!on.board_hero_reader);
    }

    #[test]
    fn saving_needs_the_board_reader_on() {
        assert!(!saving_on(false, BoardHeroSetting::Off));
        assert!(!saving_on(false, BoardHeroSetting::On));
        assert!(!saving_on(true, BoardHeroSetting::Off));
        assert!(saving_on(true, BoardHeroSetting::On));
        assert!(blocked_without_board_reader(true, BoardHeroSetting::Off));
        assert!(!blocked_without_board_reader(true, BoardHeroSetting::On));
        assert!(!blocked_without_board_reader(false, BoardHeroSetting::Off));
    }
}
