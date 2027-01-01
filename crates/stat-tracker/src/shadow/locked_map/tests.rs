//! Pack load, on-disk override, blank rejection, synthetic self-match.

use image::{DynamicImage, Rgb, RgbImage};

use super::templates::{SEED_CHARS, SEED_GLYPHS, TemplateSet};
use super::{
    FLOOR, H_STRIP, LockedMapRead, LockedMapReader, MARGIN, W_STRIP, compose_one,
    read_locked_map_title,
};

#[test]
fn embedded_templates_json_loads_cleanly() {
    let set = TemplateSet::embedded().expect("seed pack");
    assert_eq!(set.glyphs.len(), SEED_GLYPHS);
    assert_eq!(set.chars(), SEED_CHARS);
    assert_eq!(set.recognizer, super::RECOGNIZER_ID);
    assert_eq!(set.feature, super::FEATURE_ID);
    assert_eq!(set.height, super::H_TPL);
    assert_eq!(set.pad, super::PAD);
    assert!((set.shear - super::SHEAR).abs() < 1e-6);
    assert!((set.gap - super::GAP).abs() < 1e-4);
    assert!((set.space - super::SPACE).abs() < 1e-4);
    for g in &set.glyphs {
        assert_eq!(g.height, super::HP);
        assert_eq!(g.dim, 2 * g.width * g.height);
        assert_eq!(g.i8.len(), g.dim);
        let mut sq = 0.0f32;
        for &q in &g.i8 {
            let v = f32::from(q);
            assert!(v.is_finite(), "glyph {}", g.ch);
            sq += v * v;
        }
        let norm = sq.sqrt();
        assert!(norm.is_finite() && norm > 0.0, "glyph {} norm {norm}", g.ch);
    }
}

#[test]
fn on_disk_templates_json_overrides_the_embedded_seed() {
    let dir = tempfile::tempdir().expect("temp");
    let pack_dir = dir.path().join(super::TEMPLATE_DIR);
    std::fs::create_dir_all(&pack_dir).unwrap();
    let set = TemplateSet::embedded().unwrap();
    std::fs::write(
        pack_dir.join(super::PACK_FILE),
        serde_json::to_string(&set).unwrap(),
    )
    .unwrap();
    let loaded = TemplateSet::load(dir.path()).expect("on-disk pack");
    assert_eq!(loaded.glyphs.len(), set.glyphs.len());
    assert_eq!(loaded.glyphs[0].i8.len(), set.glyphs[0].i8.len());
    let reader = LockedMapReader::load_from_dir(dir.path());
    assert_eq!(reader.templates().glyphs.len(), SEED_GLYPHS);
    let from_str =
        LockedMapReader::from_json_str(&serde_json::to_string(&set).unwrap()).expect("json");
    assert_eq!(from_str.templates().chars(), SEED_CHARS);
}

#[test]
fn a_truncated_on_disk_pack_falls_back_to_the_embedded_seed() {
    let dir = tempfile::tempdir().expect("temp");
    let pack_dir = dir.path().join(super::TEMPLATE_DIR);
    std::fs::create_dir_all(&pack_dir).unwrap();
    let mut set = TemplateSet::embedded().unwrap();
    set.glyphs.truncate(1);
    std::fs::write(
        pack_dir.join(super::PACK_FILE),
        serde_json::to_string(&set).unwrap(),
    )
    .unwrap();
    assert!(TemplateSet::load(dir.path()).is_err());
    let reader = LockedMapReader::load_from_dir(dir.path());
    assert_eq!(reader.templates().glyphs.len(), SEED_GLYPHS);
}

#[test]
fn flat_blank_and_noisy_frames_return_none() {
    let reader = LockedMapReader::load_default();
    let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(2560, 1440, Rgb([18, 22, 40])));
    assert!(reader.read(&blank).is_none());
    assert!(read_locked_map_title(&blank).is_none());

    let mut noisy = RgbImage::from_pixel(2560, 1440, Rgb([20, 20, 20]));
    for (i, p) in noisy.pixels_mut().enumerate() {
        let v = ((i * 37) % 11) as u8;
        *p = Rgb([v, v, v]);
    }
    assert!(reader.read(&DynamicImage::ImageRgb8(noisy)).is_none());

    let flat_strip = vec![40.0f32; W_STRIP * H_STRIP];
    assert!(reader.read_strip(&flat_strip).is_none());

    let mut noise_strip = vec![0.0f32; W_STRIP * H_STRIP];
    for (i, v) in noise_strip.iter_mut().enumerate() {
        *v = ((i * 53) % 17) as f32;
    }
    assert!(reader.read_strip(&noise_strip).is_none());
}

#[test]
fn synthetic_self_match_reads_standard_and_seasonal_spellings() {
    let reader = LockedMapReader::load_default();
    let cases = [
        ("ILIOS", "Ilios"),
        ("NUMBANI", "Numbani"),
        ("KING'S ROW", "King's Row"),
        ("KING'S ROW (WINTER)", "King's Row"),
        ("GRÍMSVÖTN", "Watchpoint: Grímsvötn"),
        ("ESPERANÇA", "Esperanca"),
        ("PARAÍSO", "Paraiso"),
        ("BLIZZARD WORLD (WINTER)", "Blizzard World"),
        ("ADLERSBRUNN", "Eichenwalde"),
        ("HOLLYWOOD (HALLOWEEN)", "Hollywood"),
    ];
    for (spelling, canonical) in cases {
        let img = synth_frame(&reader, spelling);
        let read = reader
            .read(&img)
            .unwrap_or_else(|| panic!("expected a sure read of {spelling}"));
        assert_eq!(read.map, canonical, "{spelling}");
        assert!(
            read.score >= FLOOR && read.margin >= MARGIN,
            "{spelling} score {} margin {}",
            read.score,
            read.margin
        );
        assert_eq!(
            crate::parse::canonical_map(&read.map).as_deref(),
            Some(canonical),
            "{spelling} canonical"
        );
        assert!(
            crate::parse::map_is_known(&read.map),
            "{spelling} emitted {}",
            read.map
        );
    }
}

#[test]
fn synthetic_self_match_reads_ilios_at_1080p_ultrawide_and_portrait() {
    let reader = LockedMapReader::load_default();
    for (w, h) in [(1920, 1080), (3440, 1440), (1080, 1920)] {
        let img = synth_frame_at(&reader, "ILIOS", w, h);
        let read = reader
            .read(&img)
            .unwrap_or_else(|| panic!("expected a sure read of ILIOS at {w}x{h}"));
        assert_eq!(read.map, "Ilios", "{w}x{h}");
        assert!(crate::parse::map_is_known(&read.map));
    }
}

#[test]
fn a_short_hand_built_glyph_does_not_panic() {
    let g = super::templates::Glyph {
        ch: 'A',
        width: 4,
        height: 4,
        dim: 32,
        i8: vec![1, 2, 3],
    };
    assert!(g.gx().is_empty());
    assert!(g.gy().is_empty());
}

#[test]
fn threshold_gate_rejects_low_score_and_low_margin() {
    let low_score = LockedMapRead {
        map: "Ilios".into(),
        score: FLOOR - 0.01,
        margin: 0.20,
    };
    let low_margin = LockedMapRead {
        map: "Ilios".into(),
        score: 0.90,
        margin: MARGIN - 0.01,
    };
    let sure = LockedMapRead {
        map: "Ilios".into(),
        score: FLOOR,
        margin: MARGIN,
    };
    assert!(!low_score.is_sure());
    assert!(!low_margin.is_sure());
    assert!(sure.is_sure());

    let reader = LockedMapReader::load_default();
    // A strip that is not flat, but does not spell a map, stays unread.
    let mut strip = vec![30.0f32; W_STRIP * H_STRIP];
    for y in 0..H_STRIP {
        for x in 120..180 {
            strip[y * W_STRIP + x] = 200.0;
        }
    }
    assert!(reader.read_strip(&strip).is_none());
}

pub(crate) fn synth_frame(reader: &LockedMapReader, spelling: &str) -> DynamicImage {
    synth_frame_at(reader, spelling, 2560, 1440)
}

fn synth_frame_at(reader: &LockedMapReader, spelling: &str, fw: u32, fh: u32) -> DynamicImage {
    let set = reader.templates();
    let atlas = set.atlas();
    let variant = compose_one(&atlas, "synth", spelling, 1.0, set.gap, set.space)
        .unwrap_or_else(|| panic!("compose {spelling}"));
    let (gx, gy, tw) = canvas_from_atlas(&atlas, spelling, set.gap, set.space);
    let lum = poisson(&gx, &gy, super::HP, tw, 250);
    let mut strip = vec![20.0f32; W_STRIP * H_STRIP];
    let base_c = super::ANCHOR_R + super::RIGHT_GUARD + 2 * super::PAD - variant.tw;
    let x0 = base_c.saturating_sub(super::PAD);
    for y in 0..H_STRIP.min(super::HP) {
        for x in 0..tw {
            let dx = x0 + x;
            if dx < W_STRIP {
                strip[y * W_STRIP + dx] = lum[y * tw + x];
            }
        }
    }
    let (rx, ry, rw, rh) = crate::frame::geometry::game_rect_16_9(fw, fh);
    let x0c = rx + super::py_round64(0.75000 * rw as f64) as u32;
    let x1c = rx + super::py_round64(0.98125 * rw as f64) as u32;
    let y0c = ry + super::py_round64(0.0361111 * rh as f64) as u32;
    let y1c = ry + super::py_round64(0.0763889 * rh as f64) as u32;
    let cw = (x1c - x0c) as usize;
    let ch = (y1c - y0c) as usize;
    let up = super::resize_bilinear(&strip, W_STRIP, H_STRIP, cw, ch);
    let sheared = inverse_deslant(&up, cw, ch, set.shear);
    let mut rgb = RgbImage::from_pixel(fw, fh, Rgb([18, 20, 28]));
    for y in 0..ch {
        for x in 0..cw {
            let v = sheared[y * cw + x].clamp(0.0, 255.0).round() as u8;
            rgb.put_pixel(x0c + x as u32, y0c + y as u32, Rgb([v, v, v]));
        }
    }
    DynamicImage::ImageRgb8(rgb)
}

fn canvas_from_atlas(
    atlas: &std::collections::HashMap<char, &super::Glyph>,
    spelling: &str,
    gap: f32,
    space: f32,
) -> (Vec<f32>, Vec<f32>, usize) {
    let mut x = super::LEFT_GUARD as f32;
    let mut placed = Vec::new();
    let mut prev_space = true;
    let mut first = true;
    for ch in spelling.chars() {
        if ch == ' ' {
            x += space;
            prev_space = true;
            first = false;
            continue;
        }
        let g = atlas[&ch];
        if !first && !prev_space {
            x += gap;
        }
        placed.push((super::py_round(x) as usize, g.gw(), ch));
        x += g.gw() as f32;
        prev_space = false;
        first = false;
    }
    let total_w = super::py_round(x) as usize + super::RIGHT_GUARD;
    let canvas_w = total_w + 2 * super::PAD;
    let mut cx = vec![0.0f32; super::HP * canvas_w];
    let mut cy = vec![0.0f32; super::HP * canvas_w];
    for &(x0, _, ch) in &placed {
        super::blit_glyph(&mut cx, &mut cy, canvas_w, x0, atlas[&ch]);
    }
    (cx, cy, canvas_w)
}

fn poisson(gx: &[f32], gy: &[f32], h: usize, w: usize, iters: usize) -> Vec<f32> {
    let at = |p: &[f32], x: isize, y: isize| -> f32 {
        let xx = x.clamp(0, w as isize - 1) as usize;
        let yy = y.clamp(0, h as isize - 1) as usize;
        p[yy * w + xx]
    };
    let mut div = vec![0.0f32; w * h];
    for y in 0..h as isize {
        for x in 0..w as isize {
            div[y as usize * w + x as usize] = 0.5 * (at(gx, x + 1, y) - at(gx, x - 1, y))
                + 0.5 * (at(gy, x, y + 1) - at(gy, x, y - 1));
        }
    }
    let mut img = vec![0.0f32; w * h];
    for _ in 0..iters {
        let mut next = vec![0.0f32; w * h];
        for y in 0..h as isize {
            for x in 0..w as isize {
                next[y as usize * w + x as usize] = 0.25
                    * (at(&img, x - 1, y)
                        + at(&img, x + 1, y)
                        + at(&img, x, y - 1)
                        + at(&img, x, y + 1)
                        - div[y as usize * w + x as usize]);
            }
        }
        img = next;
    }
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for &v in &img {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let span = (hi - lo).max(1e-3);
    img.iter().map(|v| 15.0 + 230.0 * (v - lo) / span).collect()
}

fn inverse_deslant(dest: &[f32], cw: usize, ch: usize, shear: f32) -> Vec<f32> {
    let mut src = vec![0.0f32; cw * ch];
    let mid = shear * (ch as f32 / 2.0);
    for sy in 0..ch {
        for sx in 0..cw {
            let dx = sx as f32 + shear * sy as f32 - mid;
            src[sy * cw + sx] = super::sample_bilinear(dest, cw, ch, dx, sy as f32);
        }
    }
    src
}

#[test]
fn maps_with_a_letter_the_pack_lacks_are_listed() {
    let reader = LockedMapReader::load_default();
    assert_eq!(
        reader.unreadable_maps(),
        [
            "Wuxing University - Water College",
            "Place Lacroix",
            "Workshop Expanse",
            "Château Guillard"
        ]
    );
    // A pack with the two letters reads every known map.
    let mut set = TemplateSet::embedded().unwrap();
    let a = set.glyphs.iter().find(|g| g.ch == 'A').unwrap().clone();
    for ch in ['X', 'Â'] {
        set.glyphs.push(super::Glyph { ch, ..a.clone() });
    }
    let full = LockedMapReader::from_json_str(&serde_json::to_string(&set).unwrap()).unwrap();
    assert!(full.unreadable_maps().is_empty());
}
