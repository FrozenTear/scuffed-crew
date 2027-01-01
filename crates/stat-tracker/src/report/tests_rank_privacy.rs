//! What the rank screen picture of a report shows: the role line, the
//! emblem with its tier, and the progress bar, and only where chat and
//! overlays cannot be on them. The mode banner is neither kept nor sent
//! (#954).

use std::time::{Duration, SystemTime};

use image::{DynamicImage, Rgb, RgbImage};

use super::blank::{FILL, RANK_BAND};
use super::bundle::{GameCategory, build_game_report};
use super::kit;
use super::rank_privacy::{BAR_BOX, REPORT_RANK_CROPS, ROLE_BOX, TIER_BOX, panel_rect};
use super::tests::game::{frame, input, reads, unzip};
use crate::detect::match_end::OutcomeSource;

/// The screen behind everything: dark, and not [`FILL`].
const WORLD: Rgb<u8> = Rgb([24, 20, 18]);
const WHITE: Rgb<u8> = Rgb([240, 240, 240]);

fn paint(img: &mut RgbImage, [x0, y0, x1, y1]: [u32; 4], px: Rgb<u8>) {
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, px);
        }
    }
}

/// Thin white strokes in the chat box on the reference rows `top..bottom`.
fn chat(img: &mut RgbImage, top: u32, bottom: u32) {
    for x in (100..400).step_by(7) {
        paint(img, [x, top, x + 1, bottom], WHITE);
    }
}

/// A 2560x1440 rank screen with a role line (an icon, a gap, a name).
fn rank_screen() -> RgbImage {
    let mut img = RgbImage::from_pixel(2560, 1440, WORLD);
    paint(&mut img, [1180, 286, 1212, 318], WHITE);
    for x in [1240, 1262, 1284, 1306] {
        paint(&mut img, [x, 286, x + 14, 318], WHITE);
    }
    img
}

/// `rank.png` as the kit stores it for `img`.
fn stored(img: RgbImage) -> Vec<u8> {
    kit::rank_screen_pngs(
        Some(OutcomeSource::RankScreen),
        &DynamicImage::ImageRgb8(img),
    )
    .expect("a rank screen")
    .rank
    .expect("rank.png")
}

fn decode(png: &[u8]) -> RgbImage {
    image::load_from_memory(png).unwrap().to_rgb8()
}

fn encode(img: &RgbImage) -> Vec<u8> {
    kit::encode_png(img).unwrap()
}

/// Which of the role, tier and bar parts show on `png`. Each part is all
/// shown or all fill, and every pixel outside the three is fill.
fn shown(png: &[u8]) -> [bool; 3] {
    let img = decode(png);
    let rects = [ROLE_BOX, TIER_BOX, BAR_BOX].map(|b| panel_rect(b, img.width(), img.height()));
    let mut kept = [0u32; 3];
    for (x, y, px) in img.enumerate_pixels() {
        let part = rects
            .iter()
            .position(|&[x0, y0, x1, y1]| (x0..x1).contains(&x) && (y0..y1).contains(&y));
        match part {
            Some(i) if *px != FILL => kept[i] += 1,
            Some(_) => {}
            None => assert_eq!(*px, FILL, "{x},{y} shows outside the three parts"),
        }
    }
    let mut out = [false; 3];
    for (i, [x0, y0, x1, y1]) in rects.into_iter().enumerate() {
        let area = (x1 - x0) * (y1 - y0);
        assert!(kept[i] == 0 || kept[i] == area, "part {i} is half shown");
        out[i] = kept[i] > 0;
    }
    out
}

/// A kit for `sess-1` whose `rank.png` is `rank`.
fn kit_with(rank: &[u8]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    kit::record_scoreboard(tmp.path(), "sess-1", &frame(), Some(6), &reads(Some(6))).unwrap();
    let dir = kit::session_dir(tmp.path(), "sess-1").unwrap();
    std::fs::write(dir.join(kit::RANK_PNG), rank).unwrap();
    tmp
}

/// `crops/rank.png` of a report with the box ticked.
fn sent(rank: &[u8]) -> Vec<u8> {
    let tmp = kit_with(rank);
    let mut inp = input(tmp.path(), GameCategory::WrongStats);
    inp.rank_included = true;
    let zip = build_game_report(&inp).unwrap();
    let mut files = unzip(&zip.bytes);
    assert!(!files.contains_key("crops/rank_banner.png"));
    files.remove(REPORT_RANK_CROPS[0]).expect("the rank panel")
}

#[test]
fn the_rank_picture_shows_only_the_role_line_the_emblem_and_the_bar() {
    let png = stored(rank_screen());
    assert_eq!(shown(&png), [true; 3]);
    // The report sends those same pixels.
    assert_eq!(decode(&sent(&png)), decode(&png));
}

/// Text outside the three parts: chat under the bar, an overlay's name list
/// on the right, hero names and SR.
#[test]
fn text_beside_the_parts_never_reaches_the_rank_picture() {
    let mut img = rank_screen();
    for at in [
        [560, 1236, 1400, 1300],
        [540, 700, 1060, 1040],
        [1500, 130, 2440, 1040],
    ] {
        paint(&mut img, at, Rgb([200, 30, 30]));
    }
    let red = |png: &[u8]| {
        decode(png)
            .pixels()
            .filter(|p| p.0[0] > 100 && p.0[1] < 90)
            .count()
    };
    let png = stored(img);
    assert_eq!(red(&png), 0);
    assert_eq!(red(&sent(&png)), 0);
}

#[test]
fn chat_beside_the_bar_fills_the_bar() {
    let mut beside = rank_screen();
    chat(&mut beside, 1100, 1125);
    assert_eq!(shown(&stored(beside)), [true, true, false]);
    // Chat only on rows under the bar does not touch it.
    let mut under = rank_screen();
    chat(&mut under, 1290, 1315);
    assert_eq!(shown(&stored(under)), [true; 3]);
}

#[test]
fn ink_that_is_no_role_line_fills_the_role_part() {
    let mut img = RgbImage::from_pixel(2560, 1440, WORLD);
    paint(&mut img, [1100, 250, 1400, 258], WHITE);
    assert_eq!(shown(&stored(img)), [false, true, true]);
}

/// The chat check knows the chat box only on a 16:9 screen.
#[test]
fn a_screen_that_is_not_16_9_shows_the_tier_only() {
    for (w, h) in [(3440, 1440), (2560, 1600)] {
        let img = RgbImage::from_pixel(w, h, WORLD);
        assert_eq!(shown(&stored(img)), [false, true, false], "{w}x{h}");
    }
}

/// An older version stored the whole panel, and nothing says whether chat
/// was on that screen: only the tier part leaves, at either size.
#[test]
fn a_rank_picture_from_an_older_version_sends_the_tier_part_only() {
    for (w, h) in [(1280, 800), (RANK_BAND.w, RANK_BAND.h)] {
        let old = encode(&RgbImage::from_pixel(w, h, WORLD));
        assert_eq!(shown(&sent(&old)), [false, true, false], "{w}x{h}");
    }
}

#[test]
fn a_rank_screen_writes_no_mode_banner() {
    let tmp = tempfile::tempdir().unwrap();
    let pngs = kit::rank_screen_pngs(
        Some(OutcomeSource::RankScreen),
        &DynamicImage::ImageRgb8(rank_screen()),
    )
    .unwrap();
    kit::record_rank_screen_pngs(tmp.path(), "sess-1", &pngs).unwrap();
    let dir = kit::session_dir(tmp.path(), "sess-1").unwrap();
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, [kit::OUTCOME_PNG, kit::RANK_PNG]);
}

/// The banners older versions kept go, nothing else does, and the kit's
/// age stays what it was.
#[test]
fn old_mode_banners_are_deleted_and_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let root = kit::kit_root(tmp.path());
    let old = SystemTime::now() - Duration::from_secs(5 * 24 * 60 * 60);
    for dir in [root.join("sess-1"), root.join("not a session")] {
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["rank_banner.png", "rank.png", "my_rank_banner.png"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        std::fs::File::open(&dir)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    std::fs::write(tmp.path().join("rank_banner.png"), b"x").unwrap();
    std::fs::write(root.join("rank_banner.png"), b"x").unwrap();

    kit::remove_old_rank_banners(tmp.path());

    let kit_dir = root.join("sess-1");
    assert!(!kit_dir.join("rank_banner.png").exists());
    assert_eq!(
        std::fs::metadata(&kit_dir).unwrap().modified().unwrap(),
        old,
        "the delete does not make the kit look new"
    );
    for kept in [
        kit_dir.join("rank.png"),
        kit_dir.join("my_rank_banner.png"),
        root.join("not a session/rank_banner.png"),
        root.join("rank_banner.png"),
        tmp.path().join("rank_banner.png"),
    ] {
        assert!(kept.exists(), "{}", kept.display());
    }
    // A folder with no kits is fine.
    kit::remove_old_rank_banners(&tmp.path().join("nothing"));
}

/// The daemon deletes them at start.
#[test]
fn the_daemon_removes_old_mode_banners_at_start() {
    let start = include_str!("../daemon/lifecycle.rs");
    assert!(start.contains("report::kit::remove_old_rank_banners(&config.data_dir);"));
}
