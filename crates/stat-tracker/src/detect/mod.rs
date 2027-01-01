pub mod hero_portrait;
pub mod hud_own_hero;
pub mod loading_screen;
pub mod locked_map;
pub mod match_end;
pub mod match_start;
pub mod names;
pub mod outcome_read;
pub mod own_row;
pub mod phase_quiet;
pub mod preferred_hero;
mod result_word;
pub(crate) mod role_icons;
pub mod roster_screen;
#[cfg(test)]
pub(crate) mod tests_loading_stand_ins;
// Moved to `frame/stability.rs` (0.6 lane D V2); old path kept.
pub use crate::frame::stability;
// Tab key input and the game-process check read no screen: they live in
// `input.rs` and `game_running.rs`. Re-exported at their old paths.
pub use crate::game_running;
pub use crate::input::{MultiKeyboardStream, TabKey};

pub use crate::model::MatchOutcome;

/// The rank screen's result-word crop: its log context and its
/// [`stability::FrameStability`] key, so the poll can ask whether this
/// tick's gate held the crop back on a first sighting
/// ([`stability::FrameStability::first_seen`]).
pub const RANK_SCREEN_CONTEXT: &str = "rank screen";

#[derive(Debug, Clone, PartialEq)]
pub enum GamePhase {
    MapVote {
        maps: Vec<String>,
    },
    /// Pre-ban preferred-hero pick (`SELECT A PREFERRED HERO`), shown between
    /// map vote and hero ban in competitive matches.
    PreferredHero,
    /// Hero ban vote (`BAN HEROES` / `VOTE TO BAN`).
    ///
    /// Future product: OCR should register the voted bans (out of scope
    /// here). [`match_start::detect_ban_screen`] is the cheap layout hook.
    /// Must not set `end_reel_wake_until` — ban UI is not an outcome-cadence
    /// wake. The poller already treats this as a match-start phase only.
    HeroBan,
    HeroSelect,
    InGame,
    Unknown,
}
