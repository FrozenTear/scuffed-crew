//! The request a grab holds open while it waits for a frame.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::{PackedFrame, State, lock};

/// Asks the PipeWire thread to copy a buffer for as long as it lives. A grab
/// that is dropped mid-wait (a Tab interrupts a poll) takes its request with
/// it. A frame it did not take is old by the next grab, so that goes too.
pub(super) struct Request<'a>(&'a State);

impl<'a> Request<'a> {
    pub(super) fn open(state: &'a State) -> Self {
        state.want.store(true, Ordering::Release);
        Self(state)
    }
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        self.0.want.store(false, Ordering::Release);
        *lock(&self.0.latest) = None;
    }
}

/// Hand a copied frame to the waiting grab. Nothing is stored when that grab
/// ended during the copy. `ends` closes the request.
pub(super) fn store(state: &State, frame: Arc<PackedFrame>, ends: bool) {
    let mut slot = lock(&state.latest);
    if !state.want.load(Ordering::Acquire) {
        return;
    }
    *slot = Some(frame);
    if ends {
        state.want.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::{GrabOutcome, framebuf, test_stream};
    use super::*;

    fn frame(seq: u64) -> Arc<PackedFrame> {
        let clock = framebuf::FrameClock { seq, pts: 1 };
        let packed = framebuf::pack(framebuf::FMT_BGRX, 1, 1, 4, &[0, 0, 255, 0], clock);
        Arc::new(packed.expect("a red pixel"))
    }

    /// The Tab arm of the event loop drops a poll that is still waiting.
    #[tokio::test]
    async fn a_dropped_poll_leaves_no_request_and_no_frame_behind() {
        let handle = test_stream(true);
        handle.state.fresh_done.store(true, Ordering::Release);
        {
            let mut poll = std::pin::pin!(handle.grab(Duration::from_secs(5), None));
            tokio::select! {
                biased;
                _ = &mut poll => panic!("there is no frame yet"),
                () = std::future::ready(()) => {}
            }
            assert!(handle.state.want.load(Ordering::Acquire));
            // It landed, but the poll did not get to run again.
            store(&handle.state, frame(7), false);
        }
        assert!(!handle.state.want.load(Ordering::Acquire));
        // A copy that was running when the poll was dropped.
        store(&handle.state, frame(8), true);
        let next = handle.grab(Duration::ZERO, None).await;
        assert!(
            !matches!(next, Ok(GrabOutcome::Frame { is_new: true, .. })),
            "an old frame came back as new: {next:?}"
        );
    }

    #[tokio::test]
    async fn a_waiting_poll_still_gets_the_frame_it_asked_for() {
        let handle = test_stream(true);
        handle.state.fresh_done.store(true, Ordering::Release);
        let delivery = async {
            tokio::task::yield_now().await;
            store(&handle.state, frame(9), true);
            handle.state.notify.notify_waiters();
        };
        let (got, ()) = tokio::join!(handle.grab(Duration::from_secs(5), None), delivery);
        match got.expect("the frame") {
            GrabOutcome::Frame { frame, is_new } => {
                assert!(is_new);
                assert_eq!(frame.clock.seq, 9);
            }
            GrabOutcome::TabMiss { .. } => panic!("a poll cannot miss a Tab"),
        }
        assert!(!handle.state.want.load(Ordering::Acquire));
    }
}
