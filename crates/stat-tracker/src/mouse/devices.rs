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
        if !keep {
            return;
        }
        let Some(buf) = self.device_buf(path) else {
            return;
        };
        buf.push_delta(t, dx, dy, true);
    }

    pub fn note_syn_dropped(&mut self, path: &str) {
        if let Some(buf) = self.device_buf(path) {
            buf.note_syn_dropped();
        }
    }

    /// A device left. Only that path is marked lost.
    pub fn note_device_lost(&mut self, path: &str) {
        if let Some(buf) = self.devices.get_mut(path) {
            buf.note_device_lost();
        }
    }

    /// Every path that already holds data is marked lost.
    pub fn note_all_devices_lost(&mut self) {
        for buf in self.devices.values_mut() {
            buf.note_device_lost();
        }
    }

    fn device_buf(&mut self, path: &str) -> Option<&mut MatchBuffer> {
        if !self.devices.contains_key(path) {
            if self.devices.len() >= MAX_DEVICE_BUFFERS {
                return None;
            }
            self.devices.insert(
                path.to_string(),
                MatchBuffer::new(self.session_id.clone(), false),
            );
        }
        self.devices.get_mut(path)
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
            buf.set_match_quality(self.recovered, self.focus_unconfirmed_ms);
            buf.finish()
        } else {
            MatchMouseSummary {
                schema_version: MATCH_MOUSE_SUMMARY_SCHEMA,
                session_id: self.session_id.clone(),
                bin_ms: BIN_MS,
                captured_ms: 0,
                quality: MouseQuality {
                    partial: self.recovered,
                    focus_unconfirmed_ms: self.focus_unconfirmed_ms,
                    ..MouseQuality::default()
                },
                flick: FlickStats::default(),
                tracking: TrackingStats::default(),
            }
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
