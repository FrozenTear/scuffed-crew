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
fn a_split_reread_does_not_use_the_previous_games_last_sure_row() {
    // A blank frame cannot be measured, so the injected row is kept.
    let blank = image::DynamicImage::new_rgb8(64, 64);
    assert!(reread_own_row_after_split(&blank, 5, &[]).is_none());
}
