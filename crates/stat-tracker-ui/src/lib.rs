//! Iced 0.14 tracker GUI for the Scuffed Crew stat tracker (P4 + P3 overlay).
//!
//! Reads `live_snapshot.json` / `active_game` via the daemon lib API and writes
//! `StoreCommand` files under `<data_dir>/commands/`. Seasons come from
//! `GET /api/public/seasons`, cached to `<data_dir>/seasons.json`. Settings
//! write `config.toml` through `Config::save`. Capture preview uses the
//! existing capture backends. The companion overlay is a `--companion`
//! iced_layershell process the daemon window starts and stops. Companion
//! show/hide shortcut is evdev in this process (Settings → Companion). Does
//! not change OCR, capture, sync, or the store schema. There is no software
//! `--preview` path. Release notes from the tracker changelog are bundled
//! into this binary and shown from the update prompt, once after the
//! installed version changes, and from About.

mod account_card;
mod account_edit;
mod account_filter;
mod account_move;
pub mod aggregate;
pub mod app;
mod bans_picks_setting;
mod board_hero_setting;
/// Shared with build.rs; the lib only compiles it for its tests.
#[cfg(test)]
mod build_id_hash;
pub mod capture;
mod capture_reading;
mod capture_shared;
mod chrome;
pub mod cli;
pub mod clipboard;
pub mod commands;
pub mod companion_gate;
pub mod companion_keys;
pub(crate) mod companion_overlay;
#[cfg(test)]
mod companion_wiring;
#[cfg(test)]
mod copy_rules;
pub mod daemon;
mod delete_data;
mod dialog_focus;
mod enemy_hero_setting;
mod filter_chips;
pub mod fixtures;
mod fixtures_bans;
mod fixtures_companion;
mod fixtures_full;
mod fixtures_games;
mod focus_status;
mod form_widgets;
pub mod games;
mod games_bans;
mod games_bans_view;
mod games_delete;
mod games_detail;
mod games_length;
mod games_map_fit;
mod games_mouse;
mod games_panel;
mod games_picker;
mod games_queue;
mod games_rank;
mod games_rank_gap;
mod games_retry;
mod games_rows;
mod games_sessions;
mod games_state;
mod games_table;
mod games_table_row;
mod health;
mod hero_pack_hint;
pub mod heroes;
mod heroes_banned;
mod heroes_banned_view;
mod heroes_page;
mod heroes_teammates;
mod heroes_teammates_view;
pub mod hotkey;
mod hud_own_hero_setting;
pub mod icons;
#[cfg(test)]
mod include_tracked;
pub mod instance;
pub mod layout;
pub mod maps;
pub mod maps_tab;
pub mod model;
mod mouse_range;
pub mod nav;
pub mod nav_fit;
pub mod notes;
mod open_external;
pub mod overlay;
mod overlay_bans;
mod overlay_bans_refresh;
mod overlay_map_vote;
mod overlay_marks;
mod overlay_matchup;
mod overlay_matchup_refresh;
pub mod overlay_pages;
#[cfg(feature = "companion")]
pub mod overlay_shell;
pub mod overview;
mod overview_chips;
mod overview_heroes;
mod overview_main;
mod overview_mouse;
mod overview_page;
mod overview_side;
mod per_map;
mod queued_changes;
pub mod report;
mod report_choices;
mod report_update;
pub mod restart_prompt;
mod scroll_gutter;
pub mod seasons;
pub mod seasons_tab;
mod session_bits;
mod session_window;
pub mod settings;
mod settings_account;
mod settings_bar;
pub mod settings_cards;
mod settings_env;
mod settings_fixed;
mod settings_keys;
pub mod settings_model;
mod settings_mouse;
mod settings_open;
pub mod settings_page;
mod settings_rows;
pub mod settings_save;
pub mod settings_update;
pub mod setup_guide;
mod small_sample;
pub mod snapshot;
mod snapshot_notice;
mod stat_tiles;
mod status_pill;
pub mod tab_bits;
pub mod theme;
pub mod tracker_status;
mod training_card;
pub mod tray;
mod tray_host;
mod tray_window;
mod typed_text;
pub mod uninstall;
mod uninstall_open;
mod unsure_reads;
pub mod update;
mod update_check;
#[cfg(test)]
mod update_pretag06_tests;
pub mod vision_size_notice;
mod what_leaves;
pub mod widgets;
mod winrate_bar;

#[cfg(test)]
mod tests_answer_cap;
#[cfg(test)]
mod tests_companion_autojump;
#[cfg(test)]
mod tests_companion_fast_page;
#[cfg(test)]
mod tests_dialog_scroll;
#[cfg(test)]
mod tests_fake_tracker;
#[cfg(test)]
mod tests_launch_args;
#[cfg(test)]
mod tests_page_details;
#[cfg(test)]
mod tests_season_files;
#[cfg(test)]
mod tests_settings_to_config;
#[cfg(test)]
mod tests_site_urls;
#[cfg(test)]
mod tests_token_debug;
#[cfg(test)]
mod tests_uninstall_names;
#[cfg(test)]
mod tests_uploads_refused;

pub use aggregate::{Aggregates, SeasonWindow, aggregate};
pub use cli::{Cli, FixtureKind};
pub use model::{Game, Role, SeasonSel};
pub use snapshot::load_snapshot;
