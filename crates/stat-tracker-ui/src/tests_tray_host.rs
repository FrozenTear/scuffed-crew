use super::*;

#[test]
fn x11_keeps_the_icon_without_asking() {
    assert!(shown_with(true, false, || panic!("asked")));
    assert!(!shown_with(false, true, || panic!("asked")));
    assert!(!shown_with(true, true, || Some(false)));
}

/// Passes on a computer without a session bus too.
#[test]
fn the_bus_is_asked_who_owns_a_name() {
    assert_ne!(name_has_owner("org.freedesktop.DBus"), Some(false));
    assert_ne!(name_has_owner("example.scuffed.Nobody"), Some(true));
}
