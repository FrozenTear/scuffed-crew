//! Release gate for the pinned koverwatch model (#946).
//!
//! [`ocr::recognize_region`] is a production call site that loads
//! `koverwatch` when that model is installed (map label, career hero).
//! Stat cells stay on `eng`. This gate sends name-free committed crops
//! through `recognize_region` and requires the same text with whitespace
//! removed. A space split such as "18 3" for 183 still passes.
//! The release job installs the fetched model where the daemon looks it
//! up, then runs [`pinned_model_reads_fixture_crops`].
//!
//! No new screenshots.

use image::DynamicImage;
use stat_tracker::ocr;
use stat_tracker::setup::{self, KOVERWATCH_MODEL};

use crate::tess_engine;

/// Bytes of `tessdata/koverwatch.traineddata` in the stat-tracker-v0.6.1
/// release tarball. A pin edit that only stays well formed fails this test.
const PIN_SHA256: &str = "c278df14566ecfbb15b115e0e2c8b3795cfac6d34c356c7db6bfde667bd01220";
const PIN_SIZE: u64 = 15_400_601;

/// (path under test-data, digits the crop shows)
const CELLS: &[(&str, &str)] = &[
    ("real-cells/dorado_purple_elims_white13.png", "13"),
    ("real-cells/dorado_purple_elims_white11.png", "11"),
    ("real-cells/dorado_purple_assists_white1.png", "1"),
    ("real-cells/dorado_purple_deaths_white4.png", "4"),
    ("real-cells/dorado_purple_assists_white9.png", "9"),
    ("real-cells/dorado_yellow_elims_white7.png", "7"),
    ("real-cells/dorado_yellow_deaths_white5.png", "5"),
    (
        "vision-baseline/native_bottom_row_assists_white8_a.png",
        "8",
    ),
    (
        "vision-baseline/native_bottom_row_assists_white8_b.png",
        "8",
    ),
    (
        "vision-baseline/native_bottom_row_assists_white8_c.png",
        "8",
    ),
    // recognize_region reads this as "18 3" on Tesseract 5.5.3. The gate
    // compares with whitespace removed, so that split still matches 183.
    (
        "vision-baseline/native_bottom_row_mitigation_white183.png",
        "183",
    ),
    ("vision-baseline/s075_bottom_row_assists_white8.png", "8"),
    (
        "vision-baseline/s075_bottom_row_mitigation_white183.png",
        "183",
    ),
];

fn fixture(rel: &str) -> DynamicImage {
    let path = format!("{}/test-data/{rel}", env!("CARGO_MANIFEST_DIR"));
    let img = image::open(&path).unwrap_or_else(|err| panic!("{path}: {err}"));
    DynamicImage::ImageRgb8(img.to_rgb8())
}

/// [`setup::tessdata_dir`] is where the daemon installs and loads this model.
/// A missing file makes [`ocr::recognize_region`] fall through to `eng`.
fn require_installed_model() {
    let model = setup::tessdata_dir().join(KOVERWATCH_MODEL);
    assert!(
        model.is_file(),
        "koverwatch model is not installed at {}",
        model.display()
    );
}

/// Drop every whitespace character. The release gate uses this on both the
/// read and the expected digits, so "18 3" and "183" are the same read.
fn without_whitespace(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Pins the space-split rule without Tesseract. `recognize_region` returned
/// "18 3" for the native 183 crop on Tesseract 5.5.3.
#[test]
fn a_space_split_matches_the_same_digits() {
    assert_eq!(without_whitespace("18 3"), without_whitespace("183"));
    assert_eq!(without_whitespace(" 7\n"), without_whitespace("7"));
    assert_ne!(without_whitespace("18 3"), without_whitespace("184"));
}

/// The pin file is the v0.6.1 model, not merely a well-formed checksum.
#[test]
fn pin_file_names_the_v061_model() {
    let text = include_str!("../../tessdata/koverwatch.sha256");
    let mut sha = None;
    let mut size = None;
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let key = parts.next();
        let value = parts.next();
        assert!(
            parts.next().is_none(),
            "pin line {} has extra fields: {raw}",
            number + 1
        );
        match (key, value) {
            (Some("sha256"), Some(hex)) => {
                assert!(sha.is_none(), "pin names sha256 twice");
                sha = Some(hex);
            }
            (Some("size"), Some(raw_size)) => {
                let parsed: u64 = raw_size
                    .parse()
                    .unwrap_or_else(|_| panic!("pin size is not an integer: {raw_size}"));
                assert!(size.is_none(), "pin names size twice");
                size = Some(parsed);
            }
            _ => panic!("pin line {} is not sha256 or size: {raw}", number + 1),
        }
    }
    assert_eq!(sha, Some(PIN_SHA256), "pin sha256 is not the v0.6.1 model");
    assert_eq!(size, Some(PIN_SIZE), "pin size is not the v0.6.1 model");
}

/// Release job only. Needs the pinned model in the user tessdata dir and
/// Tesseract 5.5.3, the library the release daemon links.
#[test]
#[ignore = "release job: pinned koverwatch.traineddata in the user tessdata dir, Tesseract 5.5.3"]
fn pinned_model_reads_fixture_crops() {
    let engine = tess_engine::tesseract_version();
    assert_eq!(
        engine, "5.5.3",
        "this gate is the production Tesseract, got {engine}"
    );
    require_installed_model();
    let mut failures = Vec::new();
    for (rel, expect) in CELLS {
        let raw = ocr::recognize_region(&fixture(rel))
            .unwrap_or_else(|err| panic!("{rel}: recognize_region failed: {err}"));
        let got = without_whitespace(&raw);
        let want = without_whitespace(expect);
        eprintln!("{rel}: {raw:?} -> {got:?}");
        if got != want {
            failures.push(format!("{rel}: expected {want}, got {got:?} from {raw:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "pinned koverwatch via recognize_region on Tesseract {engine}:\n{}",
        failures.join("\n")
    );
}
