//! RAM-only match accumulator. Bins and scratch are zeroized on end.

use super::bursts::summarize_motion;
use super::types::{
    BIN_MS, DT, FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MAX_BINS, MatchMouseSummary, MouseQuality,
    TrackingStats,
};
use zeroize::Zeroize;

#[cfg(test)]
thread_local! {
    pub(super) static DROP_ZEROED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One live match buffer.
#[derive(Debug)]
pub struct MatchBuffer {
    pub session_id: String,
    bx: Vec<f64>,
    by: Vec<f64>,
    quality: MouseQuality,
    captured_bins: usize,
    /// Time out of focus before the last kept delta.
    unfocused_ms: u64,
    movement: u64,
}

impl MatchBuffer {
    pub fn new(session_id: String, recovered: bool) -> Self {
        Self {
            session_id,
            bx: Vec::new(),
            by: Vec::new(),
            quality: MouseQuality {
                partial: recovered,
                ..MouseQuality::default()
            },
            captured_bins: 0,
            unfocused_ms: 0,
            movement: 0,
        }
    }

    /// Sum of `|dx| + |dy|` over kept deltas.
    pub fn movement(&self) -> u64 {
        self.movement
    }

    pub fn syn_dropped(&self) -> u32 {
        self.quality.syn_dropped
    }

    pub fn device_lost(&self) -> bool {
        self.quality.device_lost
    }

    pub fn note_syn_dropped(&mut self) {
        self.quality.syn_dropped = self.quality.syn_dropped.saturating_add(1);
    }

    pub fn note_device_lost(&mut self) {
        self.quality.device_lost = true;
        self.quality.partial = true;
    }

    /// Match time spent out of focus up to the delta just pushed. A full
    /// buffer stops counting, like its bins.
    pub fn note_unfocused(&mut self, ms: u64) {
        if !self.quality.buffer_overflow {
            self.unfocused_ms = ms;
        }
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
            self.quality.buffer_overflow = true;
            return;
        }
        self.reserve_bins();
        self.ensure_len(k + 1);
        if self.quality.buffer_overflow {
            return;
        }
        self.bx[k] += f64::from(dx);
        self.by[k] += f64::from(dy);
        self.captured_bins = self.captured_bins.max(k + 1);
        self.movement = self
            .movement
            .saturating_add(u64::from(dx.unsigned_abs()) + u64::from(dy.unsigned_abs()));
    }

    /// Reserve the full bin capacity once, so later growth never reallocates
    /// and leaves a copy of raw samples in freed memory.
    fn reserve_bins(&mut self) {
        if self.bx.capacity() < MAX_BINS {
            self.bx.reserve_exact(MAX_BINS - self.bx.len());
        }
        if self.by.capacity() < MAX_BINS {
            self.by.reserve_exact(MAX_BINS - self.by.len());
        }
    }

    fn ensure_len(&mut self, n: usize) {
        if n > MAX_BINS {
            self.quality.buffer_overflow = true;
            return;
        }
        if self.bx.len() < n {
            self.bx.resize(n, 0.0);
            self.by.resize(n, 0.0);
        }
    }

    #[cfg(test)]
    pub fn bin_capacity(&self) -> usize {
        self.bx.capacity().min(self.by.capacity())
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

    /// Build the summary from the live bins. Does not zero or consume them.
    pub fn summarize(&self) -> MatchMouseSummary {
        let captured_ms =
            ((self.captured_bins as u64) * u64::from(BIN_MS)).saturating_sub(self.unfocused_ms);
        let (flick, tracking) = if self.bx.is_empty() {
            (FlickStats::default(), TrackingStats::default())
        } else {
            summarize_motion(&self.bx, &self.by)
        };
        MatchMouseSummary {
            schema_version: MATCH_MOUSE_SUMMARY_SCHEMA,
            session_id: self.session_id.clone(),
            bin_ms: BIN_MS,
            captured_ms,
            quality: self.quality,
            flick,
            tracking,
        }
    }

    /// Build the summary, then zero the bins.
    pub fn finish(mut self) -> MatchMouseSummary {
        let summary = self.summarize();
        self.zero_buffers();
        summary
    }

    /// Drop the match and zero the bins.
    #[cfg(test)]
    pub fn discard(mut self) {
        self.zero_buffers();
    }

    pub fn zero_buffers(&mut self) {
        self.bx.zeroize();
        self.by.zeroize();
        self.bx.clear();
        self.by.clear();
        self.captured_bins = 0;
        self.unfocused_ms = 0;
        self.movement = 0;
    }
}

impl Drop for MatchBuffer {
    fn drop(&mut self) {
        #[cfg(test)]
        let probe = (
            self.bx.as_ptr(),
            self.bx.len(),
            self.by.as_ptr(),
            self.by.len(),
        );
        self.zero_buffers();
        #[cfg(test)]
        {
            let (xp, xl, yp, yl) = probe;
            // Only initialized elements are read. Spare capacity is reserved
            // and never written, so it is not part of the check.
            let zeroed = initialized_are_zero(xp, xl) && initialized_are_zero(yp, yl);
            DROP_ZEROED.with(|flag| flag.set(zeroed));
        }
    }
}

#[cfg(test)]
fn initialized_are_zero(ptr: *const f64, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    // SAFETY: `len` is the Vec length saved before Drop zeroized and
    // cleared the buffer. clear keeps the allocation, and those slots
    // were initialized, so reading them is defined.
    (0..len).all(|i| unsafe { *ptr.add(i) } == 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_impl_zeroizes_backing_bins() {
        DROP_ZEROED.with(|flag| flag.set(false));
        let mut buf = MatchBuffer::new("drop".into(), false);
        buf.push_delta(0.01, 7, -3, true);
        assert!(!buf.bins_are_zero());
        drop(buf);
        assert!(
            DROP_ZEROED.with(|flag| flag.get()),
            "Drop must zero the backing bins, not only skip a panic"
        );
    }
}
