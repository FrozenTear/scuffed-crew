//! A tracker started with `--data-dir`, on another folder than the one in
//! config.toml.

use std::path::Path;

use super::{PidGuard, acquire_pid_guard};

/// Takes the pid file of the `configured` folder too, when this tracker runs
/// on another one (`used`). Two trackers on two folders read the same screen
/// and use the same sign-in, so each game would be saved and uploaded twice.
/// With both files taken, a tracker on the configured folder keeps this one
/// from starting, and the other way round.
pub(crate) fn claim_configured(configured: &Path, used: &Path) -> anyhow::Result<Option<PidGuard>> {
    // No such folder: no tracker runs there. It is not created.
    let Ok(real) = configured.canonicalize() else {
        return Ok(None);
    };
    if used.canonicalize().is_ok_and(|used| used == real) {
        return Ok(None);
    }
    if !stat_tracker::replace::live_stray_pids(configured).is_empty() {
        anyhow::bail!(
            "A tracker already runs on {}. Stop it first.",
            configured.display()
        );
    }
    // A folder that cannot be written must not stop a run on another one.
    Ok(acquire_pid_guard(configured)
        .inspect_err(|error| {
            tracing::warn!(target: "scuffed_stat_tracker", %error, "could not write daemon.pid in the configured data folder");
        })
        .ok())
}
