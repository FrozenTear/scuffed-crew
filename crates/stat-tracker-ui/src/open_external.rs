//! Opens a link or a picture with `xdg-open`.
//!
//! A thread waits for the child, so it does not stay behind as a zombie,
//! and a failure becomes a toast.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use iced::Task;
use tokio::sync::oneshot;

use crate::app::Message;

/// Tests open nothing: `false` stands in for an opener that fails.
const OPENER: &str = if cfg!(test) { "false" } else { "xdg-open" };

/// A failure later than this is no failed open. `xdg-open` can stay until
/// the browser closes, and then it ends with the browser's own exit code.
const REPORT_WITHIN: Duration = Duration::from_secs(10);

const LINK_FAILED: &str = "Could not open the link. Check that you have a default browser set.";
const PICTURE_FAILED: &str =
    "Could not open the scoreboard picture. Check that you have an image viewer set.";

pub(crate) fn link(url: &str) -> Task<Message> {
    open(OPENER, url.as_ref(), LINK_FAILED, REPORT_WITHIN)
}

pub(crate) fn picture(path: &Path) -> Task<Message> {
    open(OPENER, path.as_os_str(), PICTURE_FAILED, REPORT_WITHIN)
}

fn open(program: &str, target: &OsStr, failed: &'static str, within: Duration) -> Task<Message> {
    let child = match Command::new(program).arg(target).spawn() {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!(%error, program, "could not start the opener");
            return Task::done(Message::OpenFailed(failed.into()));
        }
    };
    Task::perform(wait_in_background(child, within), Result::ok)
        .and_then(move |()| Task::done(Message::OpenFailed(failed.into())))
}

/// Waits for `child` on a thread of its own, which does not hold up an exit
/// of the app. The receiver gets a value only when the child fails `within`
/// that time.
fn wait_in_background(mut child: Child, within: Duration) -> oneshot::Receiver<()> {
    let (failed, receiver) = oneshot::channel();
    let started = Instant::now();
    std::thread::spawn(move || match child.wait() {
        Ok(status) if !status.success() => {
            tracing::warn!(%status, "the opener failed");
            if started.elapsed() <= within {
                let _ = failed.send(());
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(%error, "could not wait for the opener"),
    });
    receiver
}

#[cfg(test)]
#[path = "tests_open_external.rs"]
mod tests;
