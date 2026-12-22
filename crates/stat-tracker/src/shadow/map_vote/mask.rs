//! `full_card_masked` geometry: the 32x48 sample grid, the HUD holes, the
//! 1-pixel erosion, and the signed Sobel feature.

/// Sample columns of one card.
pub const WIDTH: usize = 32;
/// Sample rows of one card.
pub const HEIGHT: usize = 48;
/// Active mask pixels after erosion.
pub const ACTIVE: usize = 674;
/// Feature length: `gx` then `gy` on every active pixel.
pub const DIM: usize = ACTIVE * 2;

/// Half-width of the unscaled card window, as a fraction of the 16:9 game rect.
pub const DX: f64 = 0.075;
/// Top of the unscaled card window.
pub const Y0: f64 = 0.285;
/// Bottom of the unscaled card window.
pub const Y1: f64 = 0.715;
/// Vertical centre the three scales grow around.
pub const CY: f64 = 0.468;
/// Horizontal centres of the three vote cards.
pub const CX: [f64; 3] = [0.2865, 0.5103, 0.7340];
/// Query scales applied to `dx` and to `(y0 - cy, y1 - cy)`.
pub const SCALES: [f64; 3] = [0.93, 1.00, 1.07];

/// Inclusive `linspace` matching NumPy: `n` samples from `a` to `b`.
pub fn linspace(a: f64, b: f64, n: usize) -> Vec<f64> {
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![a];
    }
    let step = (b - a) / (n - 1) as f64;
    (0..n).map(|i| a + step * i as f64).collect()
}

/// True when `(x, y)` sits in a HUD hole of the unscaled card window.
fn in_hole(x: f64, y: f64) -> bool {
    let circle = (x / 0.036).powi(2) + ((y - CY) / 0.060).powi(2) <= 1.0;
    let text = (0.518..=0.594).contains(&y);
    let vote = y >= 0.604 && x.abs() <= 0.064;
    circle || text || vote
}

/// Active pixels of the eroded `full_card_masked` grid, row-major.
///
/// The outer border is padded with active cells so the frame edge is not
/// eaten; holes still erode one pixel into the surrounding art.
pub fn active_mask() -> Vec<bool> {
    let xs = linspace(-DX, DX, WIDTH);
    let ys = linspace(Y0, Y1, HEIGHT);
    let mut raw = vec![false; WIDTH * HEIGHT];
    for (j, &y) in ys.iter().enumerate() {
        for (i, &x) in xs.iter().enumerate() {
            raw[j * WIDTH + i] = !in_hole(x, y);
        }
    }
    let mut eroded = vec![false; WIDTH * HEIGHT];
    for j in 0..HEIGHT {
        for i in 0..WIDTH {
            let mut keep = true;
            for dj in -1isize..=1 {
                for di in -1isize..=1 {
                    let jj = j as isize + dj;
                    let ii = i as isize + di;
                    let on = if jj < 0 || ii < 0 || jj >= HEIGHT as isize || ii >= WIDTH as isize {
                        true
                    } else {
                        raw[jj as usize * WIDTH + ii as usize]
                    };
                    if !on {
                        keep = false;
                    }
                }
            }
            eroded[j * WIDTH + i] = keep;
        }
    }
    eroded
}

/// Signed 3x3 Sobel at `(x, y)`, clamp-to-edge.
fn sobel(gray: &[f32], x: usize, y: usize) -> (f32, f32) {
    let at = |xx: isize, yy: isize| -> f32 {
        let xx = xx.clamp(0, WIDTH as isize - 1) as usize;
        let yy = yy.clamp(0, HEIGHT as isize - 1) as usize;
        gray[yy * WIDTH + xx]
    };
    let x = x as isize;
    let y = y as isize;
    let gx = -at(x - 1, y - 1) + at(x + 1, y - 1) - 2.0 * at(x - 1, y) + 2.0 * at(x + 1, y)
        - at(x - 1, y + 1)
        + at(x + 1, y + 1);
    let gy = -at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1)
        + at(x - 1, y + 1)
        + 2.0 * at(x, y + 1)
        + at(x + 1, y + 1);
    (gx, gy)
}

/// Mean-subtract and L2-normalize `v`. `None` when the norm is 0 or not finite.
pub fn l2_normalize(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    let mean = v.iter().copied().sum::<f32>() / v.len() as f32;
    if !mean.is_finite() {
        return None;
    }
    for x in v.iter_mut() {
        *x -= mean;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return None;
    }
    for x in v.iter_mut() {
        *x /= norm;
    }
    Some(norm)
}

/// Signed Sobel feature of a 32x48 luminance crop, L2-normalized.
pub fn feature_from_gray(gray: &[f32], mask: &[bool]) -> Option<Vec<f32>> {
    if gray.len() != WIDTH * HEIGHT || mask.len() != WIDTH * HEIGHT {
        return None;
    }
    let mut gx = Vec::with_capacity(ACTIVE);
    let mut gy = Vec::with_capacity(ACTIVE);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            if !mask[y * WIDTH + x] {
                continue;
            }
            let (dx, dy) = sobel(gray, x, y);
            gx.push(dx);
            gy.push(dy);
        }
    }
    if gx.len() != ACTIVE {
        return None;
    }
    gx.extend(gy);
    l2_normalize(&mut gx)?;
    Some(gx)
}
