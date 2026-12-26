//! Synthetic-trace parity with the Python research scripts.

use super::bursts::{
    BurstClass, burst_features, bursts, classify, link_corrections, primary_sparc, settle_ms,
};
use super::signal::{smooth3, sparc, speed};
use super::tests_synth_paths::{bins_of, path_flick, path_overshoot, path_track, window_slice};
use super::tremor::lateral_tremor_ratio;

const POLLS: [f64; 7] = [125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];

#[test]
fn sparc_is_invariant_across_polling_dpi_and_jitter() {
    let mut sparc_at = Vec::new();
    for poll in POLLS {
        let path = path_flick(1.0);
        let (bx, by) = bins_of(&path, poll, 0.0, 1);
        let vs = smooth3(&speed(&bx, &by));
        let s = sparc(&vs);
        sparc_at.push((poll, s));
        println!("sparc poll {poll}: {s:.5}");
        assert!(
            (s + 1.406).abs() < 0.03,
            "poll {poll}: SPARC {s} far from Python -1.406"
        );
    }
    let refer = sparc_at
        .iter()
        .find(|(p, _)| (*p - 1000.0).abs() < 1e-9)
        .unwrap()
        .1;
    for (poll, s) in &sparc_at {
        assert!(
            (s - refer).abs() < 0.02,
            "poll {poll}: SPARC {s} drifted from 1000 Hz {refer}"
        );
    }

    let mut dpi = Vec::new();
    for scale in [0.5, 1.0, 2.0] {
        let path = path_flick(scale);
        let (bx, by) = bins_of(&path, 1000.0, 0.0, 1);
        let s = sparc(&smooth3(&speed(&bx, &by)));
        println!("sparc dpi x{scale}: {s:.5}");
        dpi.push(s);
    }
    assert!((dpi[0] - dpi[1]).abs() < 0.02, "DPI x0.5 SPARC {:?}", dpi);
    assert!((dpi[2] - dpi[1]).abs() < 0.02, "DPI x2 SPARC {:?}", dpi);

    let path = path_flick(1.0);
    let (bx0, by0) = bins_of(&path, 1000.0, 0.0, 1);
    let (bxj, byj) = bins_of(&path, 1000.0, 0.0005, 1);
    let s0 = sparc(&smooth3(&speed(&bx0, &by0)));
    let sj = sparc(&smooth3(&speed(&bxj, &byj)));
    println!("sparc jitter 0: {s0:.5} 0.5ms: {sj:.5}");
    assert!((s0 - sj).abs() < 0.03, "jitter SPARC {sj} vs clean {s0}");
}

#[test]
fn lateral_tremor_ratio_is_monotone_and_dpi_stable() {
    for poll in [1000.0, 125.0] {
        let mut row = Vec::new();
        for amp in [0.0, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0] {
            let path = path_track(amp, 1.0);
            let (bx, by) = bins_of(&path, poll, 0.0, 1);
            let (wx, wy) = window_slice(&bx, &by, path.window);
            let r = lateral_tremor_ratio(wx, wy);
            println!("tremor poll {poll} amp {amp}: {r:.4}");
            row.push(r);
        }
        for i in 0..row.len() - 1 {
            assert!(
                row[i] < row[i + 1],
                "poll {poll}: tremor ratio not monotone: {row:?}"
            );
        }
        assert!(
            row[0] < 0.03,
            "poll {poll}: clean tracking ratio {}",
            row[0]
        );
        assert!(row[6] > 0.15, "poll {poll}: amp 8 ratio {}", row[6]);
    }

    let mut scaled = Vec::new();
    for scale in [0.5, 1.0, 2.0] {
        let path = path_track(4.0 * scale, scale);
        let (bx, by) = bins_of(&path, 1000.0, 0.0, 1);
        let (wx, wy) = window_slice(&bx, &by, path.window);
        let r = lateral_tremor_ratio(wx, wy);
        println!("tremor dpi x{scale}: {r:.4}");
        scaled.push(r);
    }
    assert!(
        (scaled[0] - scaled[1]).abs() < 0.03,
        "DPI x0.5 tremor {scaled:?}"
    );
    assert!(
        (scaled[2] - scaled[1]).abs() < 0.03,
        "DPI x2 tremor {scaled:?}"
    );
}

#[test]
fn linked_corrections_primary_sparc_and_settle() {
    // Clean flick: one flick, no linked correction, primary SPARC ~ -1.397.
    let path = path_flick(1.0);
    let (bx, by) = bins_of(&path, 1000.0, 0.0, 1);
    let bs = bursts(&bx, &by);
    let (_feats, cls, linked) = link_corrections(&bx, &by, &bs);
    assert_eq!(bs.len(), 1, "clean flick bursts {bs:?}");
    assert_eq!(cls[0], BurstClass::Flick);
    assert!(linked[0].is_none());
    let sparc_p = primary_sparc(&bx, &by, bs[0].0, bs[0].1);
    let settle = settle_ms(&bx, &by, bs[0].0, bs[0].1, bs[0].1);
    println!("clean flick primary SPARC {sparc_p:.3} settle {settle:.0} ms");
    assert!(
        (sparc_p + 1.397).abs() < 0.03,
        "clean primary SPARC {sparc_p}"
    );
    assert!((settle - 92.0).abs() < 20.0, "clean settle {settle} ms");

    // 60 ms gap: linked correction, primary SPARC stays on the first burst.
    let path = path_overshoot(0.06);
    let (bx, by) = bins_of(&path, 1000.0, 0.0, 1);
    let bs = bursts(&bx, &by);
    let (_feats, cls, linked) = link_corrections(&bx, &by, &bs);
    assert!(bs.len() >= 2, "60 ms gap bursts {bs:?} class {cls:?}");
    assert_eq!(cls[0], BurstClass::Flick);
    assert_eq!(
        linked[0],
        Some(1),
        "60 ms correction not linked: {linked:?}"
    );
    let sparc_p = primary_sparc(&bx, &by, bs[0].0, bs[0].1);
    let settle = settle_ms(&bx, &by, bs[0].0, bs[0].1, bs[1].1);
    println!(
        "60 ms gap primary SPARC {sparc_p:.3} settle {settle:.0} ms linked {:?}",
        linked[0]
    );
    assert!(
        (sparc_p + 1.397).abs() < 0.04,
        "linked primary SPARC {sparc_p} should ignore the correction"
    );
    assert!(
        (settle - 288.0).abs() < 40.0,
        "60 ms gap settle {settle} ms"
    );

    // 150 ms gap still links (<= 300 ms).
    let path = path_overshoot(0.15);
    let (bx, by) = bins_of(&path, 1000.0, 0.0, 1);
    let bs = bursts(&bx, &by);
    let (_feats, cls, linked) = link_corrections(&bx, &by, &bs);
    assert_eq!(cls[0], BurstClass::Flick);
    assert_eq!(
        linked[0],
        Some(1),
        "150 ms correction not linked: {linked:?}"
    );
    let settle = settle_ms(&bx, &by, bs[0].0, bs[0].1, bs[1].1);
    println!("150 ms gap settle {settle:.0} ms linked {:?}", linked[0]);
    assert!(
        (settle - 380.0).abs() < 40.0,
        "150 ms gap settle {settle} ms"
    );

    // Tracking is classified separately.
    let path = path_track(0.0, 1.0);
    let (bx, by) = bins_of(&path, 1000.0, 0.0, 1);
    let bs = bursts(&bx, &by);
    assert!(!bs.is_empty());
    let f = burst_features(&bx, &by, bs[0].0, bs[0].1);
    assert_eq!(classify(&f), BurstClass::Tracking);
}
