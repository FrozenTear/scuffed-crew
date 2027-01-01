//! `debug/mapcrops/` stays on this PC: no report the app builds holds a
//! map-label crop.

use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::bundle::{
    GameCategory, GameReportInput, LogOnlyCategory, LogReportInput, ReportZip, build_game_report,
    build_log_report, kit_preview_images,
};
use super::kit;
use super::tests::game::{frame, input, reads, unzip};
use super::tests_rank_crops::rank_frame;
use crate::detect::match_end::OutcomeSource;
use crate::mapcrops::{commit_mapcrop, prepare_mapcrop};
use crate::ocr::preprocess;

const SID: &str = "sess-1";

/// Crop paths as the daemon names them, for a 1920x1080 game.
const SLOT_1: &str = "debug/mapcrops/sess-1-1920x1080-1.png";
const SLOT_2: &str = "debug/mapcrops/sess-1-1920x1080-2.png";

fn write_slot_1(dir: &Path) -> Vec<u8> {
    let mut img = image::RgbImage::new(1920, 1080);
    let rect = preprocess::map_name_rect(1920, 1080).unwrap();
    for y in rect.y..rect.y + 8 {
        for x in rect.x..rect.x + 16 {
            img.put_pixel(x, y, image::Rgb([220, 220, 220]));
        }
    }
    let frame = image::DynamicImage::ImageRgb8(img);
    assert!(commit_mapcrop(prepare_mapcrop(dir, SID, &frame).unwrap()));
    std::fs::read(dir.join(SLOT_1)).unwrap()
}

/// Every report the app can build over `dir`, with every box ticked.
fn build_everything(dir: &Path) -> Vec<ReportZip> {
    let mut zips = Vec::new();
    for category in GameCategory::ALL {
        let game = GameReportInput {
            rank_included: true,
            ..input(dir, category)
        };
        assert!(!kit_preview_images(&game.kit).is_empty());
        zips.push(build_game_report(&game).unwrap());
    }
    for category in [
        LogOnlyCategory::Crash,
        LogOnlyCategory::Performance,
        LogOnlyCategory::Other,
    ] {
        let game = input(dir, GameCategory::Other);
        let log = LogReportInput {
            category,
            text: game.text,
            resolution: game.resolution,
            ui_scale: None,
            system: game.system,
            training: true,
            scrub: game.scrub,
            window: game.window,
            log_dir: game.log_dir,
        };
        zips.push(build_log_report(&log).unwrap());
    }
    zips
}

/// Slot 1 is a real crop, so a builder that copies the folder is caught by
/// its bytes or its path. Slot 2 is a FIFO: opening it never returns, so a
/// builder that reads the folder for anything else is caught too.
#[test]
fn no_built_report_reads_or_holds_a_map_crop() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    kit::record_scoreboard(&dir, SID, &frame(), Some(6), &reads(Some(6))).unwrap();
    let pngs = kit::rank_screen_pngs(Some(OutcomeSource::RankScreen), &rank_frame()).unwrap();
    kit::record_rank_screen_pngs(&dir, SID, &pngs).unwrap();
    let crop = write_slot_1(&dir);
    let fifo = std::ffi::CString::new(dir.join(SLOT_2).as_os_str().as_bytes()).unwrap();
    // SAFETY: `fifo` is a valid NUL-terminated path for the whole call.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0, "mkfifo");

    let (done, built) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(build_everything(&dir));
    });
    let zips = built
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("a report build failed, or opened a file under debug/mapcrops");

    let allowed = BTreeSet::from([
        "manifest.json",
        "log.txt",
        "crops/scoreboard.png",
        "crops/outcome.png",
        "crops/rank.png",
    ]);
    for zip in zips {
        assert!(!zip.manifest_json.to_lowercase().contains("mapcrops"));
        for (name, bytes) in unzip(&zip.bytes) {
            assert!(allowed.contains(name.as_str()), "{name}");
            assert_ne!(bytes, crop, "{name}");
        }
    }
}
