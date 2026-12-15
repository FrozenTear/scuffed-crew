//! Tank role reads that the direct template match drops.
//!
//! A solid 31 by 33 shield against its own outline scores about 0.49, under
//! the score bar. A solid shield against a thick-outline Tank template and a
//! thick Support plus clears the score bar and leads by less than the margin
//! bar, which is what the saved crops do against the installed pack (Tank
//! about 0.74, lead about 0.05). Neither case is a size gate: the cut is kept.

use image::imageops::{self, FilterType};

use super::ink::Plane;
use super::layout::{RoleLine, role_icon};
use super::tests_synth::{self, Scene, draw, paint};
use super::*;

const SHIELD_X: u32 = 1212;
const SHIELD_Y: u32 = 285;
const SHIELD_W: u32 = 31;
const SHIELD_H: u32 = 33;

fn paint_solid() -> RgbImage {
    let mut img = paint(&Scene::default());
    tests_synth::fill(
        &mut img,
        SHIELD_X,
        SHIELD_Y,
        SHIELD_X + SHIELD_W,
        SHIELD_Y + SHIELD_H,
        tests_synth::WHITE,
    );
    draw(
        &mut img,
        "TEL",
        SHIELD_X + SHIELD_W + 12,
        SHIELD_Y,
        4,
        tests_synth::WHITE,
    );
    img
}

fn paint_outline() -> RgbImage {
    let mut img = paint(&Scene::default());
    let (x0, y0) = (SHIELD_X, SHIELD_Y);
    let (x1, y1) = (x0 + SHIELD_W, y0 + SHIELD_H);
    let t = 4;
    tests_synth::fill(&mut img, x0, y0, x1, y0 + t, tests_synth::WHITE);
    tests_synth::fill(&mut img, x0, y1 - t, x1, y1, tests_synth::WHITE);
    tests_synth::fill(&mut img, x0, y0, x0 + t, y1, tests_synth::WHITE);
    tests_synth::fill(&mut img, x1 - t, y0, x1, y1, tests_synth::WHITE);
    draw(&mut img, "TEL", x1 + 12, y0, 4, tests_synth::WHITE);
    img
}

fn reader_with_tank(tank: &RgbImage) -> Reader {
    let mut learner = Learner::new();
    for scene in tests_synth::training() {
        if scene.role == Some(Role::Tank) {
            continue;
        }
        learner.add_frame(&paint(&scene), &tests_synth::labels(&scene));
    }
    let mut labels = tests_synth::labels(&Scene::default());
    labels.role = Some(Role::Tank);
    learner.add_frame(tank, &labels);
    Reader::new(learner.build())
}

/// Direct match under the score bar, lead already clear. Holes filled, same
/// bars, reads Tank. Damage and Support stay on the direct match.
#[test]
fn a_solid_31x33_tank_shield_reads_against_its_outline_template() {
    let outline = paint_outline();
    let solid = paint_solid();
    let RoleLine::Icon(g) = role_icon(&solid) else {
        panic!("no icon");
    };
    assert_eq!(
        [g.bbox[2] - g.bbox[0], g.bbox[3] - g.bbox[1]],
        [SHIELD_W, SHIELD_H]
    );
    let reader = reader_with_tank(&outline);
    let raw = reader
        .templates()
        .best(Family::Role, &g.ink, None)
        .expect("a class");
    assert_eq!(raw.class, "Tank");
    assert!(raw.score < MIN_SCORE, "direct score {}", raw.score);
    assert!(raw.margin >= MIN_MARGIN, "direct margin {}", raw.margin);

    let read = reader.read(&solid).expect("rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(read.role.confidence > OPEN_CONFIDENCE);

    let read = reader_with_tank(&solid)
        .read(&outline)
        .expect("rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");

    for role in [Role::Damage, Role::Support] {
        let scene = Scene {
            role: Some(role),
            ..Scene::default()
        };
        let read = reader_with_tank(&outline)
            .read(&paint(&scene))
            .expect("rank screen");
        assert_eq!(read.role.value, Some(role), "{role:?} {read:?}");
    }
}

#[test]
fn a_solid_tank_shield_at_1080p_reads_against_its_outline_template() {
    let reader = reader_with_tank(&paint_outline());
    let small = imageops::resize(&paint_solid(), 1920, 1080, FilterType::Nearest);
    let read = reader.read(&small).expect("1080p rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(read.role.confidence > OPEN_CONFIDENCE);
}

fn plane_fill(w: usize, h: usize, ink_at: impl Fn(usize, usize) -> bool) -> Plane {
    let mut p = Plane::new(w, h);
    for y in 0..h {
        for x in 0..w {
            if ink_at(x, y) {
                p.set(x, y, 1.0);
            }
        }
    }
    p
}

/// A thick outline of the 31 by 33 shield. Against the solid shield the mass
/// correlation clears 0.70 and leads a thick plus by less than 0.08, the
/// shape of the installed-pack reads. The outline of the shield still leads.
#[test]
fn a_solid_shield_with_a_short_lead_over_support_reads_tank() {
    let solid = plane_fill(31, 33, |_, _| true);
    let frame = plane_fill(31, 33, |x, y| x < 8 || y < 8 || x >= 23 || y >= 25);
    let plus = plane_fill(38, 37, |x, y| (10..28).contains(&x) || (8..29).contains(&y));
    let damage = plane_fill(36, 34, |x, y| {
        (14..22).contains(&x) || (12..22).contains(&y)
    });
    let mut learner = Learner::new();
    for scene in tests_synth::training() {
        if matches!(scene.role, Some(Role::Tank | Role::Support | Role::Damage)) {
            continue;
        }
        learner.add_frame(&paint(&scene), &tests_synth::labels(&scene));
    }
    learner.add(Family::Role, "Tank", &frame);
    learner.add(Family::Role, "Support", &plus);
    learner.add(Family::Role, "Damage", &damage);
    let reader = Reader::new(learner.build());
    let raw = reader
        .templates()
        .best(Family::Role, &solid, None)
        .expect("a class");
    assert_eq!(raw.class, "Tank", "{raw:?}");
    assert!(
        raw.score >= MIN_SCORE,
        "the crops clear the score bar: {}",
        raw.score
    );
    assert!(
        raw.margin < MIN_MARGIN,
        "the crops are short of margin, not of score: {}",
        raw.margin
    );

    let img = paint_solid();
    let read = reader.read(&img).expect("rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(read.role.confidence > OPEN_CONFIDENCE);

    let support = reader
        .templates()
        .best(Family::Role, &plus, None)
        .expect("support");
    assert_eq!(support.class, "Support");
    assert!(support.score >= MIN_SCORE && support.margin >= MIN_MARGIN);
}
