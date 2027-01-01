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

fn crop_named(name: &[usize], own: usize, team: usize, pitch: u32) -> Candidate {
    let mut names = other_names(2 * team);
    names[own] = name.to_vec();
    candidate(&named_board(team, pitch, [TEAL, PURPLE], &names), team, own)
}

fn learn(store: &mut SeedStore, name: &[usize], tag: &str) {
    learn_at(store, name, tag, 5, 88);
}

fn learn_at(store: &mut SeedStore, name: &[usize], tag: &str, team: usize, pitch: u32) {
    for (i, session) in ["a", "a", "b"].into_iter().enumerate() {
        store.offer(
            crop_named(name, i, team, pitch),
            &game(&format!("{tag}{session}")),
        );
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
    let oversized = MAX_SEED_FILE + 1;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(oversized)
        .unwrap();
    let opened = SeedStore::open(data, None);
    assert!(opened.trusted().is_empty());
    assert_eq!(std::fs::metadata(&file).unwrap().len(), oversized);
    // A later save must not replace the oversized file with an empty store.
    let mut again = SeedStore::open(data, None);
    fill(&mut again, 5, 88);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), oversized);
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

#[test]
fn many_seeds_across_two_scales_round_trip_under_the_file_limit() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let file = seed_dir(data).join(SEED_FILE);
    let mut store = SeedStore::open(data, None);
    let names: Vec<Vec<usize>> = (0..10).map(name_of).collect();
    for (i, name) in names.iter().enumerate() {
        learn_at(&mut store, name, &format!("a{i}"), 5, 88);
        learn_at(&mut store, name, &format!("b{i}"), 6, 75);
    }
    assert_eq!(store.name_count(88), 10);
    assert_eq!(store.name_count(75), 10);
    let written = store.trusted().to_vec();
    let bytes = std::fs::metadata(&file).unwrap().len();
    assert!(bytes > 0 && bytes <= MAX_SEED_FILE, "wrote {bytes} bytes");
    // Typical cost of one learned name: three samples at one scale.
    let per_name = bytes / 20;
    assert!(
        per_name > 1_000 && per_name < 80_000,
        "typical bytes per name {per_name} from file {bytes}"
    );
    let opened = SeedStore::open(data, None);
    assert_eq!(opened.trusted(), written.as_slice());
    assert_eq!(opened.name_count(88), 10);
    assert_eq!(opened.name_count(75), 10);
    const { assert!(SCALE_CEILING >= 2) };
    const { assert!(MAX_SEED_FILE > 1 << 20) };
    const { assert!(MAX_SEED_FILE <= 8 << 20) };
}

#[test]
fn a_full_byte_budget_refuses_a_new_name_and_keeps_learned_ones() {
    let mut store = SeedStore::in_memory(None);
    learn(&mut store, &name_of(0), "keep");
    let kept = store.trusted().to_vec();
    // Fill the budget with copies of a large but sane seed, without
    // dropping the learned name.
    let mut fat = kept[0].clone();
    fat.w = 400;
    fat.h = 80;
    fat.px = vec![7; 400 * 80];
    fat.row_h = 88;
    while store.trusted_bytes() + 80_000 < MAX_SEED_FILE {
        store.push_trusted_for_test(fat.clone());
        fat.px[0] = fat.px[0].wrapping_add(1);
        fat.row_h = fat.row_h.saturating_add(5);
    }
    let before = store.trusted().len();
    learn(&mut store, &name_of(1), "new");
    assert!(store.trusted().len() >= before);
    assert!(kept.iter().all(|seed| store.trusted().contains(seed)));
}

#[test]
fn an_older_one_mib_seed_file_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let file = seed_dir(data).join(SEED_FILE);
    let mut store = SeedStore::open(data, None);
    fill(&mut store, 5, 88);
    let mut bytes = std::fs::read(&file).unwrap();
    bytes.resize(1 << 20, b' ');
    std::fs::write(&file, &bytes).unwrap();
    let opened = SeedStore::open(data, None);
    assert_eq!(opened.trusted(), store.trusted());
}

/// The name comes from the website after the store was opened without one.
#[test]
fn a_name_that_comes_later_follows_the_rules_of_open() {
    let first = name_of(0);
    let learned_as = |configured: Option<&str>| {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SeedStore::open(dir.path(), configured);
        learn(&mut store, &first, "n");
        assert!(!store.trusted().is_empty());
        dir
    };

    // The name the seeds were learned under: nothing changes.
    let dir = learned_as(Some("First Name"));
    let mut store = SeedStore::open(dir.path(), None);
    let seeds = store.trusted().to_vec();
    store.name_known("first name");
    assert_eq!(store.trusted(), seeds);

    // Another name: cleared, on disk too. A crop still waiting stays.
    store.offer(crop_named(&name_of(1), 0, 5, 88), &game("g"));
    store.name_known("Second Name");
    assert!(store.trusted().is_empty());
    assert_eq!(store.pending_len(), 1);
    assert!(!seed_dir(dir.path()).join(SEED_FILE).exists());

    // Learned with no name known: kept, and bound to the name.
    let dir = learned_as(None);
    let mut store = SeedStore::open(dir.path(), None);
    store.name_known("First Name");
    assert!(!store.trusted().is_empty());
    let text = std::fs::read_to_string(seed_dir(dir.path()).join(SEED_FILE)).unwrap();
    assert!(text.contains(&name_hash(Some("First Name"))));
}
