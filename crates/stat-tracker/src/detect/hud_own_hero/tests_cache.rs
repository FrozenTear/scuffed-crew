//! Compact cache, the 40-variant cap, version 1 migration, and corrupt
//! input. Synthetic portraits only. A local real cache can be replayed
//! with `SCUFFED_HUD_CACHE_DATA_DIR` (see [`load_a_local_cache_from_env`]).

use super::tests::{file_cache, hero_1440, hk, queries};
use super::*;

/// Learn 40 distinct synthetic looks of one hero.
fn fill_forty(hero: &str) -> HudPortraitCache {
    let mut cache = HudPortraitCache::default();
    for k in 0..MAX_VARIANTS_PER_HERO {
        let got = cache.learn(&hero_1440(k), hero);
        assert!(
            matches!(
                got,
                LearnResult::AddedFirstVariant | LearnResult::AddedNewVariant { .. }
            ),
            "variant {k}: {got:?}"
        );
    }
    cache
}

#[test]
fn forty_variants_learn_save_and_load() {
    let mut cache = fill_forty("D.Mon");
    assert_eq!(cache.variant_count("D.Mon"), 40);
    assert_eq!(
        cache.learn(&hero_1440(40), "D.Mon"),
        LearnResult::VariantCapReached
    );
    let dir = tempfile::tempdir().unwrap();
    cache.save_to_data_dir(dir.path()).unwrap();
    let mut back = HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert_eq!(back.variant_count("D.Mon"), 40);
    assert_eq!(
        back.learn(&hero_1440(40), "D.Mon"),
        LearnResult::VariantCapReached
    );
    for k in 0..MAX_VARIANTS_PER_HERO {
        assert_eq!(
            back.match_frame(&hero_1440(k)).hero(),
            Some(hk_dmon()),
            "{k}"
        );
    }
    let bytes = std::fs::metadata(cache_path(dir.path())).unwrap().len();
    assert!(bytes < 40 * 16_000, "{bytes}");
    assert!(!legacy_cache_path(dir.path()).exists());
}

fn hk_dmon() -> &'static str {
    hero_label("D.Mon").unwrap()
}

#[test]
fn compact_round_trip_keeps_every_variant() {
    let cache = file_cache();
    let dir = tempfile::tempdir().unwrap();
    cache.save_to_data_dir(dir.path()).unwrap();
    let back = HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert_eq!(back.heroes(), cache.heroes());
    assert_eq!(back.template_count(), cache.template_count());
    for (i, q) in queries().iter().enumerate() {
        assert_eq!(back.match_frame(q), cache.match_frame(q), "query {i}");
        assert_eq!(back.scores(q), cache.scores(q), "query {i}");
    }
    let raw = std::fs::read(cache_path(dir.path())).unwrap();
    assert_eq!(&raw[..8], b"SCHUDC01");
}

#[test]
fn version_1_json_loads_every_variant_and_is_kept() {
    let cache = file_cache();
    let dir = tempfile::tempdir().unwrap();
    let json_path = legacy_cache_path(dir.path());
    std::fs::create_dir_all(json_path.parent().unwrap()).unwrap();
    let json = cache.to_v1_json();
    std::fs::write(&json_path, &json).unwrap();
    let loaded = HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert_eq!(loaded.heroes(), cache.heroes());
    assert_eq!(loaded.template_count(), cache.template_count());
    assert_eq!(loaded.variant_count(hk(0)), 2);
    loaded.save_to_data_dir(dir.path()).unwrap();
    assert_eq!(std::fs::read(&json_path).unwrap(), json);
    assert!(cache_path(dir.path()).is_file());
    let back = HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert_eq!(back.template_count(), cache.template_count());
    assert_eq!(back.variant_count(hk(0)), 2);
}

#[test]
fn a_corrupt_compact_file_is_refused_even_when_json_is_good() {
    let cache = file_cache();
    let dir = tempfile::tempdir().unwrap();
    cache.save_to_data_dir(dir.path()).unwrap();
    let json_path = legacy_cache_path(dir.path());
    std::fs::write(&json_path, cache.to_v1_json()).unwrap();
    std::fs::write(cache_path(dir.path()), b"not a compact cache").unwrap();
    let err = HudPortraitCache::load_from_data_dir(dir.path()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(json_path.is_file());
}

#[test]
fn load_refuses_a_bad_compact_file() {
    let dir = tempfile::tempdir().unwrap();
    file_cache().save_to_data_dir(dir.path()).unwrap();
    let path = cache_path(dir.path());
    let good = std::fs::read(&path).unwrap();

    let refuse = |bytes: &[u8], name: &str| {
        std::fs::write(&path, bytes).unwrap();
        let err = HudPortraitCache::load_from_data_dir(dir.path()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData, "{name}");
    };

    refuse(b"", "empty");
    refuse(b"not a cache file", "garbage");
    refuse(&good[..good.len() / 2], "truncated");

    let mut bad_magic = good.clone();
    bad_magic[0] ^= 0xff;
    refuse(&bad_magic, "magic");

    let mut bad_sum = good.clone();
    let last = bad_sum.len() - 1;
    bad_sum[last] ^= 0xff;
    refuse(&bad_sum, "checksum");

    let mut bad_version = good.clone();
    bad_version[8] = 9;
    refuse(&bad_version, "version");

    let f = std::fs::File::create(&path).unwrap();
    f.set_len(MAX_CACHE_FILE + 1).unwrap();
    drop(f);
    assert_eq!(
        HudPortraitCache::load_from_data_dir(dir.path())
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidData,
        "oversize"
    );
}

/// Replay a real cache locally. Point `SCUFFED_HUD_CACHE_DATA_DIR` at a
/// data folder that already holds `private/hud-own-hero/cache.json` or
/// `cache.bin`. Unset, the test prints one skip line and passes. The
/// cache is never committed.
#[test]
fn load_a_local_cache_from_env() {
    let Some(dir) = std::env::var_os("SCUFFED_HUD_CACHE_DATA_DIR") else {
        eprintln!("skip load_a_local_cache_from_env: SCUFFED_HUD_CACHE_DATA_DIR unset");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let cache = HudPortraitCache::load_from_data_dir(&dir).expect("local cache");
    eprintln!(
        "local HUD cache: {} heroes, {} variants",
        cache.hero_count(),
        cache.template_count()
    );
    for hero in cache.heroes() {
        eprintln!("  {hero}: {}", cache.variant_count(&hero));
        assert!(cache.variant_count(&hero) <= MAX_VARIANTS_PER_HERO);
    }
}

#[test]
fn forgetting_a_look_keeps_the_others_and_drops_an_empty_hero() {
    let mut cache = HudPortraitCache::default();
    for (k, hero) in [(0, "D.Mon"), (1, "D.Mon"), (2, "Ana")] {
        cache.learn(&hero_1440(k), hero);
    }
    let looks = [0, 1, 2].map(|k| cache.portrait(&hero_1440(k)));
    assert_eq!(cache.forget_look(&looks[0], "Ana"), 0);
    assert_eq!(cache.forget_look(&looks[0], "D.Mon"), 1);
    assert_eq!(cache.match_frame(&hero_1440(0)).hero(), None);
    assert_eq!(cache.match_frame(&hero_1440(1)).hero(), Some(hk_dmon()));
    assert_eq!(cache.forget_look(&looks[2], "Ana"), 1);
    assert_eq!(cache.heroes().len(), 1);
}

/// The edge library finds its features by the template's address, so a
/// dropped template's address must not be free for the next one.
#[test]
fn the_edge_library_holds_a_template_the_cache_dropped() {
    let mut cache = HudPortraitCache::default();
    let look = cache.portrait(&hero_1440(0));
    cache.learn_read(&look, "Ana");
    let template = {
        let (_, _, masked) = cache.each_template().next().unwrap();
        std::sync::Arc::downgrade(masked)
    };
    let mut library = EdgeLibrary::default();
    library.score_cache(&cache, &look.masked, None);
    assert_eq!(cache.forget_look(&look, "Ana"), 1);
    assert!(template.upgrade().is_some());
}
