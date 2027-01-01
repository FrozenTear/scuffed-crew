//! What the rank screen picture may show when it leaves the PC.
//!
//! `crops/rank.png` covers most of the screen, and chat, a voice overlay or
//! the hero column's SR digits can hold text there that is not the
//! member's. So the picture is an allowlist, as the scoreboard is: it shows
//! only the three parts the rank reader reads that the training crops use
//! too ([`ROLE_BOX`], [`TIER_BOX`], [`BAR_BOX`]), and every other pixel is
//! [`super::blank::FILL`]. `crops/rank_banner.png` is not written any more
//! and never leaves (#954).
//!
//! The parts are checked on the full frame, before the picture is stored
//! ([`blank_rank_panel`]). A picture an older version stored has no such
//! check behind it, so a report keeps only its tier part
//! ([`blank_stored_rank_panel`]).

use image::RgbImage;

use super::blank::{self, FILL, RANK_BAND};
use crate::ocr::preprocess::game_rect_16_9;
use crate::shadow::rank::layout::{self, RoleLine};

/// Rank crop paths a report may carry when Include rank screen is on.
/// The banner path is omitted on purpose (#954).
pub const REPORT_RANK_CROPS: [&str; 1] = ["crops/rank.png"];

/// The role line above the emblem, as `[x0, y0, x1, y1]` (half-open) at the
/// 2560x1440 reference layout.
pub const ROLE_BOX: [u32; 4] = [1060, 236, 1500, 326];
/// The emblem down to the tier word and division.
pub const TIER_BOX: [u32; 4] = [1070, 340, 1490, 1020];
/// The progress bar with its labels, percentile, change pill and tags.
pub const BAR_BOX: [u32; 4] = [540, 1048, 2040, 1232];

/// Blank the rank panel cut from `frame` down to the parts that are safe on
/// this frame:
/// * the tier part always;
/// * the role line only when the reader finds its role icon: other ink
///   there can be an overlay;
/// * the bar only when no chat shows beside it. That check needs a 16:9
///   screen, so the bar is filled on any other.
pub fn blank_rank_panel(frame: &RgbImage, panel: &mut RgbImage) {
    let mut keep = vec![TIER_BOX];
    if matches!(layout::role_icon(frame), RoleLine::Icon(_)) {
        keep.push(ROLE_BOX);
    }
    let [_, top, _, bottom] = BAR_BOX;
    if is_16_9(frame) && !blank::chat_in_rows(frame, f64::from(top), f64::from(bottom)) {
        keep.push(BAR_BOX);
    }
    fill_outside(panel, &keep);
}

/// The stored `rank.png` as a report may send it, as a new PNG. A picture
/// [`blank_rank_panel`] made is kept as it is. Any other (an older version
/// stored the whole panel) keeps only its tier part. `None` when `png` is
/// not a readable picture.
pub fn blank_stored_rank_panel(png: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    let mut rgb = img.to_rgb8();
    let parts = part_rects(&rgb, &[ROLE_BOX, TIER_BOX, BAR_BOX]);
    let checked = rgb
        .enumerate_pixels()
        .all(|(x, y, px)| *px == FILL || holds(&parts, x, y));
    if !checked {
        fill_outside(&mut rgb, &[TIER_BOX]);
    }
    encode_png(&rgb)
}

/// `[x0, y0, x1, y1]` (half-open) of reference box `b` inside a rank panel
/// of `width` x `height`, whatever it was scaled to. Rounded inward.
pub fn panel_rect(b: [u32; 4], width: u32, height: u32) -> [u32; 4] {
    // RANK_BAND is in thousandths of the playfield.
    let at = |v: u32, reference: f64, start: u32, span: u32, pixels: u32| {
        let thousandths = f64::from(v) * 1000.0 / reference;
        (thousandths - f64::from(start)) * f64::from(pixels) / f64::from(span)
    };
    let x = |v| at(v, 2560.0, RANK_BAND.x, RANK_BAND.w, width);
    let y = |v| at(v, 1440.0, RANK_BAND.y, RANK_BAND.h, height);
    [
        x(b[0]).ceil() as u32,
        y(b[1]).ceil() as u32,
        (x(b[2]).floor() as u32).min(width),
        (y(b[3]).floor() as u32).min(height),
    ]
}

fn part_rects(panel: &RgbImage, boxes: &[[u32; 4]]) -> Vec<[u32; 4]> {
    let (w, h) = panel.dimensions();
    boxes.iter().map(|b| panel_rect(*b, w, h)).collect()
}

fn holds(rects: &[[u32; 4]], x: u32, y: u32) -> bool {
    rects
        .iter()
        .any(|&[x0, y0, x1, y1]| (x0..x1).contains(&x) && (y0..y1).contains(&y))
}

fn fill_outside(panel: &mut RgbImage, keep: &[[u32; 4]]) {
    let rects = part_rects(panel, keep);
    for (x, y, px) in panel.enumerate_pixels_mut() {
        if !holds(&rects, x, y) {
            *px = FILL;
        }
    }
}

/// The frame is 16:9, give or take a client area a few rows short.
fn is_16_9(frame: &RgbImage) -> bool {
    let (w, h) = frame.dimensions();
    let (gx, gy, _, _) = game_rect_16_9(w, h);
    gx * 100 <= w && gy * 100 <= h
}

fn encode_png(img: &RgbImage) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Best, FilterType::Adaptive)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(out)
}
