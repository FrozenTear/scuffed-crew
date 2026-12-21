//! Pre-ban preferred-hero screen (`SELECT A PREFERRED HERO`), shown between
//! map vote and hero ban in competitive matches. Pixel/layout check only, no
//! OCR, so it works across client languages, resolutions, and UI scales.
//!
//! All geometry is expressed as shares of the centered 16:9 game area
//! ([`crate::frame::geometry::game_rect_16_9`]).
//!
//! Visual layout (2560x1440 reference):
//! - Dark navy/indigo full-screen background (top header band and bottom chrome
//!   margins flanking the READY button), unlike post-ban HeroSelect which has a
//!   bright 3D map/hero-stage background and a horizontal hero strip along the
//!   bottom.
//! - Top-center title flanked by symmetric horizontal orange accent bars, with
//!   no HeroBan bright-red header accent in the top sixth or title band.
//! - Middle playfield with three hero portrait grids (non-role grids dimmed),
//!   producing color variance well above flat dark screens.
//! - Bottom-center brown/orange READY button.
//! - On initial entry, a bright cyan horizontal banner may briefly overlay the
//!   center of the hero grids.

use image::RgbImage;

use crate::frame::geometry::game_rect_16_9;

/// Pixel-scan stride for area ratio boxes.
const STRIDE: usize = 2;

/// Top header band (above the centered title and orange accent bars).
const TOP_NAVY_BOX: [f32; 4] = [0.0, 0.0, 1.0, 0.14];
/// Lower margins flanking the bottom-center READY button. On post-ban
/// HeroSelect this vertical band (`y: 0.85..0.95`) is occupied by the
/// horizontal hero portrait strip rather than solid dark navy chrome.
const BOTTOM_LEFT_NAVY_BOX: [f32; 4] = [0.04, 0.85, 0.38, 0.95];
const BOTTOM_RIGHT_NAVY_BOX: [f32; 4] = [0.62, 0.85, 0.96, 0.95];

/// Top sixth red-accent veto band (matches `match_start::ban_ratios`).
const BAN_RED_BOX: [f32; 4] = [0.0, 0.0, 1.0, 1.0 / 6.0];
/// Centered title band for red-accent veto and horizontal orange accent bars.
const TITLE_BAND_Y: (f32, f32) = (0.08, 0.24);
const TITLE_RED_BOX: [f32; 4] = [0.08, TITLE_BAND_Y.0, 0.92, TITLE_BAND_Y.1];
/// Left and right horizontal search spans for the orange flanking accent bars.
const ORANGE_LEFT_X: (f32, f32) = (0.06, 0.45);
const ORANGE_RIGHT_X: (f32, f32) = (0.55, 0.94);
/// Maximum vertical offset (share of game height) between the left and right
/// flanking orange accent bars.
const ORANGE_BAR_LEVEL: f32 = 0.03;

/// Bottom-center brown/orange READY button region.
const READY_BUTTON_BOX: [f32; 4] = [0.41, 0.85, 0.59, 0.96];

/// Middle hero-portrait grid region (excludes the dimmed right-side ban-vote
/// column and top/bottom chrome).
const MID_GRID_BOX: [f32; 4] = [0.10, 0.25, 0.84, 0.83];

/// Initial-entry bright cyan horizontal overlay banner region.
const CYAN_BANNER_BOX: [f32; 4] = [0.12, 0.38, 0.88, 0.62];

/// Minimum dark navy/indigo share in the top band.
pub const TOP_NAVY_MIN: f32 = 0.40;
/// Minimum dark navy/indigo share in each bottom flanking margin.
pub const BOTTOM_NAVY_MIN: f32 = 0.50;
/// Stronger navy thresholds used when the READY button is not warm orange
/// (for example after the player clicks READY).
const STRONG_TOP_NAVY_MIN: f32 = 0.50;
const STRONG_BOTTOM_NAVY_MIN: f32 = 0.55;

/// HeroBan red-accent ceiling in the top sixth (same cutoff as HeroBan gate).
pub const BAN_RED_MAX: f32 = 0.003;
/// Red-accent ceiling in the title band.
const TITLE_RED_MAX: f32 = 0.005;

/// Minimum color variance across the middle playfield.
pub const MID_VARIANCE_MIN: f64 = 800.0;

/// Minimum flanking orange accent bar run (share of game width) on each side
/// when paired with the bottom-center warm READY button.
pub const ORANGE_BAR_MIN: f32 = 0.015;
/// Minimum flanking orange accent bar run (share of game width) on each side
/// when confirming without the READY button color (post-READY click).
const STRONG_ORANGE_BAR_MIN: f32 = 0.030;
/// Minimum warm brown/orange pixel share in the READY button region.
pub const READY_BUTTON_MIN: f32 = 0.10;

/// Minimum overall cyan share and peak single-row cyan share in the center
/// banner box for the initial-entry cyan wipe banner.
pub const CYAN_BANNER_MIN: f32 = 0.12;
pub const CYAN_PEAK_ROW_MIN: f32 = 0.40;

/// Layout/color/geometry measurements for the pre-ban Preferred Hero screen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PreferredHeroScores {
    /// Dark navy/indigo share in the top header band.
    pub top_navy: f32,
    /// Dark navy/indigo share in the bottom-left and bottom-right margins.
    pub bottom_navy_left: f32,
    pub bottom_navy_right: f32,
    /// Bright-red share in the top sixth (HeroBan veto).
    pub ban_red: f32,
    /// Bright-red share in the title band (HeroBan veto).
    pub title_red: f32,
    /// Best level horizontal orange bar span (share of game width) on each side.
    pub orange_bar_span: f32,
    /// Warm brown/orange pixel share in the bottom-center READY button box.
    pub ready_button: f32,
    /// Color variance across the middle hero-grid region.
    pub mid_variance: f64,
    /// Overall bright-cyan share in the center overlay band.
    pub cyan_banner: f32,
    /// Highest single-row bright-cyan share across the center overlay band.
    pub cyan_peak_row: f32,
}

impl PreferredHeroScores {
    /// Lower of the two bottom navy flanking margins.
    pub fn bottom_navy(&self) -> f32 {
        self.bottom_navy_left.min(self.bottom_navy_right)
    }

    /// Dark navy/indigo top and bottom chrome with no HeroBan red accent.
    pub fn has_navy_chrome(&self) -> bool {
        self.top_navy >= TOP_NAVY_MIN
            && self.bottom_navy() >= BOTTOM_NAVY_MIN
            && self.ban_red < BAN_RED_MAX
            && self.title_red < TITLE_RED_MAX
    }

    /// Steady screen chrome: flanking orange title bars plus bottom READY button.
    pub fn has_steady_chrome(&self) -> bool {
        self.orange_bar_span >= ORANGE_BAR_MIN && self.ready_button >= READY_BUTTON_MIN
    }

    /// Post-READY state where the button color may change but strong navy chrome
    /// and clear symmetric orange flanking bars remain.
    pub fn has_strong_orange_bars(&self) -> bool {
        self.top_navy >= STRONG_TOP_NAVY_MIN
            && self.bottom_navy() >= STRONG_BOTTOM_NAVY_MIN
            && self.orange_bar_span >= STRONG_ORANGE_BAR_MIN
    }

    /// Initial-entry bright cyan horizontal banner overlaying the center grids.
    pub fn has_entry_banner(&self) -> bool {
        self.cyan_banner >= CYAN_BANNER_MIN && self.cyan_peak_row >= CYAN_PEAK_ROW_MIN
    }

    /// Whether the layout/color/geometry measurements identify PreferredHero.
    pub fn is_preferred_hero(&self) -> bool {
        self.has_navy_chrome()
            && self.mid_variance >= MID_VARIANCE_MIN
            && (self.has_steady_chrome()
                || self.has_strong_orange_bars()
                || self.has_entry_banner())
    }
}

fn is_navy_indigo([r, g, b]: [u8; 3]) -> bool {
    r < 65 && g < 75 && (26..=135).contains(&b) && (i16::from(b) - i16::from(r)) >= 10 && b >= g
}

fn is_red_accent([r, g, b]: [u8; 3]) -> bool {
    r > 150 && g < 80 && b < 80
}

fn is_orange_accent([r, g, b]: [u8; 3]) -> bool {
    r >= 135
        && (60..=210).contains(&g)
        && b <= 105
        && (i16::from(r) - i16::from(b)) >= 65
        && (i16::from(r) - i16::from(g)) >= 12
        && (i16::from(g) - i16::from(b)) >= 18
}

fn is_warm_button([r, g, b]: [u8; 3]) -> bool {
    r >= 85
        && g >= 40
        && b <= 115
        && r > g
        && g > b
        && (i16::from(r) - i16::from(b)) >= 28
        && (i16::from(r) - i16::from(g)) >= 10
}

fn is_cyan_banner([r, g, b]: [u8; 3]) -> bool {
    b >= 170
        && g >= 145
        && r <= 145
        && (i16::from(b) - i16::from(r)) >= 60
        && (i16::from(g) - i16::from(r)) >= 40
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
        let x0 = self.x(b[0]);
        let x1 = self.x(b[2]).min(rgb.width());
        let y0 = self.y(b[1]);
        let y1 = self.y(b[3]).min(rgb.height());
        let (mut n, mut total) = (0u32, 0u32);
        for y in (y0..y1).step_by(STRIDE) {
            for x in (x0..x1).step_by(STRIDE) {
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

    /// Longest contiguous run of warm-orange samples on row `y` across `x0..x1`
    /// (tolerating a single non-orange sample gap for anti-aliasing), returned
    /// as a share of `self.gw`.
    fn row_orange_run(&self, rgb: &RgbImage, y: u32, x0: u32, x1: u32) -> f32 {
        let mut best = 0u32;
        let mut cur = 0u32;
        let mut gap = 0u32;
        for x in (x0..x1).step_by(STRIDE) {
            if is_orange_accent(rgb.get_pixel(x, y).0) {
                cur += 1;
                gap = 0;
                if cur > best {
                    best = cur;
                }
            } else if cur > 0 && gap == 0 {
                gap = 1;
            } else {
                cur = 0;
                gap = 0;
            }
        }
        (best * STRIDE as u32) as f32 / self.gw as f32
    }

    /// Largest symmetric orange bar span (min of left and right runs) whose
    /// rows sit within [`ORANGE_BAR_LEVEL`] of each other vertically.
    fn symmetric_orange_bar_span(&self, rgb: &RgbImage) -> f32 {
        let y0 = self.y(TITLE_BAND_Y.0);
        let y1 = self.y(TITLE_BAND_Y.1).min(rgb.height());
        if y1 <= y0 {
            return 0.0;
        }
        let lx0 = self.x(ORANGE_LEFT_X.0);
        let lx1 = self.x(ORANGE_LEFT_X.1).min(rgb.width());
        let rx0 = self.x(ORANGE_RIGHT_X.0);
        let rx1 = self.x(ORANGE_RIGHT_X.1).min(rgb.width());

        let rows = (y1 - y0) as usize;
        let mut left = Vec::with_capacity(rows);
        let mut right = Vec::with_capacity(rows);
        for y in y0..y1 {
            left.push(self.row_orange_run(rgb, y, lx0, lx1));
            right.push(self.row_orange_run(rgb, y, rx0, rx1));
        }

        let tol = ((ORANGE_BAR_LEVEL * self.gh as f32).round() as usize).max(1);
        let mut best = 0.0f32;
        for (i, &l) in left.iter().enumerate() {
            if l <= best {
                continue;
            }
            let lo = i.saturating_sub(tol);
            let hi = (i + tol).min(rows - 1);
            let mut r_max = 0.0f32;
            for &r in &right[lo..=hi] {
                if r > r_max {
                    r_max = r;
                }
            }
            let pair = l.min(r_max);
            if pair > best {
                best = pair;
            }
        }
        best
    }

    fn cyan_banner_stats(&self, rgb: &RgbImage) -> (f32, f32) {
        let x0 = self.x(CYAN_BANNER_BOX[0]);
        let x1 = self.x(CYAN_BANNER_BOX[2]).min(rgb.width());
        let y0 = self.y(CYAN_BANNER_BOX[1]);
        let y1 = self.y(CYAN_BANNER_BOX[3]).min(rgb.height());
        let (mut total_hits, mut total_samples) = (0u32, 0u32);
        let mut peak_row = 0.0f32;
        for y in (y0..y1).step_by(STRIDE) {
            let (mut row_hits, mut row_samples) = (0u32, 0u32);
            for x in (x0..x1).step_by(STRIDE) {
                row_samples += 1;
                row_hits += u32::from(is_cyan_banner(rgb.get_pixel(x, y).0));
            }
            if row_samples > 0 {
                let share = row_hits as f32 / row_samples as f32;
                if share > peak_row {
                    peak_row = share;
                }
                total_hits += row_hits;
                total_samples += row_samples;
            }
        }
        let overall = if total_samples == 0 {
            0.0
        } else {
            total_hits as f32 / total_samples as f32
        };
        (overall, peak_row)
    }

    fn mid_variance(&self, rgb: &RgbImage) -> f64 {
        let x0 = self.x(MID_GRID_BOX[0]);
        let x1 = self.x(MID_GRID_BOX[2]).min(rgb.width());
        let y0 = self.y(MID_GRID_BOX[1]);
        let y1 = self.y(MID_GRID_BOX[3]).min(rgb.height());
        let bw = x1.saturating_sub(x0);
        let bh = y1.saturating_sub(y0);
        if bw < 30 || bh < 16 {
            return 0.0;
        }
        let step_x = (bw / 30).max(1);
        let step_y = (bh / 16).max(1);
        let mut colors = Vec::with_capacity(30 * 16);
        for sy in 0..16 {
            let y = y0 + sy * step_y;
            if y >= y1 {
                break;
            }
            for sx in 0..30 {
                let x = x0 + sx * step_x;
                if x >= x1 {
                    break;
                }
                colors.push(rgb.get_pixel(x, y).0);
            }
        }
        if colors.len() < 64 {
            return 0.0;
        }
        let n = colors.len() as f64;
        let avg_r = colors.iter().map(|c| c[0] as f64).sum::<f64>() / n;
        let avg_g = colors.iter().map(|c| c[1] as f64).sum::<f64>() / n;
        let avg_b = colors.iter().map(|c| c[2] as f64).sum::<f64>() / n;
        colors
            .iter()
            .map(|c| {
                let dr = c[0] as f64 - avg_r;
                let dg = c[1] as f64 - avg_g;
                let db = c[2] as f64 - avg_b;
                dr * dr + dg * dg + db * db
            })
            .sum::<f64>()
            / n
    }
}

/// Measure all PreferredHero layout/color/geometry signals on `rgb` without OCR.
pub fn scores(rgb: &RgbImage) -> PreferredHeroScores {
    let Some(area) = Area::from_rgb(rgb) else {
        return PreferredHeroScores::default();
    };
    let top_navy = area.share(rgb, TOP_NAVY_BOX, is_navy_indigo);
    let bottom_navy_left = area.share(rgb, BOTTOM_LEFT_NAVY_BOX, is_navy_indigo);
    let bottom_navy_right = area.share(rgb, BOTTOM_RIGHT_NAVY_BOX, is_navy_indigo);
    let ban_red = area.share(rgb, BAN_RED_BOX, is_red_accent);
    let title_red = area.share(rgb, TITLE_RED_BOX, is_red_accent);
    let orange_bar_span = area.symmetric_orange_bar_span(rgb);
    let ready_button = area.share(rgb, READY_BUTTON_BOX, is_warm_button);
    let mid_variance = area.mid_variance(rgb);
    let (cyan_banner, cyan_peak_row) = area.cyan_banner_stats(rgb);
    PreferredHeroScores {
        top_navy,
        bottom_navy_left,
        bottom_navy_right,
        ban_red,
        title_red,
        orange_bar_span,
        ready_button,
        mid_variance,
        cyan_banner,
        cyan_peak_row,
    }
}

/// Fast pixel/layout check for the pre-ban Preferred Hero screen (no OCR).
/// Short-circuits on the cheap navy/red chrome gates before scanning bars or
/// variance so non-matching gameplay frames cost almost nothing.
pub fn is_preferred_hero(rgb: &RgbImage) -> bool {
    let Some(area) = Area::from_rgb(rgb) else {
        return false;
    };
    let top_navy = area.share(rgb, TOP_NAVY_BOX, is_navy_indigo);
    if top_navy < TOP_NAVY_MIN {
        return false;
    }
    let bottom_navy_left = area.share(rgb, BOTTOM_LEFT_NAVY_BOX, is_navy_indigo);
    if bottom_navy_left < BOTTOM_NAVY_MIN {
        return false;
    }
    let bottom_navy_right = area.share(rgb, BOTTOM_RIGHT_NAVY_BOX, is_navy_indigo);
    if bottom_navy_right < BOTTOM_NAVY_MIN {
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
    let mid_variance = area.mid_variance(rgb);
    if mid_variance < MID_VARIANCE_MIN {
        return false;
    }
    let orange_bar_span = area.symmetric_orange_bar_span(rgb);
    let ready_button = area.share(rgb, READY_BUTTON_BOX, is_warm_button);
    let (cyan_banner, cyan_peak_row) = area.cyan_banner_stats(rgb);
    PreferredHeroScores {
        top_navy,
        bottom_navy_left,
        bottom_navy_right,
        ban_red,
        title_red,
        orange_bar_span,
        ready_button,
        mid_variance,
        cyan_banner,
        cyan_peak_row,
    }
    .is_preferred_hero()
}

/// Whether `rgb` has the dark navy/indigo top and bottom chrome (without
/// HeroBan red accents) that distinguishes pre-ban PreferredHero from post-ban
/// HeroSelect's bright 3D stage background.
pub fn has_dark_navy_chrome(rgb: &RgbImage) -> bool {
    let Some(area) = Area::from_rgb(rgb) else {
        return false;
    };
    area.share(rgb, TOP_NAVY_BOX, is_navy_indigo) >= TOP_NAVY_MIN
        && area.share(rgb, BOTTOM_LEFT_NAVY_BOX, is_navy_indigo) >= BOTTOM_NAVY_MIN
        && area.share(rgb, BOTTOM_RIGHT_NAVY_BOX, is_navy_indigo) >= BOTTOM_NAVY_MIN
        && area.share(rgb, BAN_RED_BOX, is_red_accent) < BAN_RED_MAX
}

#[cfg(test)]
#[path = "tests_preferred_hero.rs"]
mod tests_preferred_hero;
