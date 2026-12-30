//! Retention of several learned own-name seeds. Synthetic boards only.
use super::tests::*;
use super::*;
use crate::shadow::tests_fixtures::heroes::{PURPLE, TEAL};

fn name_of(i: usize) -> Vec<usize> {
    // Ten clearly different made-up names, each short enough to cut.
    vec![
        i % 10,
        (i + 2) % 10,
        (i + 5) % 10,
        (i + 7) % 10,
        (i * 3 + 1) % 10,
        (9 - (i % 10)),
    ]
}

fn crop_named(name: &[usize], own: usize) -> Candidate {
    let mut names = other_names(10);
    names[own] = name.to_vec();
    candidate(&named_board(5, 88, [TEAL, PURPLE], &names), 5, own)
}

fn learn(store: &mut SeedStore, name: &[usize], tag: &str) {
    for (i, session) in ["a", "a", "b"].into_iter().enumerate() {
        store.offer(crop_named(name, i), &game(&format!("{tag}{session}")));
    }
}

#[test]
fn ten_names_are_kept_and_the_first_still_matches_after_a_switch_back() {
    let mut store = SeedStore::in_memory(None);
    let names: Vec<Vec<usize>> = (0..10).map(name_of).collect();
    for (i, name) in names.iter().enumerate() {
        learn(&mut store, name, &format!("n{i}"));
    }
    assert_eq!(store.name_count(88), 10);
    assert!(store.trusted().len() <= 10 * SEEDS_PER_NAME);
    const { assert!(NAME_CEILING >= 10) };
    // Switch back to the first name: its seeds still find the row.
    let mut roster = other_names(10);
    roster[3] = names[0].clone();
    let img = named_board(5, 88, [TEAL, PURPLE], &roster);
    let started = std::time::Instant::now();
    let scores = measure(&img, 5).scores(store.trusted());
    let elapsed = started.elapsed();
    assert_eq!(seed_row(&scores), Some(3), "{scores:?}");
    assert!(
        elapsed.as_millis() < 5_000,
        "matching 10 names took {elapsed:?}"
    );
}

#[test]
fn a_disagree_drops_only_the_name_that_disagreed() {
    let mut store = SeedStore::in_memory(None);
    learn(&mut store, &name_of(0), "a");
    learn(&mut store, &name_of(1), "b");
    assert_eq!(store.name_count(88), 2);
    let before = store.trusted().len();
    for _ in 0..DISAGREE_DROPS {
        store.note(
            Verdict::DisagreeName {
                row_h: 88,
                group: 0,
            },
            "s",
        );
    }
    assert_eq!(store.name_count(88), 1);
    assert!(store.trusted().len() < before);
    // The other name still matches its own board.
    let mut roster = other_names(10);
    roster[2] = name_of(1);
    let img = named_board(5, 88, [TEAL, PURPLE], &roster);
    assert_eq!(seed_row(&measure(&img, 5).scores(store.trusted())), Some(2));
}

#[test]
fn an_oversized_seed_file_is_not_wiped_or_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let file = seed_dir(data).join(SEED_FILE);
    let mut store = SeedStore::open(data, None);
    fill(&mut store, 5, 88);
    let good = std::fs::read(&file).unwrap();
    let mut big = good.clone();
    big.resize(MAX_SEED_FILE as usize + 1, b' ');
    std::fs::write(&file, &big).unwrap();
    let opened = SeedStore::open(data, None);
    assert!(opened.trusted().is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), big);
    // A later save must not replace the oversized file with an empty store.
    let mut again = SeedStore::open(data, None);
    fill(&mut again, 5, 88);
    assert_eq!(std::fs::read(&file).unwrap(), big);
}

#[test]
fn existing_seeds_survive_open_without_a_flat_fifo_trim() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let mut store = SeedStore::open(data, None);
    fill(&mut store, 5, 88);
    learn(&mut store, &name_of(4), "z");
    let kept = store.trusted().to_vec();
    let opened = SeedStore::open(data, None);
    assert_eq!(opened.trusted(), kept.as_slice());
    assert_eq!(opened.name_count(88), 2);
}
