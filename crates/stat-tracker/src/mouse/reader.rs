//! Reader-boundary event filter. EV_KEY is dropped here and never stored.

/// Linux event type codes used at the reader boundary.
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const SYN_REPORT: u16 = 0x00;
pub const SYN_DROPPED: u16 = 0x03;

/// What the reader kept from one kernel event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptEvent {
    RelX(i32),
    RelY(i32),
    SynReport,
    SynDropped,
    Dropped,
}

/// Drop every EV_KEY. Keep only relative X/Y and sync markers.
pub fn filter_event(event_type: u16, code: u16, value: i32) -> KeptEvent {
    match event_type {
        EV_KEY => KeptEvent::Dropped,
        EV_REL if code == REL_X => KeptEvent::RelX(value),
        EV_REL if code == REL_Y => KeptEvent::RelY(value),
        EV_SYN if code == SYN_DROPPED => KeptEvent::SynDropped,
        EV_SYN if code == SYN_REPORT => KeptEvent::SynReport,
        _ => KeptEvent::Dropped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ev_key_is_dropped_at_the_reader_boundary() {
        // BTN_LEFT press, KEY_A, KEY_TAB: none retained.
        assert_eq!(filter_event(EV_KEY, 0x110, 1), KeptEvent::Dropped);
        assert_eq!(filter_event(EV_KEY, 30, 1), KeptEvent::Dropped);
        assert_eq!(filter_event(EV_KEY, 15, 0), KeptEvent::Dropped);
        assert_eq!(filter_event(EV_REL, REL_X, 4), KeptEvent::RelX(4));
        assert_eq!(filter_event(EV_REL, REL_Y, -2), KeptEvent::RelY(-2));
        assert_eq!(filter_event(EV_SYN, SYN_DROPPED, 0), KeptEvent::SynDropped);
    }
}
