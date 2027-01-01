//! What goes wrong after a good start, for [`capture_notice`]: grabs that
//! keep failing, Tabs that cannot be read or saved, and a window in front the
//! tracker does not know as the game.
//!
//! A failure shows once it has repeated and lasted ([`Run`]), and goes with
//! the next success.
//!
//! [`capture_notice`]: super::state::capture_notice

use std::time::{Duration, Instant};

use super::state::publish_notice;
use super::types::CaptureKind;

/// Failures in a row before the app is told.
const FAILURES: u32 = 3;

/// And they must span this long, so a few quick misses, or the grabs while
/// the game closes, say nothing.
const LASTED: Duration = Duration::from_secs(10);

/// Screen grabs keep failing.
pub const GRABS_FAIL_NOTICE: &str = "The last screen captures failed, so games may not be recorded. If this stays, restart the tracker or pick another capture method in Settings.";

/// Tabs were grabbed but not read or not saved.
pub const TABS_NOT_SAVED_NOTICE: &str = "The last Tab captures could not be read or saved. The tracker log has the reason. A full disk is one cause. If this stays, restart the tracker.";

/// How a Tab capture's error starts when the grab itself failed. Those are
/// counted at the grab, not as a Tab that could not be
/// read or saved.
pub const GRAB_FAILED: &str = "screen capture failed";

/// Failures of one kind since the last success.
#[derive(Debug)]
struct Run {
    count: u32,
    since: Option<Instant>,
    /// Repeated and lasted: the app is told until the next success.
    shown: bool,
}

impl Run {
    const NONE: Self = Self {
        count: 0,
        since: None,
        shown: false,
    };

    /// Counts one failure.
    fn failed(&mut self, now: Instant) {
        self.count = self.count.saturating_add(1);
        let since = *self.since.get_or_insert(now);
        self.shown |= self.count >= FAILURES && now.saturating_duration_since(since) >= LASTED;
    }
}

/// The runs, and the window the app is told about.
#[derive(Debug)]
struct Health {
    poll: Run,
    tab: Run,
    saves: Run,
    unknown_window: String,
}

impl Health {
    const fn new() -> Self {
        Self {
            poll: Run::NONE,
            tab: Run::NONE,
            saves: Run::NONE,
            unknown_window: String::new(),
        }
    }

    fn grab_failed(&mut self, kind: CaptureKind, now: Instant) {
        match kind {
            CaptureKind::Poll => self.poll.failed(now),
            CaptureKind::Tab => self.tab.failed(now),
        }
    }

    /// A Tab that worked ends both runs. A poll ends only its own: the
    /// stream can hand polls an old frame while every Tab misses.
    fn grab_worked(&mut self, kind: CaptureKind) {
        self.poll = Run::NONE;
        if kind == CaptureKind::Tab {
            self.tab = Run::NONE;
        }
    }

    fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.poll.shown || self.tab.shown {
            parts.push(GRABS_FAIL_NOTICE);
        }
        if self.saves.shown {
            parts.push(TABS_NOT_SAVED_NOTICE);
        }
        if !self.unknown_window.is_empty() {
            parts.push(&self.unknown_window);
        }
        parts.join(" ")
    }
}

static HEALTH: std::sync::Mutex<Health> = std::sync::Mutex::new(Health::new());

/// Change the health and publish the notice when its text changed.
fn update(change: impl FnOnce(&mut Health)) {
    let changed = {
        let mut health = HEALTH.lock().unwrap_or_else(|err| err.into_inner());
        let before = health.text();
        change(&mut health);
        before != health.text()
    };
    if changed {
        publish_notice();
    }
}

/// This module's part of the capture notice.
pub(super) fn text() -> String {
    HEALTH.lock().unwrap_or_else(|err| err.into_inner()).text()
}

/// Whether a grab error is a failure the app should hear about. Known
/// states (a busy lock, a share that opens, was declined or waits for the
/// game, a portal that does not answer) have their own notice or none on
/// purpose. A Tab with no fresh frame counts: its board was lost.
/// `no_shot`: this grab was not allowed to fall back to a screenshot.
/// `discarded`: the first Tab drops this miss and grabs again.
fn is_failure(kind: CaptureKind, err: &str, no_shot: bool, discarded: bool) -> bool {
    if no_shot || super::is_portal_unanswered(err) {
        return false;
    }
    let tab_missed = kind == CaptureKind::Tab && super::is_stream_miss(err) && !discarded;
    tab_missed || !super::is_expected_poll_miss(err)
}

/// One grab failed, on any route.
pub(super) fn note_grab_failed(kind: CaptureKind, err: &str, now: Instant) {
    if is_failure(
        kind,
        err,
        super::stream::policy::pregame_no_shot(),
        super::tab::stream_miss_log_suppressed(),
    ) {
        update(|health| health.grab_failed(kind, now));
    }
}

/// One grab worked, on any route.
pub(super) fn note_grab_worked(kind: CaptureKind) {
    update(|health| health.grab_worked(kind));
}

/// A Tab capture ended in `err`, in the read or the store, so its board was
/// not saved.
pub fn note_tab_failed(err: &str, now: Instant) {
    if !err.starts_with(GRAB_FAILED) {
        update(|health| health.saves.failed(now));
    }
}

/// A Tab's board was saved.
pub fn note_tab_saved() {
    update(|health| health.saves = Run::NONE);
}

/// Tabs are ignored because the window in front, `id`, is not known as the
/// game. `None` clears the sentence.
pub fn set_unknown_window(id: Option<&str>) {
    let text = id.map(unknown_window_notice).unwrap_or_default();
    update(|health| health.unknown_window = text);
}

fn unknown_window_notice(id: &str) -> String {
    format!(
        "Tab presses are ignored because the window in front is {id:?}, which the tracker does not know as Overwatch. If it is the game, add this line near the top of config.toml and restart the tracker: game_window_ids = [{id:?}]"
    )
}

#[cfg(test)]
#[path = "tests_health.rs"]
mod tests;
