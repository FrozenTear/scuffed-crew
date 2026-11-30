//! Release gate for the pinned koverwatch model (#946).
//!
//! Stat cells in the app are read with `eng`. This gate sends the same
//! prepared image through [`ocr::recognize_prepared_lang`] with
//! `koverwatch`, the production LepTess path that can pin a language.
//! The model file is the one the daemon looks up, under
//! `scuffed-stat-tracker/tessdata/koverwatch.traineddata` in the user data
//! dir. The release job installs the fetched file there and runs
//! [`pinned_model_reads_fixture_crops`]. A missing model or a different
//! read fails that job.
//!
//! Crops are the committed name-free stat cells whose digits the eng
//! fixture tests already name. No new screenshots.

use image::DynamicImage;
use stat_tracker::ocr::{self, preprocess};

use crate::tess_engine;

/// Same floor as `ocr::MIN_CELL_INK_PIXELS`. Below it the cell path does
/// not call Tesseract.
const MIN_CELL_INK_PIXELS: usize = 20;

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

fn ink_pixels(binary: &image::GrayImage) -> usize {
    binary.pixels().filter(|pixel| pixel.0[0] < 128).count()
}

/// One Tesseract call, the same PSM and whitelist as a stat cell, on the
/// pinned language.
fn read_prepared(binary: &image::GrayImage) -> String {
    if ink_pixels(binary) < MIN_CELL_INK_PIXELS {
        return String::new();
    }
    let bordered = preprocess::add_cell_border(binary);
    ocr::recognize_prepared_lang(&bordered, "7", Some("0123456789,"), "koverwatch")
        .unwrap_or_else(|err| panic!("koverwatch OCR failed (model missing or unreadable): {err}"))
        .trim()
        .to_string()
}

/// Bright-ink cell path from `recognize_cell`, with `koverwatch` in place
/// of `eng`: capped upscale first, uncapped retry only when that read is
/// empty.
fn read_cell(img: &DynamicImage) -> String {
    let first = read_prepared(&preprocess::prepare_cell_binary(img));
    if !first.is_empty() {
        return first;
    }
    if let Some(binary) = preprocess::prepare_cell_binary_uncapped(img) {
        let retry = read_prepared(&binary);
        if !retry.is_empty() {
            return retry;
        }
    }
    first
}

/// The pin file names a sha256 and a size of at least 10 MB. The release
/// job parses the same two fields.
#[test]
fn pin_file_names_sha256_and_size() {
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
                assert!(
                    hex.len() == 64
                        && hex
                            .chars()
                            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                    "pin sha256 must be 64 lowercase hex chars"
                );
                assert!(sha.is_none(), "pin names sha256 twice");
                sha = Some(hex);
            }
            (Some("size"), Some(raw_size)) => {
                let parsed: u64 = raw_size
                    .parse()
                    .unwrap_or_else(|_| panic!("pin size is not an integer: {raw_size}"));
                assert!(
                    parsed >= 10_000_000,
                    "pin size {parsed} is under the 10000000 byte floor"
                );
                assert!(size.is_none(), "pin names size twice");
                size = Some(parsed);
            }
            _ => panic!("pin line {} is not sha256 or size: {raw}", number + 1),
        }
    }
    assert!(sha.is_some(), "pin has no sha256");
    assert!(size.is_some(), "pin has no size");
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
    let mut failures = Vec::new();
    for (rel, expect) in CELLS {
        let got = read_cell(&fixture(rel));
        eprintln!("{rel}: {got:?}");
        if got != *expect {
            failures.push(format!("{rel}: expected {expect}, got {got:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "pinned koverwatch on Tesseract {engine}:\n{}",
        failures.join("\n")
    );
}
