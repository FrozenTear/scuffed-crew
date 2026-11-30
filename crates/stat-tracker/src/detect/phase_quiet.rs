//! Phase confirm for a tabbed-out pre-game poll. Miss lines do not include
//! the OCR text, so a dropped frame's text never reaches the log.

use super::GamePhase;
use super::match_start::{PhaseSource, detect_phase_polled_with, hero_ban_phrase};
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

pub(super) fn quiet_map_vote(text: &str, navy: f32) -> Option<GamePhase> {
    if text.contains("VOTE") && text.contains("MAP") {
        Some(GamePhase::MapVote { maps: Vec::new() })
    } else {
        tracing::debug!(
            navy_ratio = navy,
            "map-vote pixel gate passed but OCR did not confirm"
        );
        None
    }
}

pub(super) fn quiet_hero_ban(text: &str, red_ratio: f32, dark_ratio: f32) -> bool {
    if hero_ban_phrase(text) {
        tracing::info!(red_ratio, "hero ban screen detected");
        true
    } else {
        tracing::debug!(
            red_ratio,
            dark_ratio,
            "hero-ban pixel gate passed but OCR did not confirm"
        );
        false
    }
}

pub(super) fn confirm_hero_select(upper: &str, dark_ratio: f32, variance: f64) -> bool {
    let is_hero_select = upper.contains("ASSEMBLE")
        || upper.contains("PREFERRED HERO")
        || (upper.contains("SELECT") && upper.contains("HERO"));
    if is_hero_select {
        tracing::info!(variance, "hero select screen detected");
    } else {
        tracing::debug!(
            dark_ratio,
            variance,
            text = %upper.chars().take(80).collect::<String>(),
            "hero-select pixel gates passed but OCR did not confirm"
        );
    }
    is_hero_select
}

pub(super) fn quiet_hero_select(text: &str, dark_ratio: f32, variance: f64) -> bool {
    let yes = text.contains("ASSEMBLE")
        || text.contains("PREFERRED HERO")
        || (text.contains("SELECT") && text.contains("HERO"));
    if yes {
        tracing::info!(variance, "hero select screen detected");
    } else {
        tracing::debug!(
            dark_ratio,
            variance,
            "hero-select pixel gates passed but OCR did not confirm"
        );
    }
    yes
}
