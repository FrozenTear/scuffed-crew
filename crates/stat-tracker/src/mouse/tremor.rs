//! Sideways 6 to 12 Hz lateral tremor ratio.

use super::types::DT;
use rustfft::{FftPlanner, num_complex::Complex};
use zeroize::Zeroize;

/// Moving-average low-pass, numpy `convolve(..., mode="same")`.
fn moving_average(sig: &[f64], win: usize) -> Vec<f64> {
    let n = sig.len();
    if win <= 1 || n == 0 {
        return sig.to_vec();
    }
    let mut out = vec![0.0; n];
    let half_left = (win - 1) / 2;
    for (i, slot) in out.iter_mut().enumerate() {
        let mut sum = 0.0;
        for k in 0..win {
            let src = i as isize + k as isize - half_left as isize;
            if src >= 0 && (src as usize) < n {
                sum += sig[src as usize];
            }
        }
        *slot = sum / win as f64;
    }
    out
}

/// Lateral velocity relative to a 100 ms moving-average heading.
pub fn lateral(wx: &[f64], wy: &[f64], dt: f64, dir_ms: f64) -> Vec<f64> {
    let n = wx.len();
    let vx: Vec<f64> = wx.iter().map(|x| x / dt).collect();
    let vy: Vec<f64> = wy.iter().map(|y| y / dt).collect();
    let w = ((dir_ms / 1000.0 / dt).round() as usize).max(1);
    let sx = moving_average(&vx, w);
    let sy = moving_average(&vy, w);
    let mut lat = vec![0.0; n];
    for i in 0..n {
        let mag = (sx[i] * sx[i] + sy[i] * sy[i]).sqrt();
        let (nx, ny) = if mag > 0.0 {
            let d = mag.max(1e-9);
            (-sy[i] / d, sx[i] / d)
        } else {
            (0.0, 1.0)
        };
        lat[i] = vx[i] * nx + vy[i] * ny;
    }
    lat
}

/// Band-pass a real signal with a full FFT, matching numpy rfft masking.
fn bandpass(sig: &[f64], dt: f64, lo: f64, hi: f64) -> Vec<f64> {
    let n = sig.len();
    if n == 0 {
        return Vec::new();
    }
    let mean = sig.iter().sum::<f64>() / n as f64;
    let mut buf: Vec<Complex<f64>> = sig
        .iter()
        .map(|&x| Complex {
            re: x - mean,
            im: 0.0,
        })
        .collect();
    let mut planner = FftPlanner::<f64>::new();
    let fwd = planner.plan_fft_forward(n);
    fwd.process(&mut buf);
    let fs = 1.0 / dt;
    for (k, c) in buf.iter_mut().enumerate() {
        let freq = if k <= n / 2 {
            k as f64 * fs / n as f64
        } else {
            (k as f64 - n as f64) * fs / n as f64
        };
        let f = freq.abs();
        if f < lo || f > hi {
            c.re = 0.0;
            c.im = 0.0;
        }
    }
    let inv = planner.plan_fft_inverse(n);
    inv.process(&mut buf);
    let scale = 1.0 / n as f64;
    let out: Vec<f64> = buf.iter().map(|c| c.re * scale).collect();
    for c in &mut buf {
        c.re.zeroize();
        c.im.zeroize();
    }
    out
}

fn rms(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt()
}

/// 6-12 Hz lateral RMS divided by RMS speed, 10% edge trim.
pub fn lateral_tremor_ratio(wx: &[f64], wy: &[f64]) -> f64 {
    lateral_tremor_ratio_dt(wx, wy, DT)
}

pub fn lateral_tremor_ratio_dt(wx: &[f64], wy: &[f64], dt: f64) -> f64 {
    let n = wx.len().min(wy.len());
    if n < 20 {
        return 0.0;
    }
    let lat = lateral(&wx[..n], &wy[..n], dt, 100.0);
    let mut latb = bandpass(&lat, dt, 6.0, 12.0);
    let k = n / 10;
    if n - k <= k {
        latb.zeroize();
        return 0.0;
    }
    let mut speed = Vec::with_capacity(n);
    for i in 0..n {
        speed.push((wx[i] * wx[i] + wy[i] * wy[i]).sqrt() / dt);
    }
    let num = rms(&latb[k..n - k]);
    let den = rms(&speed[k..n - k]);
    latb.zeroize();
    speed.zeroize();
    if den <= 1e-12 { 0.0 } else { num / den }
}
