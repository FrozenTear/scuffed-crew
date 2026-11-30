//! Phase confirm for a tabbed-out pre-game poll. Miss lines do not include
//! the OCR text, so a dropped frame's text never reaches the log.

use super::GamePhase;
use super::match_start::{PhaseSource, detect_phase_polled_with};
use crate::frame::stability::FrameStability;
use image::{DynamicImage, RgbImage};

/// [`super::detect_phase_polled`] that does not put OCR text in the log.
pub fn detect_phase_polled_quiet(
    img: &DynamicImage,
    rgb: &RgbImage,
    stability: &mut FrameStability,
    source: PhaseSource,
) -> GamePhase {
    detect_phase_polled_with(
        img,
        rgb,
        stability,
        source,
        true,
        crate::shadow::read_phrase,
        |crop: &DynamicImage| {
            if crate::ocr::gate::is_off() {
                None
            } else {
                crate::ocr::recognize_sparse_region(crop).ok()
            }
        },
    )
}
