//! Map Vote card-art reader (`cv-v1`): `full_card_masked` 32x48 signed Sobel
//! against the map-vote-v1 pack.
//!
//! Used only on the new reader path, after words-v1 (or the OCR fallback
//! when those masks are missing) has confirmed the vote screen. `ocr-v1`
//! never calls this. A card is named when its best slug scores at least
//! [`FLOOR`] and leads the next slug by [`MARGIN`]. Anything below that is
//! low-margin and the caller falls back to the existing text matcher.

use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use image::RgbImage;

use crate::frame::geometry::game_rect_16_9;

pub mod mask;
pub mod templates;
#[cfg(test)]
mod tests;

pub use mask::{ACTIVE, DIM, HEIGHT, WIDTH, active_mask};
pub use templates::{
    FEATURE_ID, PACK_FILE, Pack, RECOGNIZER_ID, SEED_VARIANTS, STANDARD_MAPS, TEMPLATE_DIR,
    TemplateError, TemplateSet, slug_query,
};

/// Minimum cosine for a sure card read.
pub const FLOOR: f32 = 0.55;
/// Minimum lead over the next slug for a sure card read.
pub const MARGIN: f32 = 0.08;

/// One card's art read.
#[derive(Debug, Clone, PartialEq)]
pub struct CardRead {
    pub slug: String,
    pub score: f32,
    pub margin: f32,
}

impl CardRead {
    /// True when this read clears [`FLOOR`] and [`MARGIN`].
    pub fn is_sure(&self) -> bool {
        self.score >= FLOOR && self.margin >= MARGIN
    }
}

static PACK: OnceLock<RwLock<Arc<Pack>>> = OnceLock::new();

fn pack_lock() -> &'static RwLock<Arc<Pack>> {
    PACK.get_or_init(|| RwLock::new(Arc::new(Pack::load_or_embedded(Path::new("")))))
}

/// Load the on-disk pack when it is there, else keep the embedded seed.
pub fn install(data_dir: &Path) {
    let pack = Pack::load_or_embedded(data_dir);
    tracing::info!(
        variants = pack.set.templates.len(),
        maps = pack.set.slugs().len(),
        "map vote card-art pack loaded"
    );
    *pack_lock().write().expect("map vote pack lock") = Arc::new(pack);
}

fn current_pack() -> Arc<Pack> {
    Arc::clone(&pack_lock().read().expect("map vote pack lock"))
}

/// Rec. 601 luminance in 0..1.
fn luma(r: u8, g: u8, b: u8) -> f32 {
    (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0
}

/// Area/box average of the card window down to 32x48 luminance.
fn crop_gray(rgb: &RgbImage, cx: f64, cy: f64, scale: f64) -> Option<Vec<f32>> {
    let (w, h) = rgb.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let (gx, gy, gw, gh) = game_rect_16_9(w, h);
    if gw == 0 || gh == 0 {
        return None;
    }
    let dx = mask::DX * scale;
    let y0 = cy + (mask::Y0 - cy) * scale;
    let y1 = cy + (mask::Y1 - cy) * scale;
    let x0 = cx - dx;
    let x1 = cx + dx;
    let mut out = vec![0.0f32; WIDTH * HEIGHT];
    for row in 0..HEIGHT {
        let fy0 = y0 + (y1 - y0) * (row as f64) / HEIGHT as f64;
        let fy1 = y0 + (y1 - y0) * ((row + 1) as f64) / HEIGHT as f64;
        let py0 = gy as f64 + fy0 * gh as f64;
        let py1 = gy as f64 + fy1 * gh as f64;
        for col in 0..WIDTH {
            let fx0 = x0 + (x1 - x0) * (col as f64) / WIDTH as f64;
            let fx1 = x0 + (x1 - x0) * ((col + 1) as f64) / WIDTH as f64;
            let px0 = gx as f64 + fx0 * gw as f64;
            let px1 = gx as f64 + fx1 * gw as f64;
            out[row * WIDTH + col] = box_mean(rgb, px0, py0, px1, py1);
        }
    }
    Some(out)
}

fn box_mean(rgb: &RgbImage, x0: f64, y0: f64, x1: f64, y1: f64) -> f32 {
    let (w, h) = rgb.dimensions();
    let xa = x0.floor().max(0.0) as u32;
    let ya = y0.floor().max(0.0) as u32;
    let xb = x1.ceil().min(w as f64) as u32;
    let yb = y1.ceil().min(h as f64) as u32;
    if xb <= xa || yb <= ya {
        let x = x0.round().clamp(0.0, (w.saturating_sub(1)) as f64) as u32;
        let y = y0.round().clamp(0.0, (h.saturating_sub(1)) as f64) as u32;
        let p = rgb.get_pixel(x.min(w - 1), y.min(h - 1));
        return luma(p[0], p[1], p[2]);
    }
    let mut sum = 0.0f32;
    let mut n = 0u32;
    for y in ya..yb {
        for x in xa..xb {
            let p = rgb.get_pixel(x, y);
            sum += luma(p[0], p[1], p[2]);
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { sum / n as f32 }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

/// Best score per slug for one query feature.
fn best_per_slug(query: &[f32], pack: &Pack) -> Vec<(String, f32)> {
    use std::collections::BTreeMap;
    let mut best: BTreeMap<String, f32> = BTreeMap::new();
    for (slug, row) in &pack.rows {
        let score = dot(query, row);
        best.entry(slug.clone())
            .and_modify(|s| {
                if score > *s {
                    *s = score;
                }
            })
            .or_insert(score);
    }
    let mut ranked: Vec<(String, f32)> = best.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    ranked
}

/// Read one card at `cx` against `pack`.
pub fn read_card(rgb: &RgbImage, cx: f64, pack: &Pack, mask: &[bool]) -> Option<CardRead> {
    let mut ranked: Vec<(String, f32)> = Vec::new();
    for &scale in &mask::SCALES {
        let Some(gray) = crop_gray(rgb, cx, mask::CY, scale) else {
            continue;
        };
        let Some(feat) = mask::feature_from_gray(&gray, mask) else {
            continue;
        };
        let this = best_per_slug(&feat, pack);
        if ranked.is_empty() {
            ranked = this;
            continue;
        }
        for (slug, score) in this {
            if let Some((_, best)) = ranked.iter_mut().find(|(s, _)| *s == slug) {
                if score > *best {
                    *best = score;
                }
            } else {
                ranked.push((slug, score));
            }
        }
    }
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let (slug, score) = ranked.first()?.clone();
    let second = ranked.get(1).map(|(_, s)| *s).unwrap_or(0.0);
    Some(CardRead {
        slug,
        score,
        margin: score - second,
    })
}

/// Read the three vote cards. Each entry is `Some` only for a sure read.
pub fn read_cards(rgb: &RgbImage) -> [Option<CardRead>; 3] {
    let pack = current_pack();
    let mask = active_mask();
    let mut out = [None, None, None];
    for (i, &cx) in mask::CX.iter().enumerate() {
        if let Some(read) = read_card(rgb, cx, pack.as_ref(), &mask)
            && read.is_sure()
        {
            out[i] = Some(read);
        }
    }
    out
}

/// Sure card slugs as query strings `canonical_map` accepts, left to right.
/// Empty when no card was sure. A low-margin card is left out.
pub fn sure_map_queries(rgb: &RgbImage) -> Vec<String> {
    read_cards(rgb)
        .into_iter()
        .flatten()
        .map(|c| slug_query(&c.slug))
        .collect()
}

/// Score an already-normalized feature against the pack (tests, self-match).
pub fn score_feature(query: &[f32], pack: &Pack) -> Option<CardRead> {
    let ranked = best_per_slug(query, pack);
    let (slug, score) = ranked.first()?.clone();
    let second = ranked.get(1).map(|(_, s)| *s).unwrap_or(0.0);
    Some(CardRead {
        slug,
        score,
        margin: score - second,
    })
}
