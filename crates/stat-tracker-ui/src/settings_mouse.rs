//! Local mouse telemetry row for Capture and reading.

use iced::Element;
use stat_tracker::mouse::{MouseOpenIssue, probe_mouse_access};
use stat_tracker::storage;

use crate::app::{Message, TrackerApp};
use crate::form_widgets::hint;
use crate::settings_keys::edit_switch;
use crate::settings_model::ConfigEdit;
use crate::settings_rows::{setting_row, title_line};

pub(crate) const LABEL: &str = "Local mouse telemetry";
pub(crate) const HELP: &str = "Post-match mouse movement summaries. Local only.";
pub(crate) const LOCAL_ONLY: &str = "Local only. Post-match summaries stay on this machine and are never uploaded. No keyboard input is read, mouse samples are discarded after each match, and nothing is shown on the Companion overlay.";

pub(crate) fn row(app: &TrackerApp, demo: bool) -> Element<'_, Message> {
    let on = app.saved_config.mouse_telemetry;
    let mut help = vec![hint(HELP), hint(LOCAL_ONLY)];
    for line in &app.page_reads.mouse_lines {
        help.push(hint(line.as_str()));
    }
    setting_row(
        title_line(
            LABEL,
            on,
            crate::settings_bar::part_tag(app, |c| c.mouse_telemetry),
        ),
        help,
        edit_switch(on, demo, ConfigEdit::MouseTelemetry),
    )
}

/// What the row says about reading the mouse. Looks through `/dev/input`,
/// so [`crate::page_reads`] asks, never the drawing.
pub(crate) fn permission_lines(app: &TrackerApp) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(status) = storage::load_mouse_status(&app.data_dir)
        && status.state != "off"
        && let Some(message) = status.message
    {
        lines.push(message);
    }
    match probe_mouse_access(app.saved_config.mouse_device.as_deref()) {
        Ok(device) => lines.push(format!("evdev read access: Ready ({device})")),
        Err(MouseOpenIssue::PermissionDenied) => {
            lines.push("evdev read access: No read permission on /dev/input/event*".into());
            lines.push(
                "Add your user to the input group or install the udev rule, then restart the tracker."
                    .into(),
            );
        }
        Err(MouseOpenIssue::NoMouse) => {
            lines.push("evdev read access: no mouse found".into());
        }
        Err(MouseOpenIssue::Other(why)) => {
            lines.push(format!("evdev read access: {why}"));
        }
    }
    lines
}
