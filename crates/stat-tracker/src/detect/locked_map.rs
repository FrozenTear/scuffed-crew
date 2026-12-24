//! Locked map name on hero pick and hero ban (companion Bans and picks).
//!
//! After the map vote the name and mode sit in the top right of the 16:9
//! playfield, the same spot on preferred hero, hero ban and hero select.
//! The companion overlay is anchored bottom right so it does not cover
//! that block. The locked-map-v1 title reader runs first and needs no
//! Tesseract, so it still reads when `ocr = "off"`. If that reader returns
//! nothing and OCR is on, the reserved top-right band is OCR'd and kept
//! only when the text names exactly one known map. Anything else (blank
//! frame, unknown text, two names) is unread. A Random-vote winner that
//! was not on the three vote cards is still kept: this read does not
//! filter against vote candidates.
//!
//! The crop is the reserved region in companion-spec.md section 7: the
//! top 0.12 of the playfield, from 0.40 across to the right edge. That
//! covers the eyeballed 1440p name and mode boxes with slack. It is not
//! the Tab top-bar box.

use image::DynamicImage;

use crate::frame::geometry::game_rect_16_9;

/// Left edge of the crop, as a share of the 16:9 playfield.
pub const CROP_X: f64 = 0.40;
/// Top edge of the crop.
pub const CROP_Y: f64 = 0.0;
/// Width of the crop, to the right edge of the playfield.
pub const CROP_W: f64 = 0.60;
/// Height of the crop: the reserved top band.
pub const CROP_H: f64 = 0.12;

/// Pixel rectangle of the pick and ban map name, in full-frame coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockedMapRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// The reserved top-right rectangle, or `None` when it does not fit.
pub fn locked_map_rect(frame_w: u32, frame_h: u32) -> Option<LockedMapRect> {
    let (gx, gy, gw, gh) = game_rect_16_9(frame_w, frame_h);
    if gw == 0 || gh == 0 || frame_w == 0 || frame_h == 0 {
        return None;
    }
    let x = gx + (gw as f64 * CROP_X) as u32;
    let y = gy + (gh as f64 * CROP_Y) as u32;
    let w = (gw as f64 * CROP_W) as u32;
    let h = (gh as f64 * CROP_H) as u32;
    if w == 0 || h == 0 {
        return None;
    }
    let x_end = x.checked_add(w)?;
    let y_end = y.checked_add(h)?;
    if x_end > frame_w || y_end > frame_h {
        return None;
    }
    Some(LockedMapRect { x, y, w, h })
}

/// Crop the pick and ban map-name band. Empty when the rectangle misses.
pub fn crop_locked_map(img: &DynamicImage) -> Option<DynamicImage> {
    let rect = locked_map_rect(img.width(), img.height())?;
    Some(img.crop_imm(rect.x, rect.y, rect.w, rect.h))
}

/// Exactly one known map in OCR text, else `None`.
///
/// Exact match first, then the usual map matcher. A second, different
/// map in the leftover text is unread: the crop named more than one map.
pub fn locked_map_from_text(text: &str) -> Option<String> {
    let first = crate::parse::exact_map_in_text(text)
        .or_else(|| crate::parse::canonical_map(text))
        .or_else(|| crate::parse::match_map_in_text(text))?;
    if !crate::parse::map_is_known(&first) {
        return None;
    }
    let leftover = strip_map_mention(text, &first);
    if let Some(second) = crate::parse::exact_map_in_text(&leftover)
        .or_else(|| crate::parse::match_map_in_text(&leftover))
        && second != first
    {
        return None;
    }
    Some(first)
}

fn strip_map_mention(text: &str, map: &str) -> String {
    let lower = text.to_lowercase();
    let needle = map.to_lowercase();
    if let Some(at) = lower.find(&needle) {
        // Slice the lowercased string. Lowercasing can change UTF-8 byte
        // length (`İ` becomes two chars), so an index from `lower` is not
        // a valid index into `text`.
        let mut out = String::new();
        out.push_str(&lower[..at]);
        out.push(' ');
        out.push_str(&lower[at + needle.len()..]);
        return out;
    }
    lower
}

/// Read the locked map from a pick, ban or select frame.
///
/// The locked-map-v1 title reader runs first, including when OCR is off.
/// OCR is the fallback only when that reader returns nothing and OCR is
/// on. A missed crop, a failed OCR call, or text that does not name
/// exactly one known map: `None`. Never a guess.
pub fn read_locked_map(img: &DynamicImage) -> Option<String> {
    if let Some(read) = crate::shadow::locked_map::read_locked_map_title(img) {
        return Some(read.map);
    }
    if crate::ocr::gate::is_off() {
        return None;
    }
    let crop = crop_locked_map(img)?;
    let text = crate::ocr::recognize_sparse_region(&crop).ok()?;
    locked_map_from_text(&text)
}

/// True when this phase is a screen that shows the locked map name.
pub fn phase_shows_locked_map(phase: &crate::detect::GamePhase) -> bool {
    matches!(
        phase,
        crate::detect::GamePhase::PreferredHero
            | crate::detect::GamePhase::HeroBan
            | crate::detect::GamePhase::HeroSelect
    )
}

/// This tick's locked-map read, or `None` when the phase is not a lock
/// screen or the name was not read.
pub fn read_if_lock_screen(phase: &crate::detect::GamePhase, img: &DynamicImage) -> Option<String> {
    phase_shows_locked_map(phase)
        .then(|| read_locked_map(img))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn crop_covers_the_reserved_top_right_band_at_1440p() {
        let rect = locked_map_rect(2560, 1440).expect("1440p rect");
        // Eyeballed name y 60-100 and mode y 110-135, right edge near 2495.
        assert!(rect.y <= 60, "crop starts above the name: {rect:?}");
        assert!(
            rect.y + rect.h >= 135,
            "crop reaches the mode line: {rect:?}"
        );
        assert!(rect.x <= 1740, "crop starts left of a long name: {rect:?}");
        assert!(
            rect.x + rect.w >= 2495,
            "crop reaches the right edge: {rect:?}"
        );
        assert_eq!(rect.y, 0);
        assert!(rect.h >= (1440.0 * 0.12) as u32 - 1);
    }

    #[test]
    fn one_known_name_is_the_locked_map() {
        assert_eq!(
            locked_map_from_text("CIRCUIT ROYAL\nESCORT").as_deref(),
            Some("Circuit Royal")
        );
        assert_eq!(
            locked_map_from_text("Watchpoint: Gibraltar Hybrid").as_deref(),
            Some("Watchpoint: Gibraltar")
        );
        assert_eq!(
            locked_map_from_text("1LIOS CONTROL").as_deref(),
            Some("Ilios")
        );
    }

    #[test]
    fn unknown_empty_or_two_maps_are_unread() {
        assert_eq!(locked_map_from_text(""), None);
        assert_eq!(locked_map_from_text("BAN HEROES 12"), None);
        assert_eq!(locked_map_from_text("ATLANTIS"), None);
        assert_eq!(locked_map_from_text("CIRCUIT ROYAL HAVANA"), None);
    }

    #[test]
    fn lowercase_byte_length_change_does_not_panic() {
        // U+0130 lowercases to two chars, so a byte index from the
        // lowercased text is past the end of the original.
        assert_eq!(
            locked_map_from_text("İ CIRCUIT ROYAL").as_deref(),
            Some("Circuit Royal")
        );
        assert_eq!(locked_map_from_text("İ CIRCUIT ROYAL HAVANA"), None);
    }

    #[test]
    fn ocr_off_does_not_read_the_crop() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 36, Rgb([0, 0, 0])));
        let _off = crate::ocr::gate::scoped(crate::ocr::gate::OcrMode::Off);
        assert_eq!(read_locked_map(&img), None);
        assert_eq!(
            read_if_lock_screen(&crate::detect::GamePhase::HeroBan, &img),
            None
        );
        assert_eq!(
            read_if_lock_screen(&crate::detect::GamePhase::Unknown, &img),
            None
        );
    }

    #[test]
    fn ocr_off_reads_the_locked_map_title_without_tesseract() {
        let img = crate::shadow::locked_map::synth_title_frame_for_test("ILIOS");
        let before = crate::ocr::gate::tesseract_calls_on_this_thread();
        let _off = crate::ocr::gate::scoped(crate::ocr::gate::OcrMode::Off);
        assert_eq!(read_locked_map(&img).as_deref(), Some("Ilios"));
        assert_eq!(
            read_if_lock_screen(&crate::detect::GamePhase::HeroBan, &img).as_deref(),
            Some("Ilios")
        );
        assert_eq!(
            read_if_lock_screen(&crate::detect::GamePhase::Unknown, &img),
            None
        );
        assert_eq!(
            crate::ocr::gate::tesseract_calls_on_this_thread(),
            before,
            "locked-map-v1 must not start Tesseract"
        );
        let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(2560, 1440, Rgb([18, 22, 40])));
        assert_eq!(read_locked_map(&blank), None);
    }

    #[test]
    fn a_random_vote_map_is_not_filtered_against_vote_cards() {
        // Circuit Royal was not one of the three vote cards. The lock
        // screen still names it, and this read keeps that name.
        let img = crate::shadow::locked_map::synth_title_frame_for_test("CIRCUIT ROYAL");
        let _off = crate::ocr::gate::scoped(crate::ocr::gate::OcrMode::Off);
        assert_eq!(read_locked_map(&img).as_deref(), Some("Circuit Royal"));
        assert_eq!(
            locked_map_from_text("CIRCUIT ROYAL").as_deref(),
            Some("Circuit Royal")
        );
    }
}
