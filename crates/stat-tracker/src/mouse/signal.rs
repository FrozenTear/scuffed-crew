//! 4 ms resampling, speed smoothing, and SPARC.

use super::types::{DT, FS};
use rustfft::{FftPlanner, num_complex::Complex};
use zeroize::Zeroize;

/// Fold timed deltas into 4 ms bins covering `[0, t_end)`.
#[cfg(test)]
pub fn resample(events: &[(f64, i32, i32)], t_end: f64) -> (Vec<f64>, Vec<f64>) {
    let n = ((t_end / DT).ceil() as usize).max(1);
    let mut bx = vec![0.0; n];
    let mut by = vec![0.0; n];
    for &(tk, dx, dy) in events {
        if tk < 0.0 {
            continue;
        }
        let k = ((tk / DT + 1e-9).floor() as usize).min(n - 1);
        bx[k] += f64::from(dx);
        by[k] += f64::from(dy);
    }
    (bx, by)
}

/// Speed in counts per second from bin deltas.
pub fn speed(bx: &[f64], by: &[f64]) -> Vec<f64> {
    bx.iter()
        .zip(by.iter())
        .map(|(&x, &y)| (x * x + y * y).sqrt() / DT)
        .collect()
}

/// `[0.25, 0.5, 0.25]` smoothing, numpy `convolve(..., mode="same")`.
pub fn smooth3(v: &[f64]) -> Vec<f64> {
    let n = v.len();
    if n == 0 {
        return Vec::new();
    }
    let mut out = vec![0.0; n];
    for i in 0..n {
        let left = if i == 0 { 0.0 } else { v[i - 1] };
        let right = if i + 1 == n { 0.0 } else { v[i + 1] };
        out[i] = 0.25 * left + 0.5 * v[i] + 0.25 * right;
    }
    out
}

/// SPARC of a speed profile. `padlevel=4`, `fc=10 Hz`, `amp_th=0.05`.
pub fn sparc(v: &[f64]) -> f64 {
    sparc_with(v, FS, 4, 10.0, 0.05)
}

pub fn sparc_with(v: &[f64], fs: f64, padlevel: u32, fc: f64, amp_th: f64) -> f64 {
    if v.len() < 2 {
        return 0.0;
    }
    let len = v.len();
    let log2 = (len as f64).log2().ceil() as u32;
    let nfft = 1usize << (log2 + padlevel);
    let mut buf: Vec<Complex<f64>> = vec![Complex { re: 0.0, im: 0.0 }; nfft];
    for (i, &x) in v.iter().enumerate() {
        buf[i].re = x;
    }
    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(nfft);
    fft.process(&mut buf);

    let mut mag: Vec<f64> = buf
        .iter()
        .map(|c| (c.re * c.re + c.im * c.im).sqrt())
        .collect();
    let max = mag.iter().copied().fold(0.0_f64, f64::max);
    if max > 0.0 {
        for m in &mut mag {
            *m /= max;
        }
    }

    let df = fs / nfft as f64;
    let mut f_sel = Vec::new();
    let mut m_sel = Vec::new();
    for (k, &m) in mag.iter().enumerate() {
        let f = k as f64 * df;
        if f > fc {
            break;
        }
        f_sel.push(f);
        m_sel.push(m);
    }
    if f_sel.len() < 2 {
        zero_complex(&mut buf);
        mag.zeroize();
        return 0.0;
    }
    let first = m_sel.iter().position(|&m| m >= amp_th);
    let last = m_sel.iter().rposition(|&m| m >= amp_th);
    let (Some(i0), Some(i1)) = (first, last) else {
        zero_complex(&mut buf);
        mag.zeroize();
        return 0.0;
    };
    if i1 <= i0 {
        zero_complex(&mut buf);
        mag.zeroize();
        return 0.0;
    }
    let f_span = f_sel[i1] - f_sel[i0];
    if f_span <= 0.0 {
        zero_complex(&mut buf);
        mag.zeroize();
        return 0.0;
    }
    let mut arc = 0.0;
    for i in i0..i1 {
        let df_n = (f_sel[i + 1] - f_sel[i]) / f_span;
        let dm = m_sel[i + 1] - m_sel[i];
        arc += (df_n * df_n + dm * dm).sqrt();
    }
    zero_complex(&mut buf);
    mag.zeroize();
    -arc
}

fn zero_complex(buf: &mut [Complex<f64>]) {
    for c in buf {
        c.re.zeroize();
        c.im.zeroize();
    }
}

/// Linear percentile matching numpy's default (`linear`).
pub fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut s = values.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if s.len() == 1 {
        return s[0];
    }
    let idx = (p / 100.0) * (s.len() - 1) as f64;
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    if lo == hi {
        s[lo]
    } else {
        let w = idx - lo as f64;
        s[lo] * (1.0 - w) + s[hi] * w
    }
}

/// Median, or `None` when there is nothing to score. Empty matches must
/// not store `0.0`, which would read as a perfect SPARC.
pub fn median_opt(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(percentile(values, 50.0))
    }
}
