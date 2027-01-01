//! The lock that keeps two installs apart, held for a whole in-app update.
//!
//! install.sh takes the same one: an exclusive `flock` on `PREFIX/bin`. The
//! app needs it longer than the script does, from saving the installed files
//! until they are put back. The installer gets the app's open descriptor, so
//! it does not wait for the app, and it keeps the lock if the app quits.

use std::fs::{File, TryLockError};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

/// The descriptor's number, for install.sh.
const LOCK_FD_ENV: &str = "SCUFFED_INSTALL_LOCK_FD";

/// Above the numbers bash and bootstrap.sh (`exec 9<`) use themselves.
const MIN_FD: libc::c_int = 200;

/// How long an update waits for another install.
const WAIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });

/// Empty where the folder cannot be locked: the update goes on without, as
/// install.sh does.
pub(crate) struct InstallLock(Option<OwnedFd>);

impl InstallLock {
    /// `Err` when another install still holds the lock after [`WAIT`].
    pub(crate) async fn take(prefix: &Path) -> Result<Self, String> {
        let Ok(bin) = File::open(prefix.join("bin")) else {
            return Ok(Self(None));
        };
        let started = Instant::now();
        loop {
            match bin.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if started.elapsed() < WAIT => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(
                        "Another install is running, so nothing was changed. Try again when it is done."
                            .into(),
                    );
                }
                Err(TryLockError::Error(e)) => {
                    tracing::warn!(error = %e, "update: the install folder cannot be locked");
                    return Ok(Self(None));
                }
            }
        }
        // SAFETY: fcntl on an open descriptor. The copy shares the lock and
        // is owned by nothing else.
        let copy = unsafe {
            let fd = libc::fcntl(bin.as_raw_fd(), libc::F_DUPFD_CLOEXEC, MIN_FD);
            (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
        };
        match copy {
            Some(fd) => Ok(Self(Some(fd))),
            None => Err(format!(
                "Could not lock the install folder, so nothing was changed: {}",
                std::io::Error::last_os_error()
            )),
        }
    }

    /// Let `cmd` inherit the lock. It must be spawned while `self` lives.
    pub(crate) fn share_with(&self, cmd: &mut tokio::process::Command) {
        let Some(fd) = self.0.as_ref().map(AsRawFd::as_raw_fd) else {
            return;
        };
        cmd.env(LOCK_FD_ENV, fd.to_string());
        // SAFETY: fcntl is async-signal-safe. It clears close-on-exec in the
        // child only.
        unsafe {
            cmd.pre_exec(move || match libc::fcntl(fd, libc::F_SETFD, 0) {
                -1 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
    }
}

#[cfg(test)]
#[path = "update_lock_tests.rs"]
mod tests;
