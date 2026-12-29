// The bottom layer, in its own crate (0.6 N4). Each module is re-exported
// here at the path it had in this crate, so `stat_tracker::config::…` and
// `crate::config::…` keep resolving.
pub use stat_tracker_core::{
    companion_stage, config, fs_mode, hero_auth, host_probe, model, ocr_status, omp, parse, perf,
    perf_log, proc_id, rank_queue, replace, sandbox, setup, suspect, teammate_heroes, unsure_rule,
    version,
};

pub mod board_hero_setting;
pub mod board_heroes_game;
pub mod boundary;
pub mod capture;
pub mod capture_gate;
pub mod detect;
pub mod frame;
pub mod game_running;
pub mod games;
pub mod input;
pub mod mapcrops;
#[cfg(target_os = "linux")]
pub mod mouse;
#[cfg(not(target_os = "linux"))]
pub mod mouse {
    //! Mouse telemetry is Linux-only. Other platforms compile with the
    //! feature unavailable.
}
pub mod names;
pub mod ocr;
pub mod ocr_switch;
pub mod pack_cutter;
pub mod packs;
pub mod query;
pub mod reader_apply;
pub mod report;
pub mod shadow;
pub mod storage;
pub mod sync;
pub mod tab_retry;

/// Pins the layering of the coming lib split (0.6 N4).
#[cfg(test)]
mod tests_layering;

/// README, bootstrap and changelog pins on this package's version.
#[cfg(test)]
mod tests_release_pins;

/// No tracker source file grows past its size cap (0.6 G1).
#[cfg(test)]
mod tests_file_size;

/// The README's `config.toml` examples load as written.
#[cfg(test)]
mod tests_readme_config;
