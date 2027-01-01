//! The Settings line that says an answer to the capture size notice keeps
//! hero icons off while the website consent is on.

use stat_tracker::packs::layout::vision_sizes::{Answer, record_answer};

use super::*;

const UW: ScreenSize = ScreenSize::new(3440, 1440);

/// Open Settings with a consent answer and return the line it shows.
fn line_after_read(app: &mut TrackerApp, hero_icon: bool) -> Option<String> {
    let key = ("https://crew.example".to_string(), "tok".to_string());
    app.page_state.opened.training.asking = Some(key.clone());
    let value = Ok(TrainingCropConsent {
        hero_icon,
        ..TrainingCropConsent::default()
    });
    let _ = app.update(page(TrainingMsg::ConsentRead { key, value }));
    app.page_state.opened.training.size_no.clone()
}

#[test]
fn a_no_is_named_beside_hero_icons_on() {
    let (_dir, mut app) = crate::fixtures::test_app();
    assert_eq!(line_after_read(&mut app, true), None, "no answer");

    record_answer(&app.data_dir, UW, Answer::Dismissed).unwrap();
    let line = line_after_read(&mut app, true).expect("the no is named");
    assert!(line.contains("3440x1440"), "{line}");
    assert!(line.contains("No thanks"), "{line}");
    assert_eq!(
        line_after_read(&mut app, false),
        None,
        "off on the website anyway"
    );

    // A pack for the size came with an update: the no no longer counts.
    let record = app.data_dir.join("templates").join("pack-versions.json");
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(&record, r#"{"heroes-v3-3440x1440.tar": "x"}"#).unwrap();
    assert_eq!(line_after_read(&mut app, true), None);

    // "Don't ask again" holds for every size no pack covers.
    record_answer(&app.data_dir, UW, Answer::Never).unwrap();
    let line = line_after_read(&mut app, true).expect("the no is named");
    assert!(line.contains("Don't ask again"), "{line}");
    assert!(!line.contains('\u{2014}') && !line.contains('\u{2013}'));
}
