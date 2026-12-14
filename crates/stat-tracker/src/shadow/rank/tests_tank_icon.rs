//! A solid Tank shield against an outline template of the same outer mark.
//! On the saved rank crops the shield is one solid run, about 31 by 33 at
//! 1440p. The direct correlation of that solid cut with an outline template
//! is about 0.49, under the 0.70 score bar, so the field is stored at
//! confidence 0. There is no size gate on a 31 by 33 box.

use image::imageops::{self, FilterType};

use super::layout::{RoleLine, role_icon};
use super::tests_synth::{self, Scene, draw, paint};
use super::*;

/// The saved crop's Tank icon, placed where QA measured it: [1212, 285,
/// 1243, 318], 31 by 33.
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

/// The same outer rectangle as [`paint_solid`], four pixels thick, hollow.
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

fn icon_box(img: &RgbImage) -> [u32; 4] {
    match role_icon(img) {
        RoleLine::Icon(g) => g.bbox,
        other => panic!("role line was {other:?}, not an icon"),
    }
}

/// The direct match of a solid 31 by 33 shield against its outline is Tank
/// but under the score bar, so the old reader stored confidence 0. Filling
/// enclosed holes clears the same bars. A solid block that is not this
/// shield stays unread, and Damage and Support are unchanged.
#[test]
fn a_solid_31x33_tank_shield_reads_against_its_outline_template() {
    let outline = paint_outline();
    let solid = paint_solid();
    let box_ = icon_box(&solid);
    assert_eq!(
        [box_[2] - box_[0], box_[3] - box_[1]],
        [SHIELD_W, SHIELD_H],
        "cut {box_:?}"
    );

    let reader = reader_with_tank(&outline);
    let RoleLine::Icon(g) = role_icon(&solid) else {
        panic!("no icon");
    };
    let raw = reader
        .templates()
        .best(Family::Role, &g.ink, None)
        .expect("a class");
    assert_eq!(raw.class, "Tank");
    assert!(
        raw.score < MIN_SCORE,
        "direct score {} is under the bar, not a zero from a size gate",
        raw.score
    );
    assert!(
        raw.margin >= MIN_MARGIN,
        "the lead is already clear: {}",
        raw.margin
    );

    let read = reader.read(&solid).expect("rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(read.role.confidence > OPEN_CONFIDENCE);

    let reader = reader_with_tank(&solid);
    let read = reader.read(&outline).expect("rank screen");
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

/// The same shield at 1080p, three quarters of 31 by 33. The template stays
/// the 1440p outline.
#[test]
fn a_solid_tank_shield_at_1080p_reads_against_its_outline_template() {
    let reader = reader_with_tank(&paint_outline());
    let small = imageops::resize(&paint_solid(), 1920, 1080, FilterType::Nearest);
    let read = reader.read(&small).expect("1080p rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(read.role.confidence > OPEN_CONFIDENCE);
}
