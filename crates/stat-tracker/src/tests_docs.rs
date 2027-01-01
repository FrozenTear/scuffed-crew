//! Facts the README and `docs/report-bundle.md` state, held to the code.

use image::Rgb;

use crate::config::{DEFAULT_MAX_GAMES, DEFAULT_MAX_MB};
use crate::report::blank::{FILL, blanked_scoreboard, tests_synth as synth};
use crate::report::kit::MAX_AGE;

const README: &str = include_str!("../README.md");
const REPORT_DOC: &str = include_str!("../docs/report-bundle.md");

/// The README's config table row for `key`.
fn config_row(key: &str) -> &'static str {
    let start = format!("| `{key}` |");
    README
        .lines()
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("no README row for {key}"))
}

#[test]
fn the_report_doc_states_the_kit_limits() {
    let days = MAX_AGE.as_secs() / (24 * 60 * 60);
    for said in [
        format!("{DEFAULT_MAX_GAMES} games (`report_kit_max_games`)"),
        format!("{DEFAULT_MAX_MB} MB in all (`report_kit_max_mb`)"),
        format!("{days} days since the kit last changed"),
    ] {
        assert!(REPORT_DOC.contains(&said), "spec line missing: {said}");
    }
    assert!(!REPORT_DOC.contains("newest 20 sessions"));
}

/// `report::kit` holds the behaviour
/// (`a_board_with_no_picture_leaves_an_earlier_picture_and_its_reads`).
#[test]
fn the_report_doc_says_an_earlier_picture_keeps_its_reads() {
    assert!(REPORT_DOC.contains("then that picture and its reads both stay as they are"));
}

/// The doc said a board at another scale keeps nothing. It keeps its digit
/// cells through the name-column fallback, with every name filled.
#[test]
fn a_2160p_board_keeps_digit_cells_and_no_name_as_the_doc_says() {
    assert!(!REPORT_DOC.contains("any other scale keeps nothing"));
    assert!(REPORT_DOC.contains("(a 2160p crop, 1.5, for example)"));

    let out = blanked_scoreboard(&synth::tab_frame(synth::Teams::Six, 3840, 6), Some(6));
    assert_eq!(out.board, Ok(()));
    assert_eq!(out.digit_rows(), 0, "{:?}", out.rows);
    assert!(out.name_fill_rows > 0);
    let light = |p: &Rgb<u8>| p.0.iter().all(|c| *c >= 150);
    assert!(out.image.pixels().any(light), "no digit pixel was kept");
    let k = f64::from(out.image.width()) / f64::from(synth::W);
    let sc = |v: u32| (f64::from(v) * k).round() as u32;
    for (x0, y0, x1, y1) in synth::name_boxes(synth::Layout::L4) {
        for y in sc(y0)..sc(y1).min(out.image.height()) {
            for x in sc(x0)..sc(x1) {
                assert_eq!(*out.image.get_pixel(x, y), FILL, "({x}, {y})");
            }
        }
    }
}

/// A token on the command line lands in the shell history and the process
/// list, so the README's sync setup is a config file.
#[test]
fn the_readme_sets_sync_up_in_the_config_file() {
    assert!(!README.contains("scuffed-stat-tracker --token"));
    let (_, setup) = README.split_once("Sync setup:").expect("sync setup text");
    let (_, block) = setup.split_once("```toml\n").expect("a config example");
    let (block, _) = block.split_once("```").expect("the example ends");
    let config = crate::config::Config::parse_file_contents(block).expect("the example loads");
    let sync = config.sync.expect("the example turns sync on");
    assert!(sync.server_url.starts_with("https://") && !sync.token.is_empty());
}

/// `bootstrap.sh --uninstall` needs two scripts beside it that a normal
/// install does not leave there, so the installed command comes first.
#[test]
fn the_readme_uninstalls_with_the_installed_command() {
    let (_, text) = README.split_once("**Uninstall:**").expect("uninstall text");
    let (_, block) = text.split_once("```sh\n").expect("a command block");
    let (block, _) = block.split_once("```").expect("the block ends");
    for line in block.lines() {
        assert!(line.starts_with("scuffed-stat-tracker-uninstall"), "{line}");
    }
}

#[test]
fn the_readme_reader_rows_match_the_default_reader() {
    let config = crate::config::Config::default();
    assert!(config.uses_new_reader() && !config.shadow_recognizer);
    assert!(config_row("shadow_recognizer").contains("always runs with the new reader"));
    assert!(!config_row("reader").contains("still read with OCR"));
    assert!(!config_row("ocr").contains("still runs the Tesseract tools"));
}

/// Below a `[table]` line the key belongs to that table and does nothing.
#[test]
fn the_readme_says_where_live_upload_goes_in_the_file() {
    assert!(config_row("live_upload").contains("above the first `[table]` line"));
}
