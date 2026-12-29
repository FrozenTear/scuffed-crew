// Research check for issue 780: read the career panel portrait (right of the
// Tab table) with the tracker's own HeroSet::read_panel and print the hero,
// score, lead and box. Portrait pixels only; no name area is cut or printed.
// usage: panel_check <packroot> <full_frame.png>...
use enemy_hero_example::shadow::heroes::*;
use std::path::Path;
use std::time::Duration;

const USAGE: &str = "usage: panel_check <packroot> <full_frame.png>...";

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let root = Path::new(&a[1]);
    let set = HeroSet::load_dirs(
        Some(&root.join("heroes-v1")),
        Some(&root.join("heroes-v2")),
        Some(&root.join("heroes-v2-1080")),
    )
    .expect("no hero pack");
    for f in &a[2..] {
        let img = image::open(f).expect("open");
        let (w, h) = (img.width(), img.height());
        let (x, y, cw, ch) = enemy_hero_example::ocr::preprocess::crop_scoreboard_rect(w, h);
        let board = img.crop_imm(x, y, cw, ch);
        let stem = Path::new(f).file_stem().unwrap().to_str().unwrap();
        let parent = Path::new(f)
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        match set.read_panel(&img, &board, Duration::from_secs(30)) {
            Ok(p) => println!(
                "{}",
                serde_json::json!({"frame": format!("{parent}_{stem}"), "panel_best": p.read.best,
                    "panel_hero": p.accepted(), "score": p.read.score, "lead": p.read.lead,
                    "class": format!("{:?}", p.read.class), "box": p.box_px, "pack": p.pack.as_str()})
            ),
            Err(e) => println!(
                "{}",
                serde_json::json!({"frame": format!("{parent}_{stem}"), "error": e.to_string()})
            ),
        }
    }
}
