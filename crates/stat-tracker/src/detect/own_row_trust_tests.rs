//! Trust rules for seed-only and weak-highlight own-row reads.
use super::*;

fn lit(row: usize, lead: f64) -> Option<Highlight> {
    Some(Highlight { row, lead })
}

#[test]
fn seed_only_is_sure_on_the_last_confident_row() {
    let own = combine_with_hero(Some(2), None, None, true);
    assert_eq!(own.trust, Trust::Suspect);
    let (promoted, new_rule) = promote_own_row(own, None, None, 0.88, 0.40, Some(2));
    assert!(new_rule);
    assert_eq!(
        promoted,
        OwnRow {
            row: Some(2),
            trust: Trust::Sure,
            source: Source::SeedOnly
        }
    );
}

#[test]
fn seed_only_is_sure_when_the_match_is_strong_with_a_clear_margin() {
    let own = combine_with_hero(Some(4), None, None, true);
    let (promoted, new_rule) = promote_own_row(
        own,
        None,
        None,
        SEED_ONLY_SURE_BEST,
        SEED_ONLY_SURE_BEST - SEED_ONLY_SURE_MARGIN - 0.01,
        None,
    );
    assert!(new_rule);
    assert_eq!(promoted.trust, Trust::Sure);
    // Under the floor or the margin: still suspect.
    let (weak, flag) = promote_own_row(own, None, None, 0.91, 0.40, None);
    assert!(!flag);
    assert_eq!(weak.trust, Trust::Suspect);
    let (close, flag) = promote_own_row(own, None, None, 0.95, 0.80, None);
    assert!(!flag);
    assert_eq!(close.trust, Trust::Suspect);
    // A strong match on a different row from this game's last sure row
    // stays suspect.
    let (other, flag) = promote_own_row(own, None, None, 0.99, 0.20, Some(1));
    assert!(!flag);
    assert_eq!(other.trust, Trust::Suspect);
    assert_eq!(other.row, Some(4));
}

#[test]
fn a_weak_highlight_is_sure_when_the_career_hero_and_last_row_agree() {
    let weak = SEED_HIGHLIGHT_LEAD - 0.01;
    let own = combine_with_hero(None, lit(1, weak), Some(1), true);
    assert_eq!(own.source, Source::HighlightOnly);
    assert_eq!(own.trust, Trust::Suspect);
    let (promoted, new_rule) = promote_own_row(own, lit(1, weak), Some(1), -1.0, -1.0, Some(1));
    assert!(new_rule);
    assert_eq!(promoted.trust, Trust::Sure);
    // Without the last confident row it stays suspect.
    let (still, flag) = promote_own_row(own, lit(1, weak), Some(1), -1.0, -1.0, None);
    assert!(!flag);
    assert_eq!(still.trust, Trust::Suspect);
}

#[test]
fn disagreements_stay_suspect() {
    let strong = SEED_HIGHLIGHT_LEAD;
    let weak = strong - 0.01;
    let disagree = combine_with_hero(Some(2), lit(0, strong), None, true);
    let (got, flag) = promote_own_row(disagree, lit(0, strong), None, 0.99, 0.20, Some(2));
    assert!(!flag);
    assert_eq!(got.source, Source::Disagree);
    assert_eq!(got.trust, Trust::Suspect);

    let over = combine_with_hero(Some(2), lit(0, weak), None, true);
    let (got, flag) = promote_own_row(over, lit(0, weak), None, 0.99, 0.20, Some(2));
    assert!(!flag);
    assert_eq!(got.source, Source::SeedOverWeakHighlight);
    assert_eq!(got.trust, Trust::Suspect);

    let hero_off = combine_with_hero(Some(2), None, Some(0), true);
    let (got, flag) = promote_own_row(hero_off, None, Some(0), 0.99, 0.20, Some(2));
    assert!(!flag);
    assert_eq!(got.source, Source::SeedOnly);
    assert_eq!(got.trust, Trust::Suspect);
}

#[test]
fn continuity_only_sure_means_the_row_would_be_suspect_without_the_last_row() {
    let own = combine_with_hero(Some(2), None, None, true);
    assert!(sure_only_by_continuity(
        own,
        None,
        None,
        0.88,
        0.40,
        Some(2)
    ));
    // A strong match is sure with no last sure row, so continuity is not
    // the only reason, and a split must not lower it.
    assert!(!sure_only_by_continuity(
        own,
        None,
        None,
        SEED_ONLY_SURE_BEST,
        SEED_ONLY_SURE_BEST - SEED_ONLY_SURE_MARGIN - 0.01,
        Some(2)
    ));
    assert!(!sure_only_by_continuity(
        own,
        None,
        None,
        SEED_ONLY_SURE_BEST,
        SEED_ONLY_SURE_BEST - SEED_ONLY_SURE_MARGIN - 0.01,
        None
    ));
    let weak = SEED_HIGHLIGHT_LEAD - 0.01;
    let lit_row = combine_with_hero(None, lit(1, weak), Some(1), true);
    assert!(sure_only_by_continuity(
        lit_row,
        lit(1, weak),
        Some(1),
        -1.0,
        -1.0,
        Some(1)
    ));
    let both = combine_with_hero(Some(0), lit(0, 1.5), None, true);
    assert!(!sure_only_by_continuity(
        both,
        lit(0, 1.5),
        None,
        0.99,
        0.20,
        Some(0)
    ));
}

#[test]
fn last_confident_row_clears_on_a_new_session() {
    let mut last = LastConfidentRow::default();
    last.observe("g1", 3);
    assert_eq!(last.row_for("g1"), Some(3));
    last.open_session("g2");
    assert_eq!(last.row_for("g2"), None);
    last.observe("g2", 1);
    last.clear();
    assert_eq!(last.row(), None);
}

#[test]
fn a_new_rule_sure_row_does_not_cut_a_seed() {
    let store = seeded_for_trust();
    let img = named_board_for_trust();
    let read = read_own_row_for(
        None,
        &DynamicImage::ImageRgb8(img),
        5,
        None,
        None,
        store.trusted(),
        None,
    );
    // Strong seed-only match: sure through the new rule, nothing to learn.
    assert_eq!(read.own.trust, Trust::Sure);
    assert!(read.new_rule);
    assert!(read.candidate.is_none());
}

fn seeded_for_trust() -> SeedStore {
    let mut store = SeedStore::in_memory(None);
    for (i, session) in ["g1", "g1", "g2"].into_iter().enumerate() {
        let img = named_board_at(i);
        store.offer(
            NameBoard::measure(None, &DynamicImage::ImageRgb8(img), 5)
                .unwrap()
                .candidate(i)
                .unwrap(),
            &GameTag {
                session: session.into(),
                map: format!("map of {session}"),
                at: 0,
            },
        );
    }
    store
}

fn named_board_for_trust() -> image::RgbImage {
    named_board_at(2)
}

fn named_board_at(own: usize) -> image::RgbImage {
    // Reuse the parent tests' synthetic names through a tiny local draw:
    // the public measure path only needs a board NameBoard can read.
    super::tests::named_board(
        5,
        88,
        [
            crate::shadow::tests_fixtures::heroes::TEAL,
            crate::shadow::tests_fixtures::heroes::PURPLE,
        ],
        &{
            let mut names = super::tests::other_names(10);
            names[own] = super::tests::roster(5, own)[own].clone();
            names
        },
    )
}
