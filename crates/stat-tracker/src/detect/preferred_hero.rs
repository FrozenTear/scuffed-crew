//! Pre-ban preferred-hero screen (`SELECT A PREFERRED HERO`), shown between
//! map vote and hero ban in competitive matches. Pixel/layout check only, no
//! OCR, so it works across client languages, resolutions, and UI scales.
//!
//! All geometry is expressed as shares of the centered 16:9 game area
//! ([`crate::frame::geometry::game_rect_16_9`]).
//!
//! Hybrid detector (`cand_D2_hybrid_dimmed`):
//! - Dark navy/indigo top and bottom chrome, with a dimmed-overlay fallback
//!   when the `N`-key endorsement overlay darkens the header.
//! - Center-only HeroBan red-accent veto that skips top-right map flags.
//! - Three universal 16x16 role-icon NCC templates (tank, damage, support).
//! - Row-0 hero portrait grid: cool-dark vertical gutters and nameplate
//!   contrast above any initial-entry cyan banner.

use image::RgbImage;

use super::role_icons::{
    NORM_DMG, NORM_SUP, NORM_TANK, TMPL_DMG, TMPL_SUP, TMPL_TANK, best_role_ncc,
};
use crate::frame::geometry::game_rect_16_9;

/// Pixel-scan stride for area ratio boxes.
const STRIDE: usize = 2;
/// Stride for the dimmed-overlay mean R/B fallback.
const DIMMED_STRIDE: usize = 4;

/// Top header band (above the centered title).
const TOP_NAVY_BOX: [f32; 4] = [0.0, 0.0, 1.0, 0.14];
/// Lower margins flanking the bottom-center READY button. Normal chrome
/// requires these bands. The dimmed-overlay fallback accepts a frame from
/// the top-band mean R/B only and does not re-check bottom navy.
const BOTTOM_LEFT_NAVY_BOX: [f32; 4] = [0.04, 0.85, 0.38, 0.95];
const BOTTOM_RIGHT_NAVY_BOX: [f32; 4] = [0.62, 0.85, 0.96, 0.95];

/// Center-only top-sixth red-accent veto. Skips the top-right map-flag
/// corner (for example Lijiang Tower) that previously vetoed real frames.
/// The same box is used by [`has_dark_navy_chrome`] on the OCR fallback, so
/// a top-right map flag no longer vetoes that path either.
const BAN_RED_BOX: [f32; 4] = [0.15, 0.0, 0.82, 1.0 / 6.0];
/// Centered title band for the HeroBan red-accent veto.
const TITLE_RED_BOX: [f32; 4] = [0.08, 0.08, 0.92, 0.24];

/// Role-icon centers in 16:9 game coordinates.
const TANK_ICON: (f32, f32) = (0.1935, 0.2865);
const DMG_ICON: (f32, f32) = (0.3801, 0.2870);
const SUP_ICON: (f32, f32) = (0.6503, 0.2874);

/// Vertical cool-dark gutters between the three role portrait grids.
const GUTTER_BOXES: [[f32; 4]; 4] = [
    [0.357, 0.305, 0.372, 0.415],
    [0.628, 0.305, 0.642, 0.415],
    [0.166, 0.305, 0.183, 0.415],
    [0.818, 0.305, 0.850, 0.415],
];
/// Role columns used for Row-0 nameplate-vs-gap contrast.
const ROLE_COLUMNS: [(f32, f32); 3] = [(0.190, 0.352), (0.377, 0.622), (0.647, 0.810)];
const NAMEPLATE_Y: (f32, f32) = (0.375, 0.398);
const GAP_Y: (f32, f32) = (0.401, 0.406);

/// Minimum dark navy/indigo share in the top band.
pub const TOP_NAVY_MIN: f32 = 0.40;
/// Minimum dark navy/indigo share in each bottom flanking margin.
pub const BOTTOM_NAVY_MIN: f32 = 0.50;
/// Dimmed-overlay fallback ceilings and blue-red gap on the top band.
const DIMMED_MEAN_R_MAX: f32 = 25.0;
const DIMMED_MEAN_B_MAX: f32 = 55.0;
const DIMMED_MEAN_BR_MIN: f32 = 4.0;

/// HeroBan red-accent ceiling in the center-only top band.
pub const BAN_RED_MAX: f32 = 0.003;
/// Red-accent ceiling in the title band.
const TITLE_RED_MAX: f32 = 0.005;

/// At least two of three role icons must be this strong.
const ROLE_NCC_MID_MIN: f32 = 0.80;
/// The weakest role icon must still be above garbage.
const ROLE_NCC_MIN_MIN: f32 = 0.35;

/// Minimum cool-dark share in every Row-0 vertical gutter.
const GUTTER_COOL_DARK_MIN: f32 = 0.80;
/// Minimum nameplate-minus-gap luma contrast in at least one role column.
const ROW0_CONTRAST_MIN: f32 = 18.0;
/// Gap strip must stay this dark for the contrast check to count.
const ROW0_GAP_LUMA_MAX: f32 = 60.0;

/// Layout/color/geometry measurements for the pre-ban Preferred Hero screen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PreferredHeroScores {
    /// Dark navy/indigo share in the top header band.
    pub top_navy: f32,
    /// Dark navy/indigo share in the bottom-left and bottom-right margins.
    pub bottom_navy_left: f32,
    pub bottom_navy_right: f32,
    /// Mean red in the top header band (dimmed-overlay fallback).
    pub dimmed_top_mean_r: f32,
    /// Mean blue in the top header band (dimmed-overlay fallback).
    pub dimmed_top_mean_b: f32,
    /// Bright-red share in the center-only top band (HeroBan veto).
    pub ban_red: f32,
    /// Bright-red share in the title band (HeroBan veto).
    pub title_red: f32,
    /// Role-icon NCC scores: tank, damage, support.
    pub role_icon_ncc: [f32; 3],
    /// Lowest cool-dark share across the four Row-0 vertical gutters.
    pub min_gutter_cool_dark: f32,
    /// Best Row-0 nameplate-minus-gap luma contrast among columns whose gap
    /// stays below [`ROW0_GAP_LUMA_MAX`].
    pub best_row0_contrast: f32,
}

impl PreferredHeroScores {
    /// Lower of the two bottom navy flanking margins.
    pub fn bottom_navy(&self) -> f32 {
        self.bottom_navy_left.min(self.bottom_navy_right)
    }

    /// Normal navy chrome, or the dimmed-overlay fallback on the top band.
    pub fn has_navy_chrome(&self) -> bool {
        let normal = self.top_navy >= TOP_NAVY_MIN && self.bottom_navy() >= BOTTOM_NAVY_MIN;
        let dimmed = self.dimmed_top_mean_r < DIMMED_MEAN_R_MAX
            && self.dimmed_top_mean_b < DIMMED_MEAN_B_MAX
            && (self.dimmed_top_mean_b - self.dimmed_top_mean_r) >= DIMMED_MEAN_BR_MIN;
        normal || dimmed
    }

    /// Center-only HeroBan red veto.
    pub fn has_ban_red_veto(&self) -> bool {
        self.ban_red >= BAN_RED_MAX || self.title_red >= TITLE_RED_MAX
    }

    /// At least two role icons strong, and the third not garbage.
    pub fn has_role_icons(&self) -> bool {
        let mut ncc = self.role_icon_ncc;
        ncc.sort_by(|a, b| a.total_cmp(b));
        ncc[1] >= ROLE_NCC_MID_MIN && ncc[0] >= ROLE_NCC_MIN_MIN
    }

    /// Row-0 gutters and nameplate contrast.
    pub fn has_row0_grid(&self) -> bool {
        self.min_gutter_cool_dark >= GUTTER_COOL_DARK_MIN
            && self.best_row0_contrast >= ROW0_CONTRAST_MIN
    }

    /// Whether the layout/color/geometry measurements identify PreferredHero.
    pub fn is_preferred_hero(&self) -> bool {
        self.has_navy_chrome()
            && !self.has_ban_red_veto()
            && self.has_role_icons()
            && self.has_row0_grid()
    }
}

fn is_navy([r, g, b]: [u8; 3]) -> bool {
    r < 65 && g < 75 && (26..=135).contains(&b) && (i16::from(b) - i16::from(r)) >= 10 && b >= g
}

fn is_red_accent([r, g, b]: [u8; 3]) -> bool {
    r > 150 && g < 80 && b < 80
}

fn is_cool_dark([r, g, b]: [u8; 3]) -> bool {
    r < 65 && g < 75 && b <= 135 && (i16::from(b) - i16::from(r)) >= 4 && b >= g
}

fn rgb_luma([r, g, b]: [u8; 3]) -> f32 {
    (f32::from(r) + f32::from(g) + f32::from(b)) / 3.0
}

struct Area {
    gx: u32,
    gy: u32,
    gw: u32,
    gh: u32,
}

impl Area {
    fn from_rgb(rgb: &RgbImage) -> Option<Self> {
        let (w, h) = rgb.dimensions();
        let (gx, gy, gw, gh) = game_rect_16_9(w, h);
        if gw < 32 || gh < 18 {
            return None;
        }
        Some(Self { gx, gy, gw, gh })
    }

    fn x(&self, share: f32) -> u32 {
        self.gx + (share.clamp(0.0, 1.0) * self.gw as f32) as u32
    }

    fn y(&self, share: f32) -> u32 {
        self.gy + (share.clamp(0.0, 1.0) * self.gh as f32) as u32
    }

    fn share(&self, rgb: &RgbImage, b: [f32; 4], hit: fn([u8; 3]) -> bool) -> f32 {
        self.share_stride(rgb, b, STRIDE, hit)
    }

    fn share_stride(
        &self,
        rgb: &RgbImage,
        b: [f32; 4],
        stride: usize,
        hit: fn([u8; 3]) -> bool,
    ) -> f32 {
        let x0 = self.x(b[0]);
        let x1 = self.x(b[2]).min(rgb.width());
        let y0 = self.y(b[1]);
        let y1 = self.y(b[3]).min(rgb.height());
        let (mut n, mut total) = (0u32, 0u32);
        for y in (y0..y1).step_by(stride) {
            for x in (x0..x1).step_by(stride) {
                total += 1;
                n += u32::from(hit(rgb.get_pixel(x, y).0));
            }
        }
        if total == 0 {
            0.0
        } else {
            n as f32 / total as f32
        }
    }

    fn mean_rb(&self, rgb: &RgbImage, b: [f32; 4], stride: usize) -> (f32, f32) {
        let x0 = self.x(b[0]);
        let x1 = self.x(b[2]).min(rgb.width());
        let y0 = self.y(b[1]);
        let y1 = self.y(b[3]).min(rgb.height());
        let (mut sum_r, mut sum_b, mut total) = (0u32, 0u32, 0u32);
        for y in (y0..y1).step_by(stride) {
            for x in (x0..x1).step_by(stride) {
                let [r, _, b] = rgb.get_pixel(x, y).0;
                sum_r += u32::from(r);
                sum_b += u32::from(b);
                total += 1;
            }
        }
        if total == 0 {
            (0.0, 0.0)
        } else {
            (sum_r as f32 / total as f32, sum_b as f32 / total as f32)
        }
    }

    fn mean_luma(&self, rgb: &RgbImage, b: [f32; 4], stride: usize) -> f32 {
        let x0 = self.x(b[0]);
        let x1 = self.x(b[2]).min(rgb.width());
        let y0 = self.y(b[1]);
        let y1 = self.y(b[3]).min(rgb.height());
        let mut sum = 0.0f32;
        let mut total = 0u32;
        for y in (y0..y1).step_by(stride) {
            for x in (x0..x1).step_by(stride) {
                sum += rgb_luma(rgb.get_pixel(x, y).0);
                total += 1;
            }
        }
        if total == 0 { 0.0 } else { sum / total as f32 }
    }

    fn min_gutter_cool_dark(&self, rgb: &RgbImage) -> f32 {
        GUTTER_BOXES
            .iter()
            .map(|&b| self.share(rgb, b, is_cool_dark))
            .fold(1.0f32, f32::min)
    }

    fn best_row0_contrast(&self, rgb: &RgbImage) -> f32 {
        let mut best = 0.0f32;
        for &(xa, xb) in &ROLE_COLUMNS {
            let nameplate = self.mean_luma(rgb, [xa, NAMEPLATE_Y.0, xb, NAMEPLATE_Y.1], 2);
            let gap = self.mean_luma(rgb, [xa, GAP_Y.0, xb, GAP_Y.1], 1);
            if gap < ROW0_GAP_LUMA_MAX {
                let contrast = nameplate - gap;
                if contrast > best {
                    best = contrast;
                }
            }
        }
        best
    }
}

fn role_icon_nccs(rgb: &RgbImage) -> [f32; 3] {
    [
        best_role_ncc(rgb, TANK_ICON.0, TANK_ICON.1, &TMPL_TANK, NORM_TANK),
        best_role_ncc(rgb, DMG_ICON.0, DMG_ICON.1, &TMPL_DMG, NORM_DMG),
        best_role_ncc(rgb, SUP_ICON.0, SUP_ICON.1, &TMPL_SUP, NORM_SUP),
    ]
}

/// Measure all PreferredHero layout/color/geometry signals on `rgb` without OCR.
pub fn scores(rgb: &RgbImage) -> PreferredHeroScores {
    let Some(area) = Area::from_rgb(rgb) else {
        return PreferredHeroScores::default();
    };
    let (dimmed_top_mean_r, dimmed_top_mean_b) = area.mean_rb(rgb, TOP_NAVY_BOX, DIMMED_STRIDE);
    PreferredHeroScores {
        top_navy: area.share(rgb, TOP_NAVY_BOX, is_navy),
        bottom_navy_left: area.share(rgb, BOTTOM_LEFT_NAVY_BOX, is_navy),
        bottom_navy_right: area.share(rgb, BOTTOM_RIGHT_NAVY_BOX, is_navy),
        dimmed_top_mean_r,
        dimmed_top_mean_b,
        ban_red: area.share(rgb, BAN_RED_BOX, is_red_accent),
        title_red: area.share(rgb, TITLE_RED_BOX, is_red_accent),
        role_icon_ncc: role_icon_nccs(rgb),
        min_gutter_cool_dark: area.min_gutter_cool_dark(rgb),
        best_row0_contrast: area.best_row0_contrast(rgb),
    }
}

/// Fast pixel/layout check for the pre-ban Preferred Hero screen (no OCR).
/// Short-circuits on the cheap navy/red chrome gates before scoring role
/// icons or the Row-0 grid so non-matching gameplay frames cost almost nothing.
pub fn is_preferred_hero(rgb: &RgbImage) -> bool {
    let Some(area) = Area::from_rgb(rgb) else {
        return false;
    };
    let top_navy = area.share(rgb, TOP_NAVY_BOX, is_navy);
    // Bottom navy is only needed for the normal chrome path. When top navy
    // already failed, the dimmed fallback decides and those scans can wait.
    let (bottom_navy_left, bottom_navy_right) = if top_navy >= TOP_NAVY_MIN {
        (
            area.share(rgb, BOTTOM_LEFT_NAVY_BOX, is_navy),
            area.share(rgb, BOTTOM_RIGHT_NAVY_BOX, is_navy),
        )
    } else {
        (0.0, 0.0)
    };
    let (dimmed_top_mean_r, dimmed_top_mean_b) =
        if top_navy >= TOP_NAVY_MIN && bottom_navy_left.min(bottom_navy_right) >= BOTTOM_NAVY_MIN {
            (0.0, 0.0)
        } else {
            area.mean_rb(rgb, TOP_NAVY_BOX, DIMMED_STRIDE)
        };
    let navy = PreferredHeroScores {
        top_navy,
        bottom_navy_left,
        bottom_navy_right,
        dimmed_top_mean_r,
        dimmed_top_mean_b,
        ..PreferredHeroScores::default()
    };
    if !navy.has_navy_chrome() {
        return false;
    }
    let ban_red = area.share(rgb, BAN_RED_BOX, is_red_accent);
    if ban_red >= BAN_RED_MAX {
        return false;
    }
    let title_red = area.share(rgb, TITLE_RED_BOX, is_red_accent);
    if title_red >= TITLE_RED_MAX {
        return false;
    }
    let role_icon_ncc = role_icon_nccs(rgb);
    let min_gutter_cool_dark = area.min_gutter_cool_dark(rgb);
    let best_row0_contrast = area.best_row0_contrast(rgb);
    PreferredHeroScores {
        top_navy,
        bottom_navy_left,
        bottom_navy_right,
        dimmed_top_mean_r,
        dimmed_top_mean_b,
        ban_red,
        title_red,
        role_icon_ncc,
        min_gutter_cool_dark,
        best_row0_contrast,
    }
    .is_preferred_hero()
}

/// Whether `rgb` has the dark navy/indigo top and bottom chrome (without
/// HeroBan red accents) that distinguishes pre-ban PreferredHero from post-ban
/// HeroSelect's bright 3D stage background.
///
/// Unlike [`is_preferred_hero`], this OCR fallback still requires normal top
/// and bottom navy. There is no dimmed-overlay path here, so a heavily
/// dimmed N-key overlay that misses the layout check can fall through to
/// Hero Select.
pub fn has_dark_navy_chrome(rgb: &RgbImage) -> bool {
    let Some(area) = Area::from_rgb(rgb) else {
        return false;
    };
    area.share(rgb, TOP_NAVY_BOX, is_navy) >= TOP_NAVY_MIN
        && area.share(rgb, BOTTOM_LEFT_NAVY_BOX, is_navy) >= BOTTOM_NAVY_MIN
        && area.share(rgb, BOTTOM_RIGHT_NAVY_BOX, is_navy) >= BOTTOM_NAVY_MIN
        && area.share(rgb, BAN_RED_BOX, is_red_accent) < BAN_RED_MAX
}

#[cfg(test)]
#[path = "tests_preferred_hero.rs"]
mod tests_preferred_hero;
