//! Nameplate POTG ROI tests for [`super`].
//!
//! Synthetic layouts only. The current December 1440p position puts
//! PLAY OF THE GAME near y 71-75% and the battletag near y 77-83%.
//! The higher September 1440p position puts the title near y 66-71%
//! and the battletag near y 72-80%. Both positions have to wake.
//! Gold `rgb(255, 221, 0)` and orange `rgb(255, 148, 46)` both wake.

use super::*;
use image::{Rgb, RgbImage};

#[path = "tests_nameplate_order.rs"]
pub(super) mod order;

fn pair_ratios(frame: &RgbImage, pair: (u32, u32, u32, u32)) -> (f32, f32) {
    let orange = playfield_hit_ratio(
        frame,
        NAMEPLATE_ORANGE_X_PM,
        pair.2,
        NAMEPLATE_ORANGE_W_PM,
        pair.3,
        is_potg_orange,
    );
    let white = playfield_hit_ratio(
        frame,
        NAMEPLATE_WHITE_X_PM,
        pair.0,
        NAMEPLATE_WHITE_W_PM,
        pair.1,
        is_title_white,
    );
    (orange, white)
}

/// Current December 1440p lower-left card. `name` is the battletag colour.
fn december_nameplate_frame(name: [u8; 3]) -> RgbImage {
    let mut img = RgbImage::from_pixel(640, 360, Rgb([110, 95, 85]));
    for y in 0..360 {
        for x in 280..640 {
            img.put_pixel(x, y, Rgb([150, 120, 100]));
        }
    }
    // Chat-like white ticks above y 66%. These must not open the white gate.
    for y in 214..226 {
        for x in 40..180 {
            if x % 8 < 3 {
                img.put_pixel(x, y, Rgb([235, 235, 235]));
            }
        }
    }
    // White title glyphs at y ~71-75%.
    for y in 256..270 {
        for x in 40..260 {
            if x % 8 < 3 {
                img.put_pixel(x, y, Rgb([235, 235, 235]));
            }
        }
    }
    // Battletag glyphs at y ~77-83%.
    for y in 278..300 {
        for x in 40..280 {
            if x % 8 < 2 {
                img.put_pixel(x, y, Rgb(name));
            }
        }
    }
    img
}

/// Higher September 1440p lower-left card.
/// White title y ~66-71%, gold battletag y ~72-80%.
fn september_nameplate_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(640, 360, Rgb([40, 40, 40]));
    // Keep white above Pair 1's 70.5% band so Pair 2 is required.
    for y in 238..252 {
        for x in 40..260 {
            if x % 8 < 3 {
                img.put_pixel(x, y, Rgb([235, 235, 235]));
            }
        }
    }
    for y in 260..288 {
        for x in 40..280 {
            if x % 8 < 2 {
                img.put_pixel(x, y, Rgb([255, 221, 0]));
            }
        }
    }
    img
}

#[test]
fn december_nameplate_wakes_on_current_orange_and_older_gold() {
    for (name, label) in [
        ([255, 148, 46], "current orange battletag"),
        ([255, 221, 0], "older gold battletag"),
    ] {
        let frame = december_nameplate_frame(name);
        let img = DynamicImage::ImageRgb8(frame.clone());
        let (orange, white) = pair_ratios(&frame, NAMEPLATE_PAIRS[0]);
        assert!(
            nameplate_potg_signal(&frame),
            "{label} at the December 1440p position must wake (orange={orange:.4} white={white:.4})"
        );
        assert!(
            detect_end_reel(&img, &frame),
            "{label} nameplate must wake the end reel"
        );
    }
}

#[test]
fn september_nameplate_wakes() {
    let frame = september_nameplate_frame();
    let img = DynamicImage::ImageRgb8(frame.clone());
    let (orange, white) = pair_ratios(&frame, NAMEPLATE_PAIRS[1]);
    let (p0_orange, p0_white) = pair_ratios(&frame, NAMEPLATE_PAIRS[0]);
    assert!(
        nameplate_potg_signal(&frame),
        "September 1440p position must wake (orange={orange:.4} white={white:.4})"
    );
    assert!(
        orange >= NAMEPLATE_ORANGE_MIN && white >= NAMEPLATE_WHITE_MIN,
        "Pair 2 must clear the cheap gate (orange={orange:.4} white={white:.4})"
    );
    assert!(
        p0_white < NAMEPLATE_WHITE_MIN,
        "Pair 1 white must miss so Pair 2 is required (white={p0_white:.4} orange={p0_orange:.4})"
    );
    assert!(
        detect_end_reel(&img, &frame),
        "September 1440p position must wake the end reel"
    );
}

#[test]
fn chat_band_white_without_the_title_does_not_nameplate_wake() {
    let mut frame = december_nameplate_frame([255, 148, 46]);
    // Erase the current title band; leave chat ticks and the orange name.
    for y in 250..276 {
        for x in 0..320 {
            frame.put_pixel(x, y, Rgb([110, 95, 85]));
        }
    }
    assert!(
        !nameplate_potg_signal(&frame),
        "chat-band white plus an orange name is not PLAY OF THE GAME"
    );
}

#[test]
fn chat_above_the_title_band_does_not_nameplate_wake() {
    // White chat ticks above y 66%, plus a gold blob. Both white bands
    // start at or below 66.5%, so chat must not open the white gate.
    let mut img = RgbImage::from_pixel(640, 360, Rgb([40, 40, 40]));
    for y in 210..232 {
        for x in 40..200 {
            if x % 8 < 3 {
                img.put_pixel(x, y, Rgb([235, 235, 235]));
            }
        }
    }
    for y in 260..288 {
        for x in 40..280 {
            if x % 8 < 2 {
                img.put_pixel(x, y, Rgb([255, 221, 0]));
            }
        }
    }
    assert!(
        !nameplate_potg_signal(&img),
        "chat above y 66% plus a gold name is not PLAY OF THE GAME"
    );
}

#[test]
fn mustard_on_both_lower_halves_under_the_pair_floors_does_not_veto_a_nameplate() {
    let mut frame = december_nameplate_frame([255, 148, 46]);
    // Muted mustard on both lower halves, above the old 0.12 / 0.10 pair
    // floors and below the raised 0.30 / 0.25 floors. Too dim for the
    // playfield orange-flood reject, and kept off the battletag glyphs.
    for y in 180..250 {
        for x in 0..320 {
            if (x + y) % 5 == 0 {
                frame.put_pixel(x, y, Rgb([154, 122, 18]));
            }
        }
        for x in 320..640 {
            if (x + y) % 5 == 0 {
                frame.put_pixel(x, y, Rgb([154, 122, 18]));
            }
        }
    }
    for y in 310..360 {
        for x in 0..320 {
            if (x + y) % 5 == 0 {
                frame.put_pixel(x, y, Rgb([154, 122, 18]));
            }
        }
        for x in 320..640 {
            if (x + y) % 5 == 0 {
                frame.put_pixel(x, y, Rgb([154, 122, 18]));
            }
        }
    }
    let mustard_l = playfield_hit_ratio(&frame, 0, 500, 500, 500, is_scoreboard_mustard);
    let mustard_r = playfield_hit_ratio(&frame, 500, 500, 500, 500, is_scoreboard_mustard);
    assert!(
        mustard_l > 0.12 && mustard_r > 0.10,
        "fixture must trip the old pair floors (l={mustard_l:.4} r={mustard_r:.4})"
    );
    assert!(
        mustard_l <= 0.30 && mustard_r <= 0.25,
        "fixture must stay under the raised pair floors (l={mustard_l:.4} r={mustard_r:.4})"
    );
    assert!(
        nameplate_potg_signal(&frame),
        "mustard on both lower halves under 0.30/0.25 is not a Tab slab (l={mustard_l:.4} r={mustard_r:.4})"
    );
}

#[test]
fn potg_orange_rejects_hue_just_below_the_widened_window() {
    // hue_near(40, 20) accepts 20-60. Hue 19 is the first step below.
    assert!(!is_potg_orange(180, 57, 0), "hue 19 must stay out");
    assert!(is_potg_orange(180, 60, 0), "hue 20 is the lower edge");
    assert!(is_potg_orange(255, 148, 46), "current orange battletag");
    assert!(is_potg_orange(255, 221, 0), "older gold battletag");
}

#[test]
fn upper_left_silver_name_card_is_not_a_safe_nameplate_wake() {
    // Some POTG intros put PLAY OF THE GAME in the upper-left with a
    // silver/white name, not an orange battletag. A white-only upper gate
    // would also light on bright hero clothing, so this layout stays off
    // the cheap nameplate path.
    let mut img = RgbImage::from_pixel(640, 360, Rgb([90, 80, 70]));
    for y in 68..82 {
        for x in 40..250 {
            if x % 8 < 3 {
                img.put_pixel(x, y, Rgb([235, 235, 235]));
            }
        }
    }
    for y in 92..112 {
        for x in 50..260 {
            if x % 6 < 3 {
                img.put_pixel(x, y, Rgb([220, 220, 225]));
            }
        }
    }
    assert!(
        !nameplate_potg_signal(&img),
        "upper-left silver-name POTG is not the lower-left orange nameplate"
    );
}
