//! Whether the desktop shows tray icons at all.
//!
//! `tray-icon` makes an icon without an error on a desktop with no tray,
//! such as plain GNOME. Closing the window there must quit: nothing on
//! screen could bring the app back.

use gtk::gio;
use gtk::glib;
use gtk::glib::prelude::ToVariant as _;

/// The D-Bus name a desktop with a tray holds.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
/// The window waits for this answer, so it is short.
const TIMEOUT_MS: i32 = 500;

/// True when a closed window can come back from the tray. `has_tray` is
/// whether the icon was made.
pub(crate) fn shown(has_tray: bool) -> bool {
    #[cfg(test)]
    if let Some(host) = TEST_HOST.with(std::cell::Cell::get) {
        return shown_with(true, true, || host);
    }
    shown_with(has_tray, on_wayland(), || name_has_owner(WATCHER))
}

/// No answer from D-Bus counts as a tray. On X11 the icon can also sit in an
/// old XEmbed tray, which has no D-Bus name, so nothing is asked there.
fn shown_with(has_tray: bool, wayland: bool, host: impl FnOnce() -> Option<bool>) -> bool {
    has_tray && (!wayland || host() != Some(false))
}

#[cfg(test)]
thread_local! {
    /// A test's Wayland desktop with a tray icon made: `Some(host)` is what
    /// D-Bus answers about the tray.
    pub(crate) static TEST_HOST: std::cell::Cell<Option<Option<bool>>> =
        const { std::cell::Cell::new(None) };
}

/// The windows of this app are Wayland windows. The rule winit uses.
pub(crate) fn on_wayland() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|value| !value.is_empty()))
}

/// Ask the session bus. `None` when it gives no answer.
fn name_has_owner(name: &str) -> Option<bool> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(name,).to_variant()),
        glib::VariantTy::new("(b)").ok(),
        gio::DBusCallFlags::NONE,
        TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .ok()?
    .get::<(bool,)>()
    .map(|(owned,)| owned)
}

#[cfg(test)]
#[path = "tests_tray_host.rs"]
mod tests;
