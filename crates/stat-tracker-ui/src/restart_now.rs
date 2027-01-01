//! "Restart now": start the installed app and quit this one. When the
//! tracker still runs a replaced binary it restarts first, after the open
//! game is saved. The wait is looked at once a Tick, so it locks nothing
//! and Cancel only has to forget it, up to the moment the app restarts.
//! Typed Settings text that is not saved holds the restart back.

use std::time::Instant;

use iced::Task;
use stat_tracker::replace::{self, RestartGuiPlan};

use crate::app::{Message, TrackerApp};
use crate::daemon::{self, DaemonVerb};
use crate::restart_prompt::Bar;
use crate::tray::TrayAction;

pub(crate) const WAITS_FOR_GAME: &str = "The app restarts once this game is saved.";
pub(crate) const WAITS_FOR_WORK: &str = "The app restarts once the current task is done.";
pub(crate) const WAITS_FOR_DRAFTS: &str = "The app restarts once Settings changes are saved.";

/// [`Message::RestartGui`].
pub(crate) fn press(app: &mut TrackerApp) -> Task<Message> {
    app.restart_wait.get_or_insert_with(Instant::now);
    advance(app, Instant::now())
}

/// Go ahead with a restart that was asked for, if nothing holds it back.
pub(crate) fn advance(app: &mut TrackerApp, now: Instant) -> Task<Message> {
    let Some(since) = app.restart_wait else {
        return Task::none();
    };
    if app.work().is_some() || has_drafts(app) {
        return Task::none();
    }
    let waited = now.saturating_duration_since(since);
    let game_open = replace::game_file_in_progress(&app.data_dir)
        && !replace::game_wait_should_stop(waited, replace::GAME_WAIT_MAX);
    let tracker_replaced = app
        .daemon
        .pid
        .is_some_and(|pid| replace::pid_binary_replaced(pid).unwrap_or(false));
    match replace::plan_restart_gui(game_open, tracker_replaced) {
        RestartGuiPlan::Wait => Task::none(),
        RestartGuiPlan::RelaunchGui => relaunch(app),
        RestartGuiPlan::RestartTracker => {
            app.daemon_busy = true;
            let data_dir = app.data_dir.clone();
            let installed = app.daemon.service_installed;
            Task::perform(
                daemon::run_verb(data_dir, DaemonVerb::Restart, installed),
                Message::RestartGuiReady,
            )
        }
    }
}

/// Settings text was typed since Restart now was pressed and is not saved.
/// The press itself asks ([`crate::settings_bar::intercept`]).
fn has_drafts(app: &TrackerApp) -> bool {
    !crate::settings_bar::drafts(app).is_empty()
}

/// [`Message::RestartGuiReady`]: the tracker's restart is done. The app
/// follows, unless that was cancelled meanwhile.
pub(crate) fn tracker_done(app: &mut TrackerApp, result: Result<String, String>) -> Task<Message> {
    app.daemon_busy = false;
    match result {
        Ok(_) if app.restart_wait.is_none() || has_drafts(app) => Task::none(),
        Ok(_) => relaunch(app),
        Err(err) => {
            app.restart_wait = None;
            app.replace_toast(format!(
                "Could not restart the tracker ({err}). Quit Stat Tracker and start it again."
            ));
            Task::none()
        }
    }
}

fn relaunch(app: &mut TrackerApp) -> Task<Message> {
    app.restart_wait = None;
    // A test must not start the app installed on this computer.
    let started = if cfg!(test) {
        Err(std::io::Error::other("tests start no app"))
    } else {
        crate::instance::spawn_replacement(Some(&app.restart_prefix()))
    };
    match started {
        Ok(()) => app.apply_tray(TrayAction::Quit),
        Err(e) => {
            app.replace_toast(format!(
                "Could not start the new version ({e}). Quit Stat Tracker and start it again."
            ));
            Task::none()
        }
    }
}

/// The restart bar while a restart waits.
pub(crate) fn waiting_bar(app: &TrackerApp) -> Option<Bar> {
    app.restart_wait?;
    Some(Bar::Waiting(match app.work() {
        Some(_) => WAITS_FOR_WORK,
        None if has_drafts(app) => WAITS_FOR_DRAFTS,
        None => WAITS_FOR_GAME,
    }))
}

#[cfg(test)]
#[path = "restart_now_tests.rs"]
mod tests;
