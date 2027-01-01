//! The daemon's code, moved out of `main.rs` by job (0.6 MAIN-15).
//!
//! Every move is pure: `scripts/check-daemon-split.py` checks each item
//! against the base `main.rs`. Each file takes the crate root's names with
//! `use crate::*;`, and this module re-exports each file's items, so
//! `main.rs` and `main_tests` name them as before.

pub(crate) mod bans_picks;
pub(crate) mod board_heroes;
mod command_turn;
mod commands;
mod companion_stage;
mod debug_dumps;
mod event_loop;
pub(crate) mod focus;
pub(crate) mod gui_presence;
pub(crate) mod hud_own_hero;
mod idle_vacuum;
mod lifecycle;
mod live_upload;
pub(crate) mod memtune;
mod mouse;
pub(crate) mod pack_reload;
mod poll;
pub(crate) mod postgame_dump;
pub(crate) mod pregame_ban_title;
pub(crate) mod pregame_dump;
mod pregame_fast;
mod pregame_focus;
pub(crate) mod query_server;
pub(crate) mod queue_title;
pub(crate) mod rank;
mod rank_fast;
mod rank_training;
mod session;
mod shutdown;
mod site_name;
pub(crate) mod snapshot_policy;
pub(crate) mod snapshot_writer;
mod sync_sched;
mod tab;
mod tab_keys;
#[cfg(test)]
mod tests_commands;
#[cfg(test)]
mod tests_companion_stage;
#[cfg(test)]
mod tests_debug_dumps;
#[cfg(test)]
mod tests_focus_gate;
#[cfg(test)]
mod tests_focus_pause;
#[cfg(test)]
mod tests_focus_sources;
#[cfg(test)]
mod tests_forbidden_sync;
#[cfg(test)]
mod tests_frame_copies;
#[cfg(test)]
mod tests_gui_presence;
#[cfg(test)]
mod tests_hud_own_hero;
#[cfg(test)]
mod tests_idle_vacuum;
#[cfg(test)]
mod tests_idle_work;
#[cfg(test)]
mod tests_kwin_script;
#[cfg(test)]
mod tests_live_upload;
mod training_sched;
mod upload_rows;
pub(crate) mod vision_size;
// The loading stand-ins shared with `detect/loading_screen.rs`'s tests;
// the lib's test-only module is not built for the bin's tests.
#[cfg(test)]
#[allow(dead_code)]
#[path = "../detect/tests_loading_stand_ins.rs"]
mod tests_loading_stand_ins;
#[cfg(test)]
mod tests_memtune;
#[cfg(test)]
mod tests_mouse;
#[cfg(test)]
mod tests_orphan_kit;
#[cfg(test)]
mod tests_postgame_dump;
#[cfg(test)]
mod tests_postgame_round;
#[cfg(test)]
mod tests_pregame_ban_title;
#[cfg(test)]
mod tests_pregame_dump;
#[cfg(test)]
mod tests_pregame_focus;
#[cfg(test)]
mod tests_pregame_one_tick;
#[cfg(test)]
mod tests_pregame_pending;
#[cfg(test)]
mod tests_pregame_preferred_hero;
#[cfg(test)]
mod tests_pregame_reveal;
#[cfg(test)]
mod tests_pregame_roster;
#[cfg(test)]
mod tests_pregame_staging;
#[cfg(test)]
mod tests_pregame_tick;
#[cfg(test)]
mod tests_query_server;
#[cfg(test)]
mod tests_rank_training;
#[cfg(test)]
mod tests_rejected_frame_log;
#[cfg(test)]
mod tests_report_kit;
#[cfg(test)]
mod tests_roster_cadence;
#[cfg(test)]
mod tests_site_name;
#[cfg(test)]
mod tests_snapshot_policy;
#[cfg(test)]
mod tests_snapshot_writer;
#[cfg(test)]
mod tests_store_close;
#[cfg(test)]
mod tests_training_crops;
#[cfg(test)]
mod tests_training_sched;
#[cfg(test)]
mod tests_upload_rows;
#[cfg(test)]
mod tests_vision_size;
mod training_crops;

pub(crate) use commands::*;
pub(crate) use debug_dumps::*;
pub(crate) use event_loop::*;
pub(crate) use lifecycle::*;
pub(crate) use live_upload::*;
pub(crate) use poll::*;
pub(crate) use session::*;
pub(crate) use shutdown::*;
pub(crate) use site_name::SiteName;
pub(crate) use sync_sched::*;
pub(crate) use tab::*;
pub(crate) use tab_keys::*;
pub(crate) use training_crops::*;
pub(crate) use training_sched::*;
pub(crate) use upload_rows::*;
