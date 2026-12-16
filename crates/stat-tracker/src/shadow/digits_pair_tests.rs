//! Pair check tests for [`super`] (`shadow::digits`): template glyphs
//! only, no captured pixels.
use super::test_glyphs::{glyph_cell, glyph_means, whole_piece};
use super::*;

#[test]
fn pair_check_reads_the_region_where_look_alikes_differ() {
    let tpl = templates_for(REF_H_1440);
    let canvas = |c: usize| -> [f32; CANVAS] { tpl.t[c].as_slice().try_into().unwrap() };
    for (a, b) in [(4, 6), (0, 3)] {
        assert!(pair_check(&canvas(a), tpl, a, b) > 0.9, "{a} vs {b}");
        assert!(pair_check(&canvas(b), tpl, a, b) < -0.9, "{b} read as {a}");
        // antisymmetric: swapping the pair flips the sign
        let (x, y) = (
            pair_check(&canvas(a), tpl, a, b),
            pair_check(&canvas(a), tpl, b, a),
        );
        assert!((x + y).abs() < 1e-9);
    }
    // 3 vs 8 differ only on the left side, so the scores are weaker, but
    // a 3 still favours the 3 and an 8 the 8
    let (three, eight) = (
        pair_check(&canvas(3), tpl, 3, 8),
        pair_check(&canvas(8), tpl, 3, 8),
    );
    // the template 3 clears the line on the check alone; the template 8 sits
    // below the -0.19 measured for correctly read 8s
    assert!(
        three >= SUSPECT_CONF as f64 * PAIR_TYP_3V8 && eight < -0.19,
        "{three} {eight}"
    );
    assert!((three + pair_check(&canvas(3), tpl, 8, 3)).abs() < 1e-9);
}

#[test]
fn pair_margin_applies_only_to_known_look_alikes() {
    let tpl = templates_for(REF_H_1440);
    let four = glyph_cell(4, false);
    let p = whole_piece(&four);
    let m = pair_margin(&four, tpl, p, 4, 6, false).unwrap();
    assert!(m > 0.9, "{m}");
    // a 4 whose shape runner-up is 1 but which is far too wide to be a 1
    assert!(four.ar[p] > tpl.ar_hi[1]);
    assert!(pair_margin(&four, tpl, p, 4, 1, false).is_some());
    // other pairs get no check
    assert!(pair_margin(&four, tpl, p, 4, 9, false).is_none());
    assert!(pair_margin(&four, tpl, p, 6, 4, false).is_none());
    // a 0 is only helped when the cell is dim
    let zero = glyph_cell(0, false);
    let z = whole_piece(&zero);
    assert!(pair_margin(&zero, tpl, z, 0, 3, true).unwrap() > 0.9);
    assert!(pair_margin(&zero, tpl, z, 0, 3, false).is_none());
    assert!(pair_margin(&zero, tpl, z, 3, 0, true).is_none());
    // a 3 next to an 8 is only helped when the cell is bright
    let three = glyph_cell(3, false);
    let t = whole_piece(&three);
    assert!(pair_margin(&three, tpl, t, 3, 8, false).unwrap() > 0.9);
    assert!(pair_margin(&three, tpl, t, 3, 8, true).is_none());
    assert!(pair_margin(&three, tpl, t, 8, 3, false).is_none());
    // a clean 8 scores against the 3 (read_cell never asks: a clean 8 reads
    // 8; see the read_cell tests below for an 8 that reads 3)
    let eight = glyph_cell(8, false);
    let e = whole_piece(&eight);
    assert!(pair_margin(&eight, tpl, e, 3, 8, false).unwrap() < 0.0);
}

/// A one-glyph cell from a 1440 glyph plane, laid out like `glyph_cell`.
fn plane_cell(g: &Plane) -> Cell {
    let (w, h) = (CW + 8, CH + 8);
    let mut ink = Plane::zeros(w, h);
    for y in 0..CH {
        for x in 0..CW {
            ink.d[(y + 2) * w + x + 4] = g.at(x, y);
        }
    }
    prepare_cell(segment(ink, 160.0).unwrap()).unwrap()
}

/// The 1440 template means mixed pixel by pixel: `f(eight, three)`.
fn mixed(f: impl Fn(f32, f32) -> f32) -> Plane {
    let m = glyph_means();
    let mut g = m[8].clone();
    for y in 0..CH {
        for x in 0..CW {
            g.d[y * CW + x] = f(m[8].at(x, y), m[3].at(x, y));
        }
    }
    g
}

/// Read a one-glyph cell in the bright E column. Returns the reading, whether
/// the cell is suspect, the glyph's shape runner-up and its raw calibrated
/// margin (before any pair check).
fn read_one(g: &Plane) -> (Reading, bool, usize, f64) {
    let tpl = templates_for(REF_H_1440);
    let cell = plane_cell(g);
    let r = read_cell(Some(&cell), tpl, 0, false);
    let p = whole_piece(&cell);
    let v = &cell.v[p * CANVAS..(p + 1) * CANVAS];
    let s: Vec<f64> = (0..10)
        .map(|c| {
            v.iter()
                .zip(&tpl.t[c])
                .map(|(&a, &b)| a as f64 * b as f64)
                .sum()
        })
        .collect();
    let mut order: Vec<usize> = (0..10).collect();
    order.sort_by(|&a, &b| s[b].total_cmp(&s[a]));
    let raw = (s[order[0]] - s[order[1]]) / tpl.typ[order[0]];
    let suspect = r.flagged || r.margin < SUSPECT_CONF as f64;
    (r, suspect, order[1], raw)
}

#[test]
fn an_eight_read_as_three_in_the_lift_window_stays_suspect() {
    let window = PAIR_FLOOR..SUSPECT_CONF as f64;
    let mut hits = 0;
    for step in 0..=100 {
        let a = step as f32 / 100.0;
        // fade the ink only the 8 has (its left loops), or blend the whole
        // 8 toward the 3
        for g in [
            mixed(|e, t| e - a * (e - t).max(0.0)),
            mixed(|e, t| (1.0 - a) * e + a * t),
        ] {
            let (r, suspect, second, raw) = read_one(&g);
            if r.value != Some(3) || second != 8 || !window.contains(&raw) {
                continue;
            }
            hits += 1;
            assert!(suspect, "a={a} raw={raw} margin={}", r.margin);
            assert!(
                r.margin < SUSPECT_CONF as f64,
                "a={a} lifted to {}",
                r.margin
            );
        }
    }
    // both mixes cross the window in several steps
    assert!(hits >= 6, "{hits}");
}

#[test]
fn a_three_in_the_lift_window_is_lifted_and_one_under_the_floor_is_not() {
    // thicken the strokes the 3 shares with the 8: the whole-shape margin
    // drops while the left side, where they differ, stays a 3
    let thick = |k: f32| mixed(move |e, t| (t + k * e.min(t)).min(1.0));
    let (r, suspect, second, raw) = read_one(&thick(2.3));
    assert_eq!((r.value, second), (Some(3), 8));
    assert!((PAIR_FLOOR..SUSPECT_CONF as f64).contains(&raw), "{raw}");
    assert!(!suspect && r.margin > raw, "raw={raw} margin={}", r.margin);

    let tpl = templates_for(REF_H_1440);
    let g = thick(3.0);
    let (r, suspect, second, raw) = read_one(&g);
    assert_eq!((r.value, second), (Some(3), 8));
    assert!(raw < PAIR_FLOOR, "{raw}");
    // the check alone would clear it; the floor keeps it flagged
    let cell = plane_cell(&g);
    let m = pair_margin(&cell, tpl, whole_piece(&cell), 3, 8, false).unwrap();
    assert!(m >= SUSPECT_CONF as f64, "{m}");
    assert!(
        suspect && (r.margin - raw).abs() < 1e-12,
        "raw={raw} margin={}",
        r.margin
    );
}
