//! The app window: how it opens, and what tray Show and Hide do to it.

use iced::window;

/// What tray Hide / Show must do. Close+open (not Hidden/minimize) is the
/// only path that drops the surface from Wayland/niri Alt-Tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayWindowOp {
    Close(window::Id),
    Open,
    Focus(window::Id),
    /// Open a new window, then close this one.
    Reopen(window::Id),
}

pub(crate) fn tray_hide_op(window_id: Option<window::Id>) -> Option<TrayWindowOp> {
    window_id.map(TrayWindowOp::Close)
}

/// Wayland has no way to raise a window (winit's `focus_window` does
/// nothing there), so a covered one is opened again.
pub(crate) fn tray_show_op(window_id: Option<window::Id>, wayland: bool) -> TrayWindowOp {
    match window_id {
        Some(id) if wayland => TrayWindowOp::Reopen(id),
        Some(id) => TrayWindowOp::Focus(id),
        None => TrayWindowOp::Open,
    }
}

/// The desktop file's name, so a taskbar can match the window to it.
const APP_ID: &str = "scuffed-stat-tracker";

pub(crate) fn window_settings() -> window::Settings {
    let fit = match crate::layout::current_display_size() {
        Some((width, height)) => crate::layout::fit_window(width, height),
        None => crate::layout::fit_window(0.0, 0.0),
    };
    window::Settings {
        size: iced::Size::new(fit.width, fit.height),
        min_size: Some(iced::Size::new(
            crate::layout::WINDOW_MIN_W.min(fit.width),
            crate::layout::WINDOW_MIN_H.min(fit.height),
        )),
        // The close button asks first while Settings has unsaved text
        // and there is no tray (`Message::WindowCloseRequested`).
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific {
            application_id: APP_ID.into(),
            ..Default::default()
        },
        ..window::Settings::default()
    }
}
