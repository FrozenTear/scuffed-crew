use image::{DynamicImage, Rgb, RgbImage};

use super::*;
use crate::detect::GamePhase;
use crate::detect::match_start::{PhaseSource, detect_phase_polled_with, detect_phase_with_rgb};
use crate::detect::stability::FrameStability;
use crate::frame::geometry::game_rect_16_9;
use crate::shadow::result::phrase::{Phrase, PhraseRead};

fn fill_rect(img: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 3]) {
    let (w, h) = img.dimensions();
    for y in y0.min(h)..y1.min(h) {
        for x in x0.min(w)..x1.min(w) {
            img.put_pixel(x, y, Rgb(color));
        }
    }
}

/// Synthetic pre-ban Preferred Hero screen at any resolution (16:9 or ultrawide).
/// Mirrors the 2560x1440 reference layout: dark navy/indigo background, top
/// header, flanking horizontal orange accent bars, three hero portrait grids
/// (with two roles dimmed), dimmed right-side YOUR VOTES column, and bottom
/// brown/orange READY button.
fn preferred_hero_frame(w: u32, h: u32, with_ready: bool, with_cyan_entry: bool) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb([14, 20, 44]));
    let (gx, gy, gw, gh) = game_rect_16_9(w, h);
    let px = |s: f32| gx + (s * gw as f32) as u32;
    let py = |s: f32| gy + (s * gh as f32) as u32;

    // Slight navy/indigo gradient across the full playfield.
    for y in gy..gy + gh {
        let t = (y - gy) as f32 / gh as f32;
        let c = [
            (16.0 + t * 8.0) as u8,
            (22.0 + t * 10.0) as u8,
            (48.0 + t * 16.0) as u8,
        ];
        for x in gx..gx + gw {
            img.put_pixel(x, y, Rgb(c));
        }
    }

    // Top-left "ROLE QUEUE" and top-right map name text blocks (white).
    fill_rect(
        &mut img,
        px(0.03),
        py(0.03),
        px(0.14),
        py(0.06),
        [230, 234, 242],
    );
    fill_rect(
        &mut img,
        px(0.84),
        py(0.03),
        px(0.96),
        py(0.06),
        [230, 234, 242],
    );

    // Centered title text ("SELECT A PREFERRED HERO 15") + subheader.
    fill_rect(
        &mut img,
        px(0.36),
        py(0.14),
        px(0.64),
        py(0.18),
        [235, 238, 245],
    );
    fill_rect(
        &mut img,
        px(0.39),
        py(0.19),
        px(0.61),
        py(0.21),
        [180, 190, 210],
    );

    // Symmetric flanking horizontal orange accent bars at y ~0.16h.
    fill_rect(
        &mut img,
        px(0.22),
        py(0.155),
        px(0.34),
        py(0.168),
        [232, 134, 32],
    );
    fill_rect(
        &mut img,
        px(0.66),
        py(0.155),
        px(0.78),
        py(0.168),
        [232, 134, 32],
    );

    // Three hero portrait grids (TANK dimmed, DAMAGE active, SUPPORT dimmed).
    let grids = [
        (0.12f32, 0.30f32, false),
        (0.33f32, 0.57f32, true),
        (0.60f32, 0.78f32, false),
    ];
    for (gx0, gx1, active) in grids {
        let cols = if active { 6 } else { 4 };
        let rows = 3;
        let cell_w = (gx1 - gx0) / cols as f32;
        let cell_h = 0.14f32;
        for r in 0..rows {
            for c in 0..cols {
                let x0 = px(gx0 + c as f32 * cell_w + 0.004);
                let x1 = px(gx0 + (c + 1) as f32 * cell_w - 0.004);
                let y0 = py(0.30 + r as f32 * (cell_h + 0.02));
                let y1 = py(0.30 + r as f32 * (cell_h + 0.02) + cell_h);
                let color = if active {
                    [
                        (70 + ((c * 37 + r * 53) % 165)) as u8,
                        (80 + ((c * 61 + r * 29) % 150)) as u8,
                        (90 + ((c * 43 + r * 71) % 145)) as u8,
                    ]
                } else {
                    [
                        (30 + ((c * 19 + r * 17) % 45)) as u8,
                        (36 + ((c * 23 + r * 13) % 45)) as u8,
                        (52 + ((c * 17 + r * 29) % 50)) as u8,
                    ]
                };
                fill_rect(&mut img, x0, y0, x1, y1, color);
            }
        }
    }

    // Dimmed right-side "YOUR VOTES" column with 3 empty ban slots.
    fill_rect(
        &mut img,
        px(0.83),
        py(0.28),
        px(0.95),
        py(0.76),
        [22, 30, 56],
    );
    for i in 0..3 {
        let sy = 0.34 + i as f32 * 0.13;
        fill_rect(
            &mut img,
            px(0.85),
            py(sy),
            px(0.93),
            py(sy + 0.09),
            [12, 16, 32],
        );
    }

    // Bottom-center brown/orange READY button.
    if with_ready {
        fill_rect(
            &mut img,
            px(0.43),
            py(0.88),
            px(0.57),
            py(0.94),
            [168, 96, 34],
        );
    }

    // Optional initial-entry bright cyan horizontal banner across the hero grids.
    if with_cyan_entry {
        fill_rect(
            &mut img,
            px(0.0),
            py(0.44),
            px(1.0),
            py(0.56),
            [38, 212, 242],
        );
        // White banner title text in center.
        fill_rect(
            &mut img,
            px(0.30),
            py(0.48),
            px(0.70),
            py(0.52),
            [245, 250, 255],
        );
    }

    img
}

/// Synthetic post-ban HeroSelect screen: 3D map/hero-stage background (day or
/// night) and a single horizontal hero portrait strip across the bottom.
fn post_ban_hero_select_frame(w: u32, h: u32, night_map: bool) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    // 3D map / hero stage background.
    for y in 0..h {
        for x in 0..w {
            let c = if night_map {
                [24, 30, 52]
            } else {
                let sky = (135 + (y * 60 / h.max(1))) as u8;
                [sky.saturating_sub(15), sky, sky.saturating_add(15)]
            };
            img.put_pixel(x, y, Rgb(c));
        }
    }
    // 3D hero model silhouette in center stage.
    fill_rect(
        &mut img,
        w * 40 / 100,
        h * 22 / 100,
        w * 60 / 100,
        h * 76 / 100,
        [195, 165, 130],
    );
    // Single horizontal hero portrait strip along the bottom (y: 0.80..0.95).
    for i in 0..24u32 {
        let x0 = w * (6 + i * 37 / 10) / 100;
        let x1 = (x0 + w * 3 / 100).min(w);
        let color = [
            (60 + (i * 47 % 185)) as u8,
            (75 + (i * 71 % 165)) as u8,
            (85 + (i * 53 % 160)) as u8,
        ];
        fill_rect(&mut img, x0, h * 80 / 100, x1, h * 95 / 100, color);
    }
    img
}

/// Synthetic HeroBan screen: dark navy/indigo chrome with bright red BAN HEROES
/// header accent and red flanking bars.
fn hero_ban_frame(w: u32, h: u32) -> RgbImage {
    let mut img = preferred_hero_frame(w, h, false, false);
    // Replace orange flanking bars and header with bright HeroBan red.
    fill_rect(
        &mut img,
        w * 22 / 100,
        h * 15 / 100,
        w * 34 / 100,
        h * 17 / 100,
        [215, 36, 40],
    );
    fill_rect(
        &mut img,
        w * 66 / 100,
        h * 15 / 100,
        w * 78 / 100,
        h * 17 / 100,
        [215, 36, 40],
    );
    fill_rect(
        &mut img,
        w * 40 / 100,
        h * 7 / 100,
        w * 60 / 100,
        h * 11 / 100,
        [210, 32, 36],
    );
    img
}

/// Synthetic MapVote screen: dark navy chrome and 3 colorful map cards, with no
/// orange header bars, no READY button, and no cyan entry banner.
fn map_vote_frame(w: u32, h: u32) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb([16, 25, 54]));
    for i in 0..3u32 {
        let x0 = w * (12 + i * 27) / 100;
        let x1 = x0 + w * 22 / 100;
        let color = [
            (90 + i * 45) as u8,
            (130 + i * 30) as u8,
            (170 - i * 35) as u8,
        ];
        fill_rect(&mut img, x0, h * 30 / 100, x1, h * 72 / 100, color);
    }
    img
}

#[test]
fn detects_steady_preferred_hero_across_resolutions_and_ultrawide() {
    for (w, h) in [(2560, 1440), (1920, 1080), (1280, 720), (3440, 1440)] {
        let rgb = preferred_hero_frame(w, h, true, false);
        let s = scores(&rgb);
        assert!(
            s.is_preferred_hero() && is_preferred_hero(&rgb),
            "failed at {w}x{h}: {s:?}"
        );
        assert!(
            s.has_steady_chrome(),
            "expected steady chrome at {w}x{h}: {s:?}"
        );
    }
}

#[test]
fn detects_initial_entry_cyan_banner_even_without_orange_bars_or_ready() {
    let mut rgb = preferred_hero_frame(1920, 1080, false, true);
    // Erase the orange flanking bars to simulate the entry banner arriving first.
    fill_rect(&mut rgb, 0, 120, 1920, 220, [18, 24, 52]);
    let s = scores(&rgb);
    assert!(s.has_entry_banner(), "expected cyan entry banner: {s:?}");
    assert!(
        s.is_preferred_hero() && is_preferred_hero(&rgb),
        "entry banner must confirm PreferredHero: {s:?}"
    );
}

#[test]
fn detects_post_ready_state_via_strong_symmetric_orange_bars() {
    let rgb = preferred_hero_frame(2560, 1440, false, false);
    let s = scores(&rgb);
    assert!(s.ready_button < READY_BUTTON_MIN);
    assert!(
        s.has_strong_orange_bars(),
        "expected strong orange bars: {s:?}"
    );
    assert!(is_preferred_hero(&rgb));
}

#[test]
fn rejects_post_ban_hero_select_day_and_night_maps() {
    for night in [false, true] {
        let rgb = post_ban_hero_select_frame(1920, 1080, night);
        let s = scores(&rgb);
        assert!(
            !s.is_preferred_hero() && !is_preferred_hero(&rgb),
            "post-ban HeroSelect (night={night}) misdetected as PreferredHero: {s:?}"
        );
        assert!(
            !has_dark_navy_chrome(&rgb),
            "post-ban HeroSelect (night={night}) must not pass dark navy chrome"
        );
    }
}

#[test]
fn rejects_hero_ban_map_vote_flat_navy_and_gameplay() {
    let ban = hero_ban_frame(1920, 1080);
    assert!(
        !is_preferred_hero(&ban),
        "HeroBan must be vetoed by red accent"
    );

    let vote = map_vote_frame(1920, 1080);
    assert!(
        !is_preferred_hero(&vote),
        "MapVote has no orange bars, READY button, or cyan banner"
    );

    let flat_navy = RgbImage::from_pixel(1280, 720, Rgb([16, 25, 50]));
    assert!(
        !is_preferred_hero(&flat_navy),
        "flat navy must fail mid variance"
    );

    let black = RgbImage::from_pixel(1280, 720, Rgb([0, 0, 0]));
    assert!(!is_preferred_hero(&black));

    let bright = RgbImage::from_pixel(1280, 720, Rgb([180, 200, 215]));
    assert!(!is_preferred_hero(&bright));
}

#[test]
fn polled_classifier_distinguishes_preferred_hero_ban_and_select_without_english_ocr() {
    let poll = |rgb: &RgbImage,
                source: PhaseSource,
                words: &dyn Fn(Phrase, &RgbImage) -> Option<PhraseRead>,
                ocr: &dyn Fn(&DynamicImage) -> Option<String>| {
        let img = DynamicImage::ImageRgb8(rgb.clone());
        let mut stab = FrameStability::default();
        assert_eq!(
            detect_phase_polled_with(&img, rgb, &mut stab, source, false, words, ocr),
            GamePhase::Unknown,
            "first sighting defers"
        );
        detect_phase_polled_with(&img, rgb, &mut stab, source, false, words, ocr)
    };

    let absent = |_: Phrase, _: &RgbImage| Some(PhraseRead::Absent(0.1));
    let non_english_ocr = |_: &DynamicImage| Some("WAEHLE EINEN BEVORZUGTEN HELDEN".to_string());

    // 1. PreferredHero confirmed by layout alone under both Words (even with all
    //    phrase masks absent) and Ocr (even with non-English text).
    let pref = preferred_hero_frame(1920, 1080, true, false);
    assert_eq!(
        poll(&pref, PhaseSource::Words, &absent, &|_| panic!(
            "OCR should not run"
        )),
        GamePhase::PreferredHero
    );
    assert_eq!(
        poll(
            &pref,
            PhaseSource::Ocr,
            &|_, _| panic!("words unused"),
            &non_english_ocr
        ),
        GamePhase::PreferredHero
    );

    // 2. HeroBan wins over PreferredHero (red header veto + ban priority).
    let ban = hero_ban_frame(1920, 1080);
    let ban_sure = |p: Phrase, _: &RgbImage| {
        Some(if p == Phrase::BanHeroes {
            PhraseRead::Sure(0.95)
        } else {
            PhraseRead::Absent(0.1)
        })
    };
    assert_eq!(
        poll(&ban, PhaseSource::Words, &ban_sure, &|_| panic!(
            "OCR should not run"
        )),
        GamePhase::HeroBan
    );
    assert_eq!(
        poll(&ban, PhaseSource::Ocr, &|_, _| None, &|_| Some(
            "BAN HEROES 20".into()
        )),
        GamePhase::HeroBan
    );

    // 3. Post-ban HeroSelect (bright 3D stage + bottom strip) stays HeroSelect,
    //    never PreferredHero, even on generic "SELECT YOUR HERO" or "ASSEMBLE" text.
    let mut select = post_ban_hero_select_frame(1920, 1080, false);
    // Dark top eighth header bar as on the post-ban select screen.
    fill_rect(&mut select, 0, 0, 1920, 135, [14, 14, 18]);
    assert_eq!(
        poll(&select, PhaseSource::Ocr, &|_, _| None, &|_| Some(
            "ASSEMBLE YOUR TEAM".into()
        )),
        GamePhase::HeroSelect
    );
    assert_eq!(
        poll(&select, PhaseSource::Ocr, &|_, _| None, &|_| Some(
            "SELECT YOUR HERO".into()
        )),
        GamePhase::HeroSelect
    );
}

#[test]
fn one_shot_detect_phase_returns_preferred_hero_on_layout() {
    let pref = preferred_hero_frame(1280, 720, true, false);
    let img = DynamicImage::ImageRgb8(pref.clone());
    assert_eq!(detect_phase_with_rgb(&img, &pref), GamePhase::PreferredHero);
}
