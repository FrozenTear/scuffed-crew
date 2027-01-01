//! Gradient-direction fallback (`cas_base_R`): when RGB NCC rejects a
//! gated crop, score the eroded-hex gradient field `R` and, if that
//! accepts, name the hero on the edge scale. Template features are
//! computed lazily in memory. The cache file is unchanged.
//!
//! Input is RGB 0..255 in [`super::mask_pixel_count`] order. `R` is the
//! max over 15 query offsets dx in -1..=1, dy in -2..=2 of the unit
//! gradient-direction dot product (blur sigma 1.0, hex eroded 4 px,
//! eps 6). Accept at [`EDGE_MIN_SCORE`] with margin [`EDGE_MIN_MARGIN`].

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use super::cache::HudPortraitCache;
use super::{HudMatch, Portrait, RejectReason, TPL_H, TPL_W, hex_mask, mask_pixel_count};

/// Lowest `R` an edge fallback may accept.
pub const EDGE_MIN_SCORE: f32 = 0.566;
/// Least lead of the named hero over the runner-up on the `R` scale.
pub const EDGE_MIN_MARGIN: f32 = 0.15;
/// Length of one [`gdir_feat`] row: eroded hex pixels times two.
pub const EDGE_FEATURE_LEN: usize = 7638;

const SIGMA: f32 = 1.0;
const ERODE: usize = 4;
const EPS: f32 = 6.0;
const OFFSETS: [(i32, i32); 15] = [
    (-1, -2),
    (0, -2),
    (1, -2),
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (0, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
    (-1, 2),
    (0, 2),
    (1, 2),
];

/// Where a named hero came from. The edge score is not on the 0.80 NCC
/// scale, so callers that assume NCC must check this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchSource {
    Baseline,
    Edge,
}

impl MatchSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Edge => "edge",
        }
    }
}

/// One pair's `R` score and the offset that produced it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairR {
    pub r: f32,
    pub g0: f32,
    pub dx: i32,
    pub dy: i32,
}

/// Best-per-hero `R` against a cache.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeScore {
    pub best_hero: Option<String>,
    pub best_score: f32,
    pub runner_up: Option<(String, f32)>,
    pub dx: i32,
    pub dy: i32,
    pub would_accept: bool,
    pub reject_why: Option<&'static str>,
}

/// Baseline verdict plus the verdict the smoother sees.
#[derive(Clone, Debug, PartialEq)]
pub struct HudRead {
    pub baseline: HudMatch,
    pub verdict: HudMatch,
    pub source: Option<MatchSource>,
    pub edge: Option<EdgeScore>,
}

impl HudRead {
    pub fn fallback_accepted(&self) -> bool {
        self.source == Some(MatchSource::Edge)
    }
}

/// In-memory template features, keyed by the template's `Arc` pointer. The
/// template is held too: one the cache drops must not free its address for
/// a new template, which would then get the old features.
#[derive(Default)]
pub struct EdgeLibrary {
    feats: HashMap<usize, TemplateFeat>,
}

struct TemplateFeat {
    _template: Arc<[u8]>,
    feat: Arc<[f32]>,
}

impl EdgeLibrary {
    pub fn score_cache(
        &mut self,
        cache: &HudPortraitCache,
        query: &[f32],
        _ncc_ranked: Option<&[(String, f32)]>,
    ) -> EdgeScore {
        let qfeat = query_features(query);
        let mut by_hero: HashMap<String, (f32, i32, i32)> = HashMap::new();
        for (hero, _i, masked) in cache.each_template() {
            let feat = self.template_feat(masked);
            let (score, dx, dy) = best_r(&qfeat, &feat);
            by_hero
                .entry(hero.to_string())
                .and_modify(|cur| {
                    if score > cur.0 {
                        *cur = (score, dx, dy);
                    }
                })
                .or_insert((score, dx, dy));
        }
        rank_heroes(by_hero)
    }

    fn template_feat(&mut self, masked: &Arc<[u8]>) -> Arc<[f32]> {
        let key = Arc::as_ptr(masked) as *const u8 as usize;
        if let Some(known) = self.feats.get(&key) {
            return Arc::clone(&known.feat);
        }
        let rgb: Vec<f32> = masked.iter().copied().map(f32::from).collect();
        let feat: Arc<[f32]> = gdir_feat(&rgb).into();
        let known = TemplateFeat {
            _template: Arc::clone(masked),
            feat: Arc::clone(&feat),
        };
        self.feats.insert(key, known);
        feat
    }
}

/// `R` of `query` against `reference`, both masked RGB 0..255.
pub fn pair_r(query: &[f32], reference: &[f32]) -> PairR {
    let rf = gdir_feat(reference);
    let qfeat = query_features(query);
    let (r, dx, dy) = best_r(&qfeat, &rf);
    let g0 = dot(&qfeat[offset_index(0, 0)], &rf);
    PairR { r, g0, dx, dy }
}

/// Whether `best` and optional runner-up pass the edge bars.
pub fn would_accept(best: f32, runner_up: Option<f32>) -> bool {
    if best < EDGE_MIN_SCORE {
        return false;
    }
    match runner_up {
        Some(second) => best - second >= EDGE_MIN_MARGIN,
        None => true,
    }
}

/// RGB NCC first; on a gated low-confidence or low-margin reject, `R`.
pub fn read_portrait(
    cache: &HudPortraitCache,
    portrait: &Portrait,
    library: &mut EdgeLibrary,
) -> HudRead {
    let baseline = cache.match_portrait(portrait);
    let fallback = matches!(
        baseline,
        HudMatch::Rejected {
            reason: RejectReason::LowConfidence | RejectReason::LowMargin,
            ..
        }
    );
    if !fallback {
        let source = baseline.hero().map(|_| MatchSource::Baseline);
        return HudRead {
            verdict: baseline.clone(),
            source,
            baseline,
            edge: None,
        };
    }
    let edge = library.score_cache(cache, &portrait.masked, None);
    if edge.would_accept {
        let hero = edge.best_hero.clone().expect("accept names a hero");
        let margin = edge.best_score - edge.runner_up.as_ref().map_or(-1.0, |r| r.1);
        let verdict = HudMatch::Matched {
            hero_id: hero,
            score: edge.best_score,
            margin,
            runner_up: edge.runner_up.clone(),
        };
        HudRead {
            baseline,
            verdict,
            source: Some(MatchSource::Edge),
            edge: Some(edge),
        }
    } else {
        HudRead {
            verdict: baseline.clone(),
            source: None,
            baseline,
            edge: Some(edge),
        }
    }
}

/// Synthetic masked RGB from `parity.json`. `k`, `ox`, `oy` may be
/// negative. Non-negative modulo and floor division.
#[allow(dead_code)]
pub fn parity_masked(k: i32, ox: i32, oy: i32, glow: bool) -> Vec<f32> {
    parity_masked_glow(k, ox, oy, glow, 30, 66)
}

/// Same pattern as [`parity_masked`], with the glow band edges given.
/// Tests use a narrower band so the crop still passes the luma-std gate.
#[allow(dead_code)]
pub fn parity_masked_glow(
    k: i32,
    ox: i32,
    oy: i32,
    glow: bool,
    glow_lo: usize,
    glow_hi: usize,
) -> Vec<f32> {
    let geo = geom();
    let mut out = vec![0f32; geo.p * 3];
    for (i, &(y, x)) in geo.hex.iter().enumerate() {
        let xx = x as i32 - ox;
        let yy = y as i32 - oy;
        let r = ((xx * (k + 3) + yy * (k + 5)).rem_euclid(97)) * 2 + 20;
        let g = ((xx.div_euclid(7 + k) + yy.div_euclid(9 + k)).rem_euclid(2)) * 150 + 40;
        let b = ((((xx - 48) * (xx - 48) + (yy - 50 - 3 * k) * (yy - 50 - 3 * k)).div_euclid(12))
            .rem_euclid(200))
            + 20;
        let (r, g, b) = if glow && (x < glow_lo || x > glow_hi) {
            (220, 40, 255)
        } else {
            (r, g, b)
        };
        out[i * 3] = r as f32;
        out[i * 3 + 1] = g as f32;
        out[i * 3 + 2] = b as f32;
    }
    out
}

fn query_features(query: &[f32]) -> Vec<Vec<f32>> {
    OFFSETS
        .iter()
        .map(|&(dx, dy)| gdir_feat(&shift_set(query, dx, dy)))
        .collect()
}

fn best_r(qfeat: &[Vec<f32>], reference: &[f32]) -> (f32, i32, i32) {
    let mut best = f32::NEG_INFINITY;
    let mut dx = 0;
    let mut dy = 0;
    for (i, &(ox, oy)) in OFFSETS.iter().enumerate() {
        let s = dot(&qfeat[i], reference);
        if s > best {
            best = s;
            dx = ox;
            dy = oy;
        }
    }
    (best, dx, dy)
}

fn offset_index(dx: i32, dy: i32) -> usize {
    OFFSETS
        .iter()
        .position(|&o| o == (dx, dy))
        .expect("offset in W15")
}

fn rank_heroes(by_hero: HashMap<String, (f32, i32, i32)>) -> EdgeScore {
    let mut ranked: Vec<(String, f32, i32, i32)> = by_hero
        .into_iter()
        .map(|(h, (s, dx, dy))| (h, s, dx, dy))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let Some((best_hero, best_score, dx, dy)) = ranked.first().cloned() else {
        return EdgeScore {
            best_hero: None,
            best_score: 0.0,
            runner_up: None,
            dx: 0,
            dy: 0,
            would_accept: false,
            reject_why: Some("empty"),
        };
    };
    let runner_up = ranked.get(1).map(|r| (r.0.clone(), r.1));
    let accept = would_accept(best_score, runner_up.as_ref().map(|r| r.1));
    let reject_why = if accept {
        None
    } else if best_score < EDGE_MIN_SCORE {
        Some("low_score")
    } else {
        Some("low_margin")
    };
    EdgeScore {
        best_hero: Some(best_hero),
        best_score,
        runner_up,
        dx,
        dy,
        would_accept: accept,
        reject_why,
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| f64::from(x) * f64::from(y))
        .sum::<f64>() as f32
}

/// Normalised gradient direction of blurred luma on the eroded hex.
pub fn gdir_feat(masked: &[f32]) -> Vec<f32> {
    let geo = geom();
    debug_assert_eq!(masked.len(), geo.p * 3);
    let mut luma = vec![0f32; TPL_H * TPL_W];
    for (i, &(y, x)) in geo.hex.iter().enumerate() {
        let o = i * 3;
        luma[y * TPL_W + x] = 0.299 * masked[o] + 0.587 * masked[o + 1] + 0.114 * masked[o + 2];
    }
    let blurred = blur2d(&luma, geo);
    let (gx, gy) = sobel(&blurred);
    let mut feat = vec![0f32; geo.eroded.len() * 2];
    for (i, &(y, x)) in geo.eroded.iter().enumerate() {
        let idx = y * TPL_W + x;
        let d = (gx[idx] * gx[idx] + gy[idx] * gy[idx]).sqrt() + EPS;
        feat[i] = gx[idx] / d;
        feat[geo.eroded.len() + i] = gy[idx] / d;
    }
    unit_row(&mut feat);
    feat
}

fn unit_row(f: &mut [f32]) {
    let n = f
        .iter()
        .map(|&x| f64::from(x) * f64::from(x))
        .sum::<f64>()
        .sqrt() as f32;
    let n = n.max(1e-6);
    for x in f {
        *x /= n;
    }
}

fn shift_set(masked: &[f32], dx: i32, dy: i32) -> Vec<f32> {
    if dx == 0 && dy == 0 {
        return masked.to_vec();
    }
    let geo = geom();
    let mut filled = vec![0f32; TPL_H * TPL_W * 3];
    for y in 0..TPL_H {
        for x in 0..TPL_W {
            let src = geo.nn[y * TPL_W + x];
            let d = (y * TPL_W + x) * 3;
            let s = src * 3;
            filled[d] = masked[s];
            filled[d + 1] = masked[s + 1];
            filled[d + 2] = masked[s + 2];
        }
    }
    let mut out = vec![0f32; geo.p * 3];
    for (i, &(y, x)) in geo.hex.iter().enumerate() {
        let sy = (y as i32 - dy).clamp(0, TPL_H as i32 - 1) as usize;
        let sx = (x as i32 - dx).clamp(0, TPL_W as i32 - 1) as usize;
        let d = i * 3;
        let s = (sy * TPL_W + sx) * 3;
        out[d] = filled[s];
        out[d + 1] = filled[s + 1];
        out[d + 2] = filled[s + 2];
    }
    out
}

fn blur2d(img: &[f32], geo: &Geom) -> Vec<f32> {
    let sep = sep_blur(img, &geo.kernel);
    let mut out = vec![0f32; img.len()];
    for i in 0..out.len() {
        out[i] = sep[i] / geo.mask_blur[i];
    }
    out
}

fn sep_blur(img: &[f32], k: &[f32]) -> Vec<f32> {
    let r = k.len() / 2;
    let mut tmp = vec![0f32; TPL_H * TPL_W];
    for y in 0..TPL_H {
        for x in 0..TPL_W {
            let mut acc = 0f32;
            for (i, &kv) in k.iter().enumerate() {
                let yy = y as i32 + i as i32 - r as i32;
                if yy >= 0 && yy < TPL_H as i32 {
                    acc += kv * img[yy as usize * TPL_W + x];
                }
            }
            tmp[y * TPL_W + x] = acc;
        }
    }
    let mut out = vec![0f32; TPL_H * TPL_W];
    for y in 0..TPL_H {
        for x in 0..TPL_W {
            let mut acc = 0f32;
            for (i, &kv) in k.iter().enumerate() {
                let xx = x as i32 + i as i32 - r as i32;
                if xx >= 0 && xx < TPL_W as i32 {
                    acc += kv * tmp[y * TPL_W + xx as usize];
                }
            }
            out[y * TPL_W + x] = acc;
        }
    }
    out
}

fn sobel(ch: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let at = |y: i32, x: i32| -> f32 {
        let yy = y.clamp(0, TPL_H as i32 - 1) as usize;
        let xx = x.clamp(0, TPL_W as i32 - 1) as usize;
        ch[yy * TPL_W + xx]
    };
    let mut gx = vec![0f32; TPL_H * TPL_W];
    let mut gy = vec![0f32; TPL_H * TPL_W];
    for y in 0..TPL_H as i32 {
        for x in 0..TPL_W as i32 {
            gx[y as usize * TPL_W + x as usize] = ((at(y - 1, x + 1) - at(y - 1, x - 1))
                + 2.0 * (at(y, x + 1) - at(y, x - 1))
                + (at(y + 1, x + 1) - at(y + 1, x - 1)))
                / 4.0;
            gy[y as usize * TPL_W + x as usize] = ((at(y + 1, x - 1) - at(y - 1, x - 1))
                + 2.0 * (at(y + 1, x) - at(y - 1, x))
                + (at(y + 1, x + 1) - at(y - 1, x + 1)))
                / 4.0;
        }
    }
    (gx, gy)
}

struct Geom {
    p: usize,
    hex: Vec<(usize, usize)>,
    eroded: Vec<(usize, usize)>,
    nn: Vec<usize>,
    kernel: Vec<f32>,
    mask_blur: Vec<f32>,
}

fn geom() -> &'static Geom {
    static GEOM: OnceLock<Geom> = OnceLock::new();
    GEOM.get_or_init(build_geom)
}

fn build_geom() -> Geom {
    let mask = hex_mask();
    let p = mask_pixel_count();
    let mut hex = Vec::with_capacity(p);
    for y in 0..TPL_H {
        for x in 0..TPL_W {
            if mask[y * TPL_W + x] {
                hex.push((y, x));
            }
        }
    }
    let mut eroded_mask = mask.clone();
    for _ in 0..ERODE {
        eroded_mask = erode(&eroded_mask);
    }
    let mut eroded = Vec::new();
    for y in 0..TPL_H {
        for x in 0..TPL_W {
            if eroded_mask[y * TPL_W + x] {
                eroded.push((y, x));
            }
        }
    }
    let mut nn = vec![0usize; TPL_H * TPL_W];
    for y in 0..TPL_H {
        for x in 0..TPL_W {
            let mut best = 0usize;
            let mut best_d = i32::MAX;
            for (i, &(hy, hx)) in hex.iter().enumerate() {
                let dy = y as i32 - hy as i32;
                let dx = x as i32 - hx as i32;
                let d = dy * dy + dx * dx;
                if d < best_d {
                    best_d = d;
                    best = i;
                }
            }
            nn[y * TPL_W + x] = best;
        }
    }
    let kernel = gauss_kernel(SIGMA);
    let mask_f: Vec<f32> = mask.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect();
    let mut mask_blur = sep_blur(&mask_f, &kernel);
    for v in &mut mask_blur {
        if *v < 1e-3 {
            *v = 1e-3;
        }
    }
    let geo = Geom {
        p,
        hex,
        eroded,
        nn,
        kernel,
        mask_blur,
    };
    debug_assert_eq!(geo.eroded.len() * 2, EDGE_FEATURE_LEN);
    geo
}

fn erode(m: &[bool]) -> Vec<bool> {
    let mut out = vec![false; TPL_H * TPL_W];
    for y in 0..TPL_H {
        for x in 0..TPL_W {
            let mut ok = true;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let yy = y as i32 + dy;
                    let xx = x as i32 + dx;
                    if yy < 0
                        || xx < 0
                        || yy >= TPL_H as i32
                        || xx >= TPL_W as i32
                        || !m[yy as usize * TPL_W + xx as usize]
                    {
                        ok = false;
                    }
                }
            }
            out[y * TPL_W + x] = ok;
        }
    }
    out
}

fn gauss_kernel(sigma: f32) -> Vec<f32> {
    let r = 1.max((3.0 * sigma).round() as i32);
    let mut k: Vec<f32> = (-r..=r)
        .map(|x| {
            let x = x as f32;
            (-x * x / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let s: f32 = k.iter().sum();
    for v in &mut k {
        *v /= s;
    }
    k
}
