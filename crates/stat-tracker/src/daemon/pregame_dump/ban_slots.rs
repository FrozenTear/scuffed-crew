//! The four ban slots under the ban-results title: which hold an icon, and
//! whether a later frame still shows the same icons, so the saver keeps the
//! frame with all four bans revealed ([`super::ban_results`]).
//!
//! Plain pixel statistics on the 16:9 game area, at any size: the cv-v1
//! reader is not used, since it is loaded lazily, is missing with the
//! reader off and right after a start, and reads 1440p and 1080p only.
//! Each slot is a box inside the hero icon, cut into a grid of grey cell
//! means. An icon is a busy picture there; an empty slot is a dark card.

use stat_tracker::frame::geometry::game_rect_16_9;

/// Slot centres, as fractions of the 16:9 game area: the cv-v1 reader's
/// 2560x1440 numbers (`shadow::bans_picks` `SLOT_X`, `SLOT_CY`).
const SLOT_X: [f32; 4] = [
    645.0 / 2560.0,
    1068.0 / 2560.0,
    1493.0 / 2560.0,
    1918.0 / 2560.0,
];

/// Slot centre y: the plain layout, then the lobby layout, whose bans sit
/// lower under the lobby ban.
const SLOT_Y: [f32; 2] = [645.0 / 1440.0, 850.0 / 1440.0];

/// Half the box read per slot: inside the icon, which is about 186x180 at
/// 1440p, so its frame and the name under it stay out.
const HALF_W: f32 = 80.0 / 2560.0;
const HALF_H: f32 = 80.0 / 1440.0;

/// The lobby ban's icon (`shadow::bans_picks` `LOBBY_XY`) and half the box
/// read there. It is shown only in the lobby layout; in the plain one that
/// spot is the empty dark ground above the bans.
const LOBBY: [f32; 2] = [1160.0 / 2560.0, 452.0 / 1440.0];
const LOBBY_HALF_W: f32 = 64.0 / 2560.0;
const LOBBY_HALF_H: f32 = 64.0 / 1440.0;

/// Cells per side of a slot's grid.
const CELLS: usize = 8;

/// A slot whose cell means spread less than this (standard deviation, of
/// 255) holds no icon. A STARTING RULE, from 22 real 2560x1440 results
/// frames of 11 games: a filled slot spread 27 to 74, the one empty slot
/// 1.6. The lobby icon spot uses it too: 27 to 53 with a lobby ban, at most
/// 4 without. Untested at 1080p captures and on colourblind filters.
pub(crate) const SLOT_SPREAD_MIN: f32 = 12.0;

/// Two cuts of a slot whose cells differ by at most this on average (of
/// 255) show the same icon. A STARTING RULE, from the same frames: the
/// same icon on two frames of one screen differed by 3.4 at most, a reveal
/// burst behind it included.
pub(crate) const SLOT_SAME_MAX: f32 = 10.0;

/// The ban slots of a ban-results frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BanSlots {
    /// The layout read: 0 plain, 1 lobby ([`SLOT_Y`]).
    pub(crate) row: u8,
    /// Each slot's grey cell means, row by row; `None` for an empty slot.
    pub(crate) cuts: [Option<[u8; CELLS * CELLS]>; 4],
}

impl BanSlots {
    /// Read the slots of `rgb`; `None` when the frame is too small to cut
    /// a slot into its grid. The layout is the lobby one when the lobby
    /// ban's icon spot is filled.
    pub(crate) fn measure(rgb: &image::RgbImage) -> Option<Self> {
        let (gx, gy, gw, gh) = game_rect_16_9(rgb.width(), rgb.height());
        let hw = (gw as f32 * HALF_W) as u32;
        let hh = (gh as f32 * HALF_H) as u32;
        if 2 * hw < 2 * CELLS as u32 || 2 * hh < 2 * CELLS as u32 {
            return None;
        }
        let at = |fx: f32, fy: f32| (gx + (gw as f32 * fx) as u32, gy + (gh as f32 * fy) as u32);
        let (lx, ly) = at(LOBBY[0], LOBBY[1]);
        let lobby_half = (
            (gw as f32 * LOBBY_HALF_W) as u32,
            (gh as f32 * LOBBY_HALF_H) as u32,
        );
        let lobby = grid(rgb, (lx, ly), lobby_half).map_or(0.0, |g| spread(&g));
        let row = u8::from(lobby >= SLOT_SPREAD_MIN);
        let mut spreads = [0.0f32; 4];
        let mut cuts = [None; 4];
        for (k, &fx) in SLOT_X.iter().enumerate() {
            let means = grid(rgb, at(fx, SLOT_Y[usize::from(row)]), (hw, hh))?;
            spreads[k] = spread(&means);
            cuts[k] = (spreads[k] >= SLOT_SPREAD_MIN).then(|| means.map(|m| m.round() as u8));
        }
        let slots = Self { row, cuts };
        tracing::debug!(
            target: "scuffed_stat_tracker",
            row,
            filled = slots.filled(),
            spreads = ?spreads,
            lobby,
            "ban-results slots"
        );
        Some(slots)
    }

    /// Slots that hold an icon.
    pub(crate) fn filled(&self) -> usize {
        self.cuts.iter().filter(|c| c.is_some()).count()
    }

    /// All four bans are shown.
    pub(crate) fn complete(&self) -> bool {
        self.filled() == 4
    }

    /// The screen did not move between `before` and this frame: the same
    /// layout, at least one icon before, and every icon of `before` still
    /// in its slot, the same (a slot empty before may fill). The select
    /// sliding in under the results title moves the icons.
    pub(crate) fn holds(&self, before: &Self) -> bool {
        self.row == before.row
            && before.filled() > 0
            && self
                .cuts
                .iter()
                .zip(&before.cuts)
                .all(|(now, then)| match (now, then) {
                    (_, None) => true,
                    (None, Some(_)) => false,
                    (Some(a), Some(b)) => distance(a, b) <= SLOT_SAME_MAX,
                })
    }
}

/// The grey cell means of the box `half` around `centre`, clipped to the
/// frame; `None` when a clipped side has fewer pixels than cells.
fn grid(
    rgb: &image::RgbImage,
    (cx, cy): (u32, u32),
    (hw, hh): (u32, u32),
) -> Option<[f32; CELLS * CELLS]> {
    let x0 = cx.saturating_sub(hw);
    let y0 = cy.saturating_sub(hh);
    let x1 = (cx + hw).min(rgb.width());
    let y1 = (cy + hh).min(rgb.height());
    let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let cells = CELLS as u32;
    if w < cells || h < cells {
        return None;
    }
    let mut means = [0.0f32; CELLS * CELLS];
    for (i, mean) in means.iter_mut().enumerate() {
        let (row, col) = (i as u32 / cells, i as u32 % cells);
        let (ya, yb) = (y0 + h * row / cells, y0 + h * (row + 1) / cells);
        let (xa, xb) = (x0 + w * col / cells, x0 + w * (col + 1) / cells);
        let mut sum = 0u64;
        for y in ya..yb {
            for x in xa..xb {
                let [r, g, b] = rgb.get_pixel(x, y).0;
                sum += u64::from(crate::daemon::pregame_ban_title::luma(r, g, b));
            }
        }
        *mean = sum as f32 / ((yb - ya) * (xb - xa)) as f32;
    }
    Some(means)
}

/// The standard deviation of the cell means.
fn spread(means: &[f32; CELLS * CELLS]) -> f32 {
    let n = means.len() as f32;
    let avg = means.iter().sum::<f32>() / n;
    (means.iter().map(|m| (m - avg).powi(2)).sum::<f32>() / n).sqrt()
}

/// The mean absolute difference of two cuts' cells.
fn distance(a: &[u8; CELLS * CELLS], b: &[u8; CELLS * CELLS]) -> f32 {
    let sum: u32 = a
        .iter()
        .zip(b)
        .map(|(x, y)| u32::from(x.abs_diff(*y)))
        .sum();
    sum as f32 / a.len() as f32
}

#[cfg(test)]
#[path = "tests_ban_slots.rs"]
mod tests;
