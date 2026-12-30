//! Real-frame tests on private local captures. The frames are never
//! committed: set `SCUFFED_HUD_SHOTS_DIR` to a folder with `f01.png` ..
//! `f11.png` (2560x1440, hero portrait in the bottom-left HUD). Unset,
//! empty or only spaces, every test here prints one skip line and passes.
//! Only hero names appear here; no frame's name strip is read.
//!
//! Each test loads all 11 frames (about 11 MB each, more with the 1080p
//! copies), so run them one at a time. The benchmark printer is ignored;
//! run it alone, in release, so no other test skews its timings:
//! `SCUFFED_HUD_SHOTS_DIR=<dir> cargo test --release -p scuffed-stat-tracker
//! --lib detect::hud_own_hero::tests_shots::bench_hud_own_hero -- --exact
//! --ignored --nocapture`. All of them:
//! `SCUFFED_HUD_SHOTS_DIR=<dir> cargo test --release -p scuffed-stat-tracker
//! --lib detect::hud_own_hero -- --include-ignored --nocapture
//! --test-threads=1`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use image::RgbImage;

use super::tests::{dimmed, resize_bilinear, with_saturation};
use super::*;

const SHOTS_ENV: &str = "SCUFFED_HUD_SHOTS_DIR";

/// Ground truth hero per frame (hero keys only, the labels the cache
/// stores: `hero_label` of D.Mon, Wrecking Ball, Soldier: 76, Hudson,
/// Doctrine, Mizuki and Wuyang).
const GT: [(usize, &str); 11] = [
    (1, "dmon"),
    (2, "dmon"),
    (3, "wrecking-ball"),
    (4, "wrecking-ball"),
    (5, "soldier-76"),
    (6, "soldier-76"),
    (7, "hudson"),
    (8, "hudson"),
    (9, "doctrine"),
    (10, "mizuki"),
    (11, "wuyang"),
];

/// Every ground truth label is the hero key `learn` stores, so the
/// comparisons with what the cache returns are exact. Runs without the
/// private frames.
#[test]
fn ground_truth_labels_are_hero_keys() {
    for (_, label) in GT {
        assert_eq!(hero_label(label), Some(label), "{label}");
    }
}

type Shot = (usize, &'static str, RgbImage);

fn shots_dir() -> Option<PathBuf> {
    std::env::var_os(SHOTS_ENV)
        .filter(|d| d.to_str().is_none_or(|s| !s.trim().is_empty()))
        .map(PathBuf::from)
}

fn load_png(path: &std::path::Path) -> RgbImage {
    image::open(path)
        .unwrap_or_else(|e| panic!("load {}: {e}", path.display()))
        .to_rgb8()
}

/// The frames, or `None` (with one skip line) when the folder is not set.
fn load_all(test: &str) -> Option<Vec<Shot>> {
    let Some(dir) = shots_dir() else {
        eprintln!("{SHOTS_ENV} not set; skipping {test}");
        return None;
    };
    let all: Vec<Shot> = GT
        .iter()
        .map(|&(i, h)| (i, h, load_png(&dir.join(format!("f{i:02}.png")))))
        .collect();
    for (i, _, f) in &all {
        assert_eq!(f.dimensions(), (2560, 1440), "f{i:02}");
    }
    Some(all)
}

fn fmt_outcome(o: &HudMatch) -> String {
    match o {
        HudMatch::Matched { hero_id, .. } => format!("Matched({hero_id})"),
        HudMatch::Rejected { reason, .. } => format!("Rejected({reason:?})"),
    }
}

/// A cache of every frame of `set` but frame `skip`.
fn learn_all_but(set: &[Shot], skip: usize) -> HudPortraitCache {
    let mut cache = HudPortraitCache::default();
    for (j, h, g) in set {
        if *j != skip {
            cache.learn(g, h);
        }
    }
    cache
}

fn learn_all(set: &[Shot]) -> HudPortraitCache {
    learn_all_but(set, 0)
}

fn has_pair(set: &[Shot], i: usize, truth: &str) -> bool {
    set.iter().any(|(j, h, _)| *j != i && *h == truth)
}

fn small_set(all: &[Shot]) -> Vec<Shot> {
    all.iter()
        .map(|(i, h, f)| (*i, *h, resize_bilinear(f, 1920, 1080)))
        .collect()
}

/// Leave-one-out counts of one learn set and query set.
#[derive(Debug, Default, PartialEq)]
struct Tally {
    ok: usize,
    wrong: usize,
    rej_paired: usize,
    single_rej: usize,
    single_false: usize,
    min_same: f32,
    max_wrong: f32,
}

fn tally(learn_set: &[Shot], query_set: &[Shot], print: bool) -> Tally {
    let mut t = Tally {
        min_same: f32::MAX,
        max_wrong: f32::MIN,
        ..Tally::default()
    };
    for (i, truth, q) in query_set {
        let cache = learn_all_but(learn_set, *i);
        let ranked = cache.scores(q);
        let paired = has_pair(learn_set, *i, truth);
        let same = ranked.iter().find(|(h, _)| h == truth).map(|x| x.1);
        let best_wrong = ranked
            .iter()
            .filter(|(h, _)| h != truth)
            .map(|x| x.1)
            .fold(f32::MIN, f32::max);
        t.max_wrong = t.max_wrong.max(best_wrong);
        if paired {
            t.min_same = t.min_same.min(same.expect("a paired hero is learned"));
        }
        let o = cache.match_frame(q);
        match (&o, paired) {
            (HudMatch::Matched { hero_id, .. }, true) if hero_id == truth => t.ok += 1,
            (HudMatch::Matched { .. }, true) => t.wrong += 1,
            (HudMatch::Rejected { .. }, true) => t.rej_paired += 1,
            (HudMatch::Rejected { .. }, false) => t.single_rej += 1,
            (HudMatch::Matched { .. }, false) => t.single_false += 1,
        }
        if print {
            eprintln!(
                "  f{:02} {:<14} top {:<14} {:.3} runner {:<14} {:.3} same {:?} best_wrong {:.3} {}",
                i,
                truth,
                ranked[0].0,
                ranked[0].1,
                ranked[1].0,
                ranked[1].1,
                same.map(|s| (s * 1000.0).round() / 1000.0),
                best_wrong,
                fmt_outcome(&o)
            );
        }
    }
    t
}

fn assert_clean(t: &Tally, name: &str) {
    assert_eq!(
        (t.ok, t.wrong, t.rej_paired, t.single_rej, t.single_false),
        (8, 0, 0, 3, 0),
        "{name}: {t:?}"
    );
    assert!(t.min_same > 0.98, "{name}: {t:?}");
    assert!(t.max_wrong < 0.6, "{name}: {t:?}");
}

#[test]
fn test1_real_1440p_leave_one_out() {
    let Some(all) = load_all("test1_real_1440p_leave_one_out") else {
        return;
    };
    assert_eq!(mask_pixel_count(), 5_054);
    let t = tally(&all, &all, true);
    eprintln!("  test1: {t:?}");
    assert_clean(&t, "1440p");
}

#[test]
fn test2_cross_resolution() {
    let Some(all) = load_all("test2_cross_resolution") else {
        return;
    };
    let small = small_set(&all);
    for (i, _, f) in &small {
        assert_eq!(f.dimensions(), (1920, 1080), "f{i:02}");
    }
    for (name, learn_set, query_set) in [
        ("a) learn 1440p, query 1080p", &all, &small),
        ("b) learn 1080p, query 1440p", &small, &all),
    ] {
        eprintln!("== {name}");
        let t = tally(learn_set, query_set, true);
        eprintln!("  {name}: {t:?}");
        assert_clean(&t, name);
    }
}

type Transform = fn(&RgbImage) -> RgbImage;

const STRESS: [(&str, Transform); 4] = [
    ("grey 0% sat", |f| with_saturation(f, 0.0)),
    ("sat 10%", |f| with_saturation(f, 0.10)),
    ("dim 35%", |f| dimmed(f, 0.35)),
    ("dim 50%", |f| dimmed(f, 0.50)),
];

#[test]
fn test3_synthetic_dead_and_dim() {
    let Some(all) = load_all("test3_synthetic_dead_and_dim") else {
        return;
    };
    let full = learn_all(&all);
    eprintln!(
        "full cache: {} heroes, {} templates",
        full.hero_count(),
        full.template_count()
    );
    for (name, tf) in STRESS {
        let mut reasons = BTreeMap::new();
        let (mut cmin, mut lmin, mut smin) = (f32::MAX, f32::MAX, f32::MAX);
        let (mut cmax, mut lmax, mut smax) = (f32::MIN, f32::MIN, f32::MIN);
        for (i, _, f) in &all {
            let t = tf(f);
            let p = full.portrait(&t);
            cmin = cmin.min(p.mean_chroma);
            cmax = cmax.max(p.mean_chroma);
            lmin = lmin.min(p.mean_luma);
            lmax = lmax.max(p.mean_luma);
            smin = smin.min(p.luma_std);
            smax = smax.max(p.luma_std);
            match full.match_frame(&t) {
                HudMatch::Rejected { reason, .. } => {
                    *reasons.entry(format!("{reason:?}")).or_insert(0) += 1;
                }
                HudMatch::Matched { hero_id, score, .. } => {
                    panic!("{name}: false accept f{i:02} -> {hero_id} {score:.3}")
                }
            }
        }
        eprintln!(
            "{name}: rejected {reasons:?}; chroma {cmin:.1}..{cmax:.1}, luma {lmin:.1}..{lmax:.1}, std {smin:.1}..{smax:.1}"
        );
        // Every frame is rejected (a match panics above). Grey frames are
        // rejected for chroma. Dimmed frames are rejected for luma, chroma,
        // or, once 35% or 50% brightness still sits above the luma bar, for
        // flat detail (luma std under MIN_LUMA_STD).
        let only = |r: &str| reasons.get(r) == Some(&11);
        match name {
            "grey 0% sat" | "sat 10%" => assert!(only("GreyscaleOrDead"), "{name}"),
            _ => {
                let gated = ["TooDim", "GreyscaleOrDead", "LowContrast"]
                    .iter()
                    .map(|r| reasons.get(*r).copied().unwrap_or(0))
                    .sum::<usize>();
                assert_eq!(gated, 11, "{name}: {reasons:?}");
            }
        }
    }
    // Real frames all pass the gate, with room to spare.
    for (i, truth, f) in &all {
        let (p, r) = full.gate(f);
        eprintln!(
            "real f{:02} {:<14} chroma {:.1} luma {:.1} std {:.1} gate {:?}",
            i, truth, p.mean_chroma, p.mean_luma, p.luma_std, r
        );
        assert_eq!(r, None, "f{i:02}");
    }
}

#[test]
fn test4_multi_skin_learning_and_json() {
    let Some(all) = load_all("test4_multi_skin_learning_and_json") else {
        return;
    };
    let f = |i: usize| &all.iter().find(|x| x.0 == i).expect("frame").2;
    let mut cache = HudPortraitCache::default();
    // Same hero, same skin twice: the second learn keeps the variant.
    assert_eq!(cache.learn(f(1), "D.Mon"), LearnResult::AddedFirstVariant);
    assert_eq!(cache.learn(f(2), "D.Mon"), LearnResult::KeptExistingVariant);
    assert_eq!(cache.variant_count("D.Mon"), 1);
    // Same label, another look (a stand-in for a second skin).
    assert_eq!(
        cache.learn(f(3), "D.Mon"),
        LearnResult::AddedNewVariant { variants: 2 }
    );
    assert_eq!(cache.variant_count("D.Mon"), 2);
    for i in [1, 2, 3, 4] {
        let o = cache.match_frame(f(i));
        assert_eq!(o.hero(), Some("dmon"), "f{i:02}: {o:?}");
    }
    // These 11 frames cannot fill the 40-variant cap. A 41st distinct look
    // is covered by the synthetic tests.
    for i in [5, 7, 9, 10, 11] {
        cache.learn(f(i), "D.Mon");
    }
    assert!(cache.variant_count("D.Mon") <= MAX_VARIANTS_PER_HERO);
    assert!(cache.variant_count("D.Mon") >= 2);

    // Compact round trip of a normal cache, in a temp folder.
    let c2 = learn_all(&all);
    let dir = tempfile::tempdir().unwrap();
    let path = cache_path(dir.path());
    c2.save_to_data_dir(dir.path()).unwrap();
    let c3 = HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert_eq!(c3.template_count(), c2.template_count());
    assert_eq!(c3.heroes(), c2.heroes());
    for (_, _, fr) in &all {
        assert_eq!(c2.match_frame(fr), c3.match_frame(fr));
    }
    let bytes = std::fs::metadata(&path).unwrap().len();
    eprintln!(
        "compact round trip ok: {} templates, {} bytes",
        c3.template_count(),
        bytes
    );
    assert!(bytes < MAX_CACHE_FILE);

    // Learn refuses gated frames.
    let mut c2 = c2;
    assert_eq!(
        c2.learn(&with_saturation(f(1), 0.0), "D.Mon"),
        LearnResult::RejectedByGate(RejectReason::GreyscaleOrDead)
    );
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx]
}

fn sort(v: &mut [f64]) {
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite timing"));
}

/// Everything the prototype bench printed, in the same format.
#[test]
#[ignore = "needs local HUD frames (SCUFFED_HUD_SHOTS_DIR); prints the benchmark"]
fn bench_hud_own_hero() {
    let Some(all) = load_all("bench_hud_own_hero") else {
        return;
    };
    eprintln!("mask pixels: {}", mask_pixel_count());

    // ---- Test 1
    eprintln!("\n== Test 1: real 1440p leave-one-out");
    eprintln!("frame truth          top1            score  runner_up        rscore margin outcome");
    let (mut ok, mut srej) = (0, 0);
    for (i, truth, f) in &all {
        let cache = learn_all_but(&all, *i);
        let ranked = cache.scores(f);
        let (top, score) = ranked[0].clone();
        let (ru, rs) = ranked[1].clone();
        let o = cache.match_frame(f);
        let paired = has_pair(&all, *i, truth);
        if paired && o.hero() == Some(*truth) {
            ok += 1;
        }
        if !paired && matches!(o, HudMatch::Rejected { .. }) {
            srej += 1;
        }
        eprintln!(
            "f{:02}   {:<14} {:<15} {:.3}  {:<15} {:.3}  {:.3}  {}",
            i,
            truth,
            top,
            score,
            ru,
            rs,
            score - rs,
            fmt_outcome(&o)
        );
    }
    eprintln!("paired correct {ok}/8, singletons rejected {srej}/3");

    // ---- Test 2
    let small = small_set(&all);
    for (name, ls, qs) in [
        (
            "a) learn 1440p, query 1080p (synthetic downscale)",
            &all,
            &small,
        ),
        (
            "b) learn 1080p, query 1440p (synthetic downscale)",
            &small,
            &all,
        ),
    ] {
        let t = tally(ls, qs, false);
        eprintln!(
            "\n== Test 2 {}\n  min same-hero {:.3}, max wrong-hero {:.3}, paired correct {}/8, paired wrong/rejected {}, singletons rejected {}/3, singleton false accepts {}",
            name,
            t.min_same,
            t.max_wrong,
            t.ok,
            t.wrong + t.rej_paired,
            t.single_rej,
            t.single_false
        );
    }

    // ---- Test 3
    eprintln!("\n== Test 3: synthetic dead / dimmed stress (full cache of all 11 frames)");
    let full = learn_all(&all);
    for (name, tf) in STRESS {
        let (mut rej, mut acc) = (0, 0);
        let mut reasons = BTreeMap::new();
        let mut ungated = 0;
        for (_, _, f) in &all {
            let t = tf(f);
            let r = full.scores(&t);
            if r[0].1 >= full.config.min_score && r[0].1 - r[1].1 >= full.config.min_margin {
                ungated += 1;
            }
            match full.match_frame(&t) {
                HudMatch::Rejected { reason, .. } => {
                    rej += 1;
                    *reasons.entry(format!("{reason:?}")).or_insert(0) += 1;
                }
                HudMatch::Matched { .. } => acc += 1,
            }
        }
        eprintln!(
            "  {name:<12} rejected {rej}/11 {reasons:?}, accepted {acc}, without gate score+margin would accept {ungated}/11"
        );
    }

    // ---- Latency: crop + resize + gate + match against 60 templates
    let mut cache = learn_all(&all);
    let base = cache.heroes();
    let mut k = 0;
    'outer: for rep in 0..20 {
        for (i, h, f) in &all {
            if cache.template_count() >= 60 {
                break 'outer;
            }
            // Synthetic extra templates: perturbed copies under distinct
            // ids, only to reach 60 templates for timing. Not accuracy data.
            let p = with_saturation(&dimmed(f, 0.9 - 0.01 * rep as f32), 0.8);
            let mut port = cache.portrait(&p);
            for (n, v) in port.masked.iter_mut().enumerate() {
                *v += ((n * 7 + k * 13) % 17) as f32 - 8.0;
            }
            cache.insert_template_unchecked(&format!("bench-{h}-{i}-{k}"), port.masked.clone());
            k += 1;
        }
    }
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    eprintln!(
        "\n== Latency ({profile}), cache {} templates ({} real heroes: {:?})",
        cache.template_count(),
        base.len(),
        base
    );
    let reps = 200;
    let mut all_us = Vec::new();
    eprintln!("frame   median_us  p95_us   (crop+resize+gate+match)");
    for (i, _, f) in &all {
        for _ in 0..20 {
            std::hint::black_box(cache.match_frame(f));
        }
        let mut t = Vec::with_capacity(reps);
        for _ in 0..reps {
            let t0 = Instant::now();
            let o = cache.match_frame(f);
            let dt = t0.elapsed().as_secs_f64() * 1e6;
            std::hint::black_box(&o);
            t.push(dt);
        }
        sort(&mut t);
        eprintln!("f{:02}    {:8.1}  {:8.1}", i, pct(&t, 0.5), pct(&t, 0.95));
        all_us.extend(t);
    }
    sort(&mut all_us);
    eprintln!(
        "all     {:8.1}  {:8.1}   over {} samples",
        pct(&all_us, 0.5),
        pct(&all_us, 0.95),
        all_us.len()
    );

    // Stage breakdown
    let f = &all[0].2;
    let mut t = Vec::new();
    for _ in 0..reps {
        let t0 = Instant::now();
        std::hint::black_box(cache.portrait(f));
        t.push(t0.elapsed().as_secs_f64() * 1e6);
    }
    sort(&mut t);
    eprintln!(
        "stage crop+resize+mask+gate only: median {:.1} us, p95 {:.1} us",
        pct(&t, 0.5),
        pct(&t, 0.95)
    );
    let png = shots_dir().expect("set above").join("f01.png");
    let mut t = Vec::new();
    for _ in 0..50 {
        let t0 = Instant::now();
        std::hint::black_box(load_png(&png));
        t.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    sort(&mut t);
    eprintln!(
        "PNG decode of f01 (2560x1440), not part of the per-frame figure: median {:.1} ms",
        pct(&t, 0.5)
    );
}
