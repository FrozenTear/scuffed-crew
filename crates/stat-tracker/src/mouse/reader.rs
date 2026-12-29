//! Reader-boundary event filter. EV_KEY is dropped here and never stored.

use std::os::fd::RawFd;
use zeroize::Zeroize;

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

/// One kept event plus its monotonic timestamp. Dropped events, including
/// every `EV_KEY`, never enter this copy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeptSample {
    pub event: KeptEvent,
    pub mono_secs: f64,
}

/// One kernel read. `kernel_events` is the raw count so a batch of only
/// dropped keys does not look like an empty queue.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptBatch {
    pub kernel_events: usize,
    pub kept: Vec<KeptSample>,
}

const EVENT_BATCH: usize = 32;

/// Read one non-blocking batch from a mouse fd, keep only filtered events,
/// then zero the raw buffer so dropped `EV_KEY` values do not linger.
///
/// Capture opens the device with `RawDevice::from_fd` and never calls
/// `fetch_events`, so evdev's `event_buf` stays empty. A direct fd read
/// therefore cannot skip events that evdev already buffered.
pub fn read_event_batch(fd: RawFd) -> std::io::Result<KeptBatch> {
    // SAFETY: `input_event` is a C struct of integers and a timeval. All
    // zeros is a valid bit pattern for that layout.
    let mut raw: [libc::input_event; EVENT_BATCH] = unsafe { std::mem::zeroed() };
    let nbytes = std::mem::size_of_val(&raw);
    // SAFETY: `raw` is a contiguous array of `input_event`, `nbytes` is its
    // size in bytes, and `fd` is the open read-only mouse device.
    let n = unsafe { libc::read(fd, raw.as_mut_ptr().cast(), nbytes) };
    if n < 0 {
        let err = std::io::Error::last_os_error();
        zero_input_events(&mut raw);
        return Err(err);
    }
    let kernel_events = (n as usize) / std::mem::size_of::<libc::input_event>();
    let mut kept = Vec::with_capacity(kernel_events);
    for ev in raw.iter().take(kernel_events) {
        let event = filter_event(ev.type_, ev.code, ev.value);
        if matches!(event, KeptEvent::Dropped) {
            continue;
        }
        kept.push(KeptSample {
            event,
            mono_secs: ev.time.tv_sec as f64 + ev.time.tv_usec as f64 / 1_000_000.0,
        });
    }
    zero_input_events(&mut raw);
    Ok(KeptBatch {
        kernel_events,
        kept,
    })
}

/// Clear every field of a raw event batch, including dropped key values.
pub fn zero_input_events(raw: &mut [libc::input_event]) {
    for ev in raw.iter_mut() {
        ev.time.tv_sec = 0;
        ev.time.tv_usec = 0;
        ev.type_ = 0;
        ev.code = 0;
        ev.value = 0;
    }
    raw.zeroize_bytes();
}

trait ZeroizeBytes {
    fn zeroize_bytes(&mut self);
}

impl ZeroizeBytes for [libc::input_event] {
    fn zeroize_bytes(&mut self) {
        // SAFETY: `input_event` is a plain C struct. The byte view covers
        // the whole slice, including any padding, and does not outlive it.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                self.as_mut_ptr().cast::<u8>(),
                std::mem::size_of_val(self),
            )
        };
        bytes.zeroize();
    }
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

    #[test]
    fn raw_event_batch_is_zero_after_clear() {
        // SAFETY: all-zero is a valid `input_event` bit pattern.
        let mut raw: [libc::input_event; 2] = unsafe { std::mem::zeroed() };
        raw[0].type_ = EV_KEY;
        raw[0].code = 30;
        raw[0].value = 1;
        raw[1].type_ = EV_REL;
        raw[1].code = REL_X;
        raw[1].value = 4;
        zero_input_events(&mut raw);
        for ev in &raw {
            assert_eq!(ev.type_, 0);
            assert_eq!(ev.code, 0);
            assert_eq!(ev.value, 0);
            assert_eq!(ev.time.tv_sec, 0);
            assert_eq!(ev.time.tv_usec, 0);
        }
    }

    #[test]
    fn filter_inside_the_read_keeps_no_ev_key_copy() {
        let kept = [
            filter_event(EV_KEY, 30, 1),
            filter_event(EV_REL, REL_X, 4),
            filter_event(EV_KEY, 0x110, 1),
        ]
        .into_iter()
        .filter(|k| !matches!(k, KeptEvent::Dropped))
        .collect::<Vec<_>>();
        assert_eq!(kept, vec![KeptEvent::RelX(4)]);
    }
}
