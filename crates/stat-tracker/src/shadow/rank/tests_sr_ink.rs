//! A hero SR that lost a digit to an overlay edge is no SR (Q56).
//! Synthetic frames only.

use image::{Rgb, RgbImage};

use super::layout;
use super::templates::Learner;
use super::tests_synth::*;
use super::*;

fn reader() -> Reader {
    let mut l = Learner::new();
    for sc in training() {
        l.add_frame(&paint(&sc), &labels(&sc));
    }
    Reader::new(l.build())
}

/// A screen showing `sr`, with its digit `k` at about a third of the
/// brightness of the others.
fn dimmed(sr: u32, k: u32) -> RgbImage {
    let mut img = paint(&Scene {
        sr: Some(sr),
        ..Scene::default()
    });
    let left = 2333 - width(&sr.to_string(), 3) + 18 * k;
    for y in 724..745 {
        for x in left..left + 15 {
            if *img.get_pixel(x, y) != BG {
                img.put_pixel(x, y, Rgb([80, 80, 80]));
            }
        }
    }
    img
}

#[test]
fn an_sr_with_a_dimmed_digit_is_not_read_as_three_digits() {
    let r = reader();
    for k in 0..4 {
        let img = dimmed(3456, k);
        let e = layout::first_entry(&img).expect("entry");
        if k == 0 || k == 3 {
            // the cuts alone look like a three digit SR
            assert_eq!(layout::sr_glyphs(&img, &e).len(), 3, "digit {k}");
        }
        let read = r.read(&img).expect("rank screen");
        assert_eq!(read.hero_sr.value, None, "digit {k}");
    }
}

#[test]
fn a_real_three_digit_sr_still_reads_beside_any_icon() {
    let r = reader();
    for sr_icon in [Icon::None, Icon::Tall, Icon::Level] {
        for hero_level in [250, 90] {
            let sc = Scene {
                sr: Some(987),
                sr_icon,
                hero_level,
                ..Scene::default()
            };
            let read = r.read(&paint(&sc)).expect("rank screen");
            assert_eq!(read.hero_sr.value, Some(987));
        }
    }
}
