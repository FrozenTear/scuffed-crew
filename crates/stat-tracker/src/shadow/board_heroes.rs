//! Tab board hero reader (`board-v1`).
//!
//! One scoreboard in, one slot list out. Every slot is the portrait box of
//! that row and nothing else: the name strip and BattleTag column are never
//! cut. Team size is chosen by running the portrait matcher at 5 and at 6
//! and keeping the higher mean score. A 6v6 winner whose last enemy row has
//! little role-icon brightness next to the row above is read as 5v5. That
//! check uses the role-icon column only.
//!
//! A full frame is cut once per team size. The 5v5 attempt gets the bottom
//! pad. The 6v6 attempt stays on the unpadded scoreboard crop, so the enemy
//! block still ends on the image edge and keeps team 1's pitch. A saved
//! scoreboard crop, such as 1664x1007, is read as it is. A portrait that
//! still hangs off the bottom of that crop keeps the full square's scale.

use std::time::Duration;

use image::{DynamicImage, RgbImage};
use serde::Serialize;

use super::heroes::{HeroFrameRead, HeroRead, HeroSet, RowClass, View, find_header, find_rows};

/// Identifies this reader. Bump when a change can move a slot.
pub const BOARD_HERO_RECOGNIZER_ID: &str = "board-v1";

/// Mean best-class score a frame needs before its slots are returned.
/// Measured gap: non-boards that still produced rows sat at 0.65 and below,
/// real boards at 0.804 and above.
pub const BOARD_MIN_FIT: f32 = 0.75;

/// Last enemy row's role-icon brightness, divided by the row above. Below
/// this, the sixth row is the legend strip under a 5v5 block.
const ROLE_LEGEND_RATIO: f32 = 0.5;

const READ_BUDGET: Duration = Duration::from_secs(30);

/// Which block a slot sits in. Own is the upper block, enemy the lower.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BoardTeam {
    Own,
    Enemy,
}

/// What the portrait box was accepted as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BoardSlotState {
    Hero,
    Skull,
    Placeholder,
    Empty,
    /// Best class missed [`super::heroes::MIN_SCORE`] or [`super::heroes::MIN_LEAD`].
    Unknown,
}

/// One row of one team.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardSlotRead {
    pub team: BoardTeam,
    /// 1 to `team_size`, top to bottom inside the team. Enemy rows start at 1 again.
    pub row: u8,
    /// Hero key when [`state`](Self::state) is [`BoardSlotState::Hero`].
    pub hero: Option<String>,
    pub state: BoardSlotState,
    /// Best-class score, 0 to 1.
    pub confidence: f32,
    /// Best score minus second best score.
    pub lead: f32,
    /// Best class before the gate: a hero key, or `skull`, `placeholder`, `empty`.
    pub best_class: String,
}

/// One board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardHeroRead {
    pub reader: &'static str,
    pub team_size: u8,
    pub pack: String,
    pub fit_score: f32,
    pub slots: Vec<BoardSlotRead>,
}

struct Attempt {
    team: usize,
    read: HeroFrameRead,
    fit: f32,
    /// Role-icon brightness of enemy row `team` relative to the row above.
    role: Option<f32>,
}

/// Read every slot on `img`.
///
/// `img` is a full frame or a scoreboard crop. `None` when the frame has no
/// board (no header, no rows, or mean score under [`BOARD_MIN_FIT`]).
pub fn read_board_heroes(img: &RgbImage, set: &HeroSet) -> Option<BoardHeroRead> {
    let owned = DynamicImage::ImageRgb8(img.clone());
    if is_saved_scoreboard_crop(img.width(), img.height())
        || !looks_like_desktop_frame(img.width(), img.height())
    {
        // A saved scoreboard crop, or a hand crop / synthetic board. Both
        // team sizes see this image. It is not cut again.
        return read_attempts(None, |_| owned.clone(), set);
    }
    // Full frame. Each attempt gets the crop for that team size. Team 6
    // stays unpadded: the 5v5 bottom pad lets bright pixels under the enemy
    // block move its pitch, and enemy row 6 scores fall through the gate.
    read_attempts(Some(&owned), |team| full_frame_board(&owned, team), set)
}

/// Scoreboard cut for one team-size attempt on a full frame.
fn full_frame_board(frame: &DynamicImage, team: usize) -> DynamicImage {
    let board = crate::ocr::preprocess::crop_scoreboard_for(frame, team);
    #[cfg(test)]
    FULL_FRAME_CROP_H.with(|heights| heights.borrow_mut().push(board.height()));
    board
}

#[cfg(test)]
thread_local! {
    static FULL_FRAME_CROP_H: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn read_attempts(
    frame: Option<&DynamicImage>,
    board_for: impl Fn(usize) -> DynamicImage,
    set: &HeroSet,
) -> Option<BoardHeroRead> {
    let mut attempts = Vec::with_capacity(2);
    for team in [5usize, 6] {
        let board = board_for(team);
        let read = match frame {
            Some(frame) => set.read_frame(frame, &board, team, READ_BUDGET).ok(),
            None => set.read_board(&board, team, READ_BUDGET).ok(),
        };
        let Some(read) = read else { continue };
        if read.board.rows.len() != team * 2 {
            continue;
        }
        let matched = matched_rgb(frame, &board, read.pad_px);
        let role = if team == 6 {
            last_enemy_role_ratio(&matched, team)
        } else {
            None
        };
        let fit = mean_fit(&read.board.rows);
        attempts.push(Attempt {
            team,
            read,
            fit,
            role,
        });
    }
    let best = pick_attempt(&attempts)?;
    gated_board_read(best.fit, label(best))
}

/// Mean score under [`BOARD_MIN_FIT`] is no board.
fn gated_board_read(fit: f32, read: BoardHeroRead) -> Option<BoardHeroRead> {
    (fit >= BOARD_MIN_FIT).then_some(read)
}

/// Higher mean score wins. A 6v6 winner whose last enemy role icon is under
/// [`ROLE_LEGEND_RATIO`] of the row above loses to the 5v5 read, when there
/// is one.
fn pick_attempt(attempts: &[Attempt]) -> Option<&Attempt> {
    let best = (0..attempts.len()).max_by(|&i, &j| attempts[i].fit.total_cmp(&attempts[j].fit))?;
    let mut i = best;
    if attempts[i].team == 6
        && attempts[i].role.is_some_and(|r| r < ROLE_LEGEND_RATIO)
        && let Some(i5) = attempts.iter().position(|a| a.team == 5)
    {
        i = i5;
    }
    Some(&attempts[i])
}

fn label(best: &Attempt) -> BoardHeroRead {
    let team_size = best.team;
    let slots = best
        .read
        .board
        .rows
        .iter()
        .enumerate()
        .map(|(i, row)| slot_read(team_size, i, row))
        .collect();
    BoardHeroRead {
        reader: BOARD_HERO_RECOGNIZER_ID,
        team_size: team_size as u8,
        pack: best.read.pack.as_str().to_string(),
        fit_score: best.fit,
        slots,
    }
}

fn slot_read(team_size: usize, index: usize, row: &HeroRead) -> BoardSlotRead {
    let (team, n) = if index < team_size {
        (BoardTeam::Own, index + 1)
    } else {
        (BoardTeam::Enemy, index - team_size + 1)
    };
    let (state, hero) = match row.class {
        RowClass::Hero if !row.suspect => match row.hero.clone() {
            Some(hero) => (BoardSlotState::Hero, Some(hero)),
            None => (BoardSlotState::Unknown, None),
        },
        RowClass::Skull if !row.suspect => (BoardSlotState::Skull, None),
        RowClass::Placeholder if !row.suspect => (BoardSlotState::Placeholder, None),
        RowClass::Empty if !row.suspect => (BoardSlotState::Empty, None),
        _ => (BoardSlotState::Unknown, None),
    };
    debug_assert!(state != BoardSlotState::Hero || hero.is_some());
    debug_assert!(state == BoardSlotState::Hero || hero.is_none());
    BoardSlotRead {
        team,
        row: n as u8,
        hero,
        state,
        confidence: row.score,
        lead: row.lead,
        best_class: row.best.trim_start_matches('?').to_string(),
    }
}

fn mean_fit(rows: &[HeroRead]) -> f32 {
    if rows.is_empty() {
        return 0.0;
    }
    rows.iter().map(|r| r.score.max(0.0)).sum::<f32>() / rows.len() as f32
}

/// The pixels the matcher used. A clipped header is re-cut wider, and a 5v5
/// bottom pad on that re-cut has to stay, or the role column is not the one
/// the rows were split on.
fn matched_rgb(frame: Option<&DynamicImage>, board: &DynamicImage, pad: Option<u32>) -> RgbImage {
    match (frame, pad) {
        (Some(frame), Some(pad)) => {
            let (_, _, _, ch) =
                crate::ocr::preprocess::crop_scoreboard_rect(frame.width(), frame.height());
            let bottom = board.height().saturating_sub(ch);
            crate::shadow::heroes::hero_crop_bottom(frame, pad, bottom).to_rgb8()
        }
        _ => board.to_rgb8(),
    }
}

/// `w` x `h` is the scoreboard crop of some 16:9 frame, with or without the
/// 5v5 bottom pad. A full 16:9 frame is not.
fn is_saved_scoreboard_crop(w: u32, h: u32) -> bool {
    if h < 200 || w < 200 {
        return false;
    }
    // Unpadded guess, plus a second guess that treats `h` as a padded 5v5
    // crop (about 7 px at 1440p, scaled). The +-48 window alone misses a
    // padded crop once the frame is taller than about 6900 px.
    let guesses = [
        (h as f64 / 0.70).round() as i32,
        ((h as f64 - 7.0 * (h as f64 / 0.70) / 1440.0) / 0.70).round() as i32,
    ];
    for guess in guesses {
        for df in -48..=48 {
            let fh = guess + df;
            if fh < 480 {
                continue;
            }
            let fh = fh as u32;
            let fw = (fh as f64 * 16.0 / 9.0).round() as u32;
            if crate::ocr::preprocess::is_frame_scoreboard_crop(fw, fh, w, h) {
                return true;
            }
        }
    }
    false
}

fn looks_like_desktop_frame(w: u32, h: u32) -> bool {
    h >= 700 && w as f64 / f64::from(h) >= 1.55
}

/// Share of rows in `[y0, y1)` whose role-icon column is bright. The x range
/// is the one [`find_rows`] uses. Nothing to the right of it is read.
fn role_col_on(img: &RgbImage, hdr: (usize, usize, usize, usize), y0: usize, y1: usize) -> f32 {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let Some((a, b)) = role_span(w, hdr) else {
        return 0.0;
    };
    if y1 <= y0 {
        return 0.0;
    }
    let mut on = 0usize;
    let mut n = 0usize;
    for y in y0..y1.min(h) {
        let mut s = 0u32;
        for x in a..b {
            let p = img.get_pixel(x as u32, y as u32).0;
            s += u32::from(p[0].max(p[1]).max(p[2]));
        }
        if s as f32 / (b - a) as f32 > 60.0 {
            on += 1;
        }
        n += 1;
    }
    if n == 0 { 0.0 } else { on as f32 / n as f32 }
}

fn role_span(img_w: usize, hdr: (usize, usize, usize, usize)) -> Option<(usize, usize)> {
    let hw = (hdr.1 - hdr.0) as f64;
    let a = (hdr.0 as f64 + 0.006 * hw) as usize;
    let b = ((hdr.0 as f64 + 0.026 * hw) as usize).min(img_w);
    (b > a).then_some((a, b))
}

fn last_enemy_role_ratio(img: &RgbImage, team: usize) -> Option<f32> {
    if team < 2 {
        return None;
    }
    let view = View::rgb(img);
    let hdr = find_header(view)?;
    let bands = find_rows(view, hdr, team);
    if bands.len() != team * 2 {
        return None;
    }
    let prev = bands[team * 2 - 2];
    let last = bands[team * 2 - 1];
    let above = role_col_on(img, hdr, prev.0, prev.1);
    if above <= 0.0 {
        return None;
    }
    Some(role_col_on(img, hdr, last.0, last.1) / above)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shadow::heroes::{MIN_LEAD, MIN_SCORE, passes_gate, portrait_box};
    use crate::shadow::tests_fixtures::heroes::{PURPLE, YELLOW, board, portrait, template_dir};
    use image::{Rgb, Rgba};

    fn load(ids: &[u32]) -> (tempfile::TempDir, HeroSet) {
        let dir = template_dir(ids);
        let set = HeroSet::load_dirs(Some(dir.path()), None, None).expect("pack");
        (dir, set)
    }

    fn assert_labels(read: &BoardHeroRead, team_size: u8, ids: &[u32]) {
        assert_eq!(read.reader, BOARD_HERO_RECOGNIZER_ID);
        assert_eq!(read.team_size, team_size);
        assert_eq!(read.pack, "heroes-v1");
        assert!(read.fit_score >= BOARD_MIN_FIT, "{}", read.fit_score);
        assert_eq!(read.slots.len(), usize::from(team_size) * 2);
        for (i, slot) in read.slots.iter().enumerate() {
            let (team, row) = if i < usize::from(team_size) {
                (BoardTeam::Own, i + 1)
            } else {
                (BoardTeam::Enemy, i - usize::from(team_size) + 1)
            };
            assert_eq!((slot.team, usize::from(slot.row)), (team, row), "{slot:?}");
            let want = format!("hero-{}", ids[i]);
            assert_eq!(slot.state, BoardSlotState::Hero, "{slot:?}");
            assert_eq!(slot.hero.as_deref(), Some(want.as_str()), "{slot:?}");
            assert_eq!(slot.best_class, want);
            assert!(
                slot.confidence >= MIN_SCORE && slot.lead >= MIN_LEAD,
                "{slot:?}"
            );
        }
    }

    #[test]
    fn five_and_six_label_own_then_enemy_from_row_one() {
        let ids5: Vec<u32> = (1..=10).collect();
        let (_d5, set5) = load(&ids5);
        let img5 = board(&ids5, 5, 88, [PURPLE, YELLOW]);
        let read5 = read_board_heroes(&img5, &set5).expect("5v5");
        assert_labels(&read5, 5, &ids5);

        let ids6: Vec<u32> = (1..=12).collect();
        let (_d6, set6) = load(&ids6);
        let img6 = board(&ids6, 6, 76, [YELLOW, PURPLE]);
        let read6 = read_board_heroes(&img6, &set6).expect("6v6");
        assert_labels(&read6, 6, &ids6);
    }

    #[test]
    fn specials_and_below_gate_slots_name_no_hero() {
        let dir = template_dir(&[1, 2, 3, 4]);
        std::fs::create_dir(dir.path().join("special")).unwrap();
        portrait(500, 74, Some(YELLOW))
            .save(dir.path().join("special/placeholder_01.png"))
            .unwrap();
        portrait(501, 74, Some(PURPLE))
            .save(dir.path().join("special/skull_01.png"))
            .unwrap();
        portrait(502, 74, Some([20, 110, 120]))
            .save(dir.path().join("special/empty_01.png"))
            .unwrap();
        let set = HeroSet::load_dirs(Some(dir.path()), None, None).unwrap();
        // Own rows: three heroes and one icon the pack does not have.
        // Enemy rows: placeholder, skull, empty, then a hero.
        let ids = [1, 2, 3, 900, 500, 501, 502, 4, 1, 2];
        let img = board(&ids, 5, 88, [PURPLE, YELLOW]);
        let read = read_board_heroes(&img, &set).expect("board");
        assert_eq!(read.team_size, 5);
        let slots = &read.slots;
        assert_eq!(slots[0].hero.as_deref(), Some("hero-1"));
        assert_eq!(slots[3].state, BoardSlotState::Unknown);
        assert!(slots[3].hero.is_none(), "{:?}", slots[3]);
        for (i, state) in [
            (4, BoardSlotState::Placeholder),
            (5, BoardSlotState::Skull),
            (6, BoardSlotState::Empty),
        ] {
            assert_eq!(slots[i].state, state, "{:?}", slots[i]);
            assert!(slots[i].hero.is_none(), "{:?}", slots[i]);
            assert_ne!(slots[i].best_class, "hero-1");
        }
        assert!(
            slots
                .iter()
                .all(|s| s.state != BoardSlotState::Hero || s.hero.is_some())
        );
        assert!(slots.iter().all(|s| match s.state {
            BoardSlotState::Hero => s.hero.is_some(),
            _ => s.hero.is_none(),
        }));
    }

    #[test]
    fn role_icon_guard_is_half_and_ignores_the_name_side() {
        // The threshold itself: 6 can fit better and still lose.
        let gate = |role: Option<f32>, fit6: f32, fit5: f32| {
            let attempts = [
                Attempt {
                    team: 6,
                    read: dummy_read(),
                    fit: fit6,
                    role,
                },
                Attempt {
                    team: 5,
                    read: dummy_read(),
                    fit: fit5,
                    role: None,
                },
            ];
            pick_attempt(&attempts).map(|a| a.team)
        };
        assert_eq!(gate(Some(0.49), 0.90, 0.80), Some(5));
        assert_eq!(gate(Some(0.50), 0.90, 0.80), Some(6));
        assert_eq!(gate(None, 0.90, 0.80), Some(6));
        assert_eq!(gate(Some(0.10), 0.70, 0.91), Some(5));

        let ids: Vec<u32> = (1..=12).collect();
        let (_dir, set) = load(&ids);
        let mut img = board(&ids, 6, 76, [PURPLE, YELLOW]);
        let ratio = last_enemy_role_ratio(&img, 6).expect("ratio");
        assert!(ratio >= ROLE_LEGEND_RATIO, "intact 6v6 role ratio {ratio}");
        let read = read_board_heroes(&img, &set).expect("6v6");
        assert_eq!(read.team_size, 6);

        let view = View::rgb(&img);
        let hdr = find_header(view).unwrap();
        let bands = find_rows(view, hdr, 6);
        let last = bands[11];
        let (a, b) = role_span(img.width() as usize, hdr).unwrap();
        let portrait_right = portrait_box(hdr, last).2;
        assert!(
            portrait_right > b,
            "portrait should sit to the right of the role icon"
        );
        for y in last.0..last.1.min(img.height() as usize) {
            for x in a..b {
                img.put_pixel(x as u32, y as u32, Rgb([0, 0, 0]));
            }
            // Where a name would be: bright, and still not part of the check.
            for x in portrait_right..img.width() as usize {
                img.put_pixel(x as u32, y as u32, Rgb([240, 240, 240]));
            }
        }
        let ratio = last_enemy_role_ratio(&img, 6).expect("dark role");
        assert!(
            ratio < ROLE_LEGEND_RATIO,
            "name-side white must not lift the role ratio ({ratio})"
        );
        let fit6 = mean_fit(
            &set.read_board(&DynamicImage::ImageRgb8(img.clone()), 6, READ_BUDGET)
                .unwrap()
                .board
                .rows,
        );
        let fit5 = mean_fit(
            &set.read_board(&DynamicImage::ImageRgb8(img.clone()), 5, READ_BUDGET)
                .unwrap()
                .board
                .rows,
        );
        assert!(
            fit6 > fit5,
            "6 should still fit better ({fit6} vs {fit5}) so the guard is the decider"
        );
        let read6 = set
            .read_board(&DynamicImage::ImageRgb8(img.clone()), 6, READ_BUDGET)
            .unwrap();
        let read5 = set
            .read_board(&DynamicImage::ImageRgb8(img.clone()), 5, READ_BUDGET)
            .unwrap();
        let attempts = [
            Attempt {
                team: 6,
                read: read6,
                fit: fit6,
                role: Some(ratio),
            },
            Attempt {
                team: 5,
                read: read5,
                fit: fit5,
                role: None,
            },
        ];
        assert_eq!(pick_attempt(&attempts).map(|a| a.team), Some(5));
        // A 5-split of a 6-row board can miss the board gate. Either way the
        // reader must not keep team size 6 once that role icon is gone.
        let read = read_board_heroes(&img, &set);
        assert_ne!(read.as_ref().map(|r| r.team_size), Some(6));
        if let Some(read) = read {
            assert_eq!(read.team_size, 5);
            assert_eq!(read.slots.len(), 10);
            assert!(read.slots.iter().take(5).all(|s| s.team == BoardTeam::Own));
            assert!(
                read.slots
                    .iter()
                    .skip(5)
                    .all(|s| s.team == BoardTeam::Enemy)
            );
            assert!(read.slots.iter().all(|s| (1..=5).contains(&s.row)));
        }
    }

    fn dummy_read() -> HeroFrameRead {
        HeroFrameRead {
            board: super::super::heroes::HeroBoard {
                rows: Vec::new(),
                elapsed_us: 0,
            },
            pack: super::super::heroes::HeroPack::V1,
            pad_px: None,
        }
    }

    #[test]
    fn a_bottom_clipped_portrait_keeps_its_scale_and_its_hero() {
        // Horizontal bars against vertical bars. Stretching the clipped
        // portrait up to a square moves the bar pitch and the score falls
        // away from the unclipped read.
        let dir = tempfile::tempdir().unwrap();
        let side = {
            let probe = board(
                &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
                6,
                76,
                [PURPLE, YELLOW],
            );
            let hdr = find_header(View::rgb(&probe)).unwrap();
            let band = find_rows(View::rgb(&probe), hdr, 6)[0];
            let (x0, _, x1, _) = portrait_box(hdr, band);
            (x1 - x0) as u32
        };
        let horizontal = bars(side, true);
        let vertical = bars(side, false);
        horizontal.save(dir.path().join("hero-1.png")).unwrap();
        vertical.save(dir.path().join("hero-2.png")).unwrap();
        let set = HeroSet::load_dirs(Some(dir.path()), None, None).unwrap();

        let mut img = board(&[1; 12], 6, 76, [PURPLE, YELLOW]);
        paint_bars(&mut img, 6, &horizontal);
        let full = read_board_heroes(&img, &set).expect("full");
        let full_last = full.slots.last().unwrap();
        assert_eq!(full_last.hero.as_deref(), Some("hero-1"));
        assert!(full_last.confidence >= 0.90, "{full_last:?}");

        let hdr = find_header(View::rgb(&img)).unwrap();
        let last = find_rows(View::rgb(&img), hdr, 6)[11];
        let y1 = portrait_box(hdr, last).3;
        let cut = 10usize;
        assert!(y1 > cut + 8, "portrait {y1} too short to cut {cut} px");
        let cropped =
            image::imageops::crop_imm(&img, 0, 0, img.width(), (y1 - cut) as u32).to_image();
        // The box really does hang off this image: that is the squash case.
        let cropped_hdr = find_header(View::rgb(&cropped)).unwrap();
        let cropped_last = find_rows(View::rgb(&cropped), cropped_hdr, 6)[11];
        let cropped_y1 = portrait_box(cropped_hdr, cropped_last).3;
        assert!(
            cropped_y1 > cropped.height() as usize,
            "expected the portrait to hang off the crop ({cropped_y1} vs {})",
            cropped.height()
        );
        let hung = cropped_y1 - cropped.height() as usize;
        assert!((6..=16).contains(&hung), "hung by {hung} px");

        let clipped = read_board_heroes(&cropped, &set).expect("clipped");
        assert_eq!(clipped.team_size, 6);
        let last = clipped.slots.last().unwrap();
        assert_eq!(last.team, BoardTeam::Enemy);
        assert_eq!(last.row, 6);
        assert_eq!(last.state, BoardSlotState::Hero);
        assert_eq!(last.hero.as_deref(), Some("hero-1"), "{last:?}");
        assert!(
            last.confidence >= MIN_SCORE && last.lead >= MIN_LEAD,
            "{last:?}"
        );
        assert!(
            (full_last.confidence - last.confidence).abs() < 0.08,
            "clipped score {} drifted from unclipped {}",
            last.confidence,
            full_last.confidence
        );
        assert!(passes_gate(last.confidence, last.lead));
    }

    #[test]
    fn a_clipped_special_slot_does_not_become_a_hero() {
        let dir = template_dir(&[1, 2, 3, 4, 5, 6]);
        std::fs::create_dir(dir.path().join("special")).unwrap();
        portrait(501, 74, Some(PURPLE))
            .save(dir.path().join("special/skull_01.png"))
            .unwrap();
        let set = HeroSet::load_dirs(Some(dir.path()), None, None).unwrap();
        let mut ids = [1, 2, 3, 4, 5, 6, 1, 2, 3, 4, 5, 6];
        ids[11] = 501;
        let img = board(&ids, 6, 76, [PURPLE, YELLOW]);
        let hdr = find_header(View::rgb(&img)).unwrap();
        let last = find_rows(View::rgb(&img), hdr, 6)[11];
        let y1 = portrait_box(hdr, last).3;
        let cropped =
            image::imageops::crop_imm(&img, 0, 0, img.width(), (y1 - 10) as u32).to_image();
        let read = read_board_heroes(&cropped, &set).expect("clipped skull board");
        let slot = read.slots.last().unwrap();
        assert_eq!(slot.team, BoardTeam::Enemy);
        assert_eq!(slot.row, 6);
        assert!(slot.hero.is_none(), "{slot:?}");
        assert_ne!(slot.state, BoardSlotState::Hero, "{slot:?}");
    }

    #[test]
    fn a_full_frame_crop_keeps_the_bottom_of_enemy_row_six() {
        let ids: Vec<u32> = (1..=12).collect();
        let (_dir, set) = load(&ids);
        // Pitch 57 keeps the whole table short enough to sit inside a 1440p
        // crop with only the last portrait hanging past the unpadded bottom.
        let board_img = board(&ids, 6, 57, [PURPLE, YELLOW]);
        let hdr = find_header(View::rgb(&board_img)).unwrap();
        let last = find_rows(View::rgb(&board_img), hdr, 6)[11];
        let (px0, py0, px1, py1) = portrait_box(hdr, last);
        // Hang the last portrait 6 px past the unpadded 1440p crop. The 6v6
        // attempt stays on that unpadded crop, so the portrait is clipped
        // and the scale-preserving match has to name it. The 5v5 pad would
        // include the pixel, and that taller crop is not used for 6v6.
        let board_img =
            image::imageops::crop_imm(&board_img, 0, 0, board_img.width(), py1 as u32).to_image();
        let (cx, cy, cw, ch) = crate::ocr::preprocess::crop_scoreboard_rect(2560, 1440);
        assert_eq!((cw, ch), (1664, 1007));
        let overhang = 6u32;
        let top = cy + ch + overhang - board_img.height();
        assert!(
            top >= cy && top + 30 < cy + ch * 3 / 5,
            "header at {top}, crop top {cy}, board height {}",
            board_img.height()
        );
        let left = cx + 80;
        let mut frame = RgbImage::from_pixel(2560, 1440, Rgb([12, 14, 24]));
        image::imageops::overlay(&mut frame, &board_img, left as i64, top as i64);
        let sample_x = left + px0 as u32 + (px1 - px0) as u32 / 2;
        let sample_y = top + py0 as u32 + (py1 - py0) as u32 - 1;
        assert!(
            sample_y >= cy + ch,
            "sample y {sample_y} is inside the unpadded crop"
        );
        assert!(
            sample_y < cy + ch + 7,
            "sample y {sample_y} is past the bottom pad"
        );
        let color = *frame.get_pixel(sample_x, sample_y);

        let short =
            crate::ocr::preprocess::crop_scoreboard(&DynamicImage::ImageRgb8(frame.clone()));
        assert_eq!(short.height(), 1007);
        assert!(
            sample_y - cy >= short.height(),
            "unpadded crop must drop the pixel"
        );
        let tall =
            crate::ocr::preprocess::crop_scoreboard_for(&DynamicImage::ImageRgb8(frame.clone()), 5);
        assert!(tall.height() > short.height());
        assert_eq!(
            tall.to_rgb8().get_pixel(sample_x - cx, sample_y - cy),
            &color
        );

        let read = read_board_heroes(&frame, &set).expect("full frame");
        assert_eq!(read.team_size, 6);
        assert_eq!(read.slots.len(), 12);
        let last = read.slots.last().unwrap();
        assert_eq!((last.team, last.row), (BoardTeam::Enemy, 6));
        assert_eq!(last.hero.as_deref(), Some("hero-12"), "{last:?}");

        let saved = short.to_rgb8();
        assert!(is_saved_scoreboard_crop(saved.width(), saved.height()));
        let from_crop = read_board_heroes(&saved, &set).expect("1664x1007 crop");
        assert_eq!(from_crop.team_size, 6);
        assert_eq!(
            from_crop.slots.last().unwrap().hero.as_deref(),
            Some("hero-12"),
            "{:?}",
            from_crop.slots.last()
        );
    }

    #[test]
    fn a_full_frame_crops_each_team_size_on_its_own() {
        // The 6v6 attempt must not inherit the 5v5 bottom pad. That pad is
        // what let bright pixels under the enemy block move its pitch.
        let (_dir, set) = load(&[1, 2, 3, 4, 5]);
        for (w, h) in [(2560u32, 1440u32), (1920, 1080)] {
            let (_, _, cw, ch) = crate::ocr::preprocess::crop_scoreboard_rect(w, h);
            let (_, _, _, ch5) = crate::ocr::preprocess::crop_scoreboard_rect_for(w, h, 5);
            assert!(ch5 > ch, "{w}x{h}");
            FULL_FRAME_CROP_H.with(|heights| heights.borrow_mut().clear());
            let img = RgbImage::new(w, h);
            assert!(read_board_heroes(&img, &set).is_none(), "{w}x{h}");
            let got = FULL_FRAME_CROP_H.with(|heights| heights.borrow().clone());
            assert_eq!(
                got,
                vec![ch5, ch],
                "{w}x{h}: attempts must be 5 then 6, and 6 stays {cw}x{ch}"
            );
        }
    }

    #[test]
    fn saved_scoreboard_crops_are_not_cut_again() {
        for (fw, fh) in [(2560u32, 1440u32), (1920, 1080), (3840, 2160)] {
            let (_, _, w, h) = crate::ocr::preprocess::crop_scoreboard_rect(fw, fh);
            let (_, _, _, h5) = crate::ocr::preprocess::crop_scoreboard_rect_for(fw, fh, 5);
            assert!(is_saved_scoreboard_crop(w, h), "{fw}x{fh} crop {w}x{h}");
            assert!(is_saved_scoreboard_crop(w, h5), "{fw}x{fh} padded {w}x{h5}");
            assert!(!is_saved_scoreboard_crop(fw, fh), "{fw}x{fh} frame");
        }
        assert!(is_saved_scoreboard_crop(1664, 1007));
        assert!(!is_saved_scoreboard_crop(1664, 900));
        // A padded 5v5 crop of a tall 16:9 frame used to fall outside +-48.
        let (_, _, w, h5) = crate::ocr::preprocess::crop_scoreboard_rect_for(12480, 7020, 5);
        assert!(is_saved_scoreboard_crop(w, h5), "7020p padded {w}x{h5}");
    }

    #[test]
    fn board_min_fit_gate_keeps_0_75_and_drops_0_74() {
        let read = BoardHeroRead {
            reader: BOARD_HERO_RECOGNIZER_ID,
            team_size: 5,
            pack: "heroes-v1".into(),
            fit_score: 0.75,
            slots: Vec::new(),
        };
        assert!(gated_board_read(0.74, read.clone()).is_none());
        assert!(gated_board_read(0.75, read).is_some());
    }

    fn bars(side: u32, horizontal: bool) -> image::RgbaImage {
        let mut img = image::RgbaImage::new(side, side);
        for y in 0..side {
            for x in 0..side {
                let on = if horizontal {
                    (y / 3) % 2 == 0
                } else {
                    (x / 3) % 2 == 0
                };
                let c = if on { 235 } else { 15 };
                let b = if horizontal { 200 } else { 40 };
                img.put_pixel(x, y, Rgba([c, c, b, 255]));
            }
        }
        img
    }

    fn paint_bars(img: &mut RgbImage, team: usize, icon: &image::RgbaImage) {
        let hdr = find_header(View::rgb(img)).unwrap();
        for band in find_rows(View::rgb(img), hdr, team) {
            let (x0, y0, x1, _) = portrait_box(hdr, band);
            let side = (x1 - x0) as u32;
            let icon = if icon.width() == side {
                icon.clone()
            } else {
                image::imageops::resize(icon, side, side, image::imageops::FilterType::Nearest)
            };
            for (x, y, px) in icon.enumerate_pixels() {
                let (xx, yy) = (x0 as u32 + x, y0 as u32 + y);
                if xx < img.width() && yy < img.height() && px.0[3] > 0 {
                    img.put_pixel(xx, yy, Rgb([px.0[0], px.0[1], px.0[2]]));
                }
            }
        }
    }

    #[test]
    fn a_failed_portrait_is_one_unknown_slot() {
        let ids: Vec<u32> = (1..=10).collect();
        let (_dir, set) = load(&ids);
        let mut img = board(&ids, 5, 88, [PURPLE, YELLOW]);
        let hdr = find_header(View::rgb(&img)).unwrap();
        let band = find_rows(View::rgb(&img), hdr, 5)[2];
        let (x0, y0, x1, y1) = portrait_box(hdr, band);
        for y in y0..y1 {
            for x in x0..x1 {
                if (x as u32) < img.width() && (y as u32) < img.height() {
                    img.put_pixel(x as u32, y as u32, Rgb([8, 8, 8]));
                }
            }
        }
        let read = read_board_heroes(&img, &set).expect("board");
        assert_eq!(read.slots[2].state, BoardSlotState::Unknown);
        assert!(read.slots[2].hero.is_none(), "{:?}", read.slots[2]);
        assert_eq!(read.slots[0].hero.as_deref(), Some("hero-1"));
        assert_eq!(read.slots[1].hero.as_deref(), Some("hero-2"));
    }

    #[test]
    fn pack_choice_uses_the_unpadded_crop_height() {
        // A 1256 px 16:9 frame: unpadded crop is at most 881, padded 5v5
        // crop is taller. Full-frame reads must pick the pack from the
        // unpadded height, the same for 5v5 and 6v6.
        let (_x, _y, _w, unpadded) = crate::ocr::preprocess::crop_scoreboard_rect(2232, 1256);
        let padded = crate::ocr::preprocess::crop_scoreboard_rect_for(2232, 1256, 5).3;
        assert!(
            unpadded <= crate::shadow::heroes::MAX_1080_CROP_H,
            "{unpadded}"
        );
        assert!(padded > unpadded, "5v5 pad {padded} vs unpadded {unpadded}");
        assert!(
            padded > crate::shadow::heroes::MAX_1080_CROP_H,
            "padded {padded} would pick the 1440 pack"
        );
    }
}
