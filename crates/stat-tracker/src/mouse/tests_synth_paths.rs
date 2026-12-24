//! Synthetic mouse traces matching the Python research scripts.

#![cfg(test)]

use super::signal::resample;
use super::types::DT;

/// Minimum-jerk interpolant on `[0, 1]`.
pub fn mj(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    10.0 * u.powi(3) - 15.0 * u.powi(4) + 6.0 * u.powi(5)
}

fn linspace(start: f64, end: f64, n: usize) -> Vec<f64> {
    if n <= 1 {
        return vec![start];
    }
    (0..n)
        .map(|i| start + (end - start) * (i as f64) / ((n - 1) as f64))
        .collect()
}

fn interp(tq: f64, t: &[f64], y: &[f64]) -> f64 {
    if tq <= t[0] {
        return y[0];
    }
    if tq >= t[t.len() - 1] {
        return y[y.len() - 1];
    }
    let mut lo = 0;
    let mut hi = t.len() - 1;
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if t[mid] <= tq {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let span = t[hi] - t[lo];
    if span <= 0.0 {
        y[lo]
    } else {
        let w = (tq - t[lo]) / span;
        y[lo] * (1.0 - w) + y[hi] * w
    }
}

/// numpy `round`: half to even.
fn round_ties_even(v: f64) -> i32 {
    v.round_ties_even() as i32
}

/// Sample a continuous path at `poll_hz` and emit integer deltas with residual carry.
pub fn simulate_device(
    t: &[f64],
    x: &[f64],
    y: &[f64],
    poll_hz: f64,
    t_end: f64,
    jitter_s: f64,
    seed: u64,
) -> Vec<(f64, i32, i32)> {
    let period = 1.0 / poll_hz;
    let mut ticks = Vec::new();
    let mut tk = 0.0;
    while tk < t_end {
        ticks.push(tk);
        tk += period;
    }
    if jitter_s > 0.0 {
        let mut rng = seed | 1;
        for tick in &mut ticks {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let u = ((rng >> 33) as f64) / ((1u64 << 31) as f64);
            *tick += (u * 2.0 - 1.0) * jitter_s;
        }
        for i in 1..ticks.len() {
            if ticks[i] < ticks[i - 1] {
                ticks[i] = ticks[i - 1];
            }
        }
        ticks[0] = ticks[0].max(0.0);
    }
    let mut ev = Vec::new();
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut rx = 0.0;
    let mut ry = 0.0;
    for tick in ticks {
        let px = interp(tick, t, x);
        let py = interp(tick, t, y);
        let vx = px - cx + rx;
        let vy = py - cy + ry;
        let ix = round_ties_even(vx);
        let iy = round_ties_even(vy);
        rx = vx - f64::from(ix);
        ry = vy - f64::from(iy);
        cx += f64::from(ix);
        cy += f64::from(iy);
        if ix != 0 || iy != 0 {
            ev.push((tick, ix, iy));
        }
    }
    ev
}

pub struct PathTrace {
    pub t: Vec<f64>,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub t_end: f64,
    pub window: (f64, f64),
}

pub fn path_flick(scale: f64) -> PathTrace {
    let d = 1200.0 * scale;
    let dur = 0.18;
    let pre = 0.3;
    let post = 0.4;
    let t_end = pre + dur + post;
    let n = (t_end * 8000.0) as usize + 1;
    let t = linspace(0.0, t_end, n);
    let x: Vec<f64> = t.iter().map(|&ti| d * mj((ti - pre) / dur)).collect();
    let y = vec![0.0; t.len()];
    PathTrace {
        t,
        x,
        y,
        t_end,
        window: (pre, pre + dur),
    }
}

pub fn path_overshoot(gap: f64) -> PathTrace {
    let d = 1200.0;
    let dur = 0.18;
    let over = 0.2;
    let tc = 0.15;
    let pre = 0.3;
    let post = 0.4;
    let t_end = pre + dur + gap + tc + post;
    let n = (t_end * 8000.0) as usize + 1;
    let t = linspace(0.0, t_end, n);
    let tc0 = pre + dur + gap;
    let x: Vec<f64> = t
        .iter()
        .map(|&ti| d * (1.0 + over) * mj((ti - pre) / dur) - d * over * mj((ti - tc0) / tc))
        .collect();
    let y = vec![0.0; t.len()];
    PathTrace {
        t,
        x,
        y,
        t_end,
        window: (pre, tc0 + tc),
    }
}

pub fn path_track(tremor_amp: f64, scale: f64) -> PathTrace {
    let dur = 2.0;
    let pre = 0.3;
    let post = 0.3;
    let a = 300.0 * scale;
    let f = 0.5;
    let f_tr = 9.0;
    let t_end = pre + dur + post;
    let n = (t_end * 8000.0) as usize + 1;
    let t = linspace(0.0, t_end, n);
    let mut x = Vec::with_capacity(n);
    let mut y = Vec::with_capacity(n);
    for &ti in &t {
        let u = (ti - pre).clamp(0.0, dur);
        x.push(a * (2.0 * std::f64::consts::PI * f * u).sin());
        let env = (u / 0.1).clamp(0.0, 1.0) * ((dur - u) / 0.1).clamp(0.0, 1.0);
        let active = ti >= pre && ti <= pre + dur;
        let tremor = if active {
            tremor_amp * env * (2.0 * std::f64::consts::PI * f_tr * u).sin()
        } else {
            0.0
        };
        y.push(0.3 * a * (2.0 * std::f64::consts::PI * 2.0 * f * u).sin() + tremor);
    }
    PathTrace {
        t,
        x,
        y,
        t_end,
        window: (pre, pre + dur),
    }
}

pub fn bins_of(path: &PathTrace, poll_hz: f64, jitter_s: f64, seed: u64) -> (Vec<f64>, Vec<f64>) {
    let ev = simulate_device(
        &path.t, &path.x, &path.y, poll_hz, path.t_end, jitter_s, seed,
    );
    resample(&ev, path.t_end)
}

pub fn window_slice<'a>(
    bx: &'a [f64],
    by: &'a [f64],
    window: (f64, f64),
) -> (&'a [f64], &'a [f64]) {
    let a = (window.0 / DT).round() as usize;
    let b = ((window.1 / DT).round() as usize).min(bx.len());
    (&bx[a..b], &by[a..b])
}
