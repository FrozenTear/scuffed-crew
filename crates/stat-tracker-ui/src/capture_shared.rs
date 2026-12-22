//! Capture pieces both Settings pages draw: the classic Capture card
//! ([`crate::settings`]) and the 0.6 Capture and reading row
//! ([`crate::capture_reading`]). The route rules (chips, notes, labels)
//! stay in [`crate::settings`]; this holds what the two pages show around
//! them, so a fix to one shows on both.

use iced::Element;
use iced::widget::{Column, checkbox, column, text};
use stat_tracker::capture::CaptureBackend;
use stat_tracker::config::Config;

use crate::app::{Message, TrackerApp};
use crate::settings::{NoteTone, SessionKind, capture_route_notes, show_kde_direct};
use crate::theme::{self, FONT_MEDIUM, SIZE_BODY, SIZE_META, TEXT_3};

/// Under the capture preview.
pub(crate) const PREVIEW_CAPTION: &str = "What the tracker sees. The scoreboard should be visible.";

/// Check the picture always grabs the output, even in window mode. Say so.
pub(crate) fn preview_caption(window_mode: bool) -> &'static str {
    if window_mode {
        "The whole monitor, not the Overwatch window. Check the picture does not open the window share."
    } else {
        PREVIEW_CAPTION
    }
}

/// Before the GUI has found a capture backend.
const LOOKING_FOR_BACKEND: &str = "Looking for a capture method…";

/// The line under the capture chips that says what Automatic does here.
pub(crate) fn capture_route_help(session: SessionKind) -> &'static str {
    if session == SessionKind::X11 {
        "This is an X11 session. Automatic captures the screen directly with X11. Older screenshot is the previous portal."
    } else {
        "Automatic uses the screen stream on KDE and GNOME, and direct capture on other desktops. Screen stream forces that stream. Older screenshot is the previous portal."
    }
}

/// The backend after "Detected:".
pub(crate) fn backend_label(backend: Option<CaptureBackend>) -> &'static str {
    match backend {
        None => LOOKING_FOR_BACKEND,
        Some(CaptureBackend::Wayshot) => "Wayland",
        Some(CaptureBackend::X11) => "X11",
        Some(CaptureBackend::Portal) => "Desktop portal",
        Some(CaptureBackend::Kwin) => "KDE direct (KWin)",
        Some(CaptureBackend::None) => "None available",
    }
}

/// The Capture now button's label: still looking, capturing, or ready.
pub(crate) fn capture_button_label(backend_known: bool, capturing: bool) -> &'static str {
    if !backend_known {
        LOOKING_FOR_BACKEND
    } else if capturing {
        "Capturing…"
    } else {
        "Capture now"
    }
}

/// Capture now can be pressed: a backend is known and no capture runs.
pub(crate) fn can_capture(app: &TrackerApp) -> bool {
    app.backend.is_some() && !app.capturing
}

/// The note when `STAT_TRACKER_CAPTURE` (the process environment or an
/// environment.d file) overrides the chosen method.
pub(crate) fn capture_env_note() -> Option<String> {
    Config::capture_env_note(
        std::env::var(stat_tracker::config::CAPTURE_ENV)
            .ok()
            .as_deref(),
        &stat_tracker::config::environment_d_capture_files(),
    )
}

/// KDE direct's help goes with its chip, and only where it can work.
pub(crate) fn shows_kde_direct_help(app: &TrackerApp) -> bool {
    app.session != SessionKind::X11 && show_kde_direct(&app.desktop, app.settings.capture_route)
}

/// The lines under the capture method ([`capture_route_notes`]) pushed
/// onto `body`: warnings in amber, the rest muted.
pub(crate) fn push_route_notes<'a>(
    mut body: Column<'a, Message>,
    app: &TrackerApp,
) -> Column<'a, Message> {
    for (note, tone) in capture_route_notes(
        &app.desktop,
        app.session,
        app.settings.capture_route,
        app.kde_direct.as_ref(),
        app.ocr_switch.capture_notice.as_deref(),
    ) {
        body = body.push(
            text(note)
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(match tone {
                    NoteTone::Info => TEXT_3,
                    NoteTone::Warn => theme::WARN,
                }),
        );
    }
    body
}

/// Overwatch window and Full-screen fallback on the classic Capture card.
/// The same saved values as the 0.6 page, so both layouts match capture.
pub(crate) fn classic_window_toggles(app: &TrackerApp, demo: bool) -> Element<'static, Message> {
    let controls = stat_tracker::capture::window_controls(
        crate::settings_model::stream_rows_apply(
            &app.desktop,
            app.session,
            app.saved_config.capture_route,
            app.outside_var(stat_tracker::config::CAPTURE_ENV)
                .as_deref(),
        ),
        app.saved_config.capture_mode.is_window(),
        app.saved_config.window_fullscreen_fallback,
    );
    let window_hint = if controls.no_stream {
        "This capture method has no window stream. On, capture pauses unless Full-screen fallback is on."
    } else {
        "Asks the desktop to share the Overwatch window. Read the next time the tracker starts."
    };
    let fallback_hint = if controls.fallback_enabled {
        "Off pauses. On captures the full screen only on niri and other wlroots desktops. A KDE screen stream and GNOME Automatic stay paused."
    } else {
        "Turn on Overwatch window first. This stays off."
    };
    let mut window = checkbox(controls.window_on)
        .label("Overwatch window")
        .size(16)
        .text_size(SIZE_BODY)
        .style(crate::form_widgets::checkbox_style);
    if !demo && controls.window_enabled {
        window = window.on_toggle(|on| {
            Message::SettingsPage(crate::settings_update::Msg::Edit(
                crate::settings_model::ConfigEdit::CaptureWindow(on),
            ))
        });
    }
    let mut fallback = checkbox(controls.fallback_on)
        .label("Full-screen fallback")
        .size(16)
        .text_size(SIZE_BODY)
        .style(crate::form_widgets::checkbox_style);
    if !demo && controls.fallback_enabled {
        fallback = fallback.on_toggle(|on| {
            Message::SettingsPage(crate::settings_update::Msg::Edit(
                crate::settings_model::ConfigEdit::WindowFullscreenFallback(on),
            ))
        });
    }
    column![
        window,
        text(window_hint)
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
        fallback,
        text(fallback_hint)
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
    ]
    .spacing(6)
    .into()
}

/// The last capture's error, in red.
pub(crate) fn preview_error(app: &TrackerApp) -> Option<Element<'static, Message>> {
    app.preview_error.as_ref().map(|err| {
        text(err.clone())
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(theme::DANGER)
            .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_the_picture_says_it_is_the_whole_monitor_in_window_mode() {
        let caption = preview_caption(true);
        assert!(caption.contains("whole monitor"), "{caption}");
        assert!(caption.contains("not the Overwatch window"), "{caption}");
        assert!(!caption.contains("What the tracker sees"), "{caption}");
        assert_eq!(preview_caption(false), PREVIEW_CAPTION);
    }

    #[test]
    fn the_button_says_what_capture_is_doing() {
        assert_eq!(capture_button_label(false, false), LOOKING_FOR_BACKEND);
        assert_eq!(capture_button_label(false, true), LOOKING_FOR_BACKEND);
        assert_eq!(capture_button_label(true, true), "Capturing…");
        assert_eq!(capture_button_label(true, false), "Capture now");
    }

    #[test]
    fn backend_labels_name_each_backend() {
        assert_eq!(backend_label(None), LOOKING_FOR_BACKEND);
        assert_eq!(
            backend_label(Some(CaptureBackend::Kwin)),
            "KDE direct (KWin)"
        );
        assert_eq!(backend_label(Some(CaptureBackend::None)), "None available");
    }
}
