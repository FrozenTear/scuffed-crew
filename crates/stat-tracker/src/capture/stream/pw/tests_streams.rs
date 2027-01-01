//! Streams in the states the capture tests need.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::ffi::{PW_STREAM_STATE_PAUSED, PW_STREAM_STATE_UNCONNECTED};
use super::pause::ActiveClock;
use super::{Handle, lock, test_stream};

/// What `on_state` does when the share ends: unconnected, and a wake-up for
/// a waiting grab.
pub(in crate::capture::stream) fn end(handle: &Handle) {
    let state = &handle.state;
    state
        .pw_state
        .store(PW_STREAM_STATE_UNCONNECTED, Ordering::Release);
    state.streaming.store(false, Ordering::Release);
    state.alive.store(false, Ordering::Release);
    state.notify.notify_waiters();
}

/// A stream the desktop paused 10 s ago. It is still alive.
pub(in crate::capture::stream) fn paused_by_the_desktop() -> Handle {
    let handle = test_stream(true);
    handle
        .state
        .pw_state
        .store(PW_STREAM_STATE_PAUSED, Ordering::Release);
    handle.state.streaming.store(false, Ordering::Release);
    {
        let mut pause = lock(&handle.state.pause);
        let now = std::time::Instant::now();
        let ago = now.checked_sub(Duration::from_secs(10)).unwrap_or(now);
        pause.clock = ActiveClock::running(ago);
        pause.paused_at = Some(Duration::ZERO);
    }
    handle
}
