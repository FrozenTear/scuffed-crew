//! The Tank mark on a role queue rank screen is a hollow shield. When the
//! rows that are read cut through the hollow (the top and bottom of the
//! shield are outside that band), the mark is two bars with an empty column
//! between them. That hole can be wider than the gap before the role name.
//! The cut must still keep the whole mark: a left bar alone does not match
//! the Tank template, so the role is dropped and the site shows "Role unknown".

use super::layout::{RoleLine, role_icon};
use super::tests_synth::{self, Scene, draw, paint};
use super::*;

/// Two vertical bars, the hollow of a shield whose caps are not in the band,
/// then the stand-in role name `name_gap` columns after the right bar.
fn paint_shield(name_gap: u32) -> RgbImage {
    let mut img = paint(&Scene::default());
    let y0 = 284;
    let y1 = 322;
    let left0 = 1190;
    let left1 = 1198;
    let right0 = 1224;
    let right1 = 1232;
    tests_synth::fill(&mut img, left0, y0, left1, y1, tests_synth::WHITE);
    tests_synth::fill(&mut img, right0, y0, right1, y1, tests_synth::WHITE);
    draw(
        &mut img,
        "TEL",
        right1 + name_gap,
        290,
        4,
        tests_synth::WHITE,
    );
    img
}

fn icon_width(img: &RgbImage) -> u32 {
    match role_icon(img) {
        RoleLine::Icon(g) => g.bbox[2] - g.bbox[0],
        other => panic!("role line was {other:?}, not an icon"),
    }
}

/// Pack whose Tank template is the whole shield (the name gap is wider than
/// the hole, so the cut keeps both bars). Damage and Support stay the
/// stand-in marks, so the pack still has all three role icons.
fn shield_reader() -> Reader {
    let mut learner = Learner::new();
    for scene in tests_synth::training() {
        if scene.role == Some(Role::Tank) {
            continue;
        }
        learner.add_frame(&paint(&scene), &tests_synth::labels(&scene));
    }
    let mut labels = tests_synth::labels(&Scene::default());
    labels.role = Some(Role::Tank);
    learner.add_frame(&paint_shield(40), &labels);
    Reader::new(learner.build())
}

/// The hole between the bars is 26 columns. A name 8 columns away makes that
/// hole the widest gap, and the cut used to keep only the left bar.
#[test]
fn a_hollow_tank_shield_reads_when_its_hole_is_wider_than_the_name_gap() {
    let whole = paint_shield(40);
    let learned = icon_width(&whole);
    assert_eq!(learned, 42, "the template frame must keep both bars");

    let close = paint_shield(8);
    let cut = icon_width(&close);
    assert_eq!(
        cut, learned,
        "cut width {cut}, both bars are {learned}: the hole is inside the shield"
    );

    let read = shield_reader().read(&close).expect("rank screen");
    assert_eq!(read.role.value, Some(Role::Tank), "{read:?}");
    assert!(
        read.role.confidence > OPEN_CONFIDENCE,
        "confidence {}",
        read.role.confidence
    );
}

/// Damage and Support marks have no empty column through them, so a close
/// name still leaves the whole mark left of the name gap.
#[test]
fn damage_and_support_icons_still_read_when_the_name_sits_close() {
    let reader = shield_reader();
    for role in [Role::Damage, Role::Support] {
        let mut img = paint(&Scene::default());
        let right = draw(
            &mut img,
            &tests_synth::role_icon(role).to_string(),
            1190,
            290,
            4,
            tests_synth::WHITE,
        );
        draw(&mut img, "TEL", right + 6, 290, 4, tests_synth::WHITE);
        let read = reader.read(&img).expect("rank screen");
        assert_eq!(read.role.value, Some(role), "{role:?} {read:?}");
    }
}
