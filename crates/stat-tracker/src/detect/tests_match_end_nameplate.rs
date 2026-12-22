//! Nameplate POTG ROI tests for [`super`].
//!
//! Synthetic layouts only. Untitled 1440p cards put PLAY OF THE GAME at
//! y ~71-75% and the battletag at y ~77-83%. A Player Title line shifts
//! that block up: title y ~66-71%, battletag y ~72-80%. Both layouts
//! have to wake. Gold `rgb(255, 221, 0)` and orange `rgb(255, 148, 46)`
//! both have to wake.

use super::*;
use image::{Rgb, RgbImage};

/// Lower-left card at the measured 1440p bands. `name` is the battletag
/// colour: current orange, or the older gold.
fn lower_left_nameplate_frame(name: [u8; 3]) -> RgbImage {
    let mut img = RgbImage::from_pixel(640, 360, Rgb([110, 95, 85]));
    for y in 0..360 {
        for x in 280..640 {
            img.put_pixel(x, y, Rgb([150, 120, 100]));
        }
    }
    // Chat-like white ticks in the old title band (y 58-70%). These must
    // not be what opens the white gate.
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

#[test]
fn lower_left_nameplate_wakes_on_current_orange_and_older_gold() {
    for (name, label) in [
        ([255, 148, 46], "current orange battletag"),
        ([255, 221, 0], "older gold battletag"),
    ] {
        let frame = lower_left_nameplate_frame(name);
        let img = DynamicImage::ImageRgb8(frame.clone());
        let orange = playfield_hit_ratio(
            &frame,
            NAMEPLATE_ORANGE_X_PM,
            NAMEPLATE_ORANGE_Y_PM,
            NAMEPLATE_ORANGE_W_PM,
            NAMEPLATE_ORANGE_H_PM,
            is_potg_orange,
        );
        let white = playfield_hit_ratio(
            &frame,
            NAMEPLATE_WHITE_X_PM,
            NAMEPLATE_WHITE_Y_PM,
            NAMEPLATE_WHITE_W_PM,
            NAMEPLATE_WHITE_H_PM,
            is_title_white,
        );
        assert!(
            nameplate_potg_signal(&frame),
            "{label} at the real lower-left bands must wake (orange={orange:.4} white={white:.4})"
        );
        assert!(
            detect_end_reel(&img, &frame),
            "{label} nameplate must wake the end reel"
        );
    }
}

#[test]
fn chat_band_white_without_the_title_does_not_nameplate_wake() {
    let mut frame = lower_left_nameplate_frame([255, 148, 46]);
    // Erase the real title band; leave chat ticks and the orange name.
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

/// Titled lower-left card: Player Title shifts the block up.
/// White title y ~66-71%, gold battletag y ~72-80%.
fn titled_nameplate_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(640, 360, Rgb([40, 40, 40]));
    for y in 238..256 {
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
fn titled_lower_left_nameplate_wakes() {
    let frame = titled_nameplate_frame();
    let img = DynamicImage::ImageRgb8(frame.clone());
    let orange = playfield_hit_ratio(
        &frame,
        NAMEPLATE_ORANGE_X_PM,
        NAMEPLATE_ORANGE_Y_PM,
        NAMEPLATE_ORANGE_W_PM,
        NAMEPLATE_ORANGE_H_PM,
        is_potg_orange,
    );
    let white = playfield_hit_ratio(
        &frame,
        NAMEPLATE_WHITE_X_PM,
        NAMEPLATE_WHITE_Y_PM,
        NAMEPLATE_WHITE_W_PM,
        NAMEPLATE_WHITE_H_PM,
        is_title_white,
    );
    assert!(
        nameplate_potg_signal(&frame),
        "titled card must wake (orange={orange:.4} white={white:.4})"
    );
    assert!(
        detect_end_reel(&img, &frame),
        "titled card must wake the end reel"
    );
}

#[test]
fn chat_above_the_title_band_does_not_nameplate_wake() {
    // White chat ticks above y 66%, plus a gold blob. The title band
    // starts at 66%, so chat must not open the white gate.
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
fn warm_hero_on_the_right_does_not_scoreboard_veto_a_nameplate() {
    let mut frame = lower_left_nameplate_frame([255, 148, 46]);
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
