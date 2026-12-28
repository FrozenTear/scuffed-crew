//! Portrait kernels for [`super::HeroTemplates`].
//!
//! A box that runs past the bottom of the image keeps the unclipped square's
//! scale. The missing rows are left out of the correlation. Stretching the
//! visible strip up to 40 px squashes the portrait and drops the score (enemy
//! row 6 on a 1664x1007 6v6 crop).

use super::{LANES, MARGIN, MIN_MASK_PX, N, View};
use image::RgbaImage;

/// Planar colour patch with a foreground mask.
#[derive(Debug, Clone)]
pub(super) struct Patch {
    n: usize,
    /// `[channel][y * n + x]`, channel order B, G, R.
    c: [Vec<f32>; 3],
    mask: Vec<f32>,
    /// Every query pixel is inside the image. The fast correlation ignores
    /// the query mask, which is what unclipped reads have always done.
    opaque: bool,
}

/// Area-average resize weights (OpenCV INTER_AREA for shrinking).
fn area_weights(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = src as f64 / dst as f64;
    (0..dst)
        .map(|o| {
            let (s0, s1) = (o as f64 * scale, (o + 1) as f64 * scale);
            let mut v = Vec::new();
            let mut i = s0.floor() as usize;
            while (i as f64) < s1 && i < src {
                let lo = s0.max(i as f64);
                let hi = s1.min((i + 1) as f64);
                if hi > lo {
                    v.push((i, ((hi - lo) / scale) as f32));
                }
                i += 1;
            }
            v
        })
        .collect()
}

/// Resize a `sw x sh` plane to `n x n` with area weights.
fn resize_plane(src: &[f32], sw: usize, sh: usize, n: usize) -> Vec<f32> {
    let wx = area_weights(sw, n);
    let wy = area_weights(sh, n);
    let mut tmp = vec![0f32; n * sh];
    for y in 0..sh {
        let row = &src[y * sw..(y + 1) * sw];
        for (ox, ws) in wx.iter().enumerate() {
            tmp[y * n + ox] = ws.iter().map(|&(i, w)| row[i] * w).sum();
        }
    }
    let mut out = vec![0f32; n * n];
    for (oy, ws) in wy.iter().enumerate() {
        for ox in 0..n {
            out[oy * n + ox] = ws.iter().map(|&(i, w)| tmp[i * n + ox] * w).sum();
        }
    }
    out
}

/// Cut `(x0, y0, x1, y1)`, drop the margin, resize to 40x40. `px(x, y)`
/// returns `[r, g, b, alpha]` with alpha in 0..=1. Channel order is B, G, R
/// like the prototype (the score does not care).
pub(super) fn prep_with(
    (iw, ih): (usize, usize),
    bx: (usize, usize, usize, usize),
    px: impl Fn(usize, usize) -> [f32; 4],
) -> Option<Patch> {
    let (x0, y0, x1, y1) = bx;
    let full_w = x1.checked_sub(x0)?;
    let full_h = y1.checked_sub(y0)?;
    if full_w < 8 || full_h < 8 || x1 > iw || y0 >= ih {
        return None;
    }
    // The last row can run past a scoreboard crop's bottom edge. Read it
    // when at most 20% of the box is past the image.
    let vis_h = y1.min(ih).saturating_sub(y0);
    if vis_h < 8 || vis_h * 5 < full_h * 4 {
        return None;
    }
    let m = (full_w.min(full_h) as f64 * MARGIN).round() as usize;
    let (cw, ch) = (full_w.saturating_sub(2 * m), full_h.saturating_sub(2 * m));
    if cw < 4 || ch < 4 {
        return None;
    }
    // Interior of the full square still lies in the image (the cut is only
    // the margin, or the box was inside to start with). Same samples as an
    // unclipped portrait, so the score does not move.
    if y0 + m + ch <= ih {
        return sample(cw, ch, false, |iy, ix| px(x0 + m + ix, y0 + m + iy));
    }
    // Bottom of the interior is past the image. Sample the full square and
    // mark the missing rows so correlation skips them. Resizing the short
    // visible strip to 40x40 would stretch it.
    sample(cw, ch, true, |iy, ix| {
        let y = y0 + m + iy;
        if y >= ih {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            px(x0 + m + ix, y)
        }
    })
}

fn sample(
    cw: usize,
    ch: usize,
    clipped: bool,
    px: impl Fn(usize, usize) -> [f32; 4],
) -> Option<Patch> {
    let mut planes: [Vec<f32>; 4] = std::array::from_fn(|_| Vec::with_capacity(cw * ch));
    for y in 0..ch {
        for x in 0..cw {
            let p = px(y, x);
            planes[0].push(p[2]);
            planes[1].push(p[1]);
            planes[2].push(p[0]);
            planes[3].push(p[3]);
        }
    }
    let mut c = std::array::from_fn(|k| resize_plane(&planes[k], cw, ch, N));
    let mut mask = resize_plane(&planes[3], cw, ch, N);
    // A destination pixel whose source window touches a missing row has
    // mask under 1 after the area average. Drop it so attenuated colour
    // cannot move a score near the gate.
    if clipped {
        for i in 0..mask.len() {
            if mask[i] < 0.999 {
                mask[i] = 0.0;
                c[0][i] = 0.0;
                c[1][i] = 0.0;
                c[2][i] = 0.0;
            }
        }
    }
    Some(Patch {
        n: N,
        c,
        mask,
        opaque: !clipped,
    })
}

/// Template image (alpha is the foreground mask when present).
pub(super) fn prep_rgba(img: &RgbaImage, use_alpha: bool) -> Option<Patch> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    prep_with((w, h), (0, 0, w, h), |x, y| {
        let p = img.get_pixel(x as u32, y as u32).0;
        let a = if use_alpha { p[3] as f32 / 255.0 } else { 1.0 };
        [p[0] as f32, p[1] as f32, p[2] as f32, a]
    })
}

/// Query crop from the board.
pub(super) fn prep_view(img: View<'_>, bx: (usize, usize, usize, usize)) -> Option<Patch> {
    prep_with((img.w, img.h), bx, |x, y| {
        let [r, g, b] = img.px(x, y);
        [r as f32, g as f32, b as f32, 1.0]
    })
}

pub(super) fn rescale(p: &Patch, k: usize) -> Patch {
    if k == p.n {
        return p.clone();
    }
    Patch {
        n: k,
        c: std::array::from_fn(|i| resize_plane(&p.c[i], p.n, p.n, k)),
        mask: resize_plane(&p.mask, p.n, p.n, k),
        opaque: p.opaque,
    }
}

/// A kernel at full size (40 px, shift search) and half size (20 px, the
/// centre-only ranking pass, a quarter of the work).
#[derive(Debug, Clone)]
pub(super) struct KernelPair {
    pub(super) full: Kernel,
    pub(super) small: Kernel,
}

impl KernelPair {
    pub(super) fn new(p: &Patch, small: &Patch, scale: f64) -> Self {
        Self {
            full: Kernel::new(p, scale),
            small: Kernel::new(small, scale),
        }
    }
}

/// One template at one scale, ready for correlation. Dense `side x side`
/// arrays with the mask as 0/1 weights, so the inner loops vectorise.
#[derive(Debug, Clone)]
pub(super) struct Kernel {
    side: usize,
    /// Foreground pixel count.
    n: f32,
    /// 1.0 on the foreground, 0.0 elsewhere.
    w: Vec<f32>,
    /// Zero-mean template values per channel, 0.0 off the foreground.
    dev: [Vec<f32>; 3],
    /// Per-channel mean on the foreground, so a clipped query can rebuild
    /// template colours and re-centre on the in-bounds pixels.
    mean: [f32; 3],
    norm: f32,
}

impl Kernel {
    pub(super) fn new(p: &Patch, scale: f64) -> Self {
        let k = (p.n as f64 * scale).round() as usize;
        let t = rescale(p, k);
        let side = (k as f64 * 0.8) as usize;
        let o = (k - side) / 2;
        let at = |y: usize, x: usize| (y + o) * k + x + o;
        let mut w: Vec<f32> = (0..side * side)
            .map(|i| f32::from(t.mask[at(i / side, i % side)] > 0.5))
            .collect();
        if w.iter().sum::<f32>() < MIN_MASK_PX as f32 {
            w.fill(1.0);
        }
        let n = w.iter().sum::<f32>();
        let mut norm = 0f32;
        let mut mean = [0f32; 3];
        let dev = std::array::from_fn(|ch| {
            let vals: Vec<f32> = (0..side * side)
                .map(|i| t.c[ch][at(i / side, i % side)])
                .collect();
            let ch_mean = vals.iter().zip(&w).map(|(v, m)| v * m).sum::<f32>() / n;
            mean[ch] = ch_mean;
            let d: Vec<f32> = vals
                .iter()
                .zip(&w)
                .map(|(v, m)| (v - ch_mean) * m)
                .collect();
            norm += d.iter().map(|a| a * a).sum::<f32>();
            d
        });
        Self {
            side,
            n,
            w,
            dev,
            mean,
            norm,
        }
    }

    /// Correlation at window offset `(dy, dx)` in the query.
    pub(super) fn at(&self, q: &Patch, dy: usize, dx: usize) -> f32 {
        if q.opaque {
            self.at_opaque(q, dy, dx)
        } else {
            self.at_in_bounds(q, dy, dx)
        }
    }

    /// Sums run in [`LANES`] independent lanes so the compiler can vectorise
    /// them. Unclipped queries only: the query mask is all ones.
    fn at_opaque(&self, q: &Patch, dy: usize, dx: usize) -> f32 {
        let side = self.side;
        let (mut num, mut var) = (0f32, 0f32);
        for ch in 0..3 {
            let mut s = [0f32; LANES];
            let mut s2 = [0f32; LANES];
            let mut sp = [0f32; LANES];
            let plane = &q.c[ch];
            for y in 0..side {
                let start = (y + dy) * q.n + dx;
                let qrow = &plane[start..start + side];
                let wrow = &self.w[y * side..(y + 1) * side];
                let drow = &self.dev[ch][y * side..(y + 1) * side];
                let (qc, qt) = qrow.as_chunks::<LANES>();
                let (wc, wt) = wrow.as_chunks::<LANES>();
                let (dc, dt) = drow.as_chunks::<LANES>();
                let tail = (qt, wt, dt);
                for ((qv, wv), dv) in qc.iter().zip(wc).zip(dc) {
                    for l in 0..LANES {
                        let vm = qv[l] * wv[l];
                        s[l] += vm;
                        s2[l] += vm * qv[l];
                        sp[l] += qv[l] * dv[l];
                    }
                }
                for ((&v, &m), &d) in tail.0.iter().zip(tail.1).zip(tail.2) {
                    let vm = v * m;
                    s[0] += vm;
                    s2[0] += vm * v;
                    sp[0] += v * d;
                }
            }
            let (s, s2, sp): (f32, f32, f32) = (s.iter().sum(), s2.iter().sum(), sp.iter().sum());
            num += sp;
            var += s2 - s * s / self.n;
        }
        let den = (self.norm * var.max(0.0)).sqrt();
        if den < 1e-3 { 0.0 } else { num / den }
    }

    /// Zero-mean correlation on the template foreground that is still inside
    /// the query. Out-of-bounds query pixels (mask at most 0.5) are dropped,
    /// and both sides are re-centred on what remains.
    fn at_in_bounds(&self, q: &Patch, dy: usize, dx: usize) -> f32 {
        let side = self.side;
        let mut weight = [0f32; N * N];
        let mut n = 0f32;
        for y in 0..side {
            for x in 0..side {
                let i = y * side + x;
                let inside = f32::from(q.mask[(y + dy) * q.n + (x + dx)] > 0.5);
                let m = self.w[i] * inside;
                weight[i] = m;
                n += m;
            }
        }
        if n < MIN_MASK_PX as f32 {
            return 0.0;
        }
        let (mut num, mut qvar, mut tvar) = (0f32, 0f32, 0f32);
        for ch in 0..3 {
            let plane = &q.c[ch];
            let dev = &self.dev[ch];
            let t_mean = self.mean[ch];
            let (mut qs, mut ts) = (0f32, 0f32);
            for y in 0..side {
                let qbase = (y + dy) * q.n + dx;
                for x in 0..side {
                    let i = y * side + x;
                    let m = weight[i];
                    qs += plane[qbase + x] * m;
                    ts += (dev[i] + t_mean) * m;
                }
            }
            let (q_mean, t_mean) = (qs / n, ts / n);
            for y in 0..side {
                let qbase = (y + dy) * q.n + dx;
                for x in 0..side {
                    let i = y * side + x;
                    let m = weight[i];
                    if m == 0.0 {
                        continue;
                    }
                    let qd = plane[qbase + x] - q_mean;
                    let td = dev[i] + self.mean[ch] - t_mean;
                    num += qd * td;
                    qvar += qd * qd;
                    tvar += td * td;
                }
            }
        }
        let den = (qvar * tvar).sqrt();
        if den < 1e-3 { 0.0 } else { num / den }
    }

    pub(super) fn centre(&self, q: &Patch) -> f32 {
        let o = (q.n - self.side) / 2;
        self.at(q, o, o)
    }

    /// Best correlation over offsets: hill climb from the centre, first in
    /// steps of 2 px, then 1 px. Matches the exhaustive search on our data
    /// (see the bench) at a fraction of the cost.
    pub(super) fn best(&self, q: &Patch) -> f32 {
        let span = (q.n - self.side) as i32;
        let c = span / 2;
        let mut seen = vec![f32::NAN; ((span + 1) * (span + 1)) as usize];
        let mut eval = |y: i32, x: i32| {
            let i = (y * (span + 1) + x) as usize;
            if seen[i].is_nan() {
                seen[i] = self.at(q, y as usize, x as usize);
            }
            seen[i]
        };
        let (mut by, mut bx) = (c, c);
        let mut best = eval(c, c);
        for step in [2, 1] {
            loop {
                let mut moved = false;
                for (dy, dx) in [
                    (-1, -1),
                    (-1, 0),
                    (-1, 1),
                    (0, -1),
                    (0, 1),
                    (1, -1),
                    (1, 0),
                    (1, 1),
                ] {
                    let (y, x) = (by + dy * step, bx + dx * step);
                    if (0..=span).contains(&y) && (0..=span).contains(&x) {
                        let v = eval(y, x);
                        if v > best {
                            (best, by, bx, moved) = (v, y, x, true);
                        }
                    }
                }
                if !moved {
                    break;
                }
            }
        }
        best
    }

    /// Exhaustive search, for tests.
    #[cfg(test)]
    pub(super) fn best_full(&self, q: &Patch) -> f32 {
        let span = q.n - self.side;
        let mut best = -1f32;
        for dy in 0..=span {
            for dx in 0..=span {
                best = best.max(self.at(q, dy, dx));
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;

    #[test]
    fn mixed_clipped_rows_drop_partial_mask_pixels() {
        // A 40 px box whose last rows hang past a 36 px image. The clipped
        // path must zero any destination pixel whose source window touched
        // a missing row, so attenuated colour cannot move a near-gate score.
        let img = RgbImage::from_pixel(40, 36, image::Rgb([200, 40, 40]));
        let view = super::View::rgb(&img);
        let patch = prep_view(view, (0, 0, 40, 40)).expect("clipped patch");
        assert!(!patch.opaque);
        assert!(
            patch.mask.contains(&0.0),
            "partial rows must leave the mask"
        );
        assert!(
            patch.mask.iter().any(|&m| m > 0.0),
            "fully visible rows stay in the mask"
        );
        for (i, &m) in patch.mask.iter().enumerate() {
            if m == 0.0 {
                assert_eq!(patch.c[0][i], 0.0);
                assert_eq!(patch.c[1][i], 0.0);
                assert_eq!(patch.c[2][i], 0.0);
            } else {
                assert!(m >= 0.999, "kept mask {m} at {i}");
            }
        }
    }
}
