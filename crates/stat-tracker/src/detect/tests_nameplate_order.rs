//! The nameplate check reads its two bands before its vetoes (P6). The
//! answer is the one the old order gave, and a frame with no nameplate
//! costs only the bands.

use std::cell::Cell;

use image::{Rgb, RgbImage};

use super::super::tests;
use super::*;

thread_local! {
    static SCANNED: Cell<u32> = const { Cell::new(0) };
}

/// Called by [`playfield_hit_ratio`] with the pixels it looked at.
pub(in super::super) fn note_scan(pixels: u32) {
    SCANNED.with(|s| s.set(s.get() + pixels));
}

/// The pixels `check` looked at, in scans of the whole playfield.
fn playfields_scanned(rgb: &RgbImage, check: impl Fn(&RgbImage) -> bool) -> f32 {
    SCANNED.with(|s| s.set(0));
    playfield_hit_ratio(rgb, 0, 0, 1000, 1000, |_, _, _| false);
    let whole = SCANNED.with(|s| s.replace(0));
    check(rgb);
    SCANNED.with(Cell::get) as f32 / whole as f32
}

/// The check as it was before P6: every veto, then the bands.
fn old_signal(rgb: &RgbImage) -> bool {
    if playfield_hit_ratio(rgb, 0, 0, 1000, 1000, is_potg_orange) > 0.30 {
        return false;
    }
    if nameplate_looks_like_scoreboard(rgb) {
        return false;
    }
    if nameplate_gold_row_groups(rgb) >= 3 {
        return false;
    }
    nameplate_bands_match(rgb)
}

fn fixture() -> RgbImage {
    image::load_from_memory(include_bytes!(
        "../../tests/fixtures/end-reel/nameplate_potg_synthetic.png"
    ))
    .unwrap()
    .to_rgb8()
}

/// Full-width bars of one colour over `base`, by rows.
fn with_bars(mut base: RgbImage, bars: &[(u32, u32)], color: [u8; 3]) -> RgbImage {
    for &(from, to) in bars {
        for y in from..to {
            for x in 0..640 {
                base.put_pixel(x, y, Rgb(color));
            }
        }
    }
    base
}

const GOLD: [u8; 3] = [255, 221, 0];

/// A nameplate the gold flood vetoes, and one the row groups veto.
fn vetoed_nameplates() -> Vec<RgbImage> {
    let card = || december_nameplate_frame([255, 148, 46]);
    let mut rows = card();
    // Three short gold runs in the left half only.
    for (from, to) in [(146, 156), (176, 186), (206, 216)] {
        for y in from..to {
            for x in 0..120 {
                rows.put_pixel(x, y, Rgb(GOLD));
            }
        }
    }
    vec![with_bars(card(), &[(0, 140)], GOLD), rows]
}

#[test]
fn the_answer_is_the_one_the_old_order_gave() {
    let mut frames = vec![
        fixture(),
        tests::nameplate_potg_frame(),
        tests::tab_scoreboard_frame(),
        tests::tab_scoreboard_muted_mustard_frame(),
        tests::letterbox_footage_frame(),
        tests::entering_game_frame(),
        december_nameplate_frame([255, 148, 46]),
        december_nameplate_frame(GOLD),
        september_nameplate_frame(),
        RgbImage::from_pixel(640, 360, Rgb(GOLD)),
        RgbImage::new(640, 360),
        RgbImage::new(1, 1),
    ];
    for (i, frame) in vetoed_nameplates().into_iter().enumerate() {
        assert!(nameplate_bands_match(&frame), "vetoed frame {i}");
        assert!(!old_signal(&frame), "vetoed frame {i}");
        frames.push(frame);
    }
    let (mut wakes, mut vetoed) = (0, 0);
    for (i, frame) in frames.iter().enumerate() {
        let old = old_signal(frame);
        assert_eq!(nameplate_potg_signal(frame), old, "frame {i}");
        wakes += u32::from(old);
        vetoed += u32::from(!old && nameplate_bands_match(frame));
    }
    // Both answers are covered, and frames only a veto turns away.
    assert!(wakes >= 5, "{wakes} wakes");
    assert!(vetoed >= 3, "{vetoed} vetoed nameplates");
}

#[test]
fn a_frame_with_no_nameplate_costs_only_the_bands() {
    let frame = tests::letterbox_footage_frame();
    let old = playfields_scanned(&frame, old_signal);
    let new = playfields_scanned(&frame, nameplate_potg_signal);
    assert!(old > 3.0, "the old order scanned {old:.2} playfields");
    assert!(new < 0.15, "the bands alone are {new:.2} playfields");
}
