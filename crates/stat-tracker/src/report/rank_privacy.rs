//! Rank crops that may leave the PC in a game report.
//!
//! Training never uploads the mode banner (`rank_banner`): voice overlays
//! on the rank screen can show other people's names. Reports follow the
//! same rule. `crops/rank_banner.png` stays on this PC. `crops/rank.png`
//! still covers the banner's overlap with the rank panel, so that overlap
//! is filled with [`super::blank::FILL`] before the crop is packed.

use image::{Rgb, RgbImage};

use super::blank::{FILL, RANK_BAND, RANK_BANNER_BAND};

/// Rank crop paths a report may carry when Include rank screen is on.
/// The banner path is omitted on purpose (#954).
pub const REPORT_RANK_CROPS: [&str; 1] = ["crops/rank.png"];

/// Fill the part of `rank.png` that overlaps the mode banner. `png` is the
/// stored rank panel, possibly scaled. Returns a new PNG, or `None` when
/// the bytes are not a readable picture.
pub fn blank_rank_panel_banner(png: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    let mut rgb = img.to_rgb8();
    fill_banner_overlap(&mut rgb);
    encode_png(&rgb)
}

/// Rectangle of the banner overlap inside a `rank.png` of `width` x
/// `height`, as `(x, y, w, h)`. Empty when the crop is too small to hold it.
pub fn banner_overlap_rect(width: u32, height: u32) -> (u32, u32, u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0, 0, 0);
    }
    let rank_x2 = RANK_BAND.x + RANK_BAND.w;
    let banner_x2 = RANK_BANNER_BAND.x + RANK_BANNER_BAND.w;
    let banner_y2 = RANK_BANNER_BAND.y + RANK_BANNER_BAND.h;
    let overlap_x0 = RANK_BANNER_BAND.x.max(RANK_BAND.x);
    let overlap_x1 = banner_x2.min(rank_x2);
    let overlap_y0 = RANK_BANNER_BAND.y.max(RANK_BAND.y);
    let overlap_y1 = banner_y2.min(RANK_BAND.y + RANK_BAND.h);
    if overlap_x1 <= overlap_x0 || overlap_y1 <= overlap_y0 {
        return (0, 0, 0, 0);
    }
    let x = scale(overlap_x0 - RANK_BAND.x, RANK_BAND.w, width);
    let y = scale(overlap_y0 - RANK_BAND.y, RANK_BAND.h, height);
    let x1 = scale(overlap_x1 - RANK_BAND.x, RANK_BAND.w, width).min(width);
    let y1 = scale(overlap_y1 - RANK_BAND.y, RANK_BAND.h, height).min(height);
    (x, y, x1.saturating_sub(x), y1.saturating_sub(y))
}

fn fill_banner_overlap(img: &mut RgbImage) {
    let (x, y, w, h) = banner_overlap_rect(img.width(), img.height());
    if w == 0 || h == 0 {
        return;
    }
    let fill: Rgb<u8> = FILL;
    for py in y..y + h {
        for px in x..x + w {
            img.put_pixel(px, py, fill);
        }
    }
}

fn scale(offset: u32, span: u32, pixels: u32) -> u32 {
    if span == 0 {
        return 0;
    }
    ((u64::from(offset) * u64::from(pixels)) / u64::from(span)) as u32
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
