//! Benchmark the board hero reader on saved frames.
//!
//! ```text
//! board_heroes_bench <packroot> <image.png>...
//! ```
//!
//! `packroot` holds `heroes-v1`, `heroes-v2` and `heroes-v2-1080` (a missing
//! folder is skipped). Each image is a full frame or a scoreboard crop. One
//! JSON object per image is printed on its own line: `path`, `ok`, `reader`,
//! `team_size`, `pack`, `fit_score`, and `slots` of `team`, `row`, `hero`,
//! `state`, `confidence`, `lead`, `best_class`.
//!
//! Portrait boxes only. Names and BattleTags are not cut or printed.

use stat_tracker::shadow::board_heroes::{BOARD_HERO_RECOGNIZER_ID, read_board_heroes};
use stat_tracker::shadow::heroes::HeroSet;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(root) = args.next() else {
        eprintln!("usage: board_heroes_bench <packroot> <image.png>...");
        std::process::exit(2);
    };
    let images: Vec<String> = args.collect();
    if images.is_empty() {
        eprintln!("usage: board_heroes_bench <packroot> <image.png>...");
        std::process::exit(2);
    }
    let root = PathBuf::from(root);
    let set = HeroSet::load_dirs(
        Some(&root.join("heroes-v1")),
        Some(&root.join("heroes-v2")),
        Some(&root.join("heroes-v2-1080")),
    );
    let Some(set) = set else {
        eprintln!("no hero pack under {}", root.display());
        std::process::exit(1);
    };

    for path in &images {
        let line = match image::open(path) {
            Ok(img) => {
                let rgb = img.to_rgb8();
                match read_board_heroes(&rgb, &set) {
                    Some(read) => serde_json::json!({
                        "path": path,
                        "ok": true,
                        "reader": read.reader,
                        "team_size": read.team_size,
                        "pack": read.pack,
                        "fit_score": read.fit_score,
                        "slots": read.slots,
                    }),
                    None => empty(path),
                }
            }
            Err(e) => {
                eprintln!("{path}: {e}");
                empty(path)
            }
        };
        println!("{line}");
    }
}

fn empty(path: &str) -> serde_json::Value {
    serde_json::json!({
        "path": path,
        "ok": false,
        "reader": BOARD_HERO_RECOGNIZER_ID,
        "team_size": null,
        "pack": null,
        "fit_score": null,
        "slots": [],
    })
}
