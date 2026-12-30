//! Game reports must not ship the rank mode banner, and the rank panel
//! crop must not keep the banner overlap: voice overlays there can show
//! other people's names (#954). Training already excludes `rank_banner`.

use image::{DynamicImage, GenericImageView, Rgb, RgbImage};

use super::blank::FILL;
use super::bundle::{GameCategory, RANK_CROPS, build_game_report};
use super::kit;
use super::rank_privacy::{REPORT_RANK_CROPS, banner_overlap_rect, blank_rank_panel_banner};
use super::tests::game::{frame, input, reads, unzip};
use crate::detect::match_end::OutcomeSource;

/// Distinct colour painted on the banner overlap of a stored rank panel.
const MARK: Rgb<u8> = Rgb([220, 40, 40]);

fn seeded_rank_kit() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    kit::record_scoreboard(tmp.path(), "sess-1", &frame(), Some(6), &reads(Some(6))).unwrap();
    let rank_frame = DynamicImage::ImageRgb8(RgbImage::from_pixel(1920, 1080, Rgb([24, 20, 18])));
    let pngs = kit::rank_screen_pngs(Some(OutcomeSource::RankScreen), &rank_frame).unwrap();
    kit::record_rank_screen_pngs(tmp.path(), "sess-1", &pngs).unwrap();
    tmp
}

#[test]
fn a_ticked_rank_report_drops_the_banner_and_blanks_its_overlap() {
    let tmp = seeded_rank_kit();
    let mut inp = input(tmp.path(), GameCategory::WrongStats);
    inp.rank_included = true;
    let stored = inp.kit.rank_png.clone().expect("rank panel");
    let marked = paint_overlap(&stored, MARK);
    inp.kit.rank_png = Some(marked.clone());
    assert!(
        inp.kit.rank_banner_png.is_some(),
        "the kit still holds the banner locally"
    );

    let zip = build_game_report(&inp).unwrap();
    let files = unzip(&zip.bytes);
    assert!(
        !files.contains_key("crops/rank_banner.png"),
        "the banner must not leave the PC"
    );
    assert!(
        zip.files.iter().all(|f| f.path != "crops/rank_banner.png"),
        "{:?}",
        zip.files.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
    let sent = files
        .get("crops/rank.png")
        .expect("the rank panel still goes when the switch is on");
    assert_ne!(sent, &marked, "the overlap is rewritten before it leaves");
    assert_overlap_filled(sent);
    let before = image::load_from_memory(&marked).unwrap();
    let after = image::load_from_memory(sent).unwrap();
    assert_eq!(before.dimensions(), after.dimensions());
    assert!(after.width() <= 1280 && after.height() <= 1280);
    assert_eq!(REPORT_RANK_CROPS, ["crops/rank.png"]);
    assert!(RANK_CROPS.contains(&"crops/rank_banner.png"));
}

#[test]
fn an_older_kit_rank_panel_gets_the_same_banner_blanking() {
    let tmp = seeded_rank_kit();
    // Older kits still store rank.png and rank_banner.png on disk. load
    // reads those files with no kit version, and the report path blanks
    // the overlap before packing.
    let loaded = kit::load(tmp.path(), "sess-1");
    let stored = loaded.rank_png.clone().expect("rank panel");
    assert!(loaded.rank_banner_png.is_some());
    let dir = tmp.path().join("report-kit").join("sess-1");
    std::fs::write(dir.join("rank.png"), paint_overlap(&stored, MARK)).unwrap();
    let mut inp = input(tmp.path(), GameCategory::WrongStats);
    inp.rank_included = true;
    assert!(inp.kit.rank_banner_png.is_some());
    let zip = build_game_report(&inp).unwrap();
    let files = unzip(&zip.bytes);
    assert!(!files.contains_key("crops/rank_banner.png"));
    assert_overlap_filled(files.get("crops/rank.png").expect("rank panel"));
}

#[test]
fn blank_rank_panel_banner_fills_only_the_overlap() {
    let mut img = RgbImage::from_pixel(744, 827, Rgb([10, 20, 30]));
    let (x, y, w, h) = banner_overlap_rect(744, 827);
    assert!(w > 0 && h > 0, "the rank panel overlaps the banner");
    for py in y..y + h {
        for px in x..x + w {
            img.put_pixel(px, py, MARK);
        }
    }
    let png = encode(&img);
    let blanked = blank_rank_panel_banner(&png).expect("blank");
    let out = image::load_from_memory(&blanked).unwrap().to_rgb8();
    assert_eq!(out.get_pixel(x, y), &FILL);
    assert_eq!(out.get_pixel(x + w - 1, y + h - 1), &FILL);
    if x > 0 {
        assert_eq!(out.get_pixel(x - 1, y), &Rgb([10, 20, 30]));
    }
}

fn paint_overlap(png: &[u8], colour: Rgb<u8>) -> Vec<u8> {
    let mut img = image::load_from_memory(png).unwrap().to_rgb8();
    let (x, y, w, h) = banner_overlap_rect(img.width(), img.height());
    for py in y..y + h {
        for px in x..x + w {
            img.put_pixel(px, py, colour);
        }
    }
    encode(&img)
}

fn assert_overlap_filled(png: &[u8]) {
    let img = image::load_from_memory(png).unwrap();
    let (w, h) = img.dimensions();
    let (x, y, ow, oh) = banner_overlap_rect(w, h);
    let rgb = img.to_rgb8();
    for py in y..y + oh {
        for px in x..x + ow {
            assert_eq!(
                rgb.get_pixel(px, py),
                &FILL,
                "overlap pixel {px},{py} still shows"
            );
        }
    }
}

fn encode(img: &RgbImage) -> Vec<u8> {
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(img.clone())
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}
