//! Gradient-direction score `R` and the live edge fallback: parity with
//! the Python research numbers, accept thresholds, and learning kept
//! off fallback accepts. Synthetic portraits only. Private crops can be
//! replayed with `SCUFFED_HUD_EDGE_CROPS_DIR` (see
//! [`replay_edge_r_scores_from_env`]).

use super::edge::{EDGE_FEATURE_LEN, EDGE_MIN_MARGIN, EDGE_MIN_SCORE, pair_r, parity_masked};
use super::tests::hk;
use super::*;

const PARITY_TOL: f64 = 5e-5;

type ParityCase = ([i32; 4], [i32; 4], f64, f64, f64);

/// `parity.json` cases: query `[k, ox, oy, glow]`, ref the same, then
/// expected `base`, `R` and `g0`.
const PARITY: &[ParityCase] = &[
    (
        [0, 0, 0, 1],
        [0, 0, 0, 0],
        0.4694904685020447,
        0.8138347268104553,
        0.8138337731361389,
    ),
    (
        [0, 1, 2, 0],
        [0, 0, 0, 0],
        0.5022460222244263,
        0.9999992847442627,
        0.5320702791213989,
    ),
    (
        [1, -1, -2, 1],
        [1, 0, 0, 0],
        0.2490636259317398,
        0.7806474566459656,
        0.40728145837783813,
    ),
    (
        [2, 0, 0, 0],
        [0, 0, 0, 0],
        0.19044654071331024,
        0.03182358294725418,
        0.004920272156596184,
    ),
    (
        [3, 0, 1, 0],
        [1, 0, 0, 0],
        0.18367983400821686,
        0.03795512765645981,
        0.008072943426668644,
    ),
];

fn glow_flag(v: i32) -> bool {
    v != 0
}

fn portrait_from_masked(masked: Vec<f32>) -> Portrait {
    let n = (masked.len() / 3).max(1) as f32;
    let mut chroma = 0f32;
    let mut luma_sum = 0f32;
    let mut luma_sq = 0f32;
    for px in masked.as_chunks::<3>().0 {
        let (r, g, b) = (px[0], px[1], px[2]);
        chroma += r.max(g).max(b) - r.min(g).min(b);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        luma_sum += l;
        luma_sq += l * l;
    }
    let mean_luma = luma_sum / n;
    let var = (luma_sq / n - mean_luma * mean_luma).max(0.0);
    Portrait {
        template: vec![0.0; TPL_W * TPL_H * 3],
        masked,
        mean_chroma: chroma / n,
        mean_luma,
        luma_std: var.sqrt(),
    }
}

fn cache_with(hero: &str, masked: Vec<f32>) -> HudPortraitCache {
    let mut cache = HudPortraitCache::default();
    cache.insert_template_unchecked(hero, masked);
    cache
}

#[test]
fn feature_len_is_the_eroded_hex_times_two() {
    assert_eq!(mask_pixel_count(), 5054);
    assert_eq!(EDGE_FEATURE_LEN, 7638);
}

#[test]
fn pair_r_matches_parity_json() {
    for &(q, r, base, want_r, want_g0) in PARITY {
        let query = parity_masked(q[0], q[1], q[2], glow_flag(q[3]));
        let reference = parity_masked(r[0], r[1], r[2], glow_flag(r[3]));
        let got = pair_r(&query, &reference);
        let ncc_score = f64::from(ncc(&query, &reference));
        assert!(
            (ncc_score - base).abs() < PARITY_TOL,
            "base {q:?} vs {r:?}: got {ncc_score} want {base}"
        );
        assert!(
            (f64::from(got.r) - want_r).abs() < PARITY_TOL,
            "R {q:?} vs {r:?}: got {} want {want_r} offset ({}, {})",
            got.r,
            got.dx,
            got.dy
        );
        assert!(
            (f64::from(got.g0) - want_g0).abs() < PARITY_TOL,
            "g0 {q:?} vs {r:?}: got {} want {want_g0}",
            got.g0
        );
    }
}

#[test]
fn a_shifted_query_recovers_the_offset_that_undoes_the_shift() {
    let query = parity_masked(0, 1, 2, false);
    let reference = parity_masked(0, 0, 0, false);
    let got = pair_r(&query, &reference);
    assert_eq!((got.dx, got.dy), (-1, -2));
    assert!(got.r > 0.99, "{}", got.r);
}

#[test]
fn fallback_thresholds_are_the_research_values() {
    assert_eq!(EDGE_MIN_SCORE, 0.566);
    assert_eq!(EDGE_MIN_MARGIN, 0.15);
}

#[test]
fn would_accept_needs_score_and_margin() {
    assert!(super::edge::would_accept(0.566, Some(0.40)));
    assert!(!super::edge::would_accept(0.565, Some(0.10)));
    assert!(!super::edge::would_accept(0.80, Some(0.70)));
    assert!(super::edge::would_accept(0.80, None));
}

/// Glow drops RGB NCC under 0.80; `R` still names the learned hero.
/// The cache is not written.
#[test]
fn a_glow_crop_that_ncc_rejects_is_named_by_the_edge_fallback() {
    let hero = hk(0);
    let cache = cache_with(hero, parity_masked(0, 0, 0, false));
    let before = cache.template_count();
    // Narrower glow than `parity.json` so luma std stays above the gate
    // (the full research glow sits at std 35). NCC still drops under 0.80.
    let portrait = portrait_from_masked(super::edge::parity_masked_glow(0, 0, 0, true, 22, 74));
    assert!(
        gate_reason(&portrait, &cache.config.gate).is_none(),
        "glow crop must pass the gate: chroma {} luma {} std {}",
        portrait.mean_chroma,
        portrait.mean_luma,
        portrait.luma_std
    );
    let baseline = cache.match_portrait(&portrait);
    assert!(
        matches!(
            baseline,
            HudMatch::Rejected {
                reason: RejectReason::LowConfidence | RejectReason::LowMargin,
                ..
            }
        ),
        "{baseline:?}"
    );
    let mut library = EdgeLibrary::default();
    let read = read_portrait(&cache, &portrait, &mut library);
    assert_eq!(read.baseline, baseline);
    assert_eq!(read.source, Some(MatchSource::Edge));
    assert_eq!(read.verdict.hero(), Some(hero));
    assert!(read.fallback_accepted());
    let edge = read.edge.expect("fallback ran");
    assert!(edge.would_accept, "{edge:?}");
    assert!(edge.best_score >= EDGE_MIN_SCORE);
    assert_eq!(cache.template_count(), before);
    assert_eq!(cache.match_portrait(&portrait), baseline);
}

#[test]
fn a_baseline_match_does_not_run_the_edge_fallback() {
    let hero = hk(0);
    let masked = parity_masked(0, 0, 0, false);
    let cache = cache_with(hero, masked.clone());
    let portrait = portrait_from_masked(masked);
    let mut library = EdgeLibrary::default();
    let read = read_portrait(&cache, &portrait, &mut library);
    assert_eq!(read.source, Some(MatchSource::Baseline));
    assert!(read.edge.is_none());
    assert_eq!(read.verdict.hero(), Some(hero));
}

#[test]
fn scoring_r_does_not_change_the_ncc_verdict_or_the_cache() {
    let cache = cache_with(hk(0), parity_masked(0, 0, 0, false));
    let before = cache.template_count();
    let portrait = portrait_from_masked(super::edge::parity_masked_glow(0, 0, 0, true, 22, 74));
    let verdict = cache.match_portrait(&portrait);
    let mut fallback = EdgeLibrary::default();
    let scored = fallback.score_cache(&cache, &portrait.masked, None);
    assert_eq!(cache.template_count(), before);
    assert_eq!(cache.match_portrait(&portrait), verdict);
    assert!(scored.best_score.is_finite());
}

/// Replay private raw u8 masked vectors. Point
/// `SCUFFED_HUD_EDGE_CROPS_DIR` at a folder of `*.bin` files, each
/// `5054 * 3` bytes. Optional `SCUFFED_HUD_EDGE_PAIRS` is
/// `query.bin,ref.bin` pairs separated by `;`. Unset, the test prints
/// one skip line and passes. Nothing from that folder is committed.
#[test]
#[ignore = "needs local raw u8 HUD crops (SCUFFED_HUD_EDGE_CROPS_DIR)"]
fn replay_edge_r_scores_from_env() {
    let Some(dir) = std::env::var_os("SCUFFED_HUD_EDGE_CROPS_DIR") else {
        eprintln!("skip replay_edge_r_scores_from_env: SCUFFED_HUD_EDGE_CROPS_DIR unset");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "bin"))
        .collect();
    files.sort();
    let load = |path: &std::path::Path| -> Vec<f32> {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert_eq!(
            bytes.len(),
            5054 * 3,
            "{}: want {} bytes, got {}",
            path.display(),
            5054 * 3,
            bytes.len()
        );
        bytes.into_iter().map(f32::from).collect()
    };
    let pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> =
        if let Ok(spec) = std::env::var("SCUFFED_HUD_EDGE_PAIRS") {
            spec.split(';')
                .filter(|s| !s.trim().is_empty())
                .map(|pair| {
                    let (a, b) = pair.split_once(',').expect("pair is query.bin,ref.bin");
                    (dir.join(a.trim()), dir.join(b.trim()))
                })
                .collect()
        } else {
            let mut out = Vec::new();
            for (i, a) in files.iter().enumerate() {
                for b in files.iter().skip(i + 1) {
                    out.push((a.clone(), b.clone()));
                }
            }
            out
        };
    eprintln!(
        "edge R replay: {} crops, {} pairs",
        files.len(),
        pairs.len()
    );
    for (q, r) in pairs {
        let got = pair_r(&load(&q), &load(&r));
        eprintln!(
            "{} vs {}: R={:.6} g0={:.6} dx={} dy={}",
            q.file_name().unwrap().to_string_lossy(),
            r.file_name().unwrap().to_string_lossy(),
            got.r,
            got.g0,
            got.dx,
            got.dy
        );
    }
}

#[test]
#[ignore = "release latency of R against 46 and 300 templates"]
fn bench_edge_r_latency() {
    let query = parity_masked(0, 0, 0, true);
    for n in [46usize, 300] {
        let mut cache = HudPortraitCache::default();
        for i in 0..n {
            let hero = hk(i % 23);
            let masked = parity_masked((i % 7) as i32, (i % 3) as i32, (i % 5) as i32, i % 2 == 0);
            cache.insert_template_unchecked(hero, masked);
        }
        let mut lib = EdgeLibrary::default();
        let _ = lib.score_cache(&cache, &query, None);
        let start = std::time::Instant::now();
        let rounds = 8;
        for _ in 0..rounds {
            let _ = lib.score_cache(&cache, &query, None);
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / f64::from(rounds);
        eprintln!(
            "edge R latency: {n} templates, {ms:.2} ms/query after features cached ({} heroes)",
            cache.hero_count()
        );
    }
}
