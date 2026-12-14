//! Hudson (Season 6) through the new reader's hero authority, the same way
//! as an older hero. A synthetic heroes-v2 pack whose files carry real hero
//! stems, `hudson.png` among them, is loaded, the own Tab row and the career
//! panel portrait are read, and the authority resolves the game hero as a
//! `HeroPack` read. Torbjorn and Sierra are the controls: the field build
//! labelled their games and not the Hudson ones. Synthetic art, no game art.

use image::{DynamicImage, RgbImage};

use crate::hero_auth::{HeroAuthState, HeroSource, resolve_hero_new_reader};
use crate::shadow::heroes::*;
use crate::shadow::tests_fixtures::heroes::*;

/// Pack file stems and the synthetic portrait id drawn for each.
const STEMS: [(&str, u32); 6] = [
    ("ana", 1),
    ("hudson", 2),
    ("torbjorn", 3),
    ("sierra", 4),
    ("kiriko", 5),
    ("mei", 6),
];

/// Art offsets of the two pack folders, as in the hero reader's own tests.
const ART_V2: u32 = 100;
const ART_1080: u32 = 200;

/// `<data>/templates/heroes-v2` (and `heroes-v2-1080` when `with_1080`),
/// each file named by its hero stem, each folder with a skull.
fn data_dir(with_1080: bool) -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    let ids: Vec<u32> = STEMS.iter().map(|(_, id)| *id).collect();
    let mut packs = vec![(data.path().join(TEMPLATE_SUBDIR_V2), 74, ART_V2)];
    if with_1080 {
        packs.push((data.path().join(TEMPLATE_SUBDIR_V2_1080), 56, ART_1080));
    }
    for (dir, size, art) in packs {
        write_templates(&dir, &ids, size, art);
        for (stem, id) in STEMS {
            std::fs::rename(
                dir.join(format!("hero-{id}.png")),
                dir.join(format!("{stem}.png")),
            )
            .unwrap();
        }
        write_skull(&dir);
    }
    data
}

/// A 2560x1440 frame with a synthetic 5v5 board of v2 art `ids` at the
/// scoreboard crop, and the v2 portrait `panel` painted where the career
/// panel's portrait sits, right of the header bar.
fn tab_frame(ids: &[u32], panel: u32) -> DynamicImage {
    let pitch = 80;
    let b = board(ids, 5, pitch, [PURPLE, YELLOW]);
    let (cx, cy, _, _) = crate::ocr::preprocess::crop_scoreboard_rect(2560, 1440);
    let mut f = RgbImage::from_pixel(2560, 1440, image::Rgb([12, 14, 24]));
    image::imageops::overlay(&mut f, &b, cx as i64, cy as i64);
    let frame = DynamicImage::ImageRgb8(f);
    let sb = crate::ocr::preprocess::crop_scoreboard(&frame);
    let hdr = find_header(View::rgb(&sb.to_rgb8())).expect("header");
    let (dx, top, side) = (0.03, 0.142, 0.16);
    let (x, y) = (cx as f64 + hdr.1 as f64 + dx * 1440.0, top * 1440.0);
    let p = portrait(panel, (side * 1440.0) as u32, None);
    let mut f = frame.into_rgb8();
    for (px, py, c) in p.enumerate_pixels() {
        if c.0[3] > 0 {
            f.put_pixel(
                x as u32 + px,
                y as u32 + py,
                image::Rgb([c.0[0], c.0[1], c.0[2]]),
            );
        }
    }
    DynamicImage::ImageRgb8(f)
}

fn id_of(stem: &str) -> u32 {
    STEMS.iter().find(|(s, _)| *s == stem).unwrap().1
}

#[test]
fn a_pack_with_hudson_loads_hudson_in_the_main_and_1080_sets() {
    let data = data_dir(true);
    let set = HeroSet::load_data_dir(data.path()).expect("a pack with hudson.png loads");
    assert_eq!(set.main_pack(), Some(HeroPack::V2));
    // The 1080 set covers the main set's classes, hudson included, so a
    // 1080p board is read with it rather than falling back to 1440p art.
    assert_eq!(set.pack_1080(), Some(HeroPack::V2At1080));
    let v2 = HeroTemplates::load_dir(&data.path().join(TEMPLATE_SUBDIR_V2)).unwrap();
    assert_eq!(v2.hero_count(), STEMS.len());
}

/// The bug report's chain for one Tab: own row read, career panel read,
/// authority, game hero. Hudson goes through each link exactly as
/// Torbjorn and Sierra do.
#[test]
fn hudson_reaches_the_hero_authority_like_torbjorn_and_sierra() {
    let data = data_dir(false);
    let reader =
        crate::shadow::Reader::load(&crate::shadow::ReaderConfig::from_data_dir(data.path()));
    for (stem, display) in [
        ("hudson", "Hudson"),
        ("torbjorn", "Torbjörn"),
        ("sierra", "Sierra"),
    ] {
        let own = id_of(stem) + ART_V2;
        // The member is row 2; the other rows are other heroes.
        let others = STEMS
            .iter()
            .map(|(_, id)| id + ART_V2)
            .filter(|&id| id != own);
        let mut ids: Vec<u32> = others.clone().chain(others).take(10).collect();
        ids[2] = own;
        let frame = tab_frame(&ids, own);
        let sb = crate::ocr::preprocess::crop_scoreboard(&frame);
        let t = reader.read_heroes(&frame, &sb, 5);
        assert_eq!(t.own_hero(2), Some(stem), "{stem}: own row {t:?}");
        let panel = t.panel.as_ref().expect("a panel read");
        assert_eq!(panel.pack, HeroPack::V2, "{stem}");
        assert!(
            panel.read.score >= PANEL_MIN_SCORE && panel.read.lead >= PANEL_MIN_LEAD,
            "{stem}: {panel:?}"
        );
        assert_eq!(t.panel_hero(), Some(stem), "{stem}: panel {panel:?}");
        assert_eq!(t.authority(Some(2)), Some(stem), "{stem}");

        let (hero, source, next) = resolve_hero_new_reader(
            t.authority(Some(2)),
            None,
            &HeroAuthState::default(),
            crate::parse::canonical_hero,
        );
        assert_eq!(hero, display, "{stem}");
        assert_eq!(source, HeroSource::HeroPack, "{stem}");
        assert!(source.is_authority() && next.career_ever_ok, "{stem}");
        assert_eq!(next.accepted_hero.as_deref(), Some(hero.as_str()));
        assert_eq!(scuffed_types::heroes::hero_key(&hero), Some(stem));
    }
}

/// The field symptom: a Hudson icon the pack's `hudson.png` does not match
/// (here, art the pack does not hold) gives no authority, so the game hero
/// can come only from a non-authority source. The reader abstains rather
/// than naming another hero.
#[test]
fn a_hudson_icon_unlike_the_pack_art_is_an_abstain_not_another_hero() {
    let data = data_dir(false);
    let reader =
        crate::shadow::Reader::load(&crate::shadow::ReaderConfig::from_data_dir(data.path()));
    let unknown = 900;
    let mut ids: Vec<u32> = [1, 3, 4, 5, 6, 1, 3, 4, 5, 6]
        .iter()
        .map(|i| i + ART_V2)
        .collect();
    ids[2] = unknown;
    let frame = tab_frame(&ids, unknown);
    let sb = crate::ocr::preprocess::crop_scoreboard(&frame);
    let t = reader.read_heroes(&frame, &sb, 5);
    assert_eq!(t.own_hero(2), None, "{t:?}");
    assert_eq!(t.panel_hero(), None, "{:?}", t.panel);
    assert_eq!(t.authority(Some(2)), None);
    let (hero, source, _) = resolve_hero_new_reader(
        t.authority(Some(2)),
        None,
        &HeroAuthState::default(),
        crate::parse::canonical_hero,
    );
    assert_eq!((hero.as_str(), source), ("Unknown", HeroSource::Held));
}
