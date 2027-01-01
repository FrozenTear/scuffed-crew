//! The member's answer to the capture size notice decides if a hero icon is
//! cut, with the website consent on all the time.

use super::*;
use stat_tracker::packs::layout::vision_sizes::{Answer, ScreenSize, asks_path, record_answer};

/// The size of [`tab_frame`].
const SIZE: ScreenSize = ScreenSize::new(1920, 1080);

/// A data dir whose pack record is `record`, if there is one, with hero icon
/// and stat digit consent on.
fn consented(record: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    set_consent(dir.path(), true, true);
    if let Some(record) = record {
        let path = dir.path().join("templates").join("pack-versions.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, record).unwrap();
    }
    dir
}

/// Offer one Tab and return how many hero icons it queued. The stat digits
/// are queued whatever the answer is.
async fn hero_icons_kept(dir: &Path, session: &str) -> usize {
    let read = panel((1600, 200, 1800, 400), "ana", 0.97);
    let src = source(Some(&read), Some("ana"));
    assert!(run(dir, session, &tab_frame(), src).await);
    assert_eq!(sync::queued_crops(dir, UploadKind::StatDigits).len(), 6);
    sync::queued_crops(dir, UploadKind::HeroIcon).len()
}

/// Packs for 2560x1440 only, so 1920x1080 is asked about.
const OTHER_SIZE: Option<&str> = Some(r#"{"heroes-v2.tar": "x"}"#);
const THIS_SIZE: Option<&str> = Some(r#"{"heroes-v2-1080.tar": "x"}"#);

#[tokio::test]
async fn a_no_for_the_size_cuts_no_hero_icon() {
    for (record, answer, name) in [
        (OTHER_SIZE, Answer::Dismissed, "declined-size"),
        (OTHER_SIZE, Answer::Never, "declined-never"),
        // A no counts before the pack record is written too.
        (None, Answer::Dismissed, "declined-no-record"),
    ] {
        let dir = consented(record);
        record_answer(dir.path(), SIZE, answer).unwrap();
        assert_eq!(hero_icons_kept(dir.path(), name).await, 0, "{name}");
    }
}

#[tokio::test]
async fn a_file_that_does_not_read_cuts_no_hero_icon() {
    let dir = consented(Some("{"));
    assert_eq!(hero_icons_kept(dir.path(), "declined-bad-record").await, 0);

    let dir = consented(OTHER_SIZE);
    std::fs::write(asks_path(dir.path()), b"{").unwrap();
    assert_eq!(hero_icons_kept(dir.path(), "declined-bad-answers").await, 0);
}

#[tokio::test]
async fn without_a_no_for_the_size_the_hero_icon_is_cut() {
    // Not answered yet, or a no for another size.
    let dir = consented(OTHER_SIZE);
    record_answer(dir.path(), ScreenSize::new(3440, 1440), Answer::Dismissed).unwrap();
    assert_eq!(hero_icons_kept(dir.path(), "declined-other-size").await, 1);

    // A size the packs declare is never asked about.
    let dir = consented(THIS_SIZE);
    record_answer(dir.path(), SIZE, Answer::Never).unwrap();
    assert_eq!(hero_icons_kept(dir.path(), "declined-declared").await, 1);
}
