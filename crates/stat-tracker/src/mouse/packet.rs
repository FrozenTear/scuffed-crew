//! Per-device packet assembly and fail-closed report gating.

use super::reader::KeptEvent;

/// Accumulator for one mouse node. A `SYN_REPORT` on this node never flushes
/// another node's partial packet.
#[derive(Debug, Default)]
pub struct PacketState {
    dx: i32,
    dy: i32,
    skip_until_syn: bool,
}

/// Outcome of one filtered kernel event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PacketOut {
    None,
    SynDropped,
    Report { dx: i32, dy: i32 },
}

impl PacketState {
    pub fn push(&mut self, kept: KeptEvent) -> PacketOut {
        match kept {
            KeptEvent::SynDropped => {
                self.dx = 0;
                self.dy = 0;
                self.skip_until_syn = true;
                PacketOut::SynDropped
            }
            KeptEvent::RelX(_) | KeptEvent::RelY(_) if self.skip_until_syn => PacketOut::None,
            KeptEvent::RelX(v) => {
                self.dx = self.dx.saturating_add(v);
                PacketOut::None
            }
            KeptEvent::RelY(v) => {
                self.dy = self.dy.saturating_add(v);
                PacketOut::None
            }
            KeptEvent::SynReport => {
                let dropped = self.skip_until_syn;
                self.skip_until_syn = false;
                let dx = self.dx;
                let dy = self.dy;
                self.dx = 0;
                self.dy = 0;
                if dropped || (dx == 0 && dy == 0) {
                    PacketOut::None
                } else {
                    PacketOut::Report { dx, dy }
                }
            }
            KeptEvent::Dropped => PacketOut::None,
        }
    }
}

/// Keep a report only when focus is confirmed now and the event itself was
/// stamped at or after that confirmation. Leftover unfocused deltas cannot
/// leak in after a refocus.
pub fn keep_report(keep_now: bool, event_mono: f64, confirmed_since_mono: Option<f64>) -> bool {
    keep_now && confirmed_since_mono.is_some_and(|since| event_mono + 1e-6 >= since)
}

/// Pull batches until `WouldBlock`. `Interrupted` retries. Returns the number
/// of batches consumed.
#[cfg(test)]
pub fn drain_until_would_block<T, F, H>(mut fetch: F, mut handle: H) -> std::io::Result<usize>
where
    F: FnMut() -> std::io::Result<Vec<T>>,
    H: FnMut(T),
{
    let mut batches = 0usize;
    loop {
        match fetch() {
            Ok(batch) => {
                if batch.is_empty() {
                    return Ok(batches);
                }
                batches += 1;
                for item in batch {
                    handle(item);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return Ok(batches),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
}

/// Admit only reports that pass the fail-closed focus timestamp gate.
#[cfg(test)]
pub fn admit_reports(
    reports: &[(f64, i32, i32)],
    keep_now: bool,
    confirmed_since_mono: Option<f64>,
) -> Vec<(f64, i32, i32)> {
    reports
        .iter()
        .copied()
        .filter(|&(t, _, _)| keep_report(keep_now, t, confirmed_since_mono))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mouse::reader::{EV_KEY, EV_REL, KeptEvent, REL_X, filter_event};

    #[test]
    fn syn_dropped_discards_until_the_next_syn_report() {
        let mut p = PacketState::default();
        assert_eq!(p.push(KeptEvent::RelX(4)), PacketOut::None);
        assert_eq!(p.push(KeptEvent::SynDropped), PacketOut::SynDropped);
        assert_eq!(p.push(KeptEvent::RelX(9)), PacketOut::None);
        assert_eq!(p.push(KeptEvent::SynReport), PacketOut::None);
        assert_eq!(p.push(KeptEvent::RelX(2)), PacketOut::None);
        assert_eq!(
            p.push(KeptEvent::SynReport),
            PacketOut::Report { dx: 2, dy: 0 }
        );
    }

    #[test]
    fn leftover_unfocused_reports_do_not_pass_after_refocus() {
        assert!(!keep_report(true, 10.0, Some(10.5)));
        assert!(keep_report(true, 10.5, Some(10.5)));
        assert!(!keep_report(false, 11.0, Some(10.5)));
        assert!(!keep_report(true, 11.0, None));
    }

    #[test]
    fn multi_batch_drain_runs_until_would_block() {
        let mut fetches = 0usize;
        let mut seen = Vec::new();
        let batches = drain_until_would_block(
            || {
                fetches += 1;
                match fetches {
                    1 => Ok(vec![1; 32]),
                    2 => Ok(vec![2; 32]),
                    3 => Ok(vec![3; 7]),
                    4 => Err(std::io::Error::from(std::io::ErrorKind::Interrupted)),
                    _ => Err(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
                }
            },
            |v| seen.push(v),
        )
        .expect("drain");
        assert_eq!(batches, 3);
        assert_eq!(seen.len(), 71);
        assert_eq!(fetches, 5);
    }

    #[test]
    fn pre_focus_buffered_events_are_dropped_on_refocus() {
        let queued = [
            (1.00, 4, 0),
            (1.10, 5, 0),
            (1.90, 6, 0),
            (2.00, 1, 0),
            (2.10, 2, 0),
        ];
        let kept = admit_reports(&queued, true, Some(2.00));
        assert_eq!(kept, vec![(2.00, 1, 0), (2.10, 2, 0)]);
        assert!(admit_reports(&queued, false, Some(2.00)).is_empty());
    }

    #[test]
    fn ev_key_never_enters_a_packet() {
        let mut p = PacketState::default();
        assert_eq!(p.push(filter_event(EV_KEY, 0x110, 1)), PacketOut::None);
        assert_eq!(p.push(filter_event(EV_REL, REL_X, 3)), PacketOut::None);
        assert_eq!(
            p.push(KeptEvent::SynReport),
            PacketOut::Report { dx: 3, dy: 0 }
        );
    }
}
