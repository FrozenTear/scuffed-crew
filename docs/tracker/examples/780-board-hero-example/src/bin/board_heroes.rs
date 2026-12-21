use enemy_hero_example::shadow::heroes::*;
use image::DynamicImage;
use std::path::{Path, PathBuf};
use std::time::Duration;

// Research example for issue 780 (board hero reader). Box only.
//
// usage:
//   board_heroes <packroot> <outdir> [--crops] [--panel] <image.png>...
//
// Acceptance (design doc section 13), per board frame:
//   board gate: mean best-class score over the rows (fit) >= BOARD_MIN_FIT
//     0.75, else the frame is "not_board" and no slot of it is used.
//   slot gate: the tracker's own gate, score >= 0.65 and lead >= 0.10, and
//     the best class is a hero.
// Per game (frames are grouped by their parent folder, one folder per game
// in FrozenTear's daily captures):
//   frames  = board frames read for the slot
//   last    = hero of the last frame (in input order) where the slot passed
//   reads   = frames where the slot passed with that hero
//   decision: passed  = the slot passed on the last board frame of the game
//             retried = it did not, but passed on an earlier board frame
//             dropped = it never passed; hero is written as null
//   --panel: also read the career panel portrait right of the table
//     (HeroSet::read_panel) and report which own-team row it matches.
//
// For each full Tab or scoreboard image it runs the tracker's own portrait
// reader (shadow/heroes.rs at wip/0.7 62b3ab3b, HeroSet::read_frame) with the
// 10 Dec hero packs, and reports every row of the board: team (own = upper
// block, enemy = lower block), row within the team, hero and confidence.
//
// Privacy: the only pixels this program cuts out and writes are portrait
// boxes (portrait_box). It never cuts, decodes, stores or prints the name or
// BattleTag columns, and it never writes a full frame or board.
//
// Team size: the tracker's own team-size scan (frame/layout.rs scan_rows)
// samples the name strip, so it is not used here. The reader runs for team
// size 5 and 6, and the size whose rows match better on average is kept.
// On top of that, the enemy block is checked with the role-icon column only
// (role_block_fit): in a 6v6 read of a 5v5 board the sixth enemy row lands
// below the enemy block, in the legend strip, and has no role icon.

/// Board gate: lowest mean best-class score over rows for a frame to count
/// as a scoreboard. Measured: 35 non-board daily frames that still produced
/// rows had fit 0.39 to 0.65; real boards had fit >= 0.902 (labelled, 55
/// boards), >= 0.927 (daily 1440p, 133 boards), >= 0.935 (Hudson 1080p, 9)
/// and >= 0.804 (new1080, 15 boards with skull rows).
const BOARD_MIN_FIT: f64 = 0.75;
/// Slot gate, the tracker's MIN_SCORE / MIN_LEAD (shadow/heroes.rs).
const SLOT_MIN_SCORE: f32 = 0.65;
const SLOT_MIN_LEAD: f32 = 0.10;

struct FrameOut {
    game: String,
    order: usize,
    out: serde_json::Value,
    /// Per slot: (team, row, accepted hero on this frame, score)
    slots: Vec<(String, usize, Option<String>, f32)>,
    board: bool,
}

fn mean_score(rows: &[HeroRead]) -> f64 {
    if rows.is_empty() {
        return 0.0;
    }
    rows.iter().map(|r| (r.score.max(0.0)) as f64).sum::<f64>() / rows.len() as f64
}

/// Share of rows y in [top, bottom) where the role-icon column (the same
/// columns find_rows uses) is bright.
fn role_col_on(view: &image::RgbImage, hdr: (usize, usize, usize, usize), y0: usize, y1: usize) -> f64 {
    let (w, h) = (view.width() as usize, view.height() as usize);
    let hw = (hdr.1 - hdr.0) as f64;
    let a = (hdr.0 as f64 + 0.006 * hw) as usize;
    let b = ((hdr.0 as f64 + 0.026 * hw) as usize).min(w);
    if b <= a || y1 <= y0 {
        return 0.0;
    }
    let mut on = 0usize;
    let mut n = 0usize;
    for y in y0..y1.min(h) {
        let s: u32 = (a..b)
            .map(|x| {
                let [r, g, bl] = view.get_pixel(x as u32, y as u32).0;
                r.max(g).max(bl) as u32
            })
            .sum();
        if s as f64 / (b - a) as f64 > 60.0 {
            on += 1;
        }
        n += 1;
    }
    if n == 0 { 0.0 } else { on as f64 / n as f64 }
}

struct Attempt {
    team: usize,
    read: HeroFrameRead,
    fit: f64,
    /// Role-icon brightness of the last enemy row, relative to the row above.
    last_enemy_role: Option<f64>,
}

const USAGE: &str = "usage: board_heroes <packroot> <outdir> [--crops] [--panel] <image.png>...";

struct CliArgs {
    root: PathBuf,
    outdir: PathBuf,
    save_crops: bool,
    do_panel: bool,
    frames: Vec<String>,
}

enum ParseError {
    Help,
    Usage(String),
}

fn parse_args(args: &[String]) -> Result<CliArgs, ParseError> {
    let mut save_crops = false;
    let mut do_panel = false;
    let mut positional: Vec<String> = Vec::new();
    for arg in args.iter().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => return Err(ParseError::Help),
            "--crops" => save_crops = true,
            "--panel" => do_panel = true,
            s if s.starts_with("--") => {
                return Err(ParseError::Usage(format!("unknown option: {s}\n{USAGE}")));
            }
            _ => positional.push(arg.clone()),
        }
    }
    if positional.len() < 3 {
        return Err(ParseError::Usage(USAGE.to_string()));
    }
    let root = PathBuf::from(&positional[0]);
    let outdir = PathBuf::from(&positional[1]);
    let frames = positional[2..].to_vec();
    Ok(CliArgs { root, outdir, save_crops, do_panel, frames })
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cli = match parse_args(&a) {
        Ok(cli) => cli,
        Err(ParseError::Help) => {
            println!("{USAGE}");
            std::process::exit(0);
        }
        Err(ParseError::Usage(msg)) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };
    let root = cli.root.as_path();
    let outdir = cli.outdir;
    let save_crops = cli.save_crops;
    let do_panel = cli.do_panel;
    let mut results: Vec<FrameOut> = Vec::new();
    let frames = &cli.frames;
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
        let is_full = h >= 720 && w as f64 / h as f64 >= 1.7;
        let (cx, cy, board) = if is_full {
            let (x, y, cw, ch) =
                enemy_hero_example::ocr::preprocess::crop_scoreboard_rect(w, h);
            (x, y, img.crop_imm(x, y, cw, ch))
        } else {
            (0, 0, img.clone())
        };

        let mut attempts: Vec<Attempt> = Vec::new();
        let mut errs = Vec::new();
        for team in [5usize, 6usize] {
            match set.read_frame(&img, &board, team, Duration::from_secs(30)) {
                Ok(read) => {
                    let fit = mean_score(&read.board.rows);
                    let bimg = board_image(&img, &board, cx, cy, is_full, read.pad_px);
                    let rgb = bimg.to_rgb8();
                    let view = rgb.clone();
                    let last_enemy_role = find_header(View::rgb(&view)).and_then(|hdr| {
                        let bands = find_rows(View::rgb(&view), hdr, team);
                        if bands.len() != 2 * team {
                            return None;
                        }
                        let last = bands[2 * team - 1];
                        let prev = bands[2 * team - 2];
                        let p = role_col_on(&view, hdr, prev.0, prev.1);
                        let l = role_col_on(&view, hdr, last.0, last.1);
                        if p <= 0.0 { None } else { Some(l / p) }
                    });
                    attempts.push(Attempt { team, read, fit, last_enemy_role });
                }
                Err(e) => errs.push(format!("team{team}: {e}")),
            }
        }
        if attempts.is_empty() {
            out["status"] = serde_json::json!("unreadable");
            out["errors"] = serde_json::json!(errs);
            let game = game_id(f);
            results.push(FrameOut { game, order: results.len(), out, slots: Vec::new(), board: false });
            continue;
        }
        out["attempts"] = serde_json::json!(attempts
            .iter()
            .map(|t| serde_json::json!({"team": t.team, "fit": t.fit, "last_enemy_role": t.last_enemy_role}))
            .collect::<Vec<_>>());

        // Team size choice. A 6v6 read whose last enemy row has little role
        // icon compared with the row above is treated as a 5v5 board.
        let mut pick = (0..attempts.len())
            .max_by(|&i, &j| attempts[i].fit.total_cmp(&attempts[j].fit))
            .unwrap();
        let mut reason = "fit";
        if attempts[pick].team == 6 {
            if let Some(rel) = attempts[pick].last_enemy_role {
                if rel < 0.5 {
                    if let Some(i5) = attempts.iter().position(|t| t.team == 5) {
                        pick = i5;
                        reason = "role_block";
                    }
                }
            }
        }
        let att = &attempts[pick];
        let team = att.team;
        let read = &att.read;
        out["team_size"] = serde_json::json!(team);
        out["team_size_reason"] = serde_json::json!(reason);
        out["pack"] = serde_json::json!(read.pack.as_str());
        out["pad_px"] = serde_json::json!(read.pad_px);
        let is_board = att.fit >= BOARD_MIN_FIT;
        out["board_fit"] = serde_json::json!(att.fit);
        out["status"] = serde_json::json!(if is_board { "read" } else { "not_board" });

        let bimg = board_image(&img, &board, cx, cy, is_full, read.pad_px);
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
        for r in read.board.rows.iter() {
            let (team_name, row) = if r.row < team {
                ("own", r.row + 1)
            } else {
                ("enemy", r.row - team + 1)
            };
            let hero = r.accepted().map(|s| s.to_string());
            let class = format!("{:?}", r.class);
            let mut crop_name = None;
            if save_crops {
                if let Some(&(x0, y0, x1, y1)) = boxes.get(r.row) {
                    let x1 = x1.min(bimg.width());
                    let y1 = y1.min(bimg.height());
                    if x1 > x0 && y1 > y0 {
                        let name = format!("{stem}_{team_name}{row}.png");
                        bimg.crop_imm(x0, y0, x1 - x0, y1 - y0)
                            .save(outdir.join(&name))
                            .unwrap();
                        crop_name = Some(name);
                    }
                }
            }
            rows.push(serde_json::json!({
                "team": team_name, "row": row, "slot": r.row, "hero": hero,
                "best": r.best, "second": r.second, "class": class,
                "score": r.score, "lead": r.lead, "suspect": r.suspect, "crop": crop_name
            }));
        }
        out["slots"] = serde_json::json!(rows);
        let slot_reads: Vec<(String, usize, Option<String>, f32)> = read
            .board
            .rows
            .iter()
            .map(|r| {
                let (team_name, row) = if r.row < team {
                    ("own", r.row + 1)
                } else {
                    ("enemy", r.row - team + 1)
                };
                let ok = is_board
                    && r.score >= SLOT_MIN_SCORE
                    && r.lead >= SLOT_MIN_LEAD
                    && format!("{:?}", r.class) == "Hero";
                let hero = if ok { r.accepted().map(|s| s.to_string()) } else { None };
                (team_name.to_string(), row, hero, r.score)
            })
            .collect();
        if do_panel && is_full && is_board {
            out["panel"] = panel_check(&set, &img, &board, &slot_reads, &outdir, &stem, save_crops);
        }
        results.push(FrameOut { game: game_id(f), order: results.len(), out, slots: slot_reads, board: is_board });
    }
    finish(&mut results, &outdir);
}

/// The image the reader matched: the board, or the wide re-crop when the
/// header was clipped (same rule as HeroSet::read_frame).
fn board_image(
    img: &DynamicImage,
    board: &DynamicImage,
    cx: u32,
    cy: u32,
    is_full: bool,
    pad: Option<u32>,
) -> DynamicImage {
    match pad {
        Some(pad) if pad > 0 && is_full => {
            let x0 = cx.saturating_sub(pad);
            img.crop_imm(x0, cy, board.width() + (cx - x0), board.height())
        }
        _ => board.clone(),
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

/// Game id: the parent folder name (one folder per game in the daily captures).
fn game_id(f: &str) -> String {
    Path::new(f)
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

/// Career panel portrait (right of the table) as a cross-check for the own
/// row. Portrait pixels only: the panel box read_panel chose is saved as a
/// crop, nothing else from the panel.
fn panel_check(
    set: &HeroSet,
    img: &DynamicImage,
    board: &DynamicImage,
    slots: &[(String, usize, Option<String>, f32)],
    outdir: &Path,
    stem: &str,
    save_crops: bool,
) -> serde_json::Value {
    match set.read_panel(img, board, Duration::from_secs(30)) {
        Ok(p) => {
            let hero = p.accepted().map(|s| s.to_string());
            let mut crop = None;
            if save_crops {
                let (x0, y0, x1, y1) = p.box_px;
                let (x1, y1) = (x1.min(img.width() as usize), y1.min(img.height() as usize));
                if x1 > x0 && y1 > y0 {
                    let name = format!("{stem}_panel.png");
                    img.crop_imm(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
                        .save(outdir.join(&name))
                        .unwrap();
                    crop = Some(name);
                }
            }
            let rows: Vec<usize> = match &hero {
                Some(h) => slots
                    .iter()
                    .filter(|(t, _, hh, _)| t == "own" && hh.as_deref() == Some(h.as_str()))
                    .map(|(_, r, _, _)| *r)
                    .collect(),
                None => Vec::new(),
            };
            let check = if hero.is_none() {
                "panel_abstain"
            } else if rows.len() == 1 {
                "agree"
            } else if rows.len() > 1 {
                "agree_several_rows"
            } else {
                "disagree"
            };
            serde_json::json!({"hero": hero, "best": p.read.best, "score": p.read.score,
                "lead": p.read.lead, "own_rows": rows, "check": check, "crop": crop})
        }
        Err(e) => serde_json::json!({"error": e.to_string(), "check": "panel_error"}),
    }
}

/// Side label for `game_slots.csv`. When `--panel` uniquely identifies the
/// member's own row on a game's board frames, `own_player` marks that row and
/// `teammate` marks the remaining own-team rows (matching `teammate_heroes`:
/// 4 in 5v5, 5 in 6v6). Without `--panel` (or when it abstains/disagrees),
/// own-team rows are labelled `own_team`.
fn slot_side(team: &str, row: usize, own_row: Option<usize>) -> &'static str {
    if team == "enemy" {
        "enemy"
    } else if own_row == Some(row) {
        "own_player"
    } else if own_row.is_some() {
        "teammate"
    } else {
        "own_team"
    }
}

/// Per-game acceptance and output: reads.jsonl, board_slots.csv and game_slots.csv.
fn finish(results: &mut [FrameOut], outdir: &Path) {
    use std::collections::BTreeMap;
    // (game, team, row) -> list of (order, accepted hero)
    let mut seq: BTreeMap<(String, String, usize), Vec<(usize, Option<String>, f32)>> = BTreeMap::new();
    let mut own_row_by_game: BTreeMap<String, usize> = BTreeMap::new();
    for r in results.iter() {
        if !r.board {
            continue;
        }
        if r.out["panel"]["check"].as_str() == Some("agree") {
            if let Some(own_rows) = r.out["panel"]["own_rows"].as_array() {
                if own_rows.len() == 1 {
                    if let Some(row) = own_rows[0].as_u64() {
                        own_row_by_game.insert(r.game.clone(), row as usize);
                    }
                }
            }
        }
        for (t, row, hero, score) in &r.slots {
            seq.entry((r.game.clone(), t.clone(), *row))
                .or_default()
                .push((r.order, hero.clone(), *score));
        }
    }
    let mut summary: BTreeMap<(String, String, usize), serde_json::Value> = BTreeMap::new();
    for (k, v) in &seq {
        let frames = v.len();
        let last_ok = v.last().map(|x| x.1.is_some()).unwrap_or(false);
        let last_seen = v.iter().rev().find_map(|x| x.1.clone());
        let reads = match &last_seen {
            Some(h) => v.iter().filter(|x| x.1.as_ref() == Some(h)).count(),
            None => 0,
        };
        let conf = match &last_seen {
            Some(h) => v
                .iter()
                .filter(|x| x.1.as_ref() == Some(h))
                .map(|x| x.2)
                .fold(0.0f32, f32::max),
            None => 0.0,
        };
        let decision = if last_seen.is_none() {
            "dropped"
        } else if last_ok {
            "passed"
        } else {
            "retried"
        };
        summary.insert(
            k.clone(),
            serde_json::json!({"hero": last_seen, "confidence": conf, "reads": reads,
                "frames": frames, "decision": decision}),
        );
    }
    let mut csv = String::from(
        "frame,game,resolution,team_size,board_fit,team,row,frame_hero,score,lead,frame_slot,game_hero,confidence,reads,frames,decision,game_slot\n",
    );
    let mut jsonl = String::new();
    for r in results.iter_mut() {
        let team_size = r.out["team_size"].clone();
        let fit = r.out["board_fit"].as_f64().unwrap_or(0.0);
        let res = format!("{}x{}", r.out["w"], r.out["h"]);
        let frame = r.out["frame"].as_str().unwrap_or("").to_string();
        if let Some(slots) = r.out.get_mut("slots").and_then(|s| s.as_array_mut()) {
            for s in slots.iter_mut() {
                let t = s["team"].as_str().unwrap_or("").to_string();
                let row = s["row"].as_u64().unwrap_or(0) as usize;
                let fh = s["hero"].as_str().map(|x| x.to_string());
                let frame_slot = if !r.board {
                    "not_board"
                } else if fh.is_some() {
                    "passed"
                } else {
                    "below_gate"
                };
                s["frame_slot"] = serde_json::json!(frame_slot);
                let g = summary.get(&(r.game.clone(), t.clone(), row));
                let (gh, gc, gr, gf, gd) = match g {
                    Some(g) => (
                        g["hero"].as_str().unwrap_or("").to_string(),
                        format!("{:.2}", g["confidence"].as_f64().unwrap_or(0.0)),
                        g["reads"].to_string(),
                        g["frames"].to_string(),
                        g["decision"].as_str().unwrap_or("").to_string(),
                    ),
                    None => (String::new(), String::new(), String::new(), String::new(), "not_board".to_string()),
                };
                csv.push_str(&format!(
                    "{},{},{},{},{:.2},{},{},{},{:.2},{:.2},{},{},{},{},{},{},{}\n",
                    frame,
                    r.game,
                    res,
                    team_size,
                    fit,
                    t,
                    row,
                    fh.clone().unwrap_or_default(),
                    s["score"].as_f64().unwrap_or(0.0),
                    s["lead"].as_f64().unwrap_or(0.0),
                    frame_slot,
                    gh,
                    gc,
                    gr,
                    gf,
                    gd,
                    if t == "own" { "own_team" } else { "enemy_team" }
                ));
            }
        }
        jsonl.push_str(&r.out.to_string());
        jsonl.push('\n');
        println!("{}", r.out);
    }
    // Per-game slot table across all board rows. Each row carries its side
    // ("teammate" / "own_player" when --panel locates the own row, "own_team"
    // otherwise, and "enemy" for the lower block) so teammate_heroes slots
    // (own team minus the own row) are distinct from own-player and enemy rows.
    let mut gcsv = String::from("game,side,team,row,hero,confidence,reads,frames,decision\n");
    for ((g, t, row), v) in &summary {
        let side = slot_side(t, *row, own_row_by_game.get(g).copied());
        gcsv.push_str(&format!(
            "{},{},{},{},{},{:.2},{},{},{}\n",
            g,
            side,
            t,
            row,
            v["hero"].as_str().unwrap_or(""),
            v["confidence"].as_f64().unwrap_or(0.0),
            v["reads"],
            v["frames"],
            v["decision"].as_str().unwrap_or("")
        ));
    }
    std::fs::write(outdir.join("board_slots.csv"), csv).unwrap();
    std::fs::write(outdir.join("game_slots.csv"), gcsv).unwrap();
    std::fs::write(outdir.join("reads.jsonl"), jsonl).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn parse_args_rejects_missing_args_without_panicking() {
        assert!(matches!(parse_args(&s(&["board_heroes"])), Err(ParseError::Usage(_))));
        assert!(matches!(
            parse_args(&s(&["board_heroes", "/packs", "/out"])),
            Err(ParseError::Usage(_))
        ));
        assert!(matches!(
            parse_args(&s(&["board_heroes", "--help"])),
            Err(ParseError::Help)
        ));
    }

    #[test]
    fn parse_args_accepts_flags_and_frames() {
        let cli = parse_args(&s(&[
            "board_heroes",
            "/packs",
            "/out",
            "--crops",
            "--panel",
            "f1.png",
            "f2.png",
        ]))
        .ok()
        .expect("valid args");
        assert_eq!(cli.root, PathBuf::from("/packs"));
        assert_eq!(cli.outdir, PathBuf::from("/out"));
        assert!(cli.save_crops);
        assert!(cli.do_panel);
        assert_eq!(cli.frames, vec!["f1.png", "f2.png"]);
    }

    #[test]
    fn slot_side_distinguishes_teammates_own_player_and_enemy() {
        assert_eq!(slot_side("enemy", 1, Some(1)), "enemy");
        assert_eq!(slot_side("own", 1, Some(1)), "own_player");
        assert_eq!(slot_side("own", 2, Some(1)), "teammate");
        assert_eq!(slot_side("own", 2, None), "own_team");
    }

    #[test]
    fn finish_labels_side_and_rounds_confidence_to_two_decimals() {
        let dir = std::env::temp_dir().join(format!(
            "board_heroes_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut results = vec![FrameOut {
            game: "g1".to_string(),
            order: 0,
            out: serde_json::json!({
                "frame": "g1_f1",
                "w": 2560,
                "h": 1440,
                "team_size": 5,
                "board_fit": 0.946,
                "panel": {"check": "agree", "own_rows": [1]},
                "slots": [
                    {"team": "own", "row": 1, "hero": "wrecking-ball", "score": 0.956, "lead": 0.417},
                    {"team": "own", "row": 2, "hero": "ana", "score": 0.874, "lead": 0.312},
                    {"team": "enemy", "row": 1, "hero": "mercy", "score": 0.918, "lead": 0.504}
                ]
            }),
            slots: vec![
                ("own".to_string(), 1, Some("wrecking-ball".to_string()), 0.956),
                ("own".to_string(), 2, Some("ana".to_string()), 0.874),
                ("enemy".to_string(), 1, Some("mercy".to_string()), 0.918),
            ],
            board: true,
        }];

        finish(&mut results, &dir);

        let gcsv = std::fs::read_to_string(dir.join("game_slots.csv")).unwrap();
        let glines: Vec<&str> = gcsv.lines().collect();
        assert_eq!(glines[0], "game,side,team,row,hero,confidence,reads,frames,decision");
        assert!(glines.contains(&"g1,enemy,enemy,1,mercy,0.92,1,1,passed"));
        assert!(glines.contains(&"g1,own_player,own,1,wrecking-ball,0.96,1,1,passed"));
        assert!(glines.contains(&"g1,teammate,own,2,ana,0.87,1,1,passed"));

        let bcsv = std::fs::read_to_string(dir.join("board_slots.csv")).unwrap();
        assert!(bcsv.contains("g1_f1,g1,2560x1440,5,0.95,own,2,ana,0.87,0.31,passed,ana,0.87,1,1,passed,own_team"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
