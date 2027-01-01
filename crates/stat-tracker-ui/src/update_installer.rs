//! Runs the release's `bootstrap.sh` for an in-app update, in two halves: the
//! download and its checks while the tracker still records, then the install.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use crate::update::{apply_installer_env, installer_download_dir, strip_ansi};
use crate::update_lock::InstallLock;

/// Tells bootstrap.sh which half to run.
pub(crate) const STEP_ENV: &str = "STAT_TRACKER_STEP";

/// A new folder only this user can open, removed when dropped. A newer app
/// finds a running update by this name and leaves this app alone then
/// (`instance::stop_stale_guis`).
pub(crate) fn work_dir() -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(&format!("sst-gui-update-{}-", std::process::id()))
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
}

/// Gets the tag's bootstrap.sh and lets it download, check and extract the
/// release next to `script`. Nothing is installed.
pub(crate) async fn download(
    url: &str,
    script: &Path,
    latest: &str,
    prefix: &Path,
    log: &Path,
) -> Result<(), String> {
    fetch_script(url, script).await?;
    // Both halves append to it.
    let _ = std::fs::remove_file(log);
    if !has_steps(script) {
        return Ok(());
    }
    let mut cmd = bootstrap(script, latest, prefix, false);
    cmd.env(STEP_ENV, "download");
    match run(cmd, log).await? {
        (true, _) => Ok(()),
        (false, line) => Err(format!(
            "Could not download the update: {line}. Copy the command and run it in a terminal if this keeps failing."
        )),
    }
}

/// Installs what [`download`] put next to `script`.
pub(crate) async fn install(
    script: &Path,
    latest: &str,
    prefix: &Path,
    tag: &str,
    log: &Path,
    keep_stopped: bool,
    lock: &InstallLock,
) -> Result<String, String> {
    let mut cmd = bootstrap(script, latest, prefix, keep_stopped);
    if has_steps(script) {
        cmd.env(STEP_ENV, "install");
    }
    lock.share_with(&mut cmd);
    match run(cmd, log).await? {
        // The restart hint is added where the message is shown, once the GUI
        // knows whether this install changed the app (G3).
        (true, line) => Ok(format!("Installed {tag}. {line}")),
        (false, line) => Err(format!(
            "Installer failed ({tag}): {line}. Copy the command and run it in a terminal if this keeps failing."
        )),
    }
}

/// A release from before the two halves downloads and installs in one run,
/// with the tracker stopped.
fn has_steps(script: &Path) -> bool {
    std::fs::read_to_string(script).is_ok_and(|text| text.contains(STEP_ENV))
}

fn bootstrap(
    script: &Path,
    latest: &str,
    prefix: &Path,
    keep_stopped: bool,
) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg(script);
    let dir = installer_download_dir(script);
    apply_installer_env(&mut cmd, latest, prefix, &dir, keep_stopped);
    cmd
}

async fn fetch_script(url: &str, script: &Path) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .user_agent("scuffed-stat-tracker-gui")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Could not start the downloader: {e}."))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Could not download bootstrap.sh: {e}."))?;
    if !response.status().is_success() {
        return Err(format!(
            "Could not download bootstrap.sh (HTTP {}). Copy the command and run it in a terminal.",
            response.status()
        ));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Could not read bootstrap.sh: {e}."))?;
    std::fs::write(script, &bytes).map_err(|e| format!("Could not write bootstrap.sh: {e}."))
}

/// Whether `cmd` succeeded, and the last line it logged.
async fn run(cmd: tokio::process::Command, log: &Path) -> Result<(bool, String), String> {
    let status = run_logged(cmd, log).await?;
    let output = std::fs::read_to_string(log).unwrap_or_default();
    Ok((status.success(), tail_useful(&output)))
}

fn tail_useful(output: &str) -> String {
    let cleaned = strip_ansi(output);
    cleaned
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("installer finished")
        .to_string()
}

/// Runs `cmd` with stdout and stderr appended to `log` and stdin closed. The
/// child gets its own process group. Dropping the returned future (the install
/// timeout) kills the whole group, so a curl that bash started does not keep
/// running. A clean exit leaves the group alone.
async fn run_logged(
    mut cmd: tokio::process::Command,
    log: &Path,
) -> Result<std::process::ExitStatus, String> {
    let out = std::fs::File::options()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("Could not create the installer log {}: {e}.", log.display()))?;
    let err = out
        .try_clone()
        .map_err(|e| format!("Could not open the installer log: {e}."))?;
    cmd.stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not run bootstrap.sh: {e}."))?;
    let mut group = KillGroupOnDrop(child.id());
    let status = child
        .wait()
        .await
        .map_err(|e| format!("Could not wait for bootstrap.sh: {e}."));
    group.0 = None;
    status
}

/// SIGKILLs a process group when dropped while armed. The leader is not
/// reaped before this runs (the drop happens before `Child`'s), so its pid,
/// which is the group id, cannot have been reused.
struct KillGroupOnDrop(Option<u32>);

impl Drop for KillGroupOnDrop {
    fn drop(&mut self) {
        if let Some(pgid) = self.0.take().and_then(|p| i32::try_from(p).ok())
            && pgid > 0
        {
            // SAFETY: kill(2) with a negative pid signals that group; no
            // memory is touched.
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
            }
        }
    }
}

#[cfg(test)]
#[path = "update_installer_tests.rs"]
mod tests;
