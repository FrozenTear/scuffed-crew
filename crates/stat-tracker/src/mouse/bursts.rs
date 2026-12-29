//! Pause-bounded burst segmentation, classification, and linked corrections.

use super::signal::{median_opt, percentile, smooth3, sparc, speed};
use super::tremor::lateral_tremor_ratio;
use super::types::DT;
use super::types::{FlickStats, TrackingStats};

const PAUSE_MS: f64 = 40.0;
const MIN_MS: f64 = 60.0;
const SPEED_FLOOR: f64 = 50.0;
const SPEED_FRAC: f64 = 0.02;
const MAX_GAP_S: f64 = 0.30;
const MAX_CORR_RATIO: f64 = 0.5;

/// Burst class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BurstClass {
    Tracking,
    Turn,
    Flick,
    Other,
}

/// Features of one pause-bounded burst.
#[derive(Debug, Clone, Copy)]
pub struct BurstFeatures {
    pub dur: f64,
    pub net: f64,
    pub straight: f64,
    pub peak: f64,
    pub corr_ratio: f64,
    pub sparc: f64,
}

/// Detect pause-bounded bursts on binned deltas.
pub fn bursts(bx: &[f64], by: &[f64]) -> Vec<(usize, usize)> {
    let v = speed(bx, by);
    let vs = smooth3(&v);
    let moving: Vec<f64> = vs.iter().copied().filter(|&s| s > SPEED_FLOOR).collect();
    let refer = if moving.is_empty() {
        SPEED_FLOOR
    } else {
        percentile(&moving, 95.0)
    };
    let thr = SPEED_FLOOR.max(SPEED_FRAC * refer);
    let act: Vec<bool> = vs.iter().map(|&s| s >= thr).collect();
    let pause_bins = (PAUSE_MS / 1000.0 / DT).round() as usize;
    let mut out = Vec::new();
    let n = vs.len();
    let mut i = 0;
    while i < n {
        if !act[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut last_act = i;
        let mut j = i;
        while j < n {
            if act[j] {
                last_act = j;
            } else if j - last_act >= pause_bins {
                break;
            }
            j += 1;
        }
        let end = last_act + 1;
        if (end - start) as f64 * DT * 1000.0 >= MIN_MS {
            out.push((start, end));
        }
        i = j.max(end);
    }
    out
}

/// Features of bins `[s, e)`.
pub fn burst_features(bx: &[f64], by: &[f64], s: usize, e: usize) -> BurstFeatures {
    let wx = &bx[s..e];
    let wy = &by[s..e];
    let vs = smooth3(&speed(wx, wy));
    let path: f64 = wx
        .iter()
        .zip(wy.iter())
        .map(|(&x, &y)| (x * x + y * y).sqrt())
        .sum();
    let net_x: f64 = wx.iter().sum();
    let net_y: f64 = wy.iter().sum();
    let net = (net_x * net_x + net_y * net_y).sqrt();
    let (ux, uy) = if net > 0.0 {
        (net_x / net, net_y / net)
    } else {
        (1.0, 0.0)
    };
    let (peak_bin, peak) = vs
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(i, &p)| (i, p))
        .unwrap_or((0, 0.0));
    let mut corr_dist = 0.0;
    for i in peak_bin..wx.len() {
        let proj = (wx[i] * ux + wy[i] * uy) / DT;
        if proj < 0.0 {
            corr_dist += -proj * DT;
        }
    }
    BurstFeatures {
        dur: (e - s) as f64 * DT,
        net,
        straight: if path > 0.0 { net / path } else { 0.0 },
        peak,
        corr_ratio: if path > 0.0 { corr_dist / path } else { 0.0 },
        sparc: sparc(&vs),
    }
}

/// Classify a burst: tracking, turn, flick, or other.
pub fn classify(f: &BurstFeatures) -> BurstClass {
    if f.dur >= 0.6 && f.straight < 0.5 {
        BurstClass::Tracking
    } else if f.net >= 2500.0 && f.dur <= 0.6 {
        BurstClass::Turn
    } else if f.peak >= 4000.0 && f.dur <= 0.5 && f.straight >= 0.6 {
        BurstClass::Flick
    } else {
        BurstClass::Other
    }
}

/// Link opposite-direction corrections within 300 ms of a flick or turn.
pub fn link_corrections(
    bx: &[f64],
    by: &[f64],
    bs: &[(usize, usize)],
) -> (Vec<BurstFeatures>, Vec<BurstClass>, Vec<Option<usize>>) {
    let feats: Vec<BurstFeatures> = bs
        .iter()
        .map(|&(s, e)| burst_features(bx, by, s, e))
        .collect();
    let cls: Vec<BurstClass> = feats.iter().map(classify).collect();
    let mut linked: Vec<Option<usize>> = vec![None; bs.len()];
    let mut used = vec![false; bs.len()];
    for i in 0..bs.len() {
        if !matches!(cls[i], BurstClass::Flick | BurstClass::Turn) {
            continue;
        }
        let (s, e) = bs[i];
        let net_x: f64 = bx[s..e].iter().sum();
        let net_y: f64 = by[s..e].iter().sum();
        let net = (net_x * net_x + net_y * net_y).sqrt();
        if net <= 0.0 {
            continue;
        }
        let (ux, uy) = (net_x / net, net_y / net);
        let j = i + 1;
        if j >= bs.len() || used[j] {
            continue;
        }
        let gap = (bs[j].0 as f64 - e as f64) * DT;
        if gap > MAX_GAP_S {
            continue;
        }
        let (sj, ej) = bs[j];
        let dx: f64 = bx[sj..ej].iter().sum();
        let dy: f64 = by[sj..ej].iter().sum();
        let dnet = (dx * dx + dy * dy).sqrt();
        if dx * ux + dy * uy < 0.0
            && dnet <= MAX_CORR_RATIO * feats[i].net
            && cls[j] != BurstClass::Tracking
        {
            linked[i] = Some(j);
            used[j] = true;
        }
    }
    (feats, cls, linked)
}

/// SPARC of the primary burst only.
pub fn primary_sparc(bx: &[f64], by: &[f64], s: usize, e: usize) -> f64 {
    sparc(&smooth3(&speed(&bx[s..e], &by[s..e])))
}

/// Settle time from primary peak to episode end, in milliseconds.
pub fn settle_ms(bx: &[f64], by: &[f64], s: usize, e: usize, episode_end: usize) -> f64 {
    let vs = smooth3(&speed(&bx[s..e], &by[s..e]));
    let k = vs
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(i, _)| i)
        .unwrap_or(0);
    (episode_end.saturating_sub(s + k)) as f64 * DT * 1000.0
}

/// Episode straightness and correction ratio over `[s, episode_end)`.
pub fn episode_shape(bx: &[f64], by: &[f64], s: usize, episode_end: usize) -> (f64, f64) {
    let f = burst_features(bx, by, s, episode_end);
    (f.straight, f.corr_ratio)
}

/// Summarize flicks/turns and tracking from binned deltas.
pub fn summarize_motion(bx: &[f64], by: &[f64]) -> (FlickStats, TrackingStats) {
    if bx.is_empty() {
        return (FlickStats::default(), TrackingStats::default());
    }
    let bs = bursts(bx, by);
    let (feats, cls, linked) = link_corrections(bx, by, &bs);
    let used: Vec<bool> = {
        let mut u = vec![false; bs.len()];
        for link in linked.iter().flatten() {
            u[*link] = true;
        }
        u
    };

    let mut sparc_v = Vec::new();
    let mut settle_v = Vec::new();
    let mut straight_v = Vec::new();
    let mut corr_v = Vec::new();
    let mut peak_v = Vec::new();
    let mut count = 0u32;
    let mut with_correction = 0u32;
    let mut linked_corrections = 0u32;

    let mut track_sparc = Vec::new();
    let mut track_tremor = Vec::new();
    let mut track_ms = 0u64;
    let mut track_n = 0u32;

    for i in 0..bs.len() {
        if used[i] {
            continue;
        }
        match cls[i] {
            BurstClass::Flick | BurstClass::Turn => {
                count += 1;
                let (s, e) = bs[i];
                let episode_end = linked[i].map(|j| bs[j].1).unwrap_or(e);
                let linked_n = u32::from(linked[i].is_some());
                linked_corrections += linked_n;
                let (straight, corr) = episode_shape(bx, by, s, episode_end);
                if linked_n > 0 || corr > 0.03 {
                    with_correction += 1;
                }
                sparc_v.push(primary_sparc(bx, by, s, e));
                settle_v.push(settle_ms(bx, by, s, e, episode_end));
                straight_v.push(straight);
                corr_v.push(corr);
                peak_v.push(feats[i].peak);
            }
            BurstClass::Tracking => {
                track_n += 1;
                let (s, e) = bs[i];
                track_ms += ((e - s) as f64 * DT * 1000.0).round() as u64;
                track_sparc.push(feats[i].sparc);
                track_tremor.push(lateral_tremor_ratio(&bx[s..e], &by[s..e]));
            }
            BurstClass::Other => {}
        }
    }

    (
        FlickStats {
            count,
            with_correction,
            linked_corrections,
            median_primary_sparc: median_opt(&sparc_v),
            median_settle_ms: median_opt(&settle_v),
            median_straightness: median_opt(&straight_v),
            median_corr_ratio: median_opt(&corr_v),
            median_peak_counts_per_s: median_opt(&peak_v),
        },
        TrackingStats {
            segments: track_n,
            total_ms: track_ms,
            median_sparc: median_opt(&track_sparc),
            lateral_tremor_ratio: median_opt(&track_tremor),
        },
    )
}
