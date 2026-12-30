//! Daemon last-confident-row tracking for own-row reads.

use crate::*;

#[test]
fn last_confident_row_is_kept_for_the_open_game_and_cleared_on_a_split() {
    let store = std::sync::Arc::new(std::sync::Mutex::new(
        detect::own_row::SeedStore::in_memory(None),
    ));
    store
        .lock()
        .unwrap()
        .note_confident_row(&detect::own_row::game_key("s1"), 2);
    assert_eq!(
        last_sure_row_for_capture(Some(&store), "s1", false),
        Some(2)
    );
    remember_confident_own_row(
        Some(&store),
        Some(detect::own_row::OwnRow {
            row: Some(2),
            trust: detect::own_row::Trust::Sure,
            source: detect::own_row::Source::Both,
        }),
        "s1",
        true,
    );
    assert_eq!(last_sure_row_for_capture(Some(&store), "s1", false), None);
    store
        .lock()
        .unwrap()
        .note_confident_row(&detect::own_row::game_key("s1"), 4);
    assert_eq!(last_sure_row_for_capture(Some(&store), "s1", true), None);
}

#[test]
fn storage_lowers_a_sure_row_and_does_not_raise_a_suspect_one() {
    let sure = detect::own_row::OwnRow {
        row: Some(2),
        trust: detect::own_row::Trust::Sure,
        source: detect::own_row::Source::SeedOnly,
    };
    let lowered = own_row_for_storage(Some(sure), true).expect("row");
    assert!(lowered.suspect());
    assert_eq!(
        stat_digit_row(Some(2), Some(lowered)),
        None,
        "training crops follow the lowered verdict"
    );
    let suspect = detect::own_row::OwnRow {
        row: Some(2),
        trust: detect::own_row::Trust::Suspect,
        source: detect::own_row::Source::SeedOnly,
    };
    assert_eq!(own_row_for_storage(Some(suspect), false), Some(suspect));
    assert_eq!(own_row_for_storage(Some(sure), false), Some(sure));
}
