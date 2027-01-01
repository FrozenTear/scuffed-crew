//! Looks at the tracker's systemd unit, for the service and Start on login
//! lines. Two `systemctl` processes each time, so only while the window is
//! open, and once more when it opens again.

use iced::Task;

use crate::app::Message;
use crate::daemon;

/// Ticks (seconds) between two looks.
const EVERY: u64 = 10;

pub(crate) fn due(tick: u64, window_open: bool) -> bool {
    window_open && tick.is_multiple_of(EVERY)
}

pub(crate) fn check() -> Task<Message> {
    Task::batch([
        Task::perform(daemon::systemd_enabled(), Message::AutostartReady),
        Task::perform(
            daemon::refresh_service_cache(),
            Message::ServiceInstallRefreshed,
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::TrackerApp;
    use crate::tray::TrayAction;

    /// The work ten seconds of ticks start.
    fn ten_ticks(app: &mut TrackerApp) -> usize {
        (0..10).map(|_| app.update(Message::Tick).units()).sum()
    }

    #[test]
    fn systemctl_runs_only_while_the_window_is_open() {
        let (_dir, mut app) = crate::fixtures::test_app();
        app.fixture = None;
        // The first ticks also start the update check and the like.
        let _ = ten_ticks(&mut app);
        assert_eq!(ten_ticks(&mut app), check().units());

        let _ = app.update(Message::Tray(TrayAction::Hide));
        assert_eq!(ten_ticks(&mut app), 0, "hidden in the tray");

        let shown = app.update(Message::Tray(TrayAction::Show));
        assert!(shown.units() > check().units(), "the window and a look");
        let focused = app.update(Message::Tray(TrayAction::Show));
        assert!(focused.units() < check().units(), "already open");
        assert_eq!(ten_ticks(&mut app), check().units());
    }
}
