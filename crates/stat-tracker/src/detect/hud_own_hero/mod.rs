//! HUD own-hero reader: names the hero the member is playing from the hero
//! portrait in the bottom-left corner of the in-game HUD. It learns its own
//! templates: a caller that already knows the hero from another source (the
//! scoreboard or the career panel) hands a frame and that hero's label to
//! [`HudPortraitCache::learn`], and later frames are matched against what
//! was learned. No hero art ships with the tracker for this.
//!
//! Off by default. Config `hud_own_hero_reader` turns it on, and [`ENV`]
//! set to any non-blank value overrides that for one run
//! ([`HudOwnHeroSetting::for_config`]): `on`, `1`, `true` or `yes` (any
//! case) is on, anything else off. The daemon's wiring
//! (`daemon::hud_own_hero`) builds nothing while it is off: no frame is
//! read and the cache file and its folder are never touched. Nothing it
//! reads is stored with a game or uploaded.
//!
//! # How it reads
//!
//! The portrait is matched as one picture, no OCR:
//!
//! 1. Crop [`crop_box`]: x 70..210, y 1200..1362 at the 2560x1440
//!    reference ([`REF_CROP`]), anchored at the bottom-left corner of the
//!    frame's 16:9 game rect (`frame::geometry::game_rect_16_9`, as the
//!    sibling readers place their crops) and scaled by that rect's height
//!    / 1440. Fractional edges are kept: the crop is cut by area, not
//!    rounded to whole pixels.
//! 2. Area resample the crop to a [`TPL_W`] x [`TPL_H`] RGB template.
//! 3. Keep only the pixels inside a fixed pointy-top hexagon ([`REF_HEX`],
//!    [`hex_mask`]): center (139.5, 1284.0), apothem 55.5 px at 1440p. That
//!    is a 4 px inset from the inner HUD border (apothem 59.5 px), so the
//!    border and the backdrop never count. The mask holds 5,054 of the
//!    10,752 template pixels.
//! 4. Gate ([`gate_reason`]): mean chroma (max minus min channel) below
//!    15 is a grey or dead portrait, mean Rec.601 luma below 40 a dim one,
//!    luma standard deviation below 40 a flat one. Tab frames fail chroma
//!    first (measured chroma 0.0). Dimmed bright portraits fail luma std.
//!    The checks run in that order and the first that fails is the reason.
//! 5. Score the masked RGB vector against every learned template by
//!    normalised cross correlation ([`ncc`]). Each hero scores its best
//!    variant. A hero is named only when its score is at least
//!    [`MIN_SCORE`] and it leads the runner-up hero by [`MIN_MARGIN`]; with
//!    one hero learned there is no runner-up and the score alone decides.
//!    Otherwise the frame is rejected, never a guess. When that matcher
//!    rejects a crop that passed the gate (low confidence or low margin),
//!    the edge fallback scores the same crop by gradient direction (`R`:
//!    blur sigma 1.0, hex eroded 4 px, eps 6, max over 15 query offsets).
//!    A hero is named on that scale at [`edge::EDGE_MIN_SCORE`] with
//!    margin [`edge::EDGE_MIN_MARGIN`]. The source (baseline or edge) is
//!    carried with the verdict so the 0.566 edge score is never treated
//!    as an NCC score. An edge accept feeds the same smoother as a
//!    baseline match. It never learns a template.
//! 6. [`StableHeroTracker`] confirms a new hero only after
//!    [`STABLE_FRAMES`] matched frames in a row name it. Short gate
//!    rejects and close calls neither advance nor reset that count.
//!    [`UNKNOWN_FRAMES`] live portraits in a row that score under
//!    [`MIN_SCORE`] (a hero not learned yet), or [`GATED_UNKNOWN_FRAMES`]
//!    dim or flat portraits in a row ([`RejectReason::TooDim`] or
//!    [`RejectReason::LowContrast`]), drop the confirmed hero.
//!
//! A hero may hold up to [`MAX_VARIANTS_PER_HERO`] variants (skins). A new
//! frame that scores at least [`SAME_VARIANT_SCORE`] against a variant the
//! hero already has is not stored again.
//!
//! # Thresholds
//!
//! Measured on a private set of 11 real 2560x1440 frames across 7 heroes
//! (4 of them seen twice) and a synthetic bilinear 1080p rendering of those
//! 11, each frame left out of the cache in turn:
//!
//! * same hero: lowest score 0.990 at 1440p, 0.987 across 1440p and 1080p
//!   in either direction;
//! * wrong hero: highest score 0.500 at 1440p, 0.504 across resolutions;
//! * all 8 frames with a learned pair matched, all 3 frames of an unlearned
//!   hero rejected, no false accept;
//! * gate signals of the 11 real frames: chroma at least 30.0, luma at
//!   least 67.0, luma deviation at least 44.5. The luma bar of 40 sits
//!   under the darkest of those portraits;
//! * two later dark Zenyatta frames sit at luma 51.9, chroma 56.5, luma
//!   std 51.5, so they pass the gate. Their 50% copies fail luma first
//!   (luma 26.0);
//! * synthetic 50% dim copies of the 11 frames stay rejected by
//!   [`MIN_LUMA_STD`] = 40.0 (max luma std 34.8, max luma 62.0). Real Tab
//!   frames (5 measured) fail chroma first (max chroma 0.0, max luma 32.0,
//!   max luma std 0.0). Synthetic dead and dimmed copies of the 11 frames
//!   are all turned away by the gate: grey and 10% saturation (chroma at
//!   most 5.3), 35% bright copies of the brighter frames clear luma 40 and
//!   reject as LowContrast, and 50% bright copies reject as LowContrast
//!   (luma at most 62.0, deviation at most 34.8).
//!
//! # Geometry
//!
//! The crop sits on the frame's 16:9 game rect: an ultrawide frame
//! (3440x1440) is pillarboxed, so the crop moves right by the side bar,
//! and a 16:10 frame (2560x1600) is letterboxed, so it moves up by the
//! bottom bar. Only 16:9 frames were measured on real captures (1440p, and
//! a synthetic 1080p). The other shapes follow `game_rect_16_9` like the
//! sibling readers, which is unmeasured on real non-16:9 frames: if
//! Overwatch anchors the HUD corner to the screen edge instead of the 16:9
//! game rect on ultrawide or 16:10 monitors, the crop would read off the
//! portrait (gameplay or chat) and could learn it into the local cache.
//! Measure real non-16:9 captures (or refuse non-16:9 frames) before any
//! consumer relies on the confirmed hero.
//!
//! # The cache file
//!
//! Templates are masked portrait pixels only. The player name strip below
//! the crop is never read. [`HudPortraitCache::save_to_data_dir`] writes
//! them as compact u8 under `<data_dir>/private/hud-own-hero/cache.bin`
//! ([`cache_path`]). Version 1 `<data_dir>/private/hud-own-hero/cache.json`
//! ([`legacy_cache_path`]) still loads when `cache.bin` is missing, and a
//! save never deletes or overwrites that JSON. An older build that only
//! reads `cache.json` keeps the portraits from before the upgrade and does
//! not see variants learned after it. Rounding to u8 cannot be reversed.
//! The file is written atomically: a 0600 temp file, synced, then renamed.
//! The file never leaves the machine. No report bundle, upload or log line
//! reads it. [`HudPortraitCache::load_from_data_dir`] refuses a link, a
//! file that is not a plain file, a file over [`MAX_CACHE_FILE`] bytes,
//! another [`CACHE_FILE_VERSION`] or [`CACHE_BIN_VERSION`], another
//! template geometry, more than [`MAX_HEROES`] heroes, a label over
//! [`MAX_LABEL_BYTES`] bytes, a hero with no variant or more than
//! [`MAX_VARIANTS_PER_HERO`] variants, a compact checksum mismatch, and a
//! version 1 template that is not [`mask_pixel_count`] x 3 values in
//! 0.0..=[`MAX_TEMPLATE_VALUE`]. A corrupt `cache.bin` stops the reader
//! for that run even when `cache.json` is still readable.
//! [`HudPortraitCache::save_to_data_dir`] refuses to write such a cache, so
//! a save never leaves a file the next load refuses. Each save writes its
//! own temp file, so two saves never mix, and the daemon's feed serializes
//! saves through one background worker. Load refuses a linked or
//! non-folder `private` or cache folder before it reads or sweeps anything,
//! as `own_row::SeedStore::open` does (a symlinked saved-games `data_dir`
//! itself is allowed). Both uninstallers remove the folder. `Debug` of the
//! cache and of a [`Portrait`] shows labels, counts and gate signals, never
//! pixel values.
//!
//! Hero labels are hero keys (`scuffed_types::hero_key`, such as `dva` or
//! `soldier-76`): [`HudPortraitCache::learn`] and
//! [`HudPortraitCache::variant_count`] fold any spelling (`D.Va`, `dva`)
//! to the one key, and `learn` refuses a label that names no known hero.
//! Save refuses any label that is not a hero key. Load drops heroes this
//! build does not know (logging once, so a rollback after a new hero does
//! not stop the reader), while still refusing a non-canonical spelling of a
//! known hero so one hero never splits in two.

mod cache;
mod cache_bin;
mod edge;
mod smoother;

pub use cache::{
    CACHE_FILE_VERSION, HudPortraitCache, LearnResult, MAX_CACHE_FILE, MAX_HEROES, MAX_LABEL_BYTES,
    MAX_TEMPLATE_VALUE, cache_dir, cache_path, hero_label, legacy_cache_path,
};
pub use cache_bin::CACHE_BIN_VERSION;
pub use edge::{
    EDGE_FEATURE_LEN, EDGE_MIN_MARGIN, EDGE_MIN_SCORE, EdgeLibrary, EdgeScore, HudRead,
    MatchSource, PairR, pair_r, read_portrait,
};
pub use edge::{parity_masked, parity_masked_glow};
pub use smoother::{GATED_UNKNOWN_FRAMES, STABLE_FRAMES, StableHeroTracker, UNKNOWN_FRAMES};

use std::sync::Arc;

use image::RgbImage;

/// Environment override of config `hud_own_hero_reader`: set to any
/// non-blank value it decides for one run, `on`, `1`, `true` or `yes` (any
/// case) on and anything else off. Unset or blank leaves the config in
/// charge ([`HudOwnHeroSetting::for_config`]).
pub const ENV: &str = "STAT_TRACKER_HUD_OWN_HERO_RECOGNIZER";

/// Whether an [`ENV`] value turns the reader on: `on`, `1`, `true` or `yes`
/// after trimming, in any case. `None` and anything else is off.
pub fn enabled_from(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        ["on", "1", "true", "yes"]
            .iter()
            .any(|o| v.eq_ignore_ascii_case(o))
    })
}

/// Whether the reader runs. Off unless config `hud_own_hero_reader` or
/// [`ENV`] turns it on ([`Self::for_config`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudOwnHeroSetting {
    #[default]
    Off,
    On,
}

impl HudOwnHeroSetting {
    /// [`enabled_from`] of `s`: on or off.
    pub fn parse(s: &str) -> Self {
        if enabled_from(Some(s)) {
            Self::On
        } else {
            Self::Off
        }
    }

    /// An [`ENV`] value as an override: `None` when it is unset or blank,
    /// else [`Self::parse`] of it.
    pub fn override_of(value: Option<&str>) -> Option<Self> {
        value.filter(|v| !v.trim().is_empty()).map(Self::parse)
    }

    /// [`ENV`] of this process as an override ([`Self::override_of`]).
    pub fn env_override() -> Option<Self> {
        Self::override_of(std::env::var(ENV).ok().as_deref())
    }

    /// The setting the tracker runs: `env` when set, else config
    /// `hud_own_hero_reader`.
    pub fn for_config(hud_own_hero_reader: bool, env: Option<Self>) -> Self {
        env.unwrap_or(if hud_own_hero_reader {
            Self::On
        } else {
            Self::Off
        })
    }

    pub fn is_on(self) -> bool {
        self == Self::On
    }
}

/// Reference frame height the geometry was measured at. Bump
/// [`CACHE_FILE_VERSION`] if this changes.
pub const REF_HEIGHT: f32 = 1440.0;
/// Portrait crop at the reference: (x0, y0, x1, y1). Bump
/// [`CACHE_FILE_VERSION`] if this changes.
pub const REF_CROP: (f32, f32, f32, f32) = (70.0, 1200.0, 210.0, 1362.0);
/// Regular pointy-top hexagon centered at (139.5, 1284.0) with apothem
/// r = 55.5 px at the reference: a 4 px inset from the measured inner
/// border r = 59.5 px. Its circumradius is 2r / sqrt(3) = 64.086. Bump
/// [`CACHE_FILE_VERSION`] if this changes.
pub const REF_HEX: [(f32, f32); 6] = [
    (139.5, 1219.914),
    (195.0, 1251.957),
    (195.0, 1316.043),
    (139.5, 1348.086),
    (84.0, 1316.043),
    (84.0, 1251.957),
];
/// Template width in pixels.
pub const TPL_W: usize = 96;
/// Template height in pixels.
pub const TPL_H: usize = 112;

/// Lowest score a named hero may have.
pub const MIN_SCORE: f32 = 0.80;
/// Least lead of the named hero over the runner-up hero.
pub const MIN_MARGIN: f32 = 0.15;
/// [`HudPortraitCache::learn`] stores no new variant when an existing one
/// of the same hero scores at least this.
pub const SAME_VARIANT_SCORE: f32 = 0.92;
/// Most variants (skins) one hero may hold.
pub const MAX_VARIANTS_PER_HERO: usize = 40;
/// Lowest mean chroma of a live portrait.
pub const MIN_CHROMA: f32 = 15.0;
/// Lowest mean luma of a live portrait. Tab frames fail the chroma gate first.
pub const MIN_LUMA: f32 = 40.0;
/// Lowest luma standard deviation of a portrait with detail in it.
pub const MIN_LUMA_STD: f32 = 40.0;

/// A crop in frame pixels. Edges may be fractional.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropBox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// The portrait crop for a `w` x `h` frame: [`REF_CROP`] scaled by the
/// 16:9 game rect's height / 1440 and anchored at that rect's bottom-left
/// corner (`frame::geometry::game_rect_16_9`). A 16:9 frame's rect is the
/// whole frame. Non-16:9 placement is unmeasured on real captures; see the
/// module Geometry note.
pub fn crop_box(w: u32, h: u32) -> CropBox {
    let (gx, gy, _, gh) = crate::frame::geometry::game_rect_16_9(w, h);
    let s = gh as f32 / REF_HEIGHT;
    let (rx0, ry0, rx1, ry1) = REF_CROP;
    let bottom = (gy + gh) as f32;
    CropBox {
        x0: gx as f32 + rx0 * s,
        x1: gx as f32 + rx1 * s,
        y0: bottom - (REF_HEIGHT - ry0) * s,
        y1: bottom - (REF_HEIGHT - ry1) * s,
    }
}

/// Even-odd point in polygon test.
fn point_in_poly(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for (i, &(xi, yi)) in poly.iter().enumerate() {
        let (xj, yj) = poly[j];
        if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The fixed hexagon mask on the template, row-major, `true` inside:
/// each template pixel center mapped back to the reference crop and tested
/// against [`REF_HEX`].
pub fn hex_mask() -> Vec<bool> {
    let (rx0, ry0, rx1, ry1) = REF_CROP;
    let mut m = vec![false; TPL_W * TPL_H];
    for ty in 0..TPL_H {
        for tx in 0..TPL_W {
            let rx = rx0 + (tx as f32 + 0.5) * (rx1 - rx0) / TPL_W as f32;
            let ry = ry0 + (ty as f32 + 0.5) * (ry1 - ry0) / TPL_H as f32;
            m[ty * TPL_W + tx] = point_in_poly(rx, ry, &REF_HEX);
        }
    }
    m
}

/// Pixels inside [`hex_mask`] (5,054).
pub fn mask_pixel_count() -> usize {
    hex_mask().iter().filter(|&&b| b).count()
}

/// Area (box) resample of a fractional source rectangle into
/// [`TPL_W`] x [`TPL_H`] RGB. Parts of the box outside the frame count as
/// missing, not as black; a template pixel with no source pixel is 0.
fn area_resample(img: &RgbImage, b: &CropBox) -> Vec<f32> {
    let raw = img.as_raw();
    let width = img.width() as usize;
    let height = img.height() as usize;
    let px = |x: usize, y: usize, c: usize| raw[(y * width + x) * 3 + c] as f32;
    let mut out = vec![0f32; TPL_W * TPL_H * 3];
    let bw = b.x1 - b.x0;
    let bh = b.y1 - b.y0;
    for ty in 0..TPL_H {
        let sy0 = b.y0 + ty as f32 * bh / TPL_H as f32;
        let sy1 = b.y0 + (ty + 1) as f32 * bh / TPL_H as f32;
        let iy0 = sy0.floor().max(0.0) as usize;
        let iy1 = (sy1.ceil() as usize).min(height);
        for tx in 0..TPL_W {
            let sx0 = b.x0 + tx as f32 * bw / TPL_W as f32;
            let sx1 = b.x0 + (tx + 1) as f32 * bw / TPL_W as f32;
            let ix0 = sx0.floor().max(0.0) as usize;
            let ix1 = (sx1.ceil() as usize).min(width);
            let mut acc = [0f32; 3];
            let mut wsum = 0f32;
            for y in iy0..iy1 {
                let wy = (sy1.min(y as f32 + 1.0) - sy0.max(y as f32)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                for x in ix0..ix1 {
                    let wx = (sx1.min(x as f32 + 1.0) - sx0.max(x as f32)).max(0.0);
                    if wx <= 0.0 {
                        continue;
                    }
                    let w = wx * wy;
                    for (c, a) in acc.iter_mut().enumerate() {
                        *a += w * px(x, y, c);
                    }
                    wsum += w;
                }
            }
            let o = (ty * TPL_W + tx) * 3;
            if wsum > 0.0 {
                for (dst, a) in out[o..o + 3].iter_mut().zip(acc) {
                    *dst = a / wsum;
                }
            }
        }
    }
    out
}

/// One frame's portrait: the template, its masked pixels and the gate
/// signals. Its `Debug` prints the gate signals and vector lengths only.
#[derive(Clone)]
pub struct Portrait {
    /// The whole [`TPL_W`] x [`TPL_H`] RGB template, row-major.
    pub template: Vec<f32>,
    /// RGB of the pixels inside the mask, in mask order.
    pub masked: Vec<f32>,
    /// Mean of max minus min channel over the mask.
    pub mean_chroma: f32,
    /// Mean Rec.601 luma over the mask.
    pub mean_luma: f32,
    /// Standard deviation of that luma.
    pub luma_std: f32,
}

impl std::fmt::Debug for Portrait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Portrait")
            .field("mean_chroma", &self.mean_chroma)
            .field("mean_luma", &self.mean_luma)
            .field("luma_std", &self.luma_std)
            .field("template_len", &self.template.len())
            .field("masked_len", &self.masked.len())
            .finish()
    }
}

/// Crop the portrait of `img` ([`crop_box`]), resample it to the template,
/// keep the pixels inside `mask` ([`hex_mask`]) and compute the gate
/// signals. Private to this module: every caller passes [`hex_mask`] (the
/// cache's own mask or [`HudReader`]'s), so `mask` always holds [`TPL_W`]
/// x [`TPL_H`] entries (also checked in debug builds).
fn extract(img: &RgbImage, mask: &[bool]) -> Portrait {
    extract_box(img, mask, &crop_box(img.width(), img.height()))
}

/// [`extract`] of the crop `b` of `img`.
fn extract_box(img: &RgbImage, mask: &[bool], b: &CropBox) -> Portrait {
    debug_assert_eq!(mask.len(), TPL_W * TPL_H, "mask size");
    let template = area_resample(img, b);
    let mask = &mask[..mask.len().min(TPL_W * TPL_H)];
    let n = mask.iter().filter(|&&b| b).count();
    let mut masked = Vec::with_capacity(n * 3);
    let (mut chroma, mut luma_sum, mut luma_sq) = (0f32, 0f32, 0f32);
    for (&inside, px) in mask.iter().zip(template.as_chunks::<3>().0) {
        if !inside {
            continue;
        }
        let (r, g, b) = (px[0], px[1], px[2]);
        masked.extend_from_slice(&[r, g, b]);
        chroma += r.max(g).max(b) - r.min(g).min(b);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        luma_sum += l;
        luma_sq += l * l;
    }
    let nf = n.max(1) as f32;
    let mean_luma = luma_sum / nf;
    let var = (luma_sq / nf - mean_luma * mean_luma).max(0.0);
    Portrait {
        template,
        masked,
        mean_chroma: chroma / nf,
        mean_luma,
        luma_std: var.sqrt(),
    }
}

/// Reads the portrait corner of a frame on the poll loop's thread. The mask
/// is made once and shared, so a clone is cheap.
#[derive(Clone, Debug)]
pub struct HudReader {
    mask: Arc<[bool]>,
}

impl Default for HudReader {
    fn default() -> Self {
        Self {
            mask: hex_mask().into(),
        }
    }
}

/// [`HudReader::read`] could not read the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// A frame with no pixels where the portrait sits. Not a failure: such
    /// a frame shows no portrait.
    EmptyFrame,
    /// The read panicked. Caught: the poll tick goes on.
    Panicked,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ReadError::EmptyFrame => "an empty frame",
            ReadError::Panicked => "the portrait read failed",
        })
    }
}

impl HudReader {
    /// The portrait of `img` ([`extract`] with [`hex_mask`]). A panic in
    /// the read is caught and is an error, never a failed poll tick.
    pub fn read(&self, img: &RgbImage) -> Result<Portrait, ReadError> {
        if img.width() == 0 || img.height() == 0 {
            return Err(ReadError::EmptyFrame);
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| extract(img, &self.mask)))
            .map_err(|_| ReadError::Panicked)
    }

    /// [`Self::read`] of a captured frame in any pixel format. Only the
    /// whole pixels under [`crop_box`] are cut out and turned into RGB,
    /// never the whole frame, so this is cheap enough for the poll loop.
    pub fn read_frame(&self, frame: &image::DynamicImage) -> Result<Portrait, ReadError> {
        let (w, h) = (frame.width(), frame.height());
        let b = crop_box(w, h);
        let px = |v: f32, max: u32| (v.max(0.0) as u32).min(max);
        let (x0, y0) = (px(b.x0.floor(), w), px(b.y0.floor(), h));
        let (x1, y1) = (px(b.x1.ceil(), w), px(b.y1.ceil(), h));
        if x1 <= x0 || y1 <= y0 {
            return Err(ReadError::EmptyFrame);
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let sub = frame.crop_imm(x0, y0, x1 - x0, y1 - y0).to_rgb8();
            let (ox, oy) = (x0 as f32, y0 as f32);
            let inner = CropBox {
                x0: b.x0 - ox,
                y0: b.y0 - oy,
                x1: b.x1 - ox,
                y1: b.y1 - oy,
            };
            extract_box(&sub, &self.mask, &inner)
        }))
        .map_err(|_| ReadError::Panicked)
    }
}

/// Why a frame names no hero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    /// Mean chroma under [`GateConfig::min_chroma`]: grey, as when dead.
    GreyscaleOrDead,
    /// Mean luma under [`GateConfig::min_luma`]: a dim portrait.
    TooDim,
    /// Luma deviation under [`GateConfig::min_luma_std`]: no detail.
    LowContrast,
    /// The best hero scores under [`MatchConfig::min_score`].
    LowConfidence,
    /// The best hero leads the runner-up by less than
    /// [`MatchConfig::min_margin`].
    LowMargin,
    /// Nothing learned yet.
    EmptyCache,
}

/// Gate thresholds on [`Portrait`] signals.
#[derive(Clone, Debug, PartialEq)]
pub struct GateConfig {
    /// Reject when mean chroma is below this.
    pub min_chroma: f32,
    /// Reject when mean luma is below this.
    pub min_luma: f32,
    /// Reject when the luma standard deviation is below this.
    pub min_luma_std: f32,
}

impl Default for GateConfig {
    fn default() -> Self {
        Self {
            min_chroma: MIN_CHROMA,
            min_luma: MIN_LUMA,
            min_luma_std: MIN_LUMA_STD,
        }
    }
}

/// The gate: chroma first, then luma, then luma deviation. `None` passes.
pub fn gate_reason(p: &Portrait, g: &GateConfig) -> Option<RejectReason> {
    if p.mean_chroma < g.min_chroma {
        Some(RejectReason::GreyscaleOrDead)
    } else if p.mean_luma < g.min_luma {
        Some(RejectReason::TooDim)
    } else if p.luma_std < g.min_luma_std {
        Some(RejectReason::LowContrast)
    } else {
        None
    }
}

/// Match and learn thresholds.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchConfig {
    pub min_score: f32,
    pub min_margin: f32,
    /// [`HudPortraitCache::learn`] keeps an existing variant of the same
    /// hero that scores at least this, instead of adding one.
    pub same_variant_score: f32,
    /// Most variants per hero. Learning never goes over
    /// [`MAX_VARIANTS_PER_HERO`], even when this is set higher.
    pub max_variants_per_hero: usize,
    pub gate: GateConfig,
}

impl Default for MatchConfig {
    fn default() -> Self {
        Self {
            min_score: MIN_SCORE,
            min_margin: MIN_MARGIN,
            same_variant_score: SAME_VARIANT_SCORE,
            max_variants_per_hero: MAX_VARIANTS_PER_HERO,
            gate: GateConfig::default(),
        }
    }
}

/// Zero-mean, unit-norm copy, so NCC is a dot product. Accumulated in `f64`
/// so a constant vector always becomes all zeros (even for non-integer
/// constants like `42.3`).
pub fn normalize(v: &[f32]) -> Vec<f32> {
    if v.is_empty() {
        return Vec::new();
    }
    let n = v.len() as f64;
    let mean = v.iter().map(|&x| f64::from(x)).sum::<f64>() / n;
    let centered: Vec<f64> = v.iter().map(|&x| f64::from(x) - mean).collect();
    let norm = centered.iter().map(|&x| x * x).sum::<f64>().sqrt();
    if norm > 1e-6 {
        centered.into_iter().map(|x| (x / norm) as f32).collect()
    } else {
        vec![0.0; v.len()]
    }
}

/// Dot product of two [`normalize`]d vectors.
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| f64::from(x) * f64::from(y))
        .sum::<f64>() as f32
}

/// Normalised cross correlation of two vectors of the same length: 1 for
/// the same picture under any gain and offset, 0 against a constant.
pub fn ncc(a: &[f32], b: &[f32]) -> f32 {
    dot(&normalize(a), &normalize(b))
}

/// One frame's verdict.
#[derive(Clone, Debug, PartialEq)]
pub enum HudMatch {
    /// A hero is named. `margin` is `score` minus the runner-up hero's
    /// score, or `score + 1` when only one hero is learned.
    Matched {
        hero_id: String,
        score: f32,
        margin: f32,
        runner_up: Option<(String, f32)>,
    },
    /// No hero is named. The best hero and score are kept when matching ran
    /// (not after a gate reject or on an empty cache).
    Rejected {
        reason: RejectReason,
        best_score: Option<f32>,
        best_hero: Option<String>,
    },
}

impl HudMatch {
    /// The named hero, if any.
    pub fn hero(&self) -> Option<&str> {
        match self {
            HudMatch::Matched { hero_id, .. } => Some(hero_id),
            HudMatch::Rejected { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cache;
#[cfg(test)]
mod tests_edge;
#[cfg(test)]
mod tests_shots;
#[cfg(test)]
mod tests_wiring;
