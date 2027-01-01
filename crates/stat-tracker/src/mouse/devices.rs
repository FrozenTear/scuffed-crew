//! Per-device match buffers. A match summary uses only the mouse that
//! moved most.

use super::session::MatchBuffer;
use super::types::{
    BIN_MS, FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MatchMouseSummary, MouseQuality, TrackingStats,
};
use std::collections::BTreeMap;

/// Most devices that may hold bins in one match. MAX_BINS is about 7 MB
/// per device.
pub const MAX_DEVICE_BUFFERS: usize = 8;

/// One live match, with kept deltas stored per device path.
#[derive(Debug)]
pub struct MatchCapture {
    session_id: String,
    recovered: bool,
    unconfirmed_ns: u64,
    last_tick_ns: Option<u64>,
    focus_unconfirmed_ms: u64,
    devices: BTreeMap<String, MatchBuffer>,
    pending_syn: BTreeMap<String, u32>,
    match_device_lost: bool,
}

impl MatchCapture {
    pub fn new(session_id: String, recovered: bool) -> Self {
        Self {
            session_id,
            recovered,
            unconfirmed_ns: 0,
            last_tick_ns: None,
            focus_unconfirmed_ms: 0,
            devices: BTreeMap::new(),
            pending_syn: BTreeMap::new(),
            match_device_lost: false,
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Advance match time. Focus is match-wide.
    pub fn tick(&mut self, now_ns: u64, keep: bool) {
        if let Some(prev) = self.last_tick_ns {
            let dt = now_ns.saturating_sub(prev);
            if !keep {
                self.unconfirmed_ns = self.unconfirmed_ns.saturating_add(dt);
            }
        }
        self.last_tick_ns = Some(now_ns);
        self.focus_unconfirmed_ms = self.unconfirmed_ns / 1_000_000;
    }

    /// Add a kept or dropped delta for one device path.
    pub fn push_delta(&mut self, path: &str, t: f64, dx: i32, dy: i32, keep: bool) {
        if !keep || t < 0.0 {
            return;
        }
        let unfocused_ms = self.focus_unconfirmed_ms;
        let buf = if dx == 0 && dy == 0 {
            self.devices.get_mut(path)
        } else {
            self.device_buf(path)
        };
        let Some(buf) = buf else {
            return;
        };
        buf.push_delta(t, dx, dy, true);
        buf.note_unfocused(unfocused_ms);
    }

    pub fn note_syn_dropped(&mut self, path: &str) {
        if let Some(buf) = self.devices.get_mut(path) {
            buf.note_syn_dropped();
            return;
        }
        let count = self.pending_syn.entry(path.to_string()).or_insert(0);
        *count = count.saturating_add(1);
    }

    /// A device left. Only that path is marked lost.
    pub fn note_device_lost(&mut self, path: &str) {
        if let Some(buf) = self.devices.get_mut(path) {
            buf.note_device_lost();
        }
    }

    /// No mice are open. Remember a match-wide loss even if nothing moved.
    pub fn note_all_devices_lost(&mut self) {
        self.match_device_lost = true;
        for buf in self.devices.values_mut() {
            buf.note_device_lost();
        }
    }

    fn device_buf(&mut self, path: &str) -> Option<&mut MatchBuffer> {
        if !self.devices.contains_key(path) {
            if self.devices.len() >= MAX_DEVICE_BUFFERS {
                return None;
            }
            let mut buf = MatchBuffer::new(self.session_id.clone(), false);
            if let Some(dropped) = self.pending_syn.remove(path) {
                for _ in 0..dropped {
                    buf.note_syn_dropped();
                }
            }
            self.devices.insert(path.to_string(), buf);
        }
        self.devices.get_mut(path)
    }

    fn pending_syn_total(&self) -> u32 {
        self.pending_syn
            .values()
            .copied()
            .fold(0, u32::saturating_add)
    }

    /// Path of the device with the most kept movement, if any moved.
    pub fn chosen_path(&self) -> Option<&str> {
        let mut best: Option<(&str, u64)> = None;
        for (path, buf) in &self.devices {
            let movement = buf.movement();
            if movement == 0 {
                continue;
            }
            match best {
                None => best = Some((path.as_str(), movement)),
                Some((_, best_move)) if movement > best_move => {
                    best = Some((path.as_str(), movement));
                }
                Some((best_path, best_move))
                    if movement == best_move && path.as_str() < best_path =>
                {
                    best = Some((path.as_str(), movement));
                }
                _ => {}
            }
        }
        best.map(|(path, _)| path)
    }

    /// Build the summary from the busiest device. Leaves the live buffers
    /// in place so capture can keep accumulating.
    pub fn snapshot(&self) -> MatchMouseSummary {
        let chosen = self.chosen_path().map(str::to_string);
        if let Some(path) = chosen {
            let buf = self
                .devices
                .get(&path)
                .expect("chosen path is a live device buffer");
            let mut summary = buf.summarize();
            summary.quality.focus_unconfirmed_ms = self.focus_unconfirmed_ms;
            if self.recovered {
                summary.quality.partial = true;
            }
            if self.match_device_lost {
                summary.quality.device_lost = true;
                summary.quality.partial = true;
            }
            summary
        } else {
            let syn_dropped = self.pending_syn_total().saturating_add(
                self.devices
                    .values()
                    .map(|buf| buf.syn_dropped())
                    .fold(0, u32::saturating_add),
            );
            let device_lost =
                self.match_device_lost || self.devices.values().any(MatchBuffer::device_lost);
            MatchMouseSummary {
                schema_version: MATCH_MOUSE_SUMMARY_SCHEMA,
                session_id: self.session_id.clone(),
                bin_ms: BIN_MS,
                captured_ms: 0,
                quality: MouseQuality {
                    syn_dropped,
                    partial: self.recovered || device_lost,
                    focus_unconfirmed_ms: self.focus_unconfirmed_ms,
                    device_lost,
                    ..MouseQuality::default()
                },
                flick: FlickStats::default(),
                tracking: TrackingStats::default(),
            }
        }
    }

    /// Build the summary from the busiest device, then zero every buffer.
    pub fn finish(mut self) -> MatchMouseSummary {
        let chosen = self.chosen_path().map(str::to_string);
        if let Some(path) = chosen.as_deref() {
            tracing::info!(
                target: "scuffed_stat_tracker",
                device = path,
                "mouse telemetry: match used this device"
            );
        }
        let summary = if let Some(path) = chosen {
            let mut buf = self
                .devices
                .remove(&path)
                .unwrap_or_else(|| MatchBuffer::new(self.session_id.clone(), false));
            if self.match_device_lost {
                buf.note_device_lost();
            }
            let mut summary = buf.finish();
            summary.quality.focus_unconfirmed_ms = self.focus_unconfirmed_ms;
            if self.recovered {
                summary.quality.partial = true;
            }
            summary
        } else {
            self.snapshot()
        };
        self.zero_all();
        summary
    }

    /// Drop the match and zero every device buffer.
    pub fn discard(mut self) {
        self.zero_all();
    }

    fn zero_all(&mut self) {
        for buf in self.devices.values_mut() {
            buf.zero_buffers();
        }
        self.devices.clear();
        self.pending_syn.clear();
    }

    #[cfg(test)]
    pub fn clear_for_test(&mut self) {
        self.zero_all();
    }

    #[cfg(test)]
    pub fn buffers_are_zero(&self) -> bool {
        self.devices.values().all(MatchBuffer::bins_are_zero)
    }

    #[cfg(test)]
    pub fn device_count(&self) -> usize {
        self.devices.len()
    }
}

impl Drop for MatchCapture {
    fn drop(&mut self) {
        self.zero_all();
    }
}
