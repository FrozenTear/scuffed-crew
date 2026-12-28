use enemy_hero_example::shadow::heroes::*;
use image::DynamicImage;
use std::path::{Path, PathBuf};
use std::time::Duration;

// Research example for issue 780 (enemy hero reader). Box only.
//
// usage:
//   enemy_heroes <packroot> <outdir> [--crops] <image.png>...
//
// For each full Tab or scoreboard image it runs the tracker's own portrait
// reader (shadow/heroes.rs, HeroSet::read_frame) with the 10 Dec hero packs,
// then reports only the enemy team rows (the lower block on the Tab board).
//
// Privacy: the only pixels this program cuts out and writes are portrait
// boxes (portrait_box). It never cuts, decodes, stores or prints the name or
// BattleTag columns, and it never writes a full frame or board.
//
// Team size: the tracker's own team-size scan (frame/layout.rs scan_rows)
// samples the name strip, so it is not used here. The reader is run for
// team 5 and team 6 and the fit whose enemy rows match better is kept.

fn team_fit(rows: &[HeroRead]) -> f64 {
    if rows.is_empty() {
        return 0.0;
    }
    rows.iter().map(|r| (r.score.max(0.0)) as f64).sum::<f64>() / rows.len() as f64
}

const USAGE: &str = "usage: enemy_heroes <packroot> <outdir> [--crops] <image.png>...";

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let root = Path::new(&a[1]);
    let outdir = PathBuf::from(&a[2]);
    let save_crops = a.iter().any(|x| x == "--crops");
    let frames: Vec<&String> = a[3..].iter().filter(|x| !x.starts_with("--")).collect();
    if frames.is_empty() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    std::fs::create_dir_all(&outdir).unwrap();
    let set = HeroSet::load_dirs(
        Some(&root.join("heroes-v1")),
        Some(&root.join("heroes-v2")),
        Some(&root.join("heroes-v2-1080")),
    )
    .expect("no hero pack");

    for f in frames {
        let img = image::open(f).expect("open");
        let (w, h) = (img.width(), img.height());
        let stem = frame_id(f);
        let mut out = serde_json::json!({"frame": stem, "w": w, "h": h});
        // A full screen is cut with crop_scoreboard. A saved scoreboard crop
        // (for example 1664x1007) is used as is.
        let is_full = w >= 1280 && h >= 720;
        let (cx, cy, board) = if is_full {
            let (x, y, cw, ch) = enemy_hero_example::ocr::preprocess::crop_scoreboard_rect(w, h);
            (x, y, img.crop_imm(x, y, cw, ch))
        } else {
            (0, 0, img.clone())
        };
        let mut cands = Vec::new();
        for team in [5usize, 6usize] {
            match set.read_frame(&img, &board, team, Duration::from_secs(30)) {
                Ok(r) => cands.push((team, r)),
                Err(e) => {
                    out[format!("err_team{team}")] = serde_json::json!(e.to_string());
                }
            }
        }
        if cands.is_empty() {
            out["status"] = serde_json::json!("unreadable");
            println!("{}", out);
            continue;
        }
        let scored: Vec<(usize, f64)> = cands
            .iter()
            .map(|(t, r)| (*t, team_fit(&r.board.rows[*t..])))
            .collect();
        let best = (0..scored.len())
            .max_by(|&a, &b| scored[a].1.total_cmp(&scored[b].1))
            .unwrap();
        let (team, read) = &cands[best];
        let team = *team;
        out["team_size"] = serde_json::json!(team);
        out["team_fit"] = serde_json::json!(scored);
        out["pack"] = serde_json::json!(read.pack.as_str());
        out["pad_px"] = serde_json::json!(read.pad_px);
        out["status"] = serde_json::json!("read");

        // Portrait boxes in the image the reader matched: the board, or the
        // wide re-crop when the header was clipped.
        let pad = read.pad_px.unwrap_or(0);
        let bimg: DynamicImage = if pad > 0 && is_full {
            let x0 = cx.saturating_sub(pad);
            img.crop_imm(x0, cy, board.width() + (cx - x0), board.height())
        } else {
            board.clone()
        };
        let rgb = bimg.to_rgb8();
        let view = View::rgb(&rgb);
        let boxes: Vec<(u32, u32, u32, u32)> = match find_header(view) {
            Some(hdr) => find_rows(view, hdr, team)
                .into_iter()
                .map(|band| {
                    let b = portrait_box(hdr, band);
                    (b.0 as u32, b.1 as u32, b.2 as u32, b.3 as u32)
                })
                .collect(),
            None => Vec::new(),
        };

        let mut rows = Vec::new();
        for r in read.board.rows.iter().skip(team) {
            let slot = r.row - team + 1;
            let hero = r.accepted().map(|s| s.to_string());
            let class = format!("{:?}", r.class);
            let mut crop_name = None;
            if save_crops && let Some(&(x0, y0, x1, y1)) = boxes.get(r.row) {
                let x1 = x1.min(bimg.width());
                let y1 = y1.min(bimg.height());
                if x1 > x0 && y1 > y0 {
                    let name = format!("{stem}_enemy{slot}.png");
                    bimg.crop_imm(x0, y0, x1 - x0, y1 - y0)
                        .save(outdir.join(&name))
                        .unwrap();
                    crop_name = Some(name);
                }
            }
            rows.push(serde_json::json!({
                "slot": slot, "row": r.row, "hero": hero, "best": r.best, "second": r.second,
                "class": class, "score": r.score, "lead": r.lead, "suspect": r.suspect,
                "crop": crop_name
            }));
        }
        out["enemy"] = serde_json::json!(rows);
        println!("{}", out);
    }
}

/// Frame id: parent folder plus file stem, e.g. 20261110_202340_postgame_07.
fn frame_id(f: &str) -> String {
    let p = Path::new(f);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("frame");
    let parent = p
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if parent.is_empty() {
        stem.to_string()
    } else {
        format!("{parent}_{stem}")
    }
}
