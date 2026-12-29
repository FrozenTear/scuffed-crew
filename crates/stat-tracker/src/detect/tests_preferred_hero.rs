use image::{DynamicImage, Rgb, RgbImage};

use super::*;
use crate::detect::GamePhase;
use crate::detect::match_start::{PhaseSource, detect_phase_polled_with, detect_phase_with_rgb};
use crate::detect::role_icons::{TMPL_DMG, TMPL_SUP, TMPL_TANK};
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

fn paint_role_icon(img: &mut RgbImage, cx: f32, cy: f32, tmpl: &[f32; 256]) {
    let (w, h) = img.dimensions();
    let (gx, gy, gw, gh) = game_rect_16_9(w, h);
    let pw = ((gh as f32) * 22.0 / 1440.0).round().max(10.0) as u32;
    let cx_px = gx as f32 + cx * gw as f32;
    let cy_px = gy as f32 + cy * gh as f32;
    let x0 = (cx_px - pw as f32 * 0.5).round() as i32;
    let y0 = (cy_px - pw as f32 * 0.5).round() as i32;
    for y in 0..pw {
        for x in 0..pw {
            let tx = (x * 16 / pw).min(15);
            let ty = (y * 16 / pw).min(15);
            let v = (tmpl[(ty * 16 + tx) as usize] + 90.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            let px = x0 + x as i32;
            let py = y0 + y as i32;
            if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                img.put_pixel(px as u32, py as u32, Rgb([v, v, v]));
            }
        }
    }
}

/// Synthetic pre-ban Preferred Hero screen at any resolution (16:9 or ultrawide).
/// Navy chrome, three role icons, cool-dark gutters, and Row-0 nameplate
/// contrast. Optional cyan entry banner sits below Row 0.
fn preferred_hero_frame(w: u32, h: u32, with_cyan_entry: bool) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb([14, 20, 44]));
    let (gx, gy, gw, gh) = game_rect_16_9(w, h);
    let px = |s: f32| gx + (s * gw as f32) as u32;
    let py = |s: f32| gy + (s * gh as f32) as u32;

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
    fill_rect(
        &mut img,
        px(0.36),
        py(0.14),
        px(0.64),
        py(0.18),
        [235, 238, 245],
    );

    paint_role_icon(&mut img, 0.1935, 0.2865, &TMPL_TANK);
    paint_role_icon(&mut img, 0.3801, 0.2870, &TMPL_DMG);
    paint_role_icon(&mut img, 0.6503, 0.2874, &TMPL_SUP);

    let columns = [(0.190f32, 0.352f32), (0.377, 0.622), (0.647, 0.810)];
    for (i, (xa, xb)) in columns.iter().copied().enumerate() {
        let cols = if i == 1 { 6 } else { 4 };
        let cell_w = (xb - xa) / cols as f32;
        for c in 0..cols {
            let color = [
                (70 + ((c * 37 + i * 53) % 165)) as u8,
                (80 + ((c * 61 + i * 29) % 150)) as u8,
                (90 + ((c * 43 + i * 71) % 145)) as u8,
            ];
            fill_rect(
                &mut img,
                px(xa + c as f32 * cell_w + 0.004),
                py(0.310),
                px(xa + (c + 1) as f32 * cell_w - 0.004),
                py(0.368),
                color,
            );
        }
        fill_rect(
            &mut img,
            px(xa),
            py(0.375),
            px(xb),
            py(0.398),
            [188, 192, 204],
        );
        fill_rect(&mut img, px(xa), py(0.401), px(xb), py(0.406), [12, 16, 32]);
        for r in 1..3 {
            fill_rect(
                &mut img,
                px(xa),
                py(0.420 + r as f32 * 0.12),
                px(xb),
                py(0.520 + r as f32 * 0.12),
                [48, 56, 88],
            );
        }
    }

    for gutter in [
        [0.357, 0.305, 0.372, 0.415],
        [0.628, 0.305, 0.642, 0.415],
        [0.166, 0.305, 0.183, 0.415],
        [0.818, 0.305, 0.850, 0.415],
    ] {
        fill_rect(
            &mut img,
            px(gutter[0]),
            py(gutter[1]),
            px(gutter[2]),
            py(gutter[3]),
            [14, 20, 44],
        );
    }

    fill_rect(
        &mut img,
        px(0.43),
        py(0.88),
        px(0.57),
        py(0.94),
        [168, 96, 34],
    );

    if with_cyan_entry {
        fill_rect(
            &mut img,
            px(0.0),
            py(0.44),
            px(1.0),
            py(0.56),
            [38, 212, 242],
        );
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

fn post_ban_hero_select_frame(w: u32, h: u32, night_map: bool) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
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
    fill_rect(
        &mut img,
        w * 40 / 100,
        h * 22 / 100,
        w * 60 / 100,
        h * 76 / 100,
        [195, 165, 130],
    );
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

fn hero_ban_frame(w: u32, h: u32) -> RgbImage {
    let mut img = preferred_hero_frame(w, h, false);
    let (gx, gy, gw, gh) = game_rect_16_9(w, h);
    let px = |s: f32| gx + (s * gw as f32) as u32;
    let py = |s: f32| gy + (s * gh as f32) as u32;
    fill_rect(
        &mut img,
        px(0.22),
        py(0.15),
        px(0.34),
        py(0.17),
        [215, 36, 40],
    );
    fill_rect(
        &mut img,
        px(0.66),
        py(0.15),
        px(0.78),
        py(0.17),
        [215, 36, 40],
    );
    fill_rect(
        &mut img,
        px(0.40),
        py(0.07),
        px(0.60),
        py(0.11),
        [210, 32, 36],
    );
    img
}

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

fn challenges_rewards_frame(w: u32, h: u32) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb([18, 22, 40]));
    fill_rect(
        &mut img,
        w * 8 / 100,
        h * 12 / 100,
        w * 92 / 100,
        h * 22 / 100,
        [40, 48, 78],
    );
    for i in 0..4u32 {
        fill_rect(
            &mut img,
            w * (10 + i * 22) / 100,
            h * 30 / 100,
            w * (28 + i * 22) / 100,
            h * 78 / 100,
            [70 + i as u8 * 20, 90, 130],
        );
    }
    img
}

fn assert_parity(rgb: &RgbImage) {
    let s = scores(rgb);
    assert_eq!(
        s.is_preferred_hero(),
        is_preferred_hero(rgb),
        "scores/is_preferred_hero parity failed: {s:?}"
    );
}

#[test]
fn detects_steady_preferred_hero_across_resolutions_and_ultrawide() {
    for (w, h) in [
        (2560, 1440),
        (1920, 1080),
        (1280, 720),
        (3440, 1440),
        (2560, 1600),
        (1921, 1081),
        (1024, 768),
        (640, 360),
    ] {
        let rgb = preferred_hero_frame(w, h, false);
        let s = scores(&rgb);
        assert_parity(&rgb);
        assert!(
            s.is_preferred_hero() && is_preferred_hero(&rgb),
            "failed at {w}x{h}: {s:?}"
        );
    }
}

#[test]
fn detects_cyan_banner_preferred_hero_across_resolutions_and_ultrawide() {
    for (w, h) in [(2560, 1440), (1920, 1080), (1280, 720), (3440, 1440)] {
        let rgb = preferred_hero_frame(w, h, true);
        let s = scores(&rgb);
        assert_parity(&rgb);
        assert!(
            s.is_preferred_hero() && is_preferred_hero(&rgb),
            "cyan-banner PreferredHero failed at {w}x{h}: {s:?}"
        );
    }
}

#[test]
fn top_right_red_map_flag_does_not_veto_preferred_hero() {
    let mut rgb = preferred_hero_frame(2560, 1440, false);
    let (gx, gy, gw, gh) = game_rect_16_9(2560, 1440);
    let px = |s: f32| gx + (s * gw as f32) as u32;
    let py = |s: f32| gy + (s * gh as f32) as u32;
    // Keep the flag in the top-right corner, outside BAN_RED_BOX (x < 0.82)
    // and TITLE_RED_BOX (x < 0.92, y >= 0.08).
    fill_rect(
        &mut rgb,
        px(0.93),
        py(0.015),
        px(0.995),
        py(0.07),
        [210, 28, 32],
    );
    let s = scores(&rgb);
    assert_parity(&rgb);
    assert!(
        s.ban_red < BAN_RED_MAX,
        "top-right map flag must stay outside the center-only veto: {s:?}"
    );
    assert!(
        s.is_preferred_hero() && is_preferred_hero(&rgb),
        "Lijiang-style top-right red flag must not veto PreferredHero: {s:?}"
    );
}

#[test]
fn hero_ban_red_header_vetoes_preferred_hero() {
    let ban = hero_ban_frame(1920, 1080);
    let s = scores(&ban);
    assert_parity(&ban);
    assert!(
        s.has_ban_red_veto() || s.ban_red >= BAN_RED_MAX || s.title_red >= 0.005,
        "HeroBan red header must raise the red veto: {s:?}"
    );
    assert!(
        !s.is_preferred_hero() && !is_preferred_hero(&ban),
        "HeroBan must be vetoed by red accent: {s:?}"
    );
}

#[test]
fn rejects_post_game_flat_navy_map_vote_hero_select_and_missing_structure() {
    let challenges = challenges_rewards_frame(1920, 1080);
    assert_parity(&challenges);
    assert!(
        !is_preferred_hero(&challenges),
        "post-game Challenges and Rewards must return false"
    );

    let vote = map_vote_frame(1920, 1080);
    assert_parity(&vote);
    assert!(!is_preferred_hero(&vote), "MapVote must return false");

    let flat_navy = RgbImage::from_pixel(1280, 720, Rgb([16, 25, 50]));
    assert_parity(&flat_navy);
    assert!(
        !is_preferred_hero(&flat_navy),
        "flat navy must return false"
    );

    for night in [false, true] {
        let rgb = post_ban_hero_select_frame(1920, 1080, night);
        assert_parity(&rgb);
        assert!(
            !is_preferred_hero(&rgb),
            "post-ban HeroSelect (night={night}) misdetected as PreferredHero"
        );
        assert!(
            !has_dark_navy_chrome(&rgb),
            "post-ban HeroSelect (night={night}) must not pass dark navy chrome"
        );
    }

    let mut missing_icons = preferred_hero_frame(1920, 1080, false);
    let (gx, gy, gw, gh) = game_rect_16_9(1920, 1080);
    fill_rect(
        &mut missing_icons,
        gx,
        gy + (0.26 * gh as f32) as u32,
        gx + gw,
        gy + (0.30 * gh as f32) as u32,
        [16, 22, 48],
    );
    assert_parity(&missing_icons);
    assert!(
        !is_preferred_hero(&missing_icons),
        "missing role icons must return false: {:?}",
        scores(&missing_icons)
    );

    let mut missing_gutters = preferred_hero_frame(1920, 1080, false);
    let px = |s: f32| gx + (s * gw as f32) as u32;
    let py = |s: f32| gy + (s * gh as f32) as u32;
    for gutter in [
        [0.357, 0.305, 0.372, 0.415],
        [0.628, 0.305, 0.642, 0.415],
        [0.166, 0.305, 0.183, 0.415],
        [0.818, 0.305, 0.850, 0.415],
    ] {
        fill_rect(
            &mut missing_gutters,
            px(gutter[0]),
            py(gutter[1]),
            px(gutter[2]),
            py(gutter[3]),
            [180, 90, 40],
        );
    }
    assert_parity(&missing_gutters);
    assert!(
        !is_preferred_hero(&missing_gutters),
        "missing cool-dark gutters must return false: {:?}",
        scores(&missing_gutters)
    );

    let black = RgbImage::from_pixel(1280, 720, Rgb([0, 0, 0]));
    assert_parity(&black);
    assert!(!is_preferred_hero(&black));

    let bright = RgbImage::from_pixel(1280, 720, Rgb([180, 200, 215]));
    assert_parity(&bright);
    assert!(!is_preferred_hero(&bright));
}

#[test]
fn dimmed_endorsement_overlay_still_detects_preferred_hero() {
    let mut rgb = preferred_hero_frame(2560, 1440, false);
    for y in 0..rgb.height() {
        for x in 0..rgb.width() {
            let [r, g, b] = rgb.get_pixel(x, y).0;
            rgb.put_pixel(x, y, Rgb([r / 3, g / 3, b / 3]));
        }
    }
    let s = scores(&rgb);
    assert_parity(&rgb);
    assert!(
        s.top_navy < TOP_NAVY_MIN || s.bottom_navy() < BOTTOM_NAVY_MIN,
        "dimmed overlay should fail the normal navy share gate: {s:?}"
    );
    assert!(
        s.is_preferred_hero() && is_preferred_hero(&rgb),
        "dimmed N-key overlay must still detect PreferredHero: {s:?}"
    );
}

#[test]
fn scores_parity_holds_on_positive_and_negative_frames() {
    let frames = [
        preferred_hero_frame(1280, 720, false),
        preferred_hero_frame(1920, 1080, true),
        hero_ban_frame(1920, 1080),
        map_vote_frame(1280, 720),
        post_ban_hero_select_frame(1920, 1080, false),
        RgbImage::from_pixel(1280, 720, Rgb([16, 25, 50])),
    ];
    for rgb in frames {
        assert_parity(&rgb);
    }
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

    let pref = preferred_hero_frame(1920, 1080, false);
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

    let mut select = post_ban_hero_select_frame(1920, 1080, false);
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
    let pref = preferred_hero_frame(1280, 720, false);
    let img = DynamicImage::ImageRgb8(pref.clone());
    assert_eq!(detect_phase_with_rgb(&img, &pref), GamePhase::PreferredHero);
}

#[test]
fn empty_and_tiny_frames_are_not_preferred_hero() {
    for (w, h) in [(0, 0), (1, 1), (8, 8)] {
        let rgb = RgbImage::from_pixel(w, h, Rgb([16, 22, 48]));
        assert!(!is_preferred_hero(&rgb), "{w}x{h}");
    }
}

#[test]
fn post_ban_hero_select_with_role_icons_is_not_preferred_hero() {
    let mut rgb = post_ban_hero_select_frame(2560, 1440, false);
    paint_role_icon(&mut rgb, 0.1935, 0.2865, &TMPL_TANK);
    paint_role_icon(&mut rgb, 0.3801, 0.2870, &TMPL_DMG);
    paint_role_icon(&mut rgb, 0.6503, 0.2874, &TMPL_SUP);
    assert!(!is_preferred_hero(&rgb));
}
