//! Zero-OCR locked map title reader (`locked-map-v1`).
//!
//! After a map vote locks, the top-right of the 16:9 playfield prints the
//! map name in the slanted title face. This reader crops that band, de-slants
//! it, and matches a composed signed-Sobel template of every known spelling
//! with an elastic ZNCC walk. A read is returned only when the best map
//! scores at least [`FLOOR`] and leads the runner-up by [`MARGIN`].
//!
//! The seed pack is embedded (`assets/locked-map-v1/templates.json`). A file
//! at `<data_dir>/templates/locked-map-v1/templates.json` replaces it when
//! present, the same one-file layout as map-vote-v1. Capture wiring is not
//! part of this module.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use image::RgbImage;

use crate::frame::geometry::game_rect_16_9;

pub mod templates;
#[cfg(test)]
mod tests;

pub use templates::{
    FEATURE_ID, GAP, Glyph, H_TPL, HP, PACK_FILE, PAD, RECOGNIZER_ID, SEED_CHARS, SEED_GLYPHS,
    SHEAR, SPACE, TEMPLATE_DIR, TemplateError, TemplateSet,
};

/// Strip width after de-slant and resize.
pub const W_STRIP: usize = 296;
/// Strip height after de-slant and resize.
pub const H_STRIP: usize = 29;
/// Left inset of the composed spelling, in strip pixels.
pub const LEFT_GUARD: usize = 6;
/// Right inset of the composed spelling, in strip pixels.
pub const RIGHT_GUARD: usize = 3;
/// Right anchor of the title on the strip.
pub const ANCHOR_R: usize = 288;
/// Per-glyph elastic shift, in strip pixels.
pub const ELASTIC: usize = 3;
/// Cost of a one-pixel shift change between neighbouring glyphs.
pub const STEP_COST: f32 = 0.015;
/// Horizontal scales scored for every spelling.
pub const SCALES: [f32; 3] = [0.94, 0.97, 1.00];
/// Minimum ZNCC for a sure read.
pub const FLOOR: f32 = 0.78;
/// Minimum lead over the next map for a sure read.
pub const MARGIN: f32 = 0.05;
/// Population std of columns `100..296` below this is a flat strip.
const FLAT_STD: f32 = 6.0;
/// Window std below this is skipped.
const MIN_WIN_STD: f32 = 1e-3;

/// Crop of the title as fractions of the 16:9 game rect.
const CROP_X0: f64 = 0.75000;
const CROP_X1: f64 = 0.98125;
const CROP_Y0: f64 = 0.0361111;
const CROP_Y1: f64 = 0.0763889;

/// Extra spellings the locked title prints, beyond the banner table.
const ALIASES: &[(&str, &str)] = &[
    ("Watchpoint: Grímsvötn", "GRÍMSVÖTN"),
    ("Watchpoint: Grímsvötn", "WATCHPOINT: GRÍMSVÖTN"),
    ("King's Row", "KING'S ROW"),
    ("King's Row", "KING'S ROW (WINTER)"),
    ("Blizzard World", "BLIZZARD WORLD"),
    ("Blizzard World", "BLIZZARD WORLD (WINTER)"),
    ("Eichenwalde", "EICHENWALDE"),
    ("Eichenwalde", "EICHENWALDE (HALLOWEEN)"),
    ("Eichenwalde", "ADLERSBRUNN"),
    ("Hollywood", "HOLLYWOOD"),
    ("Hollywood", "HOLLYWOOD (HALLOWEEN)"),
    ("Esperanca", "ESPERANÇA"),
    ("Paraiso", "PARAÍSO"),
];

/// One sure locked-map read.
#[derive(Debug, Clone, PartialEq)]
pub struct LockedMapRead {
    /// Canonical map name, matching [`crate::parse::canonical_map`].
    pub map: String,
    /// Best ZNCC of that map.
    pub score: f32,
    /// Lead over the next map.
    pub margin: f32,
}

impl LockedMapRead {
    /// True when this read clears [`FLOOR`] and [`MARGIN`].
    pub fn is_sure(&self) -> bool {
        self.score >= FLOOR && self.margin >= MARGIN
    }
}

/// One composed spelling at one scale.
#[derive(Debug, Clone)]
struct Variant {
    map: String,
    tw: usize,
    segs: Vec<Segment>,
}

#[derive(Debug, Clone)]
struct Segment {
    start: usize,
    width: usize,
    /// Normalized `(seg - t_mean) / t_denom`, `2*HP` rows by `width`.
    feat: Vec<f32>,
}

/// Loaded glyph pack with every spelling composed at [`SCALES`].
#[derive(Debug, Clone)]
pub struct LockedMapReader {
    set: TemplateSet,
    variants: Vec<Variant>,
}

static READER: OnceLock<RwLock<Arc<LockedMapReader>>> = OnceLock::new();

fn reader_lock() -> &'static RwLock<Arc<LockedMapReader>> {
    READER.get_or_init(|| RwLock::new(Arc::new(LockedMapReader::load_default())))
}

/// Load the on-disk pack when it is there, else keep the embedded seed.
pub fn install(data_dir: &Path) {
    let reader = LockedMapReader::load_from_dir(data_dir);
    tracing::info!(
        glyphs = reader.set.glyphs.len(),
        variants = reader.variants.len(),
        "locked map title pack loaded"
    );
    let unread = reader.unreadable_maps();
    if !unread.is_empty() {
        tracing::info!(
            maps = ?unread,
            "locked map title: the pack has no glyph for a letter of these maps, so they are never read"
        );
    }
    *reader_lock().write().expect("locked map pack lock") = Arc::new(reader);
}

fn current_reader() -> Arc<LockedMapReader> {
    Arc::clone(&reader_lock().read().expect("locked map pack lock"))
}

/// Read the locked map title from a full capture frame.
///
/// `None` when the strip is flat, no spelling clears [`FLOOR`], or the best
/// map does not lead by [`MARGIN`].
pub fn read_locked_map_title(img: &image::DynamicImage) -> Option<LockedMapRead> {
    current_reader().read(img)
}

/// Synthetic 1440p lock-screen frame for wiring tests.
#[cfg(test)]
pub(crate) fn synth_title_frame_for_test(spelling: &str) -> image::DynamicImage {
    tests::synth_frame(&LockedMapReader::load_default(), spelling)
}

impl LockedMapReader {
    /// Embedded seed pack.
    pub fn load_default() -> Self {
        Self::from_set(TemplateSet::embedded().expect("embedded locked-map-v1 seed pack"))
    }

    /// Parse a pack from JSON text.
    pub fn from_json_str(s: &str) -> Result<Self, String> {
        Ok(Self::from_set(TemplateSet::from_json_str(s)?))
    }

    /// On-disk pack under `data_dir` when present, otherwise the seed.
    pub fn load_from_dir(data_dir: &Path) -> Self {
        Self::from_set(TemplateSet::load_or_embedded(data_dir))
    }

    fn from_set(set: TemplateSet) -> Self {
        let variants = compose_all(&set);
        Self { set, variants }
    }

    /// The loaded pack.
    pub fn templates(&self) -> &TemplateSet {
        &self.set
    }

    /// Known maps with no readable spelling: every spelling has a letter the
    /// pack holds no glyph for.
    pub fn unreadable_maps(&self) -> Vec<&'static str> {
        crate::parse::known_map_names()
            .into_iter()
            .filter(|name| !self.variants.iter().any(|v| v.map == *name))
            .collect()
    }

    /// Read the locked map title from a full capture frame.
    pub fn read(&self, img: &image::DynamicImage) -> Option<LockedMapRead> {
        let rgb = rgb_of(img);
        let strip = strip_from_frame(&rgb)?;
        self.read_strip(&strip)
    }

    /// Score an already de-slanted `H_STRIP` x `W_STRIP` luminance strip.
    pub fn read_strip(&self, strip: &[f32]) -> Option<LockedMapRead> {
        if strip.len() != W_STRIP * H_STRIP {
            return None;
        }
        if flat_strip(strip) {
            return None;
        }
        let mut scores_dy1: BTreeMap<String, f32> = BTreeMap::new();
        self.eval_band(strip, 1, None, &mut scores_dy1);
        let mut ranked_dy1: Vec<(String, f32)> = scores_dy1.into_iter().collect();
        ranked_dy1.sort_by(|a, b| b.1.total_cmp(&a.1));
        let top: Vec<String> = ranked_dy1.iter().take(5).map(|(n, _)| n.clone()).collect();
        if top.is_empty() {
            return None;
        }
        let mut best: BTreeMap<String, f32> = ranked_dy1
            .iter()
            .filter(|(n, _)| top.iter().any(|t| t == n))
            .map(|(n, s)| (n.clone(), *s))
            .collect();
        for dy in [0usize, 2] {
            let mut extra: BTreeMap<String, f32> = BTreeMap::new();
            self.eval_band(strip, dy, Some(&top), &mut extra);
            for (name, score) in extra {
                best.entry(name)
                    .and_modify(|s| {
                        if score > *s {
                            *s = score;
                        }
                    })
                    .or_insert(score);
            }
        }
        let mut ranked: Vec<(String, f32)> = best.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (map, score) = ranked.first()?.clone();
        let second = ranked.get(1).map(|(_, s)| *s).unwrap_or(0.0);
        let margin = score - second;
        if score >= FLOOR && margin >= MARGIN {
            Some(LockedMapRead { map, score, margin })
        } else {
            None
        }
    }

    fn eval_band(
        &self,
        strip: &[f32],
        dy: usize,
        only: Option<&[String]>,
        out: &mut BTreeMap<String, f32>,
    ) {
        let mut band = vec![0.0f32; W_STRIP * H_TPL];
        for y in 0..H_TPL {
            let src = (y + dy) * W_STRIP;
            band[y * W_STRIP..(y + 1) * W_STRIP].copy_from_slice(&strip[src..src + W_STRIP]);
        }
        let feat = sobel_stacked(&band);
        let fw = W_STRIP + 2 * PAD;
        for v in &self.variants {
            if let Some(allow) = only
                && !allow.iter().any(|n| n == &v.map)
            {
                continue;
            }
            if let Some(score) = score_variant(&feat, fw, v) {
                out.entry(v.map.clone())
                    .and_modify(|s| {
                        if score > *s {
                            *s = score;
                        }
                    })
                    .or_insert(score);
            }
        }
    }
}

fn compose_all(set: &TemplateSet) -> Vec<Variant> {
    let atlas = set.atlas();
    let mut out = Vec::new();
    for (canonical, spelling) in spellings(&atlas) {
        for &sx in &SCALES {
            if let Some(v) = compose_one(&atlas, &canonical, &spelling, sx, set.gap, set.space) {
                out.push(v);
            }
        }
    }
    out
}

fn spellings(atlas: &HashMap<char, &Glyph>) -> Vec<(String, String)> {
    let mut seen = BTreeMap::<(String, String), ()>::new();
    let mut push = |canonical: &str, spelling: &str| {
        if spelling_ok(spelling, atlas) {
            seen.insert((canonical.to_string(), spelling.to_string()), ());
        }
    };
    for m in crate::shadow::banner::MAPS {
        let canonical = crate::parse::canonical_map(m.name).unwrap_or_else(|| m.name.to_string());
        for &sp in m.banner {
            push(&canonical, sp);
        }
        push(&canonical, &m.name.to_uppercase());
        push(&canonical, &canonical.to_uppercase());
    }
    for name in crate::parse::known_map_names() {
        push(name, &name.to_uppercase());
    }
    for &(canonical, spelling) in ALIASES {
        push(canonical, spelling);
    }
    seen.into_keys().collect()
}

fn spelling_ok(spelling: &str, atlas: &HashMap<char, &Glyph>) -> bool {
    spelling.chars().all(|c| c == ' ' || atlas.contains_key(&c))
}

fn compose_one(
    atlas: &HashMap<char, &Glyph>,
    canonical: &str,
    spelling: &str,
    sx: f32,
    gap: f32,
    space: f32,
) -> Option<Variant> {
    let mut x = LEFT_GUARD as f32;
    let mut placed: Vec<(usize, usize, char)> = Vec::new();
    let mut prev_space = true;
    let mut first = true;
    for ch in spelling.chars() {
        if ch == ' ' {
            x += space;
            prev_space = true;
            first = false;
            continue;
        }
        let g = *atlas.get(&ch)?;
        let gw = g.gw();
        if !first && !prev_space {
            x += gap;
        }
        placed.push((py_round(x) as usize, gw, ch));
        x += gw as f32;
        prev_space = false;
        first = false;
    }
    if placed.is_empty() {
        return None;
    }
    let total_w = py_round(x) as usize + RIGHT_GUARD;
    let canvas_w = total_w + 2 * PAD;
    let mut cx = vec![0.0f32; HP * canvas_w];
    let mut cy = vec![0.0f32; HP * canvas_w];
    for &(x0, _gw, ch) in &placed {
        let g = atlas[&ch];
        blit_glyph(&mut cx, &mut cy, canvas_w, x0, g);
    }
    let (cx, cy, tw) = if (sx - 1.0).abs() > 1e-6 {
        let nw = (py_round(canvas_w as f32 * sx) as usize).max(8);
        (
            resize_h(&cx, canvas_w, HP, nw),
            resize_h(&cy, canvas_w, HP, nw),
            nw,
        )
    } else {
        (cx, cy, canvas_w)
    };
    let mut canvas = Vec::with_capacity(2 * HP * tw);
    canvas.extend_from_slice(&cx);
    canvas.extend_from_slice(&cy);
    let n = canvas.len() as f32;
    let t_mean = canvas.iter().sum::<f32>() / n;
    let var = canvas
        .iter()
        .map(|v| {
            let d = *v - t_mean;
            d * d
        })
        .sum::<f32>()
        / n;
    let t_std = var.sqrt();
    if !t_std.is_finite() || t_std <= 0.0 {
        return None;
    }
    let t_denom = t_std * n.sqrt();
    let k = placed.len();
    let mut segs = Vec::with_capacity(k);
    for idx in 0..k {
        let (a0, gw, _) = placed[idx];
        let a1 = a0 + gw + 2 * PAD;
        let mut s_start = if idx == 0 {
            0.0
        } else {
            let (p0, pgw, _) = placed[idx - 1];
            let prev_end = (p0 + pgw + 2 * PAD) as f32;
            (prev_end + a0 as f32) / 2.0
        };
        let mut s_end = if idx == k - 1 {
            (total_w + 2 * PAD) as f32
        } else {
            let next_start = placed[idx + 1].0 as f32;
            (a1 as f32 + next_start) / 2.0
        };
        if (sx - 1.0).abs() > 1e-6 {
            s_start = py_round(s_start * sx) as f32;
            s_end = py_round(s_end * sx) as f32;
        } else {
            s_start = py_round(s_start) as f32;
            s_end = py_round(s_end) as f32;
        }
        let mut start = (s_start as usize).min(tw);
        let mut end = (s_end as usize).min(tw);
        if end <= start {
            if start < tw {
                end = start + 1;
            } else if tw > 0 {
                start = tw - 1;
                end = tw;
            } else {
                return None;
            }
        }
        let width = end - start;
        let mut feat = vec![0.0f32; 2 * HP * width];
        for row in 0..(2 * HP) {
            for col in 0..width {
                let v = canvas[row * tw + start + col];
                feat[row * width + col] = (v - t_mean) / t_denom;
            }
        }
        segs.push(Segment { start, width, feat });
    }
    Some(Variant {
        map: canonical.to_string(),
        tw,
        segs,
    })
}

fn blit_glyph(cx: &mut [f32], cy: &mut [f32], canvas_w: usize, x0: usize, g: &Glyph) {
    let w = g.width;
    let gx = g.gx();
    let gy = g.gy();
    for row in 0..HP {
        for col in 0..w {
            let dst = x0 + col;
            if dst >= canvas_w {
                continue;
            }
            let ngx = f32::from(gx[row * w + col]);
            let ngy = f32::from(gy[row * w + col]);
            let i = row * canvas_w + dst;
            if ngx.abs() + ngy.abs() >= cx[i].abs() + cy[i].abs() {
                cx[i] = ngx;
                cy[i] = ngy;
            }
        }
    }
}

/// The frame as RGB, borrowed when it already is.
fn rgb_of(frame: &image::DynamicImage) -> std::borrow::Cow<'_, RgbImage> {
    match frame.as_rgb8() {
        Some(rgb) => std::borrow::Cow::Borrowed(rgb),
        None => std::borrow::Cow::Owned(frame.to_rgb8()),
    }
}

fn strip_from_frame(rgb: &RgbImage) -> Option<Vec<f32>> {
    let (w, h) = rgb.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let (rx, ry, rw, rh) = game_rect_16_9(w, h);
    if rw == 0 || rh == 0 {
        return None;
    }
    let x0 = rx + py_round64(CROP_X0 * rw as f64) as u32;
    let x1 = rx + py_round64(CROP_X1 * rw as f64) as u32;
    let y0 = ry + py_round64(CROP_Y0 * rh as f64) as u32;
    let y1 = ry + py_round64(CROP_Y1 * rh as f64) as u32;
    if x1 <= x0 || y1 <= y0 || x1 > w || y1 > h {
        return None;
    }
    let cw = (x1 - x0) as usize;
    let ch = (y1 - y0) as usize;
    let mut crop = vec![0.0f32; cw * ch];
    for y in 0..ch {
        for x in 0..cw {
            let p = rgb.get_pixel(x0 + x as u32, y0 + y as u32);
            crop[y * cw + x] = luma601(p[0], p[1], p[2]);
        }
    }
    let deslanted = deslant(&crop, cw, ch, SHEAR);
    Some(resize_bilinear(&deslanted, cw, ch, W_STRIP, H_STRIP))
}

fn luma601(r: u8, g: u8, b: u8) -> f32 {
    0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
}

fn deslant(src: &[f32], cw: usize, ch: usize, shear: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; cw * ch];
    let mid = shear * (ch as f32 / 2.0);
    for dy in 0..ch {
        for dx in 0..cw {
            let sx = dx as f32 - shear * dy as f32 + mid;
            let sy = dy as f32;
            out[dy * cw + dx] = sample_bilinear(src, cw, ch, sx, sy);
        }
    }
    out
}

fn sample_bilinear(src: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    if w == 0 || h == 0 {
        return 0.0;
    }
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let at = |xx: i32, yy: i32| -> f32 {
        if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
            0.0
        } else {
            src[yy as usize * w + xx as usize]
        }
    };
    let p00 = at(x0, y0);
    let p10 = at(x0 + 1, y0);
    let p01 = at(x0, y0 + 1);
    let p11 = at(x0 + 1, y0 + 1);
    (1.0 - fx) * (1.0 - fy) * p00 + fx * (1.0 - fy) * p10 + (1.0 - fx) * fy * p01 + fx * fy * p11
}

fn resize_bilinear(src: &[f32], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; dw * dh];
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return out;
    }
    for y in 0..dh {
        let sy = (y as f32 + 0.5) * sh as f32 / dh as f32 - 0.5;
        for x in 0..dw {
            let sx = (x as f32 + 0.5) * sw as f32 / dw as f32 - 0.5;
            out[y * dw + x] = sample_bilinear_clamp(src, sw, sh, sx, sy);
        }
    }
    out
}

fn sample_bilinear_clamp(src: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w.saturating_sub(1)) as f32);
    let y = y.clamp(0.0, (h.saturating_sub(1)) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p00 = src[y0 * w + x0];
    let p10 = src[y0 * w + x1];
    let p01 = src[y1 * w + x0];
    let p11 = src[y1 * w + x1];
    (1.0 - fx) * (1.0 - fy) * p00 + fx * (1.0 - fy) * p10 + (1.0 - fx) * fy * p01 + fx * fy * p11
}

fn resize_h(src: &[f32], sw: usize, sh: usize, dw: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; dw * sh];
    if sw == 0 || dw == 0 {
        return out;
    }
    for y in 0..sh {
        for x in 0..dw {
            let sx = if dw == 1 {
                0.0
            } else {
                (x as f32 + 0.5) * sw as f32 / dw as f32 - 0.5
            };
            let sx = sx.clamp(0.0, (sw.saturating_sub(1)) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let p0 = src[y * sw + x0];
            let p1 = src[y * sw + x1];
            out[y * dw + x] = (1.0 - fx) * p0 + fx * p1;
        }
    }
    out
}

fn flat_strip(strip: &[f32]) -> bool {
    let mut n = 0.0f32;
    let mut sum = 0.0f32;
    let mut sq = 0.0f32;
    for y in 0..H_STRIP {
        for x in 100..W_STRIP {
            let v = strip[y * W_STRIP + x];
            n += 1.0;
            sum += v;
            sq += v * v;
        }
    }
    if n <= 0.0 {
        return true;
    }
    let mean = sum / n;
    let var = (sq / n - mean * mean).max(0.0);
    var.sqrt() < FLAT_STD
}

fn sobel_stacked(band: &[f32]) -> Vec<f32> {
    let pw = W_STRIP + 2 * PAD;
    let ph = H_TPL + 2 * PAD;
    let mut pad = vec![0.0f32; pw * ph];
    for y in 0..ph {
        let sy = y.saturating_sub(PAD).min(H_TPL - 1);
        for x in 0..pw {
            let sx = x.saturating_sub(PAD).min(W_STRIP - 1);
            pad[y * pw + x] = band[sy * W_STRIP + sx];
        }
    }
    let at = |x: isize, y: isize| -> f32 {
        let xx = x.clamp(0, pw as isize - 1) as usize;
        let yy = y.clamp(0, ph as isize - 1) as usize;
        pad[yy * pw + xx]
    };
    let mut gx = vec![0.0f32; pw * ph];
    let mut gy = vec![0.0f32; pw * ph];
    for y in 0..ph as isize {
        for x in 0..pw as isize {
            gx[y as usize * pw + x as usize] =
                -at(x - 1, y - 1) + at(x + 1, y - 1) - 2.0 * at(x - 1, y) + 2.0 * at(x + 1, y)
                    - at(x - 1, y + 1)
                    + at(x + 1, y + 1);
            gy[y as usize * pw + x as usize] =
                -at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1)
                    + at(x - 1, y + 1)
                    + 2.0 * at(x, y + 1)
                    + at(x + 1, y + 1);
        }
    }
    let mut feat = Vec::with_capacity(2 * ph * pw);
    feat.extend_from_slice(&gx);
    feat.extend_from_slice(&gy);
    feat
}

fn score_variant(feat: &[f32], fw: usize, v: &Variant) -> Option<f32> {
    let tw = v.tw;
    let base_c = ANCHOR_R as isize + RIGHT_GUARD as isize + 2 * PAD as isize - tw as isize;
    if base_c < ELASTIC as isize || base_c + tw as isize + ELASTIC as isize > fw as isize {
        return None;
    }
    let base_c = base_c as usize;
    let rows = 2 * HP;
    let mut sum = 0.0f32;
    let mut sq = 0.0f32;
    let n = (rows * tw) as f32;
    for row in 0..rows {
        for col in 0..tw {
            let val = feat[row * fw + base_c + col];
            sum += val;
            sq += val * val;
        }
    }
    let wm = sum / n;
    let var = (sq / n - wm * wm).max(0.0);
    let ws = var.sqrt();
    if ws < MIN_WIN_STD {
        return None;
    }
    let inv = 1.0 / (ws * n.sqrt());
    let states = 2 * ELASTIC + 1;
    let mut dp = vec![f32::NEG_INFINITY; states];
    for (si, seg) in v.segs.iter().enumerate() {
        let mut cur = vec![f32::NEG_INFINITY; states];
        for (shi, sh) in (-(ELASTIC as i32)..=ELASTIC as i32).enumerate() {
            let c0 = base_c as i32 + seg.start as i32 + sh;
            let c1 = c0 + seg.width as i32;
            if c0 < 0 || c1 > fw as i32 {
                continue;
            }
            let c0 = c0 as usize;
            let mut acc = 0.0f32;
            for row in 0..rows {
                for col in 0..seg.width {
                    let f = feat[row * fw + c0 + col] - wm;
                    acc += f * seg.feat[row * seg.width + col];
                }
            }
            cur[shi] = acc * inv;
        }
        if si == 0 {
            dp = cur;
        } else {
            let mut next = vec![f32::NEG_INFINITY; states];
            for shi in 0..states {
                let mut best = f32::NEG_INFINITY;
                for (pshi, prev) in dp.iter().enumerate() {
                    let step = (shi as i32 - pshi as i32).unsigned_abs() as f32;
                    let cand = *prev - STEP_COST * step;
                    if cand > best {
                        best = cand;
                    }
                }
                next[shi] = cur[shi] + best;
            }
            dp = next;
        }
    }
    dp.into_iter().reduce(f32::max).filter(|s| s.is_finite())
}

fn py_round(x: f32) -> i32 {
    x.round_ties_even() as i32
}

fn py_round64(x: f64) -> i64 {
    x.round_ties_even() as i64
}
