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
    let sure = detect::own_row::OwnRow {
        row: Some(2),
        trust: detect::own_row::Trust::Sure,
        source: detect::own_row::Source::SeedOnly,
    };
    assert_eq!(
        apply_split_reread(Some(2), Some(sure), None),
        (Some(2), Some(sure))
    );
}

#[test]
fn a_split_reread_recomputes_trust_on_the_stats_row() {
    let sure = detect::own_row::OwnRow {
        row: Some(2),
        trust: detect::own_row::Trust::Sure,
        source: detect::own_row::Source::SeedOnly,
    };
    let suspect = detect::own_row::OwnRow {
        row: Some(2),
        trust: detect::own_row::Trust::Suspect,
        source: detect::own_row::Source::SeedOnly,
    };
    // Same row: the re-read trust is the bit the plan and the gates use.
    assert_eq!(
        apply_split_reread(Some(2), Some(sure), Some(suspect)),
        (Some(2), Some(suspect))
    );
    let strong = detect::own_row::OwnRow {
        row: Some(2),
        trust: detect::own_row::Trust::Sure,
        source: detect::own_row::Source::SeedOnly,
    };
    assert_eq!(
        apply_split_reread(Some(2), Some(suspect), Some(strong)),
        (Some(2), Some(strong))
    );
    // Another row: the stats stay on the row already read, and a sure
    // row the re-read does not confirm is marked suspect.
    let other = detect::own_row::OwnRow {
        row: Some(4),
        trust: detect::own_row::Trust::Sure,
        source: detect::own_row::Source::SeedOnly,
    };
    let (row, kept) = apply_split_reread(Some(2), Some(sure), Some(other));
    assert_eq!(row, Some(2));
    let kept = kept.expect("stats row kept");
    assert_eq!(kept.row, Some(2));
    assert!(kept.suspect());
}
