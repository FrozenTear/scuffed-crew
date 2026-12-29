//! Synthetic tests: no captures, no game art. Scenes are closed-form colour
//! waves drawn in reference (1440p) coordinates, so the same scene renders
//! at any height.

use super::*;
use image::{Rgb, RgbImage};

// ---- test-only frame helpers (shared with tests_shots.rs) ----

/// Bilinear resize of a whole frame (the synthetic 1080p of the bench).
pub(super) fn resize_bilinear(img: &RgbImage, nw: u32, nh: u32) -> RgbImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let (nw, nh) = (nw as usize, nh as usize);
    let rgb = img.as_raw();
    let mut out = vec![0u8; nw * nh * 3];
    let sx = w as f32 / nw as f32;
    let sy = h as f32 / nh as f32;
    for oy in 0..nh {
        let fy = ((oy as f32 + 0.5) * sy - 0.5).clamp(0.0, (h - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(h - 1);
        let wy = fy - y0 as f32;
        for ox in 0..nw {
            let fx = ((ox as f32 + 0.5) * sx - 0.5).clamp(0.0, (w - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(w - 1);
            let wx = fx - x0 as f32;
            for c in 0..3 {
                let p = |x: usize, y: usize| rgb[(y * w + x) * 3 + c] as f32;
                let top = p(x0, y0) * (1.0 - wx) + p(x1, y0) * wx;
                let bot = p(x0, y1) * (1.0 - wx) + p(x1, y1) * wx;
                out[(oy * nw + ox) * 3 + c] = (top * (1.0 - wy) + bot * wy).round() as u8;
            }
        }
    }
    RgbImage::from_raw(nw as u32, nh as u32, out).expect("buffer fits")
}

/// Blend towards Rec.601 luma: `keep` 0.0 is fully grey, 0.1 is 10%
/// saturation. A stand-in for a dead portrait.
pub(super) fn with_saturation(img: &RgbImage, keep: f32) -> RgbImage {
    let mut out = img.clone();
    for px in out.pixels_mut() {
        let l = 0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32;
        for v in px.0.iter_mut() {
            *v = (l + (*v as f32 - l) * keep).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Multiply every channel by `factor`. A stand-in for the Tab overlay.
pub(super) fn dimmed(img: &RgbImage, factor: f32) -> RgbImage {
    let mut out = img.clone();
    for v in out.iter_mut() {
        *v = (*v as f32 * factor).round().clamp(0.0, 255.0) as u8;
    }
    out
}

// ---- synthetic scenes ----

const BACKDROP: [u8; 3] = [20, 20, 20];

/// Draw `f(rx, ry)` (reference coordinates) over the area around the
/// portrait crop of a `w` x `h` frame; the rest is a dark backdrop.
fn render(w: u32, h: u32, f: impl Fn(f32, f32) -> [f32; 3]) -> RgbImage {
    let s = h as f32 / REF_HEIGHT;
    let hf = h as f32;
    let mut img = RgbImage::from_pixel(w, h, Rgb(BACKDROP));
    let x_end = ((230.0 * s).ceil() as u32).min(w);
    let y_start = (hf - (REF_HEIGHT - 1190.0) * s).floor().max(0.0) as u32;
    let y_end = ((hf - (REF_HEIGHT - 1372.0) * s).ceil() as u32).min(h);
    for y in y_start..y_end {
        for x in 0..x_end {
            let rx = (x as f32 + 0.5) / s;
            let ry = REF_HEIGHT - (hf - (y as f32 + 0.5)) / s;
            let v = f(rx, ry);
            let px = v.map(|c| c.round().clamp(0.0, 255.0) as u8);
            img.put_pixel(x, y, Rgb(px));
        }
    }
    img
}

fn wave(rx: f32, ry: f32, freq: f32, angle: f32, phase: f32) -> f32 {
    (freq * (angle.cos() * rx + angle.sin() * ry) + phase).sin()
}

/// Synthetic hero `k`: a strong shared wave (detail in luma) plus one
/// colour wave per channel. Distinct `k` correlate weakly.
fn hero_pattern(k: usize) -> impl Fn(f32, f32) -> [f32; 3] {
    let kf = k as f32;
    move |rx, ry| {
        let common = 70.0 * wave(rx, ry, 0.08 + 0.025 * (k % 3) as f32, kf * 0.61, kf * 1.3);
        let mut out = [0f32; 3];
        for (c, o) in out.iter_mut().enumerate() {
            let angle = kf * 0.61 + 1.1 + c as f32 * 0.9;
            let freq = 0.11 + 0.015 * ((k + c) % 4) as f32;
            let phase = kf * 0.7 + c as f32 * 2.1;
            *o = 128.0 + common + 45.0 * wave(rx, ry, freq, angle, phase);
        }
        out
    }
}

/// Hero `k` on a 2560x1440 frame. The crop sits on the 16:9 game rect, so
/// the frame has the real shape; only its corner is drawn.
pub(super) fn hero_1440(k: usize) -> RgbImage {
    render(2560, 1440, hero_pattern(k))
}

fn flat(rgb: [f32; 3]) -> RgbImage {
    render(2560, 1440, move |_, _| rgb)
}

// ---- geometry and mask ----

#[test]
fn mask_has_5054_pixels_and_a_sane_shape() {
    let m = hex_mask();
    assert_eq!(m.len(), TPL_W * TPL_H);
    assert_eq!(m.iter().filter(|&&b| b).count(), 5_054);
    assert_eq!(mask_pixel_count(), 5_054);
    assert_eq!(HudPortraitCache::default().mask(), m.as_slice());
    let at = |tx: usize, ty: usize| m[ty * TPL_W + tx];
    // Center (139.5, 1284.0) sits near template (47.7, 58.1).
    assert!(at(47, 58) && at(48, 58));
    // Corners, the border band left of the hexagon, top and bottom tips.
    for (tx, ty) in [(0, 0), (95, 0), (0, 111), (95, 111), (2, 58), (93, 58)] {
        assert!(!at(tx, ty), "({tx},{ty}) should be outside");
    }
    assert!(at(10, 58) && at(85, 58), "flat sides are inside mid height");
    assert!(
        !at(47, 0) && !at(47, 111),
        "tips do not reach the crop edge"
    );
    // Every row holds one run: the hexagon is convex.
    let mut rows = 0;
    for ty in 0..TPL_H {
        let row: Vec<bool> = (0..TPL_W).map(|tx| at(tx, ty)).collect();
        let starts = (0..TPL_W)
            .filter(|&tx| row[tx] && (tx == 0 || !row[tx - 1]))
            .count();
        assert!(starts <= 1, "row {ty} has {starts} runs");
        rows += usize::from(starts == 1);
    }
    // The hexagon spans reference y 1219.9..1348.1, about 88 template rows.
    assert!((86..=90).contains(&rows), "{rows} rows hold mask pixels");
    // Close to left-right symmetric about the hexagon's axis.
    let mirror_misses = (0..TPL_H)
        .flat_map(|ty| (0..TPL_W).map(move |tx| (tx, ty)))
        .filter(|&(tx, ty)| {
            let rx = 70.0 + (tx as f32 + 0.5) * 140.0 / 96.0;
            let mx = ((2.0 * 139.5 - rx - 70.0) * 96.0 / 140.0 - 0.5).round();
            (0.0..96.0).contains(&mx) && at(tx, ty) != at(mx as usize, ty)
        })
        .count();
    assert!(mirror_misses < 200, "{mirror_misses} mirror misses");
}

#[test]
fn crop_box_scales_from_the_bottom_left() {
    assert_eq!(
        crop_box(2560, 1440),
        CropBox {
            x0: 70.0,
            y0: 1200.0,
            x1: 210.0,
            y1: 1362.0
        }
    );
    let b = crop_box(1920, 1080);
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (52.5, 900.0, 157.5, 1021.5));
}

#[test]
fn crop_finds_a_marker_at_the_scaled_place_on_1080p() {
    let marker = |rx: f32, ry: f32| {
        if (125.0..155.0).contains(&rx) && (1270.0..1300.0).contains(&ry) {
            [240.0, 40.0, 40.0]
        } else {
            [20.0, 20.0, 20.0]
        }
    };
    let small = render(1920, 1080, marker);
    let p = extract(&small, &hex_mask());
    let t = |tx: usize, ty: usize| {
        let o = (ty * TPL_W + tx) * 3;
        [p.template[o], p.template[o + 1], p.template[o + 2]]
    };
    let mid = t(47, 58);
    assert!(mid[0] > 230.0 && mid[1] < 50.0, "marker center {mid:?}");
    for (tx, ty) in [(5, 5), (90, 5), (5, 105), (90, 105), (47, 20), (47, 95)] {
        let v = t(tx, ty);
        assert!(
            v.iter().all(|&c| (c - 20.0).abs() < 1.0),
            "({tx},{ty}) {v:?}"
        );
    }
    let big = render(2560, 1440, marker);
    let q = extract(&big, &hex_mask());
    assert!(ncc(&p.masked, &q.masked) > 0.9);
}

/// Exact area weights: a 1920x1080 frame with R = x mod 256 and
/// G = y mod 256. The crop is x 52.5..157.5, y 900..1021.5, so a template
/// pixel spans 1.09375 x 1.084821 frame pixels. Expected values are the
/// fractional area averages, worked out by hand (f64).
#[test]
fn area_resample_matches_hand_computed_area_averages() {
    let mut img = RgbImage::new(1920, 1080);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = Rgb([(x % 256) as u8, (y % 256) as u8, 0]);
    }
    let p = extract(&img, &hex_mask());
    for (tx, ty, r, g) in [
        (0, 0, 52.542_86, 132.078_19),
        (47, 58, 103.914_29, 194.930_04),
        (95, 111, 156.457_14, 252.460_9),
        (13, 77, 66.742_86, 215.567_9),
    ] {
        let o = (ty * TPL_W + tx) * 3;
        let got = &p.template[o..o + 3];
        assert!(
            (got[0] - r).abs() < 1e-3 && (got[1] - g).abs() < 1e-3 && got[2] == 0.0,
            "({tx},{ty}) {got:?} want ({r}, {g}, 0)"
        );
    }
}

/// Rec.601 luma and max minus min chroma on a flat colour. The luma sum
/// runs in f32 over 5,054 pixels, so it drifts a few thousandths; Rec.709
/// weights would be off by more than 10.
#[test]
fn gate_signals_of_a_flat_colour_are_exact() {
    let p = extract(&flat([200.0, 50.0, 50.0]), &hex_mask());
    assert_eq!(p.masked.len(), 5_054 * 3);
    assert!((p.mean_chroma - 150.0).abs() < 1e-3, "{p:?}");
    assert!((p.mean_luma - 94.85).abs() < 1e-2, "{p:?}");
    assert!(p.luma_std < 1.0, "{p:?}");
    let p = extract(&flat([10.0, 100.0, 40.0]), &hex_mask());
    assert!((p.mean_chroma - 90.0).abs() < 1e-3, "{p:?}");
    assert!((p.mean_luma - 66.25).abs() < 1e-2, "{p:?}");
}

/// A regression pin of the masked vector of an integer pattern (no
/// transcendental functions, so the same on every platform). The port
/// reproduces the prototype bit for bit on the real frames (the bench);
/// these sums keep the crop, resample, mask and mask order from drifting
/// in CI. The weighted sum changes when the order changes.
#[test]
fn masked_vector_of_an_integer_pattern_is_pinned() {
    let mut img = RgbImage::new(1920, 1080);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = Rgb([
            (x % 256) as u8,
            (y % 256) as u8,
            ((x * 7 + y * 3) % 256) as u8,
        ]);
    }
    let p = extract(&img, &hex_mask());
    let sum: f64 = p.masked.iter().map(|&x| f64::from(x)).sum();
    let sq: f64 = p.masked.iter().map(|&x| f64::from(x).powi(2)).sum();
    let weighted: f64 = p
        .masked
        .iter()
        .enumerate()
        .map(|(i, &x)| (i % 97) as f64 * f64::from(x))
        .sum();
    assert!((sum - PIN_SUM).abs() < 1e-2, "sum {sum}");
    assert!((sq - PIN_SQ).abs() < 1.0, "sq {sq}");
    assert!((weighted - PIN_WEIGHTED).abs() < 1.0, "weighted {weighted}");
}

const PIN_SUM: f64 = 2_145_928.916_6;
const PIN_SQ: f64 = 357_053_819.427_9;
const PIN_WEIGHTED: f64 = 103_165_974.193_5;

#[test]
fn the_same_scene_at_1440p_and_1080p_correlates_highly() {
    let mask = hex_mask();
    for k in [0, 4, 9] {
        let big = render(2560, 1440, hero_pattern(k));
        let drawn = render(1920, 1080, hero_pattern(k));
        let shrunk = resize_bilinear(&render(2560, 1440, hero_pattern(k)), 1920, 1080);
        let a = extract(&big, &mask).masked;
        let b = extract(&drawn, &mask).masked;
        let c = extract(&shrunk, &mask).masked;
        assert!(ncc(&a, &b) > 0.98, "hero {k} drawn: {}", ncc(&a, &b));
        assert!(ncc(&a, &c) > 0.98, "hero {k} shrunk: {}", ncc(&a, &c));
    }
}

#[test]
fn a_frame_smaller_than_the_crop_is_read_without_a_panic() {
    let cache = HudPortraitCache::default();
    for (w, h) in [(1, 1), (10, 10), (100, 40)] {
        let img = RgbImage::from_pixel(w, h, Rgb([200, 30, 30]));
        let o = cache.match_frame(&img);
        assert!(matches!(o, HudMatch::Rejected { .. }), "{w}x{h}: {o:?}");
    }
}

// ---- gate ----

#[test]
fn gate_passes_colour_and_rejects_grey_dim_and_flat() {
    let cache = HudPortraitCache::default();
    for k in 0..12 {
        let (p, r) = cache.gate(&hero_1440(k));
        assert_eq!(r, None, "hero {k}: {p:?}");
    }
    let live = hero_1440(0);
    let reason = |img: &RgbImage| cache.gate(img).1;
    assert_eq!(
        reason(&with_saturation(&live, 0.0)),
        Some(RejectReason::GreyscaleOrDead)
    );
    assert_eq!(
        reason(&with_saturation(&live, 0.1)),
        Some(RejectReason::GreyscaleOrDead)
    );
    // 35% and 45% of this scene still sit above the luma bar of 40, so
    // the flat-detail check is what turns them away.
    assert_eq!(
        reason(&dimmed(&live, 0.35)),
        Some(RejectReason::LowContrast)
    );
    assert_eq!(
        reason(&dimmed(&live, 0.45)),
        Some(RejectReason::LowContrast)
    );
    // Half bright is turned away by the flat-detail check.
    assert_eq!(reason(&dimmed(&live, 0.5)), Some(RejectReason::LowContrast));
    assert_eq!(
        reason(&flat([200.0, 50.0, 50.0])),
        Some(RejectReason::LowContrast)
    );
    // Order: chroma before luma, luma before deviation.
    assert_eq!(
        reason(&dimmed(&with_saturation(&live, 0.0), 0.35)),
        Some(RejectReason::GreyscaleOrDead)
    );
    assert_eq!(
        reason(&flat([100.0, 10.0, 10.0])),
        Some(RejectReason::TooDim)
    );
    assert_eq!(
        reason(&flat([20.0, 20.0, 20.0])),
        Some(RejectReason::GreyscaleOrDead)
    );
}

#[test]
fn match_config_defaults_keep_min_luma_40() {
    assert_eq!(
        MatchConfig::default(),
        MatchConfig {
            min_score: 0.80,
            min_margin: 0.15,
            same_variant_score: 0.92,
            max_variants_per_hero: 6,
            gate: GateConfig {
                min_chroma: 15.0,
                min_luma: 40.0,
                min_luma_std: 40.0,
            },
        }
    );
    assert_eq!(
        (
            MIN_SCORE,
            MIN_MARGIN,
            SAME_VARIANT_SCORE,
            MAX_VARIANTS_PER_HERO
        ),
        (0.80, 0.15, 0.92, 6)
    );
    assert_eq!((MIN_CHROMA, MIN_LUMA, MIN_LUMA_STD), (15.0, 40.0, 40.0));
    assert_eq!((TPL_W, TPL_H, REF_HEIGHT), (96, 112, 1440.0));
    assert_eq!(REF_CROP, (70.0, 1200.0, 210.0, 1362.0));
    assert_eq!(
        (MAX_HEROES, MAX_LABEL_BYTES, MAX_TEMPLATE_VALUE),
        (64, 64, 256.0)
    );
    assert_eq!(MAX_CACHE_FILE, 128 * 1024 * 1024);
}

#[test]
fn gate_thresholds_are_strict_lower_bounds_in_order() {
    let g = GateConfig::default();
    assert_eq!(
        (g.min_chroma, g.min_luma, g.min_luma_std),
        (15.0, 40.0, 40.0)
    );
    let p = |c: f32, l: f32, s: f32| Portrait {
        template: Vec::new(),
        masked: Vec::new(),
        mean_chroma: c,
        mean_luma: l,
        luma_std: s,
    };
    let below = |v: f32| v - 0.01;
    assert_eq!(gate_reason(&p(15.0, 40.0, 40.0), &g), None);
    assert_eq!(
        gate_reason(&p(below(15.0), 0.0, 0.0), &g),
        Some(RejectReason::GreyscaleOrDead)
    );
    assert_eq!(
        gate_reason(&p(15.0, below(40.0), 0.0), &g),
        Some(RejectReason::TooDim)
    );
    assert_eq!(
        gate_reason(&p(15.0, 40.0, below(40.0)), &g),
        Some(RejectReason::LowContrast)
    );
}

/// A dark high-contrast live portrait (the measured dark Zenyatta skin)
/// passes the gate. Its 50% dim copy and a bright hero's 50% dim copy
/// both stay rejected.
#[test]
fn dark_high_contrast_live_portrait_passes_and_half_dim_copies_reject() {
    let g = GateConfig::default();
    let p = |c: f32, l: f32, s: f32| Portrait {
        template: Vec::new(),
        masked: Vec::new(),
        mean_chroma: c,
        mean_luma: l,
        luma_std: s,
    };
    assert_eq!(gate_reason(&p(56.5, 51.9, 51.5), &g), None);
    assert_eq!(
        gate_reason(&p(28.2, 26.0, 25.8), &g),
        Some(RejectReason::TooDim)
    );
    assert_eq!(
        gate_reason(&p(26.6, 61.9, 35.1), &g),
        Some(RejectReason::LowContrast)
    );
}

// ---- matcher ----

/// The hero key of roster entry `k`, the label synthetic hero `k` is
/// learned under (`ana`, `anran`, `ashe`, ...).
pub(super) fn hk(k: usize) -> &'static str {
    hero_label(scuffed_types::HERO_NAMES[k].display).expect("a roster hero has a key")
}

/// The hero key of `label`, for comparing with what the cache returns.
fn key(label: &str) -> &'static str {
    hero_label(label).expect("a known hero")
}

pub(super) fn learned(ks: &[usize]) -> HudPortraitCache {
    let mut cache = HudPortraitCache::default();
    for &k in ks {
        assert_eq!(
            cache.learn(&hero_1440(k), hk(k)),
            LearnResult::AddedFirstVariant
        );
    }
    cache
}

#[test]
fn match_on_an_empty_cache_is_rejected_after_the_gate() {
    let cache = HudPortraitCache::default();
    assert_eq!(
        cache.match_frame(&hero_1440(0)),
        HudMatch::Rejected {
            reason: RejectReason::EmptyCache,
            best_score: None,
            best_hero: None
        }
    );
    let grey = with_saturation(&hero_1440(0), 0.0);
    assert_eq!(
        cache.match_frame(&grey),
        HudMatch::Rejected {
            reason: RejectReason::GreyscaleOrDead,
            best_score: None,
            best_hero: None
        }
    );
    assert!(cache.scores(&hero_1440(0)).is_empty());
}

#[test]
fn distinct_heroes_match_with_score_and_margin() {
    let cache = learned(&[0, 1, 2, 3, 4, 5]);
    for k in 0..6 {
        // A 1080p rendering, so the query is not the learned pixels.
        let q = render(1920, 1080, hero_pattern(k));
        let HudMatch::Matched {
            hero_id,
            score,
            margin,
            runner_up,
        } = cache.match_frame(&q)
        else {
            panic!("hero {k} not matched");
        };
        assert_eq!(hero_id, hk(k));
        assert!(score > 0.98, "hero {k} score {score}");
        assert!(margin > 0.5, "hero {k} margin {margin}");
        let (ru, rs) = runner_up.expect("a runner-up");
        assert_ne!(ru, hero_id);
        assert_eq!(margin, score - rs);
        let ranked = cache.scores(&q);
        assert_eq!(ranked.len(), 6);
        assert_eq!(ranked[0], (hero_id, score));
        assert!(ranked.windows(2).all(|w| w[0].1 >= w[1].1));
    }
}

#[test]
fn an_unknown_hero_is_low_confidence() {
    let cache = learned(&[0, 1, 2, 3, 4, 5]);
    for k in [7, 8, 9] {
        match cache.match_frame(&hero_1440(k)) {
            HudMatch::Rejected {
                reason: RejectReason::LowConfidence,
                best_score: Some(s),
                best_hero: Some(_),
            } => assert!(s < MIN_SCORE, "hero {k} {s}"),
            other => panic!("hero {k}: {other:?}"),
        }
    }
}

#[test]
fn two_heroes_with_near_identical_templates_are_low_margin() {
    let mut cache = learned(&[0, 3]);
    let base = hero_pattern(0);
    let twin = render(2560, 1440, move |rx, ry| {
        let [r, g, b] = base(rx, ry);
        [r + 6.0, g, b - 4.0]
    });
    assert_eq!(
        cache.learn(&twin, "Zenyatta"),
        LearnResult::AddedFirstVariant
    );
    match cache.match_frame(&hero_1440(0)) {
        HudMatch::Rejected {
            reason: RejectReason::LowMargin,
            best_score: Some(s),
            best_hero: Some(h),
        } => {
            assert!(s >= MIN_SCORE, "{s}");
            assert!(h == hk(0) || h == key("Zenyatta"), "{h}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_single_hero_cache_accepts_on_score_alone() {
    let cache = learned(&[0]);
    match cache.match_frame(&hero_1440(0)) {
        HudMatch::Matched {
            hero_id,
            score,
            margin,
            runner_up,
        } => {
            assert_eq!(hero_id, hk(0));
            assert!(score > 0.999, "{score}");
            assert_eq!(runner_up, None);
            assert_eq!(margin, score + 1.0);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        cache.match_frame(&hero_1440(2)),
        HudMatch::Rejected {
            reason: RejectReason::LowConfidence,
            ..
        }
    ));
}

/// Scores sit exactly on each bar: `>=` accepts, one ulp above rejects.
#[test]
fn score_and_margin_bars_are_inclusive() {
    let base = learned(&[0, 1, 2]);
    let q = render(1920, 1080, hero_pattern(0));
    let ranked = base.scores(&q);
    let (s, r) = (ranked[0].1, ranked[1].1);
    let with = |f: &dyn Fn(&mut MatchConfig)| {
        let mut c = base.clone();
        f(&mut c.config);
        c.match_frame(&q)
    };
    assert_eq!(with(&|c| c.min_score = s).hero(), Some(hk(0)));
    assert!(matches!(
        with(&|c| c.min_score = s.next_up()),
        HudMatch::Rejected {
            reason: RejectReason::LowConfidence,
            ..
        }
    ));
    let m = s - r;
    assert_eq!(with(&|c| c.min_margin = m).hero(), Some(hk(0)));
    assert!(matches!(
        with(&|c| c.min_margin = m.next_up()),
        HudMatch::Rejected {
            reason: RejectReason::LowMargin,
            ..
        }
    ));
}

#[test]
fn same_variant_bar_is_inclusive() {
    let base = learned(&[0]);
    let small = render(1920, 1080, hero_pattern(0));
    let s = base.scores(&small)[0].1;
    assert!(s < 1.0, "{s}");
    let mut keep = base.clone();
    keep.config.same_variant_score = s;
    assert_eq!(keep.learn(&small, hk(0)), LearnResult::KeptExistingVariant);
    let mut add = base.clone();
    add.config.same_variant_score = s.next_up();
    assert_eq!(
        add.learn(&small, hk(0)),
        LearnResult::AddedNewVariant { variants: 2 }
    );
}

#[test]
fn hud_match_hero_names_only_a_match() {
    let m = HudMatch::Matched {
        hero_id: "D.Mon".into(),
        score: 0.99,
        margin: 0.5,
        runner_up: None,
    };
    assert_eq!(m.hero(), Some("D.Mon"));
    let r = HudMatch::Rejected {
        reason: RejectReason::LowMargin,
        best_score: Some(0.9),
        best_hero: Some("D.Mon".into()),
    };
    assert_eq!(r.hero(), None);
}

// ---- learn ----

#[test]
fn learn_adds_keeps_caps_and_gates() {
    let mut cache = HudPortraitCache::default();
    assert_eq!(
        cache.learn(&hero_1440(0), "D.Mon"),
        LearnResult::AddedFirstVariant
    );
    assert_eq!(
        cache.learn(&hero_1440(0), "D.Mon"),
        LearnResult::KeptExistingVariant
    );
    // The same scene at 1080p is the same variant too.
    let small = render(1920, 1080, hero_pattern(0));
    assert_eq!(
        cache.learn(&small, "D.Mon"),
        LearnResult::KeptExistingVariant
    );
    assert_eq!(cache.variant_count("D.Mon"), 1);
    assert_eq!(
        cache.learn(&hero_1440(1), "D.Mon"),
        LearnResult::AddedNewVariant { variants: 2 }
    );
    for k in 2..6 {
        assert_eq!(
            cache.learn(&hero_1440(k), "D.Mon"),
            LearnResult::AddedNewVariant { variants: k + 1 }
        );
    }
    assert_eq!(cache.variant_count("D.Mon"), MAX_VARIANTS_PER_HERO);
    assert_eq!(
        cache.learn(&hero_1440(6), "D.Mon"),
        LearnResult::VariantCapReached
    );
    assert_eq!(cache.variant_count("D.Mon"), 6);
    // A known look is still kept, not refused, at the cap.
    assert_eq!(
        cache.learn(&hero_1440(3), "D.Mon"),
        LearnResult::KeptExistingVariant
    );
    // Every variant names the hero.
    for k in 0..6 {
        assert_eq!(
            cache.match_frame(&hero_1440(k)).hero(),
            Some(key("D.Mon")),
            "{k}"
        );
    }
    let grey = with_saturation(&hero_1440(7), 0.0);
    assert_eq!(
        cache.learn(&grey, "Hudson"),
        LearnResult::RejectedByGate(RejectReason::GreyscaleOrDead)
    );
    assert_eq!(
        cache.learn(&dimmed(&hero_1440(7), 0.4), "Hudson"),
        LearnResult::RejectedByGate(RejectReason::LowContrast)
    );
    assert_eq!(cache.variant_count("Hudson"), 0);
    assert_eq!(cache.heroes(), vec![key("D.Mon").to_string()]);
    assert_eq!((cache.hero_count(), cache.template_count()), (1, 6));
}

#[test]
fn learn_never_goes_over_the_variant_cap_even_when_the_config_asks() {
    let mut cache = HudPortraitCache::default();
    cache.config.max_variants_per_hero = 10;
    for k in 0..6 {
        assert!(matches!(
            cache.learn(&hero_1440(k), "D.Mon"),
            LearnResult::AddedFirstVariant | LearnResult::AddedNewVariant { .. }
        ));
    }
    assert_eq!(
        cache.learn(&hero_1440(6), "D.Mon"),
        LearnResult::VariantCapReached
    );
    let mut small = HudPortraitCache::default();
    small.config.max_variants_per_hero = 2;
    small.learn(&hero_1440(0), "Ana");
    small.learn(&hero_1440(1), "Ana");
    assert_eq!(
        small.learn(&hero_1440(2), "Ana"),
        LearnResult::VariantCapReached
    );
    let mut zero = HudPortraitCache::default();
    zero.config.max_variants_per_hero = 0;
    assert_eq!(
        zero.learn(&hero_1440(0), "Ana"),
        LearnResult::VariantCapReached
    );
    assert_eq!((zero.hero_count(), zero.template_count()), (0, 0));
}

#[test]
fn learn_refuses_a_long_label_and_a_hero_past_the_cap() {
    let mut cache = HudPortraitCache::default();
    let p = cache.portrait(&hero_1440(0));
    let long = "x".repeat(MAX_LABEL_BYTES + 1);
    assert_eq!(cache.learn(&hero_1440(0), &long), LearnResult::LabelTooLong);
    let edge = "x".repeat(MAX_LABEL_BYTES);
    assert_eq!(
        cache.learn_portrait(&p, &edge),
        LearnResult::AddedFirstVariant
    );
    for i in 1..MAX_HEROES {
        assert_eq!(
            cache.learn_portrait(&p, &format!("hero {i}")),
            LearnResult::AddedFirstVariant
        );
    }
    assert_eq!(cache.hero_count(), MAX_HEROES);
    assert_eq!(
        cache.learn_portrait(&p, "one more"),
        LearnResult::HeroCapReached
    );
    // A known hero still learns at the hero cap.
    assert_eq!(
        cache.learn_portrait(&p, "hero 1"),
        LearnResult::KeptExistingVariant
    );
    assert_eq!(cache.hero_count(), MAX_HEROES);
}

/// Nit e: one hero never splits. Every spelling of a hero learns into the
/// same key and is looked up the same way, and a label that names no hero
/// is refused with nothing stored.
#[test]
fn learn_and_lookup_fold_every_spelling_to_one_hero_key() {
    let mut cache = HudPortraitCache::default();
    assert_eq!(
        cache.learn(&hero_1440(0), "dva"),
        LearnResult::AddedFirstVariant
    );
    assert_eq!(
        cache.learn(&hero_1440(0), "D.Va"),
        LearnResult::KeptExistingVariant
    );
    assert_eq!(
        cache.learn(&hero_1440(1), "DVA"),
        LearnResult::AddedNewVariant { variants: 2 }
    );
    assert_eq!(cache.heroes(), vec!["dva".to_string()]);
    for spelling in ["dva", "D.Va", "d.va", "DVA"] {
        assert_eq!(cache.variant_count(spelling), 2, "{spelling}");
    }
    assert_eq!(cache.match_frame(&hero_1440(1)).hero(), Some("dva"));
    for unknown in ["Twin", "H0", "", "not a hero"] {
        assert_eq!(
            cache.learn(&hero_1440(2), unknown),
            LearnResult::UnknownHero,
            "{unknown:?}"
        );
        assert_eq!(cache.variant_count(unknown), 0, "{unknown:?}");
    }
    assert_eq!((cache.hero_count(), cache.template_count()), (1, 2));
    // A file label that is a known hero in a non-canonical spelling is
    // refused on save and on load so one hero cannot split in two. A hero
    // this build does not know (rollback from a newer build) is dropped on
    // load and still refused on save.
    let dir = tempfile::tempdir().unwrap();
    let path = cache_path(dir.path());
    cache.save_to_data_dir(dir.path()).unwrap();
    let good: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut bad_spelling = good.clone();
    bad_spelling["heroes"]["D.Va"] = good["heroes"]["dva"].clone();
    std::fs::write(&path, serde_json::to_vec(&bad_spelling).unwrap()).unwrap();
    assert_eq!(refused(dir.path()), std::io::ErrorKind::InvalidData, "D.Va");

    let mut rollback = good.clone();
    rollback["heroes"]["future-hero"] = good["heroes"]["dva"].clone();
    std::fs::write(&path, serde_json::to_vec(&rollback).unwrap()).unwrap();
    let loaded = HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert_eq!(loaded.heroes(), vec!["dva".to_string()]);
    assert_eq!(loaded.template_count(), 2);

    let p = cache.portrait(&hero_1440(3));
    for label in ["D.Va", "future-hero"] {
        let mut split = cache.clone();
        split.insert_template_unchecked(label, p.masked.clone());
        assert_eq!(
            split.save_to_data_dir(dir.path()).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput,
            "{label}"
        );
    }
}

#[test]
fn debug_output_holds_no_pixel_values() {
    let cache = learned(&[0, 1]);
    let text = format!("{cache:?}");
    assert!(text.contains(&format!("\"{}\": 1", hk(0))), "{text}");
    assert!(text.len() < 400, "{text}");
    let p = cache.portrait(&hero_1440(0));
    let text = format!("{p:?}");
    assert!(text.contains("masked_len: 15162"), "{text}");
    assert!(text.len() < 200, "{text}");
}

// ---- smoother ----

fn matched(h: &str) -> HudMatch {
    HudMatch::Matched {
        hero_id: h.into(),
        score: 0.99,
        margin: 0.5,
        runner_up: None,
    }
}

fn rejected() -> HudMatch {
    HudMatch::Rejected {
        reason: RejectReason::GreyscaleOrDead,
        best_score: None,
        best_hero: None,
    }
}

#[test]
fn stable_tracker_confirms_after_five_and_ignores_glitches() {
    let mut t = StableHeroTracker::default();
    assert_eq!(STABLE_FRAMES, 5);
    assert_eq!(t.confirmed(), None);
    // 4 frames are not enough, the 5th confirms.
    for i in 0..4 {
        assert_eq!(t.observe(&matched("D.Mon")), None);
        assert_eq!(t.pending(), Some(("D.Mon", i + 1)));
    }
    assert_eq!(t.observe(&matched("D.Mon")), Some("D.Mon"));
    assert_eq!(t.pending(), None);
    // A one frame glitch to another hero does not switch.
    assert_eq!(t.observe(&matched("Hudson")), Some("D.Mon"));
    assert_eq!(t.observe(&matched("D.Mon")), Some("D.Mon"));
    // Dead or rejected frames do not flip the hero.
    for _ in 0..10 {
        assert_eq!(t.observe(&rejected()), Some("D.Mon"));
    }
    // Two glitch frames, then back.
    t.observe(&matched("Hudson"));
    t.observe(&matched("Hudson"));
    assert_eq!(t.observe(&matched("D.Mon")), Some("D.Mon"));
    assert_eq!(t.pending(), None);
    // A real switch: 5 in a row, a dead frame between them ignored.
    for _ in 0..3 {
        assert_eq!(t.observe(&matched("Hudson")), Some("D.Mon"));
    }
    assert_eq!(t.observe(&rejected()), Some("D.Mon"));
    assert_eq!(t.pending(), Some(("Hudson", 3)));
    assert_eq!(t.observe(&matched("Hudson")), Some("D.Mon"));
    assert_eq!(t.observe(&matched("Hudson")), Some("Hudson"));
    // Alternating glitches never switch.
    for k in 0..10 {
        let h = if k % 2 == 0 { "Mizuki" } else { "Wuyang" };
        assert_eq!(t.observe(&matched(h)), Some("Hudson"));
    }
}

#[test]
fn stable_tracker_n_is_at_least_one() {
    let mut t = StableHeroTracker::new(0);
    assert_eq!(t.observe(&matched("Ana")), Some("Ana"));
    assert_eq!(t.observe(&matched("Mercy")), Some("Mercy"));
}

fn low_confidence() -> HudMatch {
    HudMatch::Rejected {
        reason: RejectReason::LowConfidence,
        best_score: Some(0.4),
        best_hero: Some("D.Mon".into()),
    }
}

/// Nit d: a swap to a hero not learned yet gives live portraits that score
/// under the bar. The old hero does not stay confirmed: after
/// UNKNOWN_FRAMES of them in a row it drops to none. A match in between
/// starts the count again; gate rejects and close calls do not count.
#[test]
fn a_swap_to_an_unlearned_hero_drops_the_confirmed_hero() {
    assert_eq!(UNKNOWN_FRAMES, 5);
    let mut t = StableHeroTracker::default();
    for _ in 0..STABLE_FRAMES {
        t.observe(&matched("D.Mon"));
    }
    assert_eq!(t.confirmed(), Some("D.Mon"));
    for _ in 0..UNKNOWN_FRAMES - 1 {
        assert_eq!(t.observe(&low_confidence()), Some("D.Mon"));
    }
    // A match resets the count, so a run of 4 never drops the hero.
    assert_eq!(t.observe(&matched("D.Mon")), Some("D.Mon"));
    for _ in 0..UNKNOWN_FRAMES - 1 {
        assert_eq!(t.observe(&low_confidence()), Some("D.Mon"));
    }
    // Dead, Tab and close-call frames neither count nor reset.
    let low_margin = HudMatch::Rejected {
        reason: RejectReason::LowMargin,
        best_score: Some(0.9),
        best_hero: Some("D.Mon".into()),
    };
    assert_eq!(t.observe(&rejected()), Some("D.Mon"));
    assert_eq!(t.observe(&low_margin), Some("D.Mon"));
    // The 5th low-confidence frame in a row drops it, and a pending switch.
    assert_eq!(t.observe(&low_confidence()), None);
    assert_eq!((t.confirmed(), t.pending()), (None, None));
    // Once the new hero is learned it confirms as any hero does.
    for _ in 0..STABLE_FRAMES - 1 {
        assert_eq!(t.observe(&matched("Hudson")), None);
    }
    assert_eq!(t.observe(&matched("Hudson")), Some("Hudson"));
}

/// Nit d: reset forgets the confirmed hero, a pending switch and the
/// low-confidence count, as at the start of each game.
#[test]
fn reset_starts_a_new_game_with_no_hero() {
    let mut t = StableHeroTracker::default();
    for _ in 0..STABLE_FRAMES {
        t.observe(&matched("D.Mon"));
    }
    t.observe(&matched("Hudson"));
    for _ in 0..UNKNOWN_FRAMES - 1 {
        t.observe(&low_confidence());
    }
    assert_eq!(t.confirmed(), Some("D.Mon"));
    t.reset();
    assert_eq!((t.confirmed(), t.pending()), (None, None));
    // The count was reset too: one more low frame drops nothing new, and
    // the next game's hero needs the full five frames.
    t.observe(&low_confidence());
    for _ in 0..STABLE_FRAMES - 1 {
        assert_eq!(t.observe(&matched("Hudson")), None);
    }
    assert_eq!(t.observe(&matched("Hudson")), Some("Hudson"));
    for _ in 0..UNKNOWN_FRAMES - 1 {
        assert_eq!(t.observe(&low_confidence()), Some("Hudson"));
    }
}

// ---- cache file ----

pub(super) fn file_cache() -> HudPortraitCache {
    let mut cache = learned(&[0, 1, 2, 3]);
    assert_eq!(
        cache.learn(&hero_1440(5), hk(0)),
        LearnResult::AddedNewVariant { variants: 2 }
    );
    cache
}

fn queries() -> Vec<RgbImage> {
    let mut q: Vec<RgbImage> = (0..8).map(hero_1440).collect();
    q.push(render(1920, 1080, hero_pattern(2)));
    q.push(with_saturation(&hero_1440(1), 0.0));
    q
}

#[test]
fn cache_path_is_under_private() {
    let p = cache_path(std::path::Path::new("/data"));
    assert_eq!(
        p,
        std::path::Path::new("/data/private/hud-own-hero/cache.json")
    );
}

#[test]
fn json_round_trip_matches_the_same_and_is_private() {
    let dir = tempfile::tempdir().unwrap();
    let path = cache_path(dir.path());
    let cache = file_cache();
    cache.save_to_data_dir(dir.path()).unwrap();
    let back = HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert_eq!(back.config, MatchConfig::default());
    assert_eq!(back.heroes(), cache.heroes());
    assert_eq!(back.template_count(), cache.template_count());
    assert_eq!(back.variant_count(hk(0)), 2);
    for (i, q) in queries().iter().enumerate() {
        assert_eq!(back.match_frame(q), cache.match_frame(q), "query {i}");
        assert_eq!(back.scores(q), cache.scores(q), "query {i}");
    }
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(
        names,
        vec![std::ffi::OsString::from("cache.json")],
        "no temp file left"
    );
    // Saving again replaces the file.
    back.save_to_data_dir(dir.path()).unwrap();
    assert_eq!(
        HudPortraitCache::load_from_data_dir(dir.path())
            .unwrap()
            .template_count(),
        5
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dmode = std::fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dmode & 0o077, 0, "folder mode {dmode:o}");
    }
}

fn saved_json(data_dir: &std::path::Path) -> (std::path::PathBuf, serde_json::Value) {
    let path = cache_path(data_dir);
    file_cache().save_to_data_dir(data_dir).unwrap();
    let v = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    (path, v)
}

fn refused(data_dir: &std::path::Path) -> std::io::ErrorKind {
    HudPortraitCache::load_from_data_dir(data_dir)
        .expect_err("load must refuse")
        .kind()
}

#[test]
fn load_refuses_a_bad_file() {
    let dir = tempfile::tempdir().unwrap();
    let (path, good) = saved_json(dir.path());
    assert_eq!(good["version"], CACHE_FILE_VERSION);
    assert_eq!(good["mask_pixels"], 5_054);
    type Edit = Box<dyn Fn(&mut serde_json::Value)>;
    let edits: Vec<(&str, Edit)> = vec![
        (
            "version",
            Box::new(|v: &mut serde_json::Value| v["version"] = 2.into()),
        ),
        (
            "no version",
            Box::new(|v: &mut serde_json::Value| {
                v.as_object_mut().unwrap().remove("version");
            }),
        ),
        (
            "tpl_w",
            Box::new(|v: &mut serde_json::Value| v["tpl_w"] = 95.into()),
        ),
        (
            "tpl_h",
            Box::new(|v: &mut serde_json::Value| v["tpl_h"] = 111.into()),
        ),
        (
            "mask_pixels",
            Box::new(|v: &mut serde_json::Value| v["mask_pixels"] = 5_053.into()),
        ),
        (
            "short template",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(1)][0]["masked"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            }),
        ),
        (
            "long template",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(1)][0]["masked"]
                    .as_array_mut()
                    .unwrap()
                    .push(1.0.into());
            }),
        ),
        (
            "not finite",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(2)][0]["masked"][7] = serde_json::json!(1e39);
            }),
        ),
        (
            "value over 256",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(2)][0]["masked"][7] = serde_json::json!(300.0);
            }),
        ),
        (
            "negative value",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(2)][0]["masked"][7] = serde_json::json!(-1.0);
            }),
        ),
        (
            "huge finite value",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(2)][0]["masked"][7] = serde_json::json!(3e38);
            }),
        ),
        (
            "long label",
            Box::new(|v: &mut serde_json::Value| {
                let one = v["heroes"][hk(1)].clone();
                v["heroes"]["x".repeat(MAX_LABEL_BYTES + 1)] = one;
            }),
        ),
        (
            "too many heroes",
            Box::new(|v: &mut serde_json::Value| {
                let one = v["heroes"][hk(1)].clone();
                for i in 0..MAX_HEROES {
                    v["heroes"][format!("extra {i}")] = one.clone();
                }
            }),
        ),
        (
            "text value",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(2)][0]["masked"][7] = "x".into();
            }),
        ),
        (
            "too many variants",
            Box::new(|v: &mut serde_json::Value| {
                let one = v["heroes"][hk(1)][0].clone();
                v["heroes"][hk(1)] = serde_json::Value::Array(vec![one; MAX_VARIANTS_PER_HERO + 1]);
            }),
        ),
        (
            "no variant",
            Box::new(|v: &mut serde_json::Value| {
                v["heroes"][hk(1)] = serde_json::json!([]);
            }),
        ),
    ];
    for (name, edit) in edits {
        let mut v = good.clone();
        edit(&mut v);
        std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        assert_eq!(
            refused(dir.path()),
            std::io::ErrorKind::InvalidData,
            "{name}"
        );
    }
    // Six variants is still fine.
    let mut v = good.clone();
    let one = v["heroes"][hk(1)][0].clone();
    v["heroes"][hk(1)] = serde_json::Value::Array(vec![one; MAX_VARIANTS_PER_HERO]);
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(
        HudPortraitCache::load_from_data_dir(dir.path())
            .unwrap()
            .variant_count(hk(1)),
        6
    );

    std::fs::write(&path, b"not json at all").unwrap();
    assert_eq!(
        refused(dir.path()),
        std::io::ErrorKind::InvalidData,
        "garbage"
    );
    std::fs::write(&path, b"").unwrap();
    assert_eq!(
        refused(dir.path()),
        std::io::ErrorKind::InvalidData,
        "empty"
    );

    let f = std::fs::File::create(&path).unwrap();
    f.set_len(MAX_CACHE_FILE + 1).unwrap();
    drop(f);
    assert_eq!(
        refused(dir.path()),
        std::io::ErrorKind::InvalidData,
        "oversize"
    );

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(
        refused(dir.path()),
        std::io::ErrorKind::InvalidData,
        "folder"
    );

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(refused(empty.path()), std::io::ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn links_are_refused_on_load_and_as_the_save_folder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    let (real_file, _) = saved_json(&src);
    let data = dir.path().join("data");
    std::fs::create_dir_all(cache_dir(&data)).unwrap();
    std::os::unix::fs::symlink(&real_file, cache_path(&data)).unwrap();
    assert_eq!(refused(&data), std::io::ErrorKind::InvalidData);

    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let linked_cache = dir.path().join("linked-cache");
    std::fs::create_dir_all(linked_cache.join("private")).unwrap();
    std::os::unix::fs::symlink(&real, cache_dir(&linked_cache)).unwrap();
    assert_eq!(
        file_cache()
            .save_to_data_dir(&linked_cache)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert!(std::fs::read_dir(&real).unwrap().next().is_none());
}

#[cfg(unix)]
#[test]
fn a_linked_private_folder_is_refused_and_nothing_is_written_through_it() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::os::unix::fs::symlink(&elsewhere, data.join("private")).unwrap();
    let err = file_cache().save_to_data_dir(&data).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none());
}

#[cfg(unix)]
#[test]
fn an_existing_loose_cache_folder_is_tightened() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    let folder = cache_dir(dir.path());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    file_cache().save_to_data_dir(dir.path()).unwrap();
    let data_mode = std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777;
    let priv_mode = std::fs::metadata(&private).unwrap().permissions().mode() & 0o777;
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
    assert_eq!(data_mode, 0o755, "data_dir itself must not be chmodded");
    assert_eq!(priv_mode, 0o700, "private folder must be tightened");
    assert_eq!(mode, 0o700, "hud-own-hero folder must be tightened");
}

#[test]
fn save_refuses_what_load_would_refuse_and_keeps_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let (path, _) = saved_json(dir.path());
    let before = std::fs::read(&path).unwrap();
    let p = HudPortraitCache::default().portrait(&hero_1440(0));
    let mut too_many_variants = file_cache();
    for _ in 0..MAX_VARIANTS_PER_HERO {
        too_many_variants.insert_template_unchecked(hk(1), p.masked.clone());
    }
    let mut too_many_heroes = file_cache();
    for i in 0..MAX_HEROES {
        too_many_heroes.insert_template_unchecked(&format!("extra {i}"), p.masked.clone());
    }
    let mut short = file_cache();
    short.insert_template_unchecked(key("Mercy"), vec![1.0; 30]);
    let mut out_of_range = file_cache();
    let mut bad = p.masked.clone();
    bad[3] = 3e38;
    out_of_range.insert_template_unchecked(key("Hudson"), bad);
    for (name, cache) in [
        ("variants", too_many_variants),
        ("heroes", too_many_heroes),
        ("short", short),
        ("range", out_of_range),
    ] {
        let err = cache.save_to_data_dir(dir.path()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{name}");
    }
    assert_eq!(
        file_cache()
            .save_to_data_dir(std::path::Path::new(""))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
    let names: Vec<_> = std::fs::read_dir(cache_dir(dir.path()))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("cache.json")]);
}

#[test]
fn load_removes_only_stale_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    let _ = saved_json(dir.path());
    let folder = cache_dir(dir.path());
    let stale = folder.join(".cache.json.1.0.tmp");
    let fresh = folder.join(".cache.json.2.0.tmp");
    let other = folder.join(".other.json.1.0.tmp");
    for p in [&stale, &fresh, &other] {
        std::fs::write(p, b"{}").unwrap();
    }
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for p in [&stale, &other] {
        std::fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert!(!stale.exists());
    assert!(fresh.exists());
    assert!(other.exists());
}

/// The size cap holds a full cache of worst-case values: every value
/// prints in at most 16 characters, and the bound from the cap's doc
/// comment fits.
#[test]
fn the_size_cap_fits_a_full_cache_of_worst_case_values() {
    let worst = [
        0.000_001_234_567_9_f32,
        0.000_009_876_543_f32,
        0.000_123_456_79,
        1.234_567_9e-7,
        f32::MIN_POSITIVE,
        254.999_98,
        255.000_02,
        MAX_TEMPLATE_VALUE,
        0.0,
        100.123_46,
    ];
    for v in worst {
        let text = serde_json::to_string(&v).unwrap();
        assert!(text.len() <= 16, "{v}: {text}");
    }
    let values = 5_054 * 3;
    let per_variant = values * 17 + 16;
    let labels = MAX_HEROES * (MAX_LABEL_BYTES * 6 + 6);
    let bound = MAX_HEROES * MAX_VARIANTS_PER_HERO * per_variant + labels + 100;
    assert!((bound as u64) < MAX_CACHE_FILE, "{bound}");
}

#[test]
fn the_file_holds_masked_values_and_geometry_only() {
    let dir = tempfile::tempdir().unwrap();
    let (_, v) = saved_json(dir.path());
    let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["heroes", "mask_pixels", "tpl_h", "tpl_w", "version"]);
    let variant = v["heroes"][hk(0)][0].as_object().unwrap();
    assert_eq!(variant.keys().collect::<Vec<_>>(), ["masked"]);
    assert_eq!(variant["masked"].as_array().unwrap().len(), 5_054 * 3);
}

// ---- switch ----

#[test]
fn enabled_from_reads_only_clear_yes_values() {
    assert_eq!(ENV, "STAT_TRACKER_HUD_OWN_HERO_RECOGNIZER");
    for on in [
        "on", "1", "true", "yes", "ON", " On ", "TRUE", "Yes", "\ttrue\n",
    ] {
        assert!(enabled_from(Some(on)), "{on:?}");
    }
    for off in [
        "", " ", "0", "off", "false", "no", "2", "y", "enabled", "on on", "hud-v1",
    ] {
        assert!(!enabled_from(Some(off)), "{off:?}");
    }
    assert!(!enabled_from(None));
}

// ---- NCC ----

#[test]
fn ncc_is_one_for_itself_affine_invariant_and_zero_for_a_constant() {
    let a: Vec<f32> = (0..300).map(|i| ((i * 37) % 101) as f32).collect();
    assert!((ncc(&a, &a) - 1.0).abs() < 1e-5);
    let affine: Vec<f32> = a.iter().map(|x| 2.5 * x + 17.0).collect();
    assert!((ncc(&a, &affine) - 1.0).abs() < 1e-5);
    let neg: Vec<f32> = a.iter().map(|x| -x).collect();
    assert!((ncc(&a, &neg) + 1.0).abs() < 1e-5);
    let constant = vec![42.0f32; 300];
    assert_eq!(ncc(&a, &constant), 0.0);
    assert!(normalize(&constant).iter().all(|&x| x == 0.0));
    // Non-integer constants over a full masked vector stay all zeros when
    // accumulated in f64 (f32 accumulation gave a nonzero norm for 42.3).
    let frac_a = vec![42.3f32; 15_162];
    let frac_b = vec![99.7f32; 15_162];
    assert!(normalize(&frac_a).iter().all(|&x| x == 0.0));
    assert_eq!(ncc(&frac_a, &frac_b), 0.0);
    let z = normalize(&a);
    let norm: f32 = z.iter().map(|x| x * x).sum();
    assert!((norm - 1.0).abs() < 1e-5);
    assert!(z.iter().sum::<f32>().abs() < 1e-4);
    assert!(normalize(&[]).is_empty());
}
