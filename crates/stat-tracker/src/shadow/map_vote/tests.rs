//! Mask, seed pack, self-match and low-margin fallback. No captures.

use image::{Rgb, RgbImage};

use super::mask::{ACTIVE, DIM, active_mask, feature_from_gray, l2_normalize};
use super::templates::{Pack, SEED_VARIANTS, STANDARD_MAPS, TemplateSet, slug_query};
use super::{FLOOR, MARGIN, score_feature, sure_map_queries};

#[test]
fn mask_has_674_active_pixels_and_1348_feature_dims() {
    let mask = active_mask();
    let active = mask.iter().filter(|&&on| on).count();
    assert_eq!(active, ACTIVE);
    assert_eq!(ACTIVE * 2, DIM);
    assert_eq!(DIM, 1348);
    let gray = vec![0.5f32; super::WIDTH * super::HEIGHT];
    let feat = feature_from_gray(&gray, &mask);
    // A flat crop has a zero Sobel field, so the feature is refused.
    assert!(feat.is_none());
}

#[test]
fn seed_pack_loads_and_covers_the_standard_maps() {
    let set = TemplateSet::embedded().expect("seed pack");
    assert_eq!(set.templates.len(), SEED_VARIANTS);
    assert_eq!(set.slugs().len(), STANDARD_MAPS);
    let tags: Vec<&str> = set
        .templates
        .iter()
        .filter_map(|t| t.tag.as_deref())
        .collect();
    for want in [
        "blizzard-world-night",
        "hollywood-night",
        "kings-row-winter",
    ] {
        assert!(tags.contains(&want), "missing seasonal tag {want}");
    }
    for t in &set.templates {
        let mut v: Vec<f32> = t.i8.iter().map(|&q| f32::from(q)).collect();
        let norm = l2_normalize(&mut v).expect("finite non-zero norm");
        assert!(
            norm.is_finite() && norm > 0.0,
            "{}#{}",
            t.slug,
            t.variant_idx
        );
        assert!(
            crate::parse::canonical_map(&slug_query(&t.slug)).is_some(),
            "slug {} does not canonicalize",
            t.slug
        );
    }
}

#[test]
fn template_self_match_is_sure_and_separated() {
    let pack = Pack::from_set(TemplateSet::embedded().expect("seed")).expect("normalize");
    let mut seen = std::collections::BTreeSet::new();
    for (i, (slug, row)) in pack.rows.iter().enumerate() {
        if !seen.insert(slug.clone()) {
            continue;
        }
        let read = score_feature(row, &pack).expect("score");
        assert_eq!(&read.slug, slug, "self-match row {i}");
        assert!(
            read.score >= FLOOR && read.margin >= MARGIN,
            "self-match {slug} score {} margin {}",
            read.score,
            read.margin
        );
        assert!(read.score > 0.99, "self-match {slug} score {}", read.score);
    }
    // Two different maps are not near copies of each other.
    let a = &pack.rows.iter().find(|(s, _)| s == "ilios").unwrap().1;
    let b = &pack.rows.iter().find(|(s, _)| s == "nepal").unwrap().1;
    let cross: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    assert!(cross < FLOOR, "ilios vs nepal cosine {cross}");
}

#[test]
fn low_margin_blank_cards_fall_back_to_the_text_matcher() {
    let rgb = RgbImage::from_pixel(1280, 720, Rgb([16, 25, 58]));
    let sure = sure_map_queries(&rgb);
    assert!(
        sure.is_empty(),
        "a flat navy frame must not name a map: {sure:?}"
    );
    // The existing text matcher still names maps from vote OCR text.
    let text = "VOTE FOR A MAP  ILIOS   NEPAL   OASIS";
    let fallback = crate::detect::match_start::vote_maps_from_text(text);
    assert!(fallback.iter().any(|n| n.contains("ILIOS")), "{fallback:?}");
    assert!(fallback.iter().any(|n| n.contains("NEPAL")), "{fallback:?}");
    assert!(fallback.iter().any(|n| n.contains("OASIS")), "{fallback:?}");
}

#[test]
fn on_disk_templates_json_overrides_the_embedded_seed() {
    let dir = tempfile::tempdir().expect("temp");
    let pack_dir = dir.path().join(super::TEMPLATE_DIR);
    std::fs::create_dir_all(&pack_dir).unwrap();
    let set = TemplateSet::embedded().unwrap();
    std::fs::write(
        pack_dir.join(super::PACK_FILE),
        serde_json::to_string(&set).unwrap(),
    )
    .unwrap();
    let loaded = TemplateSet::load(dir.path()).expect("on-disk pack");
    assert_eq!(loaded.templates.len(), set.templates.len());
    assert_eq!(
        loaded.templates[0].i8.len(),
        DIM,
        "the on-disk pack keeps the templates.json layout"
    );
}

#[test]
fn a_truncated_on_disk_pack_falls_back_to_the_embedded_seed() {
    let dir = tempfile::tempdir().expect("temp");
    let pack_dir = dir.path().join(super::TEMPLATE_DIR);
    std::fs::create_dir_all(&pack_dir).unwrap();
    let mut set = TemplateSet::embedded().unwrap();
    set.templates.truncate(1);
    std::fs::write(
        pack_dir.join(super::PACK_FILE),
        serde_json::to_string(&set).unwrap(),
    )
    .unwrap();
    assert!(TemplateSet::load(dir.path()).is_err());
    let pack = Pack::load_or_embedded(dir.path());
    assert_eq!(pack.set.slugs().len(), STANDARD_MAPS);
}
