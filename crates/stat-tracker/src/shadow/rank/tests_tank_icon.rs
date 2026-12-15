//! The Tank shield on the rank screen ends in a point below the role name.
//! The role line is the rows with enough white pixels across the whole
//! band, so it stops where the name ends, above the tip, and a cut limited
//! to the line lost the tip. Without the tip the shield scores about 0.74
//! against the Tank template but leads Support by only about 0.05, under
//! the 0.08 margin bar, so the role was stored at confidence 0.
//!
//! The shapes here are drawn from those measurements (a solid shield about
//! 31 by 38 at 1440p, the name about 28 rows tall), not taken from crops.

use image::imageops::{self, FilterType};

use super::layout::{RoleLine, role_icon};
use super::tests_synth::{self, Scene, draw, paint};
use super::*;

/// Left edge and top of the shield, where the saved crops have it.
const SHIELD_X: u32 = 1212;
const SHIELD_Y: u32 = 285;
const SHIELD_W: u32 = 31;
/// Rows from the top to the point.
const SHIELD_H: u32 = 38;
/// Rows of straight sides under the rounded top, before the taper.
const STRAIGHT: u32 = 22;

/// Half width of the shield `dy` rows below its top.
fn half_width(dy: u32) -> f32 {
    let half = SHIELD_W as f32 / 2.0;
    if dy < 6 {
        // rounded top
        let t = (6 - dy) as f32 / 6.0;
        half * (1.0 - 0.55 * t * t)
    } else if dy < STRAIGHT {
        half
    } else {
        // taper to the point
        let left = (SHIELD_H - dy) as f32 / (SHIELD_H - STRAIGHT) as f32;
        (half * left).max(0.5)
    }
}

fn paint_shield(img: &mut RgbImage) {
    let cx = SHIELD_X as f32 + SHIELD_W as f32 / 2.0;
    for dy in 0..SHIELD_H {
        let hw = half_width(dy);
        let x0 = (cx - hw).round() as u32;
        let x1 = (cx + hw).round() as u32;
        tests_synth::fill(
            img,
            x0,
            SHIELD_Y + dy,
            x1.max(x0 + 1),
            SHIELD_Y + dy + 1,
            tests_synth::WHITE,
        );
    }
}

/// A rank screen with the shield and the role name beside it. `name_scale`
/// 4 is the usual name height, which ends above the tip; 6 makes the name
/// tall enough that the line reaches the tip.
fn shield_screen(name_scale: u32) -> RgbImage {
    let mut img = paint(&Scene::default());
    paint_shield(&mut img);
    draw(
        &mut img,
        "TEL",
        SHIELD_X + SHIELD_W + 12,
        SHIELD_Y + 2,
        name_scale,
        tests_synth::WHITE,
    );
    img
}

/// A reader whose Tank template is the whole shield, tip included, learned
/// from a screen whose tall name keeps the line open down to the tip.
fn reader_with_full_shield() -> Reader {
    let mut learner = Learner::new();
    for scene in tests_synth::training() {
        if scene.role == Some(Role::Tank) {
            continue;
        }
        learner.add_frame(&paint(&scene), &tests_synth::labels(&scene));
    }
    let mut labels = tests_synth::labels(&Scene::default());
    labels.role = Some(Role::Tank);
    let tall = shield_screen(6);
    let RoleLine::Icon(g) = role_icon(&tall) else {
        panic!("no icon on the training screen");
    };
    assert_eq!(
        g.bbox[3] - g.bbox[1],
        SHIELD_H,
        "the training cut holds the whole shield: {:?}",
        g.bbox
    );
    learner.add_frame(&tall, &labels);
    Reader::new(learner.build())
}

fn icon_box(img: &RgbImage) -> [u32; 4] {
    match role_icon(img) {
        RoleLine::Icon(g) => g.bbox,
        other => panic!("role line was {other:?}, not an icon"),
    }
}

/// The cut keeps the tip below the role line, and the shield reads Tank at
/// the unchanged bars. Damage, Support and an unknown block are unchanged.
#[test]
fn a_tank_shield_keeps_the_tip_below_the_role_line() {
    let img = shield_screen(4);
    let box_ = icon_box(&img);
    assert_eq!(
        [box_[2] - box_[0], box_[3] - box_[1]],
        [SHIELD_W, SHIELD_H],
        "cut {box_:?}"
    );
    assert_eq!(box_[3], SHIELD_Y + SHIELD_H, "cut {box_:?}");

    let reader = reader_with_full_shield();
    let RoleLine::Icon(g) = role_icon(&img) else {
        panic!("no icon");
    };
    let m = reader
        .templates()
        .best(Family::Role, &g.ink, None)
        .expect("a class");
    assert_eq!(m.class, "Tank");
    assert!(
        m.score >= MIN_SCORE && m.margin >= MIN_MARGIN,
        "score {} margin {}",
        m.score,
        m.margin
    );
    let read = reader.read(&img).expect("rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(read.role.confidence > OPEN_CONFIDENCE);

    for role in [Role::Damage, Role::Support] {
        let scene = Scene {
            role: Some(role),
            ..Scene::default()
        };
        let read = reader.read(&paint(&scene)).expect("rank screen");
        assert_eq!(read.role.value, Some(role), "{role:?} {read:?}");
    }
}

/// The same screen at 1080p.
#[test]
fn a_tank_shield_keeps_the_tip_below_the_role_line_at_1080p() {
    let reader = reader_with_full_shield();
    let small = imageops::resize(&shield_screen(4), 1920, 1080, FilterType::CatmullRom);
    let read = reader.read(&small).expect("1080p rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(read.role.confidence > OPEN_CONFIDENCE);
}

/// Ink below the icon that is not joined to it stays out of the cut.
#[test]
fn ink_below_the_role_line_away_from_the_icon_is_not_taken() {
    let plain = shield_screen(4);
    let mut img = plain.clone();
    // a separate mark under the role name, right of the shield
    tests_synth::fill(
        &mut img,
        SHIELD_X + SHIELD_W + 14,
        SHIELD_Y + SHIELD_H - 4,
        SHIELD_X + SHIELD_W + 40,
        SHIELD_Y + SHIELD_H,
        tests_synth::WHITE,
    );
    assert_eq!(icon_box(&img), icon_box(&plain));
}
