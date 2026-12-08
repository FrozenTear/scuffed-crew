//! Tests for the ban slot read ([`BanSlots`]) on synthetic frames: textured
//! icons at the slot positions on the results screen's dark ground.

use super::*;
use crate::daemon::pregame_ban_title::BanCheck;
use crate::daemon::pregame_dump::{PregameWant, Seen, classify_checked_with};
use image::{Rgb, RgbImage};

const GROUND: [u8; 3] = [18, 20, 26];
/// An unrevealed slot's flat card.
const CARD: [u8; 3] = [52, 24, 30];

/// Paint `rgb` over the 16:9 fractions `(fx0, fy0, fx1, fy1)` of `img`.
fn fill(img: &mut RgbImage, (fx0, fy0, fx1, fy1): (f32, f32, f32, f32), rgb: [u8; 3]) {
    let (gx, gy, gw, gh) = game_rect_16_9(img.width(), img.height());
    let x = |f: f32| gx + (gw as f32 * f) as u32;
    let y = |f: f32| gy + (gh as f32 * f) as u32;
    for py in y(fy0)..y(fy1) {
        for px in x(fx0)..x(fx1) {
            img.put_pixel(px, py, Rgb(rgb));
        }
    }
}

/// A hero icon `id` centred at `(fx, fy)`: 0.07 of the width by 0.12 of
/// the height of the 16:9 area, a 6x6 pattern of levels that differs per
/// id. `None` is an unrevealed slot's flat card.
fn icon(img: &mut RgbImage, (fx, fy): (f32, f32), id: Option<u8>) {
    let (gx, gy, gw, gh) = game_rect_16_9(img.width(), img.height());
    let (hw, hh) = (gw as f32 * 0.035, gh as f32 * 0.06);
    let x0 = (gx as f32 + gw as f32 * fx - hw) as u32;
    let y0 = (gy as f32 + gh as f32 * fy - hh) as u32;
    let (w, h) = ((2.0 * hw) as u32, (2.0 * hh) as u32);
    for dy in 0..h {
        for dx in 0..w {
            let rgb = match id {
                None => CARD,
                Some(id) => {
                    let (u, v) = (dx * 6 / w, dy * 6 / h);
                    let level = (30 + (u * 5 + v * 3 + u32::from(id)) % 7 * 32) as u8;
                    [level, level / 2 + id * 13, 255 - level]
                }
            };
            img.put_pixel(x0 + dx, y0 + dy, Rgb(rgb));
        }
    }
}

/// A results frame of `w` x `h`: `icons` on the slot row `row`, each moved
/// `shift` of the width to the right; the lobby layout (row 1) also shows
/// the lobby ban's icon.
fn results(w: u32, h: u32, row: usize, icons: [Option<u8>; 4], shift: f32) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb(GROUND));
    for (k, id) in icons.into_iter().enumerate() {
        icon(&mut img, (SLOT_X[k] + shift, SLOT_Y[row]), id);
    }
    if row == 1 {
        icon(&mut img, (LOBBY[0], LOBBY[1]), Some(9));
    }
    img
}

/// `img` with a fixed pattern of -3 to +3 on every channel.
fn noisy(img: &RgbImage) -> RgbImage {
    let mut out = img.clone();
    for (x, y, px) in out.enumerate_pixels_mut() {
        let d = ((x * 7 + y * 13) % 7) as i16 - 3;
        px.0 = px.0.map(|c| (i16::from(c) + d).clamp(0, 255) as u8);
    }
    out
}

const ALL: [Option<u8>; 4] = [Some(1), Some(2), Some(3), Some(4)];
const THREE: [Option<u8>; 4] = [Some(1), Some(2), Some(3), None];

fn measure(img: &RgbImage) -> BanSlots {
    BanSlots::measure(img).expect("slots read")
}

#[test]
fn four_icons_fill_all_four_slots_at_720p_1080p_and_1440p() {
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440)] {
        let slots = measure(&results(w, h, 0, ALL, 0.0));
        assert_eq!(slots.row, 0, "{w}x{h}");
        assert!(slots.complete(), "{w}x{h}: {} filled", slots.filled());
    }
}

#[test]
fn an_empty_slot_is_not_filled() {
    let slots = measure(&results(2560, 1440, 0, THREE, 0.0));
    assert_eq!(slots.filled(), 3);
    assert!(!slots.complete());
    assert!(slots.cuts[3].is_none());
    // Bare ground in the slot reads empty too.
    let mut bare = results(2560, 1440, 0, ALL, 0.0);
    fill(&mut bare, (0.70, 0.35, 0.80, 0.55), GROUND);
    assert_eq!(measure(&bare).filled(), 3);
}

#[test]
fn the_lobby_layout_is_read_on_its_lower_row() {
    for (w, h) in [(1920, 1080), (2560, 1440)] {
        let slots = measure(&results(w, h, 1, ALL, 0.0));
        assert_eq!(slots.row, 1, "{w}x{h}");
        assert!(slots.complete(), "{w}x{h}");
    }
}

#[test]
fn the_plain_layout_with_names_and_the_score_bar_below_is_read_on_its_upper_row() {
    // The names and the score bar sit where the lobby layout's icons do,
    // so the row is told by the lobby ban, not by which row is busier.
    let mut img = results(2560, 1440, 0, THREE, 0.0);
    for &x in &SLOT_X {
        for k in 0..12 {
            let x0 = x - 0.03 + 0.005 * k as f32;
            fill(&mut img, (x0, 0.545, x0 + 0.003, 0.565), [235, 235, 240]);
        }
    }
    fill(&mut img, (0.06, 0.615, 0.83, 0.64), [40, 170, 230]);
    let (hw, hh) = ((2560.0 * HALF_W) as u32, (1440.0 * HALF_H) as u32);
    for &x in &SLOT_X {
        let centre = ((2560.0 * x) as u32, (1440.0 * SLOT_Y[1]) as u32);
        let busy = grid(&img, centre, (hw, hh)).map(|g| spread(&g));
        assert!(busy.is_some_and(|s| s >= SLOT_SPREAD_MIN), "{busy:?}");
    }
    let slots = measure(&img);
    assert_eq!(slots.row, 0);
    assert_eq!(slots.filled(), 3);
}

#[test]
fn a_later_frame_with_the_same_icons_holds_them() {
    let before = measure(&results(2560, 1440, 0, THREE, 0.0));
    let same = measure(&noisy(&results(2560, 1440, 0, THREE, 0.0)));
    assert!(same.holds(&before));
    let fourth = measure(&noisy(&results(2560, 1440, 0, ALL, 0.0)));
    assert!(fourth.complete());
    assert!(fourth.holds(&before), "a slot empty before may fill");
}

#[test]
fn icons_that_moved_do_not_hold() {
    let before = measure(&results(2560, 1440, 0, ALL, 0.0));
    let moved = measure(&results(2560, 1440, 0, ALL, 0.02));
    assert!(moved.complete());
    assert!(!moved.holds(&before));
    // Other icons in the same slots do not hold either.
    let other = measure(&results(
        2560,
        1440,
        0,
        [Some(5), Some(6), Some(7), Some(8)],
        0.0,
    ));
    assert!(!other.holds(&before));
}

#[test]
fn a_slot_that_empties_does_not_hold() {
    let before = measure(&results(2560, 1440, 0, ALL, 0.0));
    let after = measure(&results(2560, 1440, 0, THREE, 0.0));
    assert!(!after.holds(&before));
}

#[test]
fn nothing_holds_after_a_frame_with_no_icons() {
    let before = measure(&results(2560, 1440, 0, [None; 4], 0.0));
    assert_eq!(before.filled(), 0);
    let after = measure(&results(2560, 1440, 0, ALL, 0.0));
    assert!(!after.holds(&before));
}

#[test]
fn a_frame_too_small_has_no_slots() {
    assert_eq!(BanSlots::measure(&RgbImage::new(64, 36)), None);
}

#[test]
fn classify_reads_the_slots_only_on_a_ban_title_pass() {
    let unknown = stat_tracker::detect::GamePhase::Unknown;
    let rgb = results(1280, 720, 0, ALL, 0.0);
    let want = PregameWant {
        ban_title: true,
        other_frame: true,
        ..PregameWant::default()
    };
    let pass = |_: &RgbImage| BanCheck {
        pass: true,
        ..BanCheck::default()
    };
    let checked = classify_checked_with(want, &unknown, &rgb, |_| false, pass);
    assert_eq!(checked.seen, Seen::BanResults);
    assert!(checked.ban_slots.is_some_and(|s| s.complete()));
    let fail = |_: &RgbImage| BanCheck::default();
    let checked = classify_checked_with(want, &unknown, &rgb, |_| false, fail);
    assert_eq!(checked.ban_slots, None);
    assert_eq!(checked, Seen::Other.into());
    let off = PregameWant {
        ban_title: false,
        ..want
    };
    let checked = classify_checked_with(off, &unknown, &rgb, |_| false, pass);
    assert_eq!(checked.ban_slots, None);
    assert_eq!(checked, Seen::Other.into());
}
