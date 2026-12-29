//! RAM-only match accumulator. Bins and scratch are zeroized on end.

use super::bursts::summarize_motion;
use super::types::{
    BIN_MS, DT, FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MAX_BINS, MatchMouseSummary, MouseQuality,
    TrackingStats,
};
use zeroize::Zeroize;

#[cfg(test)]
pub(super) static DROP_ZEROED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
pub(super) static DROP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// One live match buffer.
#[derive(Debug)]
pub struct MatchBuffer {
    pub session_id: String,
    bx: Vec<f64>,
    by: Vec<f64>,
    quality: MouseQuality,
    captured_bins: usize,
    unconfirmed_ns: u64,
    last_tick_ns: Option<u64>,
}

impl MatchBuffer {
    pub fn new(session_id: String, recovered: bool) -> Self {
        Self {
            session_id,
            bx: Vec::with_capacity(MAX_BINS),
            by: Vec::with_capacity(MAX_BINS),
            quality: MouseQuality {
                partial: recovered,
                ..MouseQuality::default()
            },
            captured_bins: 0,
            unconfirmed_ns: 0,
            last_tick_ns: None,
        }
    }

    pub fn note_syn_dropped(&mut self) {
        self.quality.syn_dropped = self.quality.syn_dropped.saturating_add(1);
    }

    pub fn note_device_lost(&mut self) {
        self.quality.device_lost = true;
        self.quality.partial = true;
    }

    /// Advance match time. `keep` is the fail-closed focus verdict.
    pub fn tick(&mut self, now_ns: u64, keep: bool) {
        if let Some(prev) = self.last_tick_ns {
            let dt = now_ns.saturating_sub(prev);
            if !keep {
                self.unconfirmed_ns = self.unconfirmed_ns.saturating_add(dt);
            }
        }
        self.last_tick_ns = Some(now_ns);
        self.quality.focus_unconfirmed_ms = self.unconfirmed_ns / 1_000_000;
    }

    /// Add a relative delta at match-relative time `t` seconds.
    pub fn push_delta(&mut self, t: f64, dx: i32, dy: i32, keep: bool) {
        if !keep {
            return;
        }
        if t < 0.0 {
            return;
        }
        let k = (t / DT + 1e-9).floor() as usize;
        if k >= MAX_BINS {
            self.quality.partial = true;
            self.quality.buffer_overflow = true;
            return;
        }
        self.ensure_len(k + 1);
        if self.quality.buffer_overflow {
            return;
        }
        self.bx[k] += f64::from(dx);
        self.by[k] += f64::from(dy);
        self.captured_bins = self.captured_bins.max(k + 1);
    }

    fn ensure_len(&mut self, n: usize) {
        if n > MAX_BINS {
            self.quality.partial = true;
            self.quality.buffer_overflow = true;
            return;
        }
        if self.bx.len() < n {
            self.bx.resize(n, 0.0);
            self.by.resize(n, 0.0);
        }
    }

    /// True when every kept bin is zero.
    #[cfg(test)]
    pub fn bins_are_zero(&self) -> bool {
        self.bx.iter().all(|&v| v == 0.0) && self.by.iter().all(|&v| v == 0.0)
    }

    #[cfg(test)]
    pub fn bin_count(&self) -> usize {
        self.bx.len()
    }

    /// Build the summary, then zero the bins.
    pub fn finish(mut self) -> MatchMouseSummary {
        let captured_ms = (self.captured_bins as u64) * u64::from(BIN_MS);
        let (flick, tracking) = if self.bx.is_empty() {
            (FlickStats::default(), TrackingStats::default())
        } else {
            summarize_motion(&self.bx, &self.by)
        };
        let summary = MatchMouseSummary {
            schema_version: MATCH_MOUSE_SUMMARY_SCHEMA,
            session_id: self.session_id.clone(),
            bin_ms: BIN_MS,
            captured_ms,
            quality: self.quality,
            flick,
            tracking,
        };
        self.zero_buffers();
        summary
    }

    /// Drop the match and zero the bins.
    pub fn discard(mut self) {
        self.zero_buffers();
    }

    pub fn zero_buffers(&mut self) {
        self.bx.zeroize();
        self.by.zeroize();
        self.bx.clear();
        self.by.clear();
        self.captured_bins = 0;
    }
}

impl Drop for MatchBuffer {
    fn drop(&mut self) {
        #[cfg(test)]
        let probe = (
            self.bx.as_ptr(),
            self.bx.capacity(),
            self.by.as_ptr(),
            self.by.capacity(),
        );
        self.zero_buffers();
        #[cfg(test)]
        {
            let (xp, xc, yp, yc) = probe;
            let zeroed = capacity_is_zero(xp, xc) && capacity_is_zero(yp, yc);
            DROP_ZEROED.store(zeroed, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
fn capacity_is_zero(ptr: *const f64, cap: usize) -> bool {
    if cap == 0 {
        return true;
    }
    (0..cap).all(|i| unsafe { *ptr.add(i) } == 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn drop_impl_zeroizes_backing_bins() {
        let _guard = DROP_LOCK.lock().expect("drop lock");
        DROP_ZEROED.store(false, Ordering::SeqCst);
        let mut buf = MatchBuffer::new("drop".into(), false);
        buf.push_delta(0.01, 7, -3, true);
        assert!(!buf.bins_are_zero());
        drop(buf);
        assert!(
            DROP_ZEROED.load(Ordering::SeqCst),
            "Drop must zero the backing bins, not only skip a panic"
        );
    }
}
