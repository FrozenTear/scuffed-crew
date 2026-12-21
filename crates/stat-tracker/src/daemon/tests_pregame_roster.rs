//! Tests for the roster screen saves and the turned-down candidates
//! (`rejected_<label>.png` and their debug lines) of the pre-game saver,
//! next to `pregame_dump/roster.rs` and `pregame_dump/rejects.rs`.
//! Synthetic frames only; the real-frame checks are the opt-in
//! `SCUFFED_PREGAME_FRAMES_DIR` run in `tests/integration/pregame_frames.rs`.

use super::pregame_dump::*;
use super::tests_loading_stand_ins::*;
use super::tests_pregame_dump::names_in;
use crate::*;
use std::time::Duration;

const VOTE: Seen = Seen::Phase(PregamePhase::MapVote);
const BAN: Seen = Seen::Phase(PregamePhase::HeroBan);
const SELECT: Seen = Seen::Phase(PregamePhase::HeroSelect);
const POLL: Duration = Duration::from_millis(1_500);

/// Drives a tracker the way the poll loop does, with the checks a tick
/// turned down: a tick hands its frame only when [`keeps_checked`] says
/// so, and a check runs only when the tracker wants it. Saved files are in
/// `shots` (rejected ones too), staged ones in `staged` until promoted.
/// Every tick checks the tracker holds at most one frame.
struct Run {
    tracker: PregameTracker<Arc<u32>>,
    start: Instant,
    games: usize,
    made: Vec<Arc<u32>>,
    shots: Vec<(String, &'static str, u32)>,
    staged: Vec<(String, &'static str, u32)>,
}

impl Run {
    fn new() -> Self {
        Self {
            tracker: PregameTracker::new(POLL),
            start: Instant::now(),
            games: 0,
            made: Vec::new(),
            shots: Vec::new(),
            staged: Vec::new(),
        }
    }

    fn at(&self, ms: u64) -> Instant {
        self.start + Duration::from_millis(ms)
    }

    fn tick(&mut self, ms: u64, seen: Seen, frame: u32) {
        self.tick_checked(ms, seen.into(), frame);
    }

    fn tick_checked(&mut self, ms: u64, mut checked: Classified, frame: u32) {
        let now = self.at(ms);
        let want = self.tracker.want(now);
        checked.seen = match checked.seen {
            Seen::Loading if !want.loading => Seen::Other,
            Seen::SelectTitle if !want.select_title => Seen::Other,
            Seen::BanResults if !want.ban_title => Seen::Other,
            Seen::Roster if !want.roster => Seen::Other,
            seen => seen,
        };
        if !want.loading {
            checked.rejects.loading = None;
        }
        if !want.ban_title {
            checked.rejects.ban_results = None;
        }
        if !want.roster {
            checked.rejects.roster = None;
        }
        let frame = keeps_checked(want, &checked).then(|| Arc::new(frame));
        if let Some(f) = &frame {
            self.made.push(Arc::clone(f));
        }
        let games = &mut self.games;
        let ops = self.tracker.observe_checked(now, checked, frame, || {
            *games += 1;
            format!("game{games}")
        });
        self.record(ops);
    }

    fn release(&mut self, ms: u64) {
        let ops = self.tracker.release(self.at(ms));
        self.record(ops);
    }

    fn record(&mut self, ops: Vec<PregameOp<Arc<u32>>>) {
        for op in ops {
            match op {
                PregameOp::Save(s) => self.shots.push((s.folder, s.name, *s.frame)),
                PregameOp::Stage(s) => {
                    self.staged
                        .retain(|(f, n, _)| (f, *n) != (&s.folder, s.name));
                    self.staged.push((s.folder, s.name, *s.frame));
                }
                PregameOp::Promote { folder, name } => {
                    let at = self
                        .staged
                        .iter()
                        .position(|(f, n, _)| (f, *n) == (&folder, name))
                        .expect("a promote has a staged frame");
                    self.shots.push(self.staged.remove(at));
                }
                PregameOp::Discard { folder, name } => {
                    self.staged.retain(|(f, n, _)| (f, *n) != (&folder, name));
                }
                PregameOp::Mark { folder, name, .. } => self.shots.push((folder, name, 0)),
                PregameOp::Adopt { folder, name } => {
                    let pending = |(f, n, _): &(String, &str, u32)| f == PENDING_DIR && *n == name;
                    if let Some(at) = self.staged.iter().position(pending) {
                        let (_, _, frame) = self.staged.remove(at);
                        self.shots.push((folder, name, frame));
                    }
                }
            }
        }
        let held = self
            .made
            .iter()
            .filter(|f| Arc::strong_count(f) > 1)
            .count();
        assert!(held <= 1, "the tracker holds {held} frames");
    }

    /// Saved names and frames, rejected ones left out.
    fn names(&self) -> Vec<(&str, u32)> {
        self.shots
            .iter()
            .filter(|(_, n, _)| !n.starts_with("rejected_"))
            .map(|(_, n, f)| (*n, *f))
            .collect()
    }

    /// The frames written as `name`, in order.
    fn written(&self, name: &str) -> Vec<u32> {
        self.shots
            .iter()
            .filter(|(_, n, _)| *n == name)
            .map(|(_, _, f)| *f)
            .collect()
    }
}

/// A roster near miss: the header passed, the colour strips did not.
fn roster_miss() -> Classified {
    let scores = detect::roster_screen::RosterScores {
        header: 0.6,
        ..Default::default()
    };
    assert!(scores.near_miss());
    Classified {
        seen: Seen::Other,
        rejects: Rejects {
            roster: Some(scores),
            ..Default::default()
        },
        vote: VoteRead::Unread,
        ban_slots: None,
    }
}

/// A loading slab whose text is too dim for the glyph level (a fade-in).
fn loading_miss() -> Classified {
    Classified {
        seen: Seen::Other,
        rejects: Rejects {
            loading: Some(LoadingReject {
                text: None,
                ban_gate: false,
            }),
            ..Default::default()
        },
        vote: VoteRead::Unread,
        ban_slots: None,
    }
}

#[test]
fn loading_ban_results_and_roster_are_separate_files() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(10_000, Seen::Loading, 2);
    run.tick(20_000, BAN, 3);
    run.tick(21_500, BAN, 4);
    run.tick(23_000, Seen::BanResults, 5);
    run.tick(24_500, Seen::Roster, 6);
    run.tick(26_000, Seen::Roster, 7);
    run.tick(27_500, Seen::Roster, 8);
    run.tick(29_000, SELECT, 9);
    assert_eq!(
        run.names(),
        vec![
            ("mapvote_first.png", 1),
            ("loading.png", 2),
            ("heroban_first.png", 3),
            ("heroban_last.png", 4),
            // The first roster sample is not accepted yet.
            ("roster.png", 7),
            ("roster_last.png", 8),
            ("ban_results.png", 5),
            ("heroselect_first.png", 9),
        ]
    );
    assert!(run.staged.is_empty(), "{:?}", run.staged);
}

#[test]
fn a_game_with_no_loading_screen_still_saves_its_roster() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(20_000, BAN, 3);
    run.tick(21_500, Seen::Other, 0);
    run.tick(23_000, Seen::Roster, 5);
    run.tick(24_500, Seen::Roster, 6);
    run.tick(26_000, SELECT, 9);
    let names: Vec<&str> = run.names().iter().map(|(n, _)| *n).collect();
    assert!(names.contains(&ROSTER_NAME), "{names:?}");
    assert!(!names.contains(&LOADING_NAME), "{names:?}");
    // One roster frame: no last frame.
    assert!(!names.contains(&ROSTER_LAST_NAME), "{names:?}");
}

#[test]
fn a_game_with_no_roster_still_saves_its_loading_screen() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(10_000, Seen::Loading, 2);
    run.tick(20_000, BAN, 3);
    run.tick(30_000, SELECT, 9);
    assert_eq!(run.written(LOADING_NAME), vec![2]);
    assert!(run.written(ROSTER_NAME).is_empty());
}

#[test]
fn the_roster_is_saved_once_per_game_and_not_looked_for_after_the_select() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(3_000, BAN, 2);
    run.tick(4_500, Seen::Other, 0);
    run.tick(6_000, Seen::Roster, 3);
    run.tick(7_500, Seen::Roster, 4);
    // A flicker of the layout check inside ROSTER_GONE: the screen goes on,
    // and the next roster sample alone is not accepted.
    run.tick(9_000, Seen::Other, 0);
    run.tick(10_500, Seen::Roster, 5);
    run.tick(12_000, Seen::Roster, 6);
    run.tick(13_500, SELECT, 7);
    assert_eq!(run.written(ROSTER_NAME), vec![4]);
    assert_eq!(run.written(ROSTER_LAST_NAME), vec![6]);
    assert!(!run.tracker.want(run.at(15_000)).roster);
    run.tick(15_000, Seen::Roster, 8);
    run.tick(16_500, Seen::Roster, 9);
    assert_eq!(run.written(ROSTER_NAME), vec![4]);
}

#[test]
fn the_roster_ends_after_a_gap_with_no_roster_frame() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(3_000, BAN, 2);
    run.tick(4_500, Seen::Other, 0);
    run.tick(6_000, Seen::Roster, 3);
    run.tick(7_500, Seen::Roster, 4);
    run.tick(9_000, Seen::Roster, 5);
    run.tick(10_500, Seen::Other, 0);
    assert!(
        run.written(ROSTER_LAST_NAME).is_empty(),
        "still within the gap"
    );
    run.tick(13_500, Seen::Other, 0);
    assert_eq!(run.written(ROSTER_LAST_NAME), vec![5]);
    assert!(!run.tracker.want(run.at(15_000)).roster);
}

#[test]
fn a_release_saves_the_staged_roster_frame() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(1_500, Seen::Other, 0);
    run.tick(3_000, Seen::Roster, 2);
    run.tick(4_500, Seen::Roster, 3);
    run.tick(6_000, Seen::Roster, 4);
    run.release(6_500);
    assert_eq!(run.written(ROSTER_NAME), vec![3]);
    assert_eq!(run.written(ROSTER_LAST_NAME), vec![4]);
    assert!(!run.tracker.holds_frame());
}

#[test]
fn outside_a_pre_game_the_roster_is_looked_for_but_no_reject_kept() {
    // For the pending slot; a turned-down candidate has no folder to go to.
    let run = Run::new();
    let want = run.tracker.want(run.at(0));
    assert!(want.roster && want.rejected == 0);
}

#[test]
fn turned_down_frames_are_written_rate_limited_per_label() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    // A long stretch of near misses every poll for a minute.
    let mut ms = 1_500;
    let mut frame = 100;
    while ms <= 61_500 {
        run.tick_checked(ms, roster_miss(), frame);
        ms += 1_500;
        frame += 1;
    }
    let written = run.written(RejectLabel::Roster.file_name());
    let most = (60_000 / REJECTED_FRAME_EVERY.as_millis() as usize) + 1;
    assert!(
        !written.is_empty() && written.len() <= most,
        "{} writes: {written:?}",
        written.len()
    );
    // Each label is limited on its own: a loading miss now still writes.
    run.tick_checked(ms, loading_miss(), 999);
    assert_eq!(run.written(RejectLabel::Loading.file_name()), vec![999]);
    // Nothing turned down is saved under a real name.
    assert_eq!(run.names(), vec![("mapvote_first.png", 1)]);
}

#[test]
fn no_turned_down_frame_is_kept_outside_a_pre_game() {
    let mut run = Run::new();
    run.tick_checked(0, roster_miss(), 1);
    run.tick_checked(1_500, loading_miss(), 2);
    assert!(run.shots.is_empty(), "{:?}", run.shots);
}

#[test]
fn a_held_loading_frame_dropped_at_a_release_is_kept_as_rejected() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(3_000, Seen::Loading, 2);
    // The game closes before any hero ban or select.
    run.release(4_500);
    assert!(!run.tracker.holds_loading());
    assert!(run.written(LOADING_NAME).is_empty());
    assert_eq!(run.written(RejectLabel::Loading.file_name()), vec![2]);
}

#[test]
fn a_dropped_ban_results_candidate_is_kept_as_rejected() {
    let mut run = Run::new();
    run.tick(0, BAN, 1);
    run.tick(1_500, Seen::BanResults, 2);
    // The ban comes back: the candidate was a frame inside it.
    run.tick(3_000, BAN, 3);
    assert!(run.written(BAN_RESULTS_NAME).is_empty());
    assert_eq!(run.written(RejectLabel::BanResults.file_name()), vec![2]);
}

#[test]
fn the_limiter_logs_changes_once_a_second_and_repeats_after_a_while() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut limiter = RejectLimiter::default();
    let label = RejectLabel::Roster;
    assert!(limiter.log_due(label, at(0), "a"));
    // Too soon, even with new numbers.
    assert!(!limiter.log_due(label, at(500), "b"));
    // New numbers a second on: logged.
    assert!(limiter.log_due(label, at(1_000), "b"));
    // The same numbers: only after REJECT_LOG_SAME.
    assert!(!limiter.log_due(label, at(5_000), "b"));
    let later = 1_000 + REJECT_LOG_SAME.as_millis() as u64;
    assert!(limiter.log_due(label, at(later), "b"));
    // Labels are limited apart.
    assert!(limiter.log_due(RejectLabel::Loading, at(later), "b"));
    // Frames: one per REJECTED_FRAME_EVERY.
    assert!(limiter.frame_due(label, at(0)));
    limiter.frame_written(label, at(0));
    assert!(!limiter.frame_due(label, at(9_999)));
    assert!(limiter.frame_due(label, at(REJECTED_FRAME_EVERY.as_millis() as u64)));
}

#[test]
fn the_debug_line_carries_the_loading_rule_numbers() {
    let t = detect::loading_screen::text_box(&two_word_band(1280, 720, (0.19, 0.74), Some(false)))
        .expect("a text box");
    let rejects = Rejects {
        loading: Some(LoadingReject {
            text: Some(t),
            ban_gate: false,
        }),
        ..Default::default()
    };
    let details = rejects.details();
    let (label, detail) = &details[0];
    assert_eq!(*label, RejectLabel::Loading);
    for part in ["A samples", "B width", "C word ratio", "spinner"] {
        assert!(detail.contains(part), "{detail}");
    }
}

#[test]
fn classify_reports_turned_down_loading_and_roster_checks() {
    let unknown = detect::GamePhase::Unknown;
    let want = PregameWant {
        loading: true,
        other_frame: true,
        select_title: false,
        ban_title: false,
        roster: true,
        rejected: 0,
    };
    let no_title = |_: &image::RgbImage| false;
    let no_ban = |_: &image::RgbImage| super::pregame_ban_title::BanCheck::default();
    // A navy slab with no text yet: a loading candidate turned down by A.
    let checked = classify_checked_with(want, &unknown, &navy_band(1280, 720), no_title, no_ban);
    assert_eq!(checked.seen, Seen::Other);
    assert_eq!(
        checked.rejects.loading,
        Some(LoadingReject {
            text: None,
            ban_gate: false
        })
    );
    // The APPLYING UPDATE band: turned down by C, with its numbers.
    let update = two_word_band(1280, 720, (0.19, 0.74), Some(false));
    let checked = classify_checked_with(want, &unknown, &update, no_title, no_ban);
    assert_eq!(checked.seen, Seen::Other);
    let ratio = checked
        .rejects
        .loading
        .and_then(|l| l.text)
        .and_then(|t| t.word_ratio);
    assert!(ratio.is_some_and(|r| r >= detect::loading_screen::WORD_RATIO_REJECT));
    // A plain frame: no candidate of any label.
    let plain = image::RgbImage::from_pixel(1280, 720, image::Rgb([90, 90, 90]));
    let checked = classify_checked_with(want, &unknown, &plain, no_title, no_ban);
    assert_eq!(checked, Seen::Other.into());
    // Not wanted: not checked.
    let off = PregameWant {
        loading: false,
        roster: false,
        ..want
    };
    assert_eq!(
        classify_checked_with(off, &unknown, &navy_band(1280, 720), no_title, no_ban),
        Seen::Other.into()
    );
}

/// A small file at `dir/name`.
fn put(dir: &std::path::Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), b"png").unwrap();
}

/// A small frame saved over `folder/name` through the writer's path.
fn save(root: &std::path::Path, folder: &str, name: &'static str, made: &mut Vec<String>) {
    let shot = PregameShot {
        folder: folder.to_string(),
        name,
        frame: Arc::new(image::DynamicImage::ImageRgb8(image::RgbImage::new(64, 36))),
    };
    write_pregame_ops(root, &[PregameOp::Save(shot)], PREGAME_KEEP_GAMES, made);
}

#[test]
fn rejected_only_folders_take_no_game_slot_and_have_their_own_cap() {
    let dir = tempfile::tempdir().unwrap();
    let root = pregame_dir(dir.path());
    // 20 real games, oldest first, and 3 folders holding only a rejected
    // frame, older than every real game.
    for i in 0..PREGAME_KEEP_GAMES {
        put(&root.join(format!("20260102_0000{i:02}")), LOADING_NAME);
    }
    for i in 0..3 {
        put(
            &root.join(format!("20260101_0000{i:02}")),
            RejectLabel::Roster.file_name(),
        );
    }
    // One of them with a staged leftover too: still rejected only.
    put(&root.join("20260101_000000"), ".roster_last.png.staged");
    // A 21st real game pushes out exactly the oldest real one, no
    // rejected-only folder.
    let mut made = Vec::new();
    save(&root, "20261030_120000", LOADING_NAME, &mut made);
    let left = names_in(&root);
    assert!(!left.contains(&"20260102_000000".to_string()), "{left:?}");
    assert!(left.contains(&"20260102_000001".to_string()), "{left:?}");
    for i in 0..3 {
        assert!(left.contains(&format!("20260101_0000{i:02}")), "{left:?}");
    }
    assert_eq!(left.len(), PREGAME_KEEP_GAMES + 3, "{left:?}");
    // The sweep (run for the new folder) took the staged leftover and kept
    // the rejected frame and its folder: a saved file.
    assert_eq!(
        names_in(&root.join("20260101_000000")),
        vec![RejectLabel::Roster.file_name().to_string()]
    );
    // New games that only turned frames down: the oldest rejected-only
    // folders go past their cap, and every real game stays.
    for g in 0..PREGAME_KEEP_REJECTED_ONLY {
        save(
            &root,
            &format!("20261030_13{g:02}00"),
            RejectLabel::Loading.file_name(),
            &mut made,
        );
    }
    let left = names_in(&root);
    let rejected_only: Vec<_> = left
        .iter()
        .filter(|f| !root.join(f).join(LOADING_NAME).exists())
        .collect();
    assert_eq!(rejected_only.len(), PREGAME_KEEP_REJECTED_ONLY, "{left:?}");
    for i in 0..3 {
        assert!(!left.contains(&format!("20260101_0000{i:02}")), "{left:?}");
    }
    assert_eq!(
        left.len() - rejected_only.len(),
        PREGAME_KEEP_GAMES,
        "{left:?}"
    );
    // A rejected frame next to a real screen: a real game, in the cap.
    assert_eq!(
        names_in(&root.join("20261030_130000")),
        vec![RejectLabel::Loading.file_name().to_string()]
    );
    save(&root, "20261030_130000", LOADING_NAME, &mut made);
    assert!(root.join("20261030_130000").join(LOADING_NAME).exists());
}

#[test]
fn a_rejected_frame_is_replaced_by_a_newer_one_of_its_label() {
    let dir = tempfile::tempdir().unwrap();
    let root = pregame_dir(dir.path());
    let save = |w: u32| {
        PregameOp::Save(PregameShot {
            folder: "20261030_120000".to_string(),
            name: RejectLabel::Roster.file_name(),
            frame: Arc::new(image::DynamicImage::ImageRgb8(image::RgbImage::new(w, 36))),
        })
    };
    let mut made = Vec::new();
    write_pregame_ops(&root, &[save(64)], PREGAME_KEEP_GAMES, &mut made);
    write_pregame_ops(&root, &[save(32)], PREGAME_KEEP_GAMES, &mut made);
    let path = root
        .join("20261030_120000")
        .join(RejectLabel::Roster.file_name());
    assert_eq!(image::image_dimensions(&path).unwrap(), (32, 36));
    assert_eq!(names_in(&root.join("20261030_120000")).len(), 1);
}

#[test]
fn a_tick_reject_just_before_does_not_crowd_out_the_held_ban_results_frame() {
    let near = super::pregame_ban_title::BanCheck {
        pass: false,
        shape: None,
        score: Some(0.5),
    };
    assert!(near.near_miss());
    let mut run = Run::new();
    run.tick(0, BAN, 1);
    run.tick(1_500, Seen::BanResults, 2);
    run.tick(3_000, Seen::BanResults, 3);
    // A ban-results near miss: written, and the 10 s limit starts.
    let miss = Classified {
        seen: Seen::Other,
        rejects: Rejects {
            ban_results: Some(near),
            ..Default::default()
        },
        vote: VoteRead::Unread,
        ban_slots: None,
    };
    run.tick_checked(4_500, miss, 4);
    // The select: the staged frame is saved, the held replacement turned
    // down, and written although the limit is on.
    run.tick(6_000, SELECT, 5);
    assert_eq!(run.written(BAN_RESULTS_NAME), vec![2]);
    assert_eq!(run.written(RejectLabel::BanResults.file_name()), vec![4, 3]);
}

#[test]
fn a_frame_with_no_ban_title_near_it_is_no_ban_results_candidate() {
    let unknown = detect::GamePhase::Unknown;
    let want = PregameWant {
        loading: false,
        other_frame: true,
        select_title: false,
        ban_title: true,
        roster: false,
        rejected: 0,
    };
    let dark = image::RgbImage::from_pixel(1280, 720, image::Rgb([20, 20, 30]));
    let check = |rgb: &image::RgbImage| super::pregame_ban_title::BanCheck {
        pass: false,
        shape: super::pregame_ban_title::shape_metrics(rgb),
        score: None,
    };
    let checked = classify_checked_with(want, &unknown, &dark, |_| false, check);
    assert_eq!(checked, Seen::Other.into());
}

#[test]
fn preferred_hero_before_ban_does_not_suppress_roster() {
    // Real Overwatch competitive pre-game order: loading, map vote,
    // pre-ban preferred hero (classified as HeroSelect), hero ban, ban
    // results, both-teams VS roster, post-ban hero select.
    let mut run = Run::new();
    run.tick(0, Seen::Loading, 1);
    run.tick(1_500, VOTE, 2);
    run.tick(10_000, SELECT, 3);
    run.tick(11_500, SELECT, 4);
    run.tick(20_000, BAN, 5);
    run.tick(21_500, BAN, 6);
    assert!(run.tracker.want(run.at(23_000)).roster);
    run.tick(23_000, Seen::BanResults, 7);
    assert!(run.tracker.want(run.at(24_500)).roster);
    run.tick(24_500, Seen::Roster, 8);
    run.tick(26_000, Seen::Roster, 9);
    run.tick(27_500, Seen::Roster, 10);
    run.tick(29_000, SELECT, 11);
    assert_eq!(run.written(ROSTER_NAME), vec![9]);
    assert_eq!(run.written(ROSTER_LAST_NAME), vec![10]);
    assert_eq!(run.written(BAN_RESULTS_NAME), vec![7]);
    assert_eq!(run.written(PregamePhase::HeroSelect.first_name()), vec![3]);
    assert_eq!(run.written(PregamePhase::HeroSelect.last_name()), vec![4]);
    assert!(!run.tracker.want(run.at(30_500)).roster);
    assert!(run.staged.is_empty(), "{:?}", run.staged);
}

#[test]
fn post_ban_hero_select_closes_roster_even_when_roster_was_missed() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    // Pre-ban preferred hero ends at 11.5 s.
    run.tick(10_000, SELECT, 2);
    run.tick(11_500, SELECT, 3);
    // Hero ban and ban results re-open the roster wait.
    run.tick(20_000, BAN, 4);
    run.tick(21_500, BAN, 5);
    run.tick(23_000, Seen::BanResults, 6);
    assert!(run.tracker.want(run.at(24_500)).roster);
    // Post-ban hero select arrives > PHASE_FLICKER after preferred hero,
    // with no roster screen detected in between: it still closes roster.
    run.tick(30_000, SELECT, 7);
    assert!(!run.tracker.want(run.at(31_500)).roster);
    run.tick(31_500, Seen::Roster, 8);
    run.tick(33_000, Seen::Roster, 9);
    assert!(run.written(ROSTER_NAME).is_empty());
}

#[test]
fn game_without_hero_bans_closes_roster_on_hero_select_and_does_not_leak_across_games() {
    let mut run = Run::new();
    // Game 1: no-ban mode (map vote -> hero select -> gameplay).
    run.tick(0, VOTE, 1);
    assert!(run.tracker.want(run.at(1_500)).roster);
    run.tick(10_000, SELECT, 2);
    assert!(!run.tracker.want(run.at(11_500)).roster);
    run.tick(11_500, Seen::Roster, 3);
    run.tick(13_000, Seen::Roster, 4);
    assert!(run.written(ROSTER_NAME).is_empty());

    // Game 2: a new map vote opens a fresh folder with roster re-enabled.
    run.tick(30_000, VOTE, 5);
    assert!(run.tracker.want(run.at(31_500)).roster);
    run.tick(35_000, SELECT, 6);
    run.tick(45_000, BAN, 7);
    run.tick(46_500, Seen::Other, 0);
    run.tick(48_000, Seen::Roster, 8);
    run.tick(49_500, Seen::Roster, 9);
    run.tick(51_000, SELECT, 10);
    assert_eq!(run.written(ROSTER_NAME), vec![9]);
    let roster_folders: Vec<&str> = run
        .shots
        .iter()
        .filter(|(_, n, _)| *n == ROSTER_NAME)
        .map(|(f, _, _)| f.as_str())
        .collect();
    assert_eq!(roster_folders, vec!["game2"]);
}

#[test]
fn roster_closes_when_match_scoreboard_starts_without_post_ban_hero_select() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(10_000, SELECT, 2);
    run.tick(20_000, BAN, 3);
    run.tick(21_500, Seen::BanResults, 4);
    // Under words-v1, post-ban ASSEMBLE YOUR TEAM may not emit HeroSelect.
    assert!(run.tracker.want(run.at(25_000)).roster);
    // Once a match scoreboard read is recorded after the pre-game phase,
    // roster scanning stops.
    run.tracker.set_match_read(Some(run.at(30_000)));
    assert!(!run.tracker.want(run.at(31_500)).roster);
}

#[test]
fn ban_results_reopens_roster_but_late_hero_ban_and_completed_roster_do_not() {
    let mut run = Run::new();
    run.tick(0, VOTE, 1);
    run.tick(5_000, SELECT, 2);
    assert!(!run.tracker.want(run.at(6_500)).roster);
    // Direct BanResults re-opens roster (e.g. if observed after HeroSelect).
    let ops = run
        .tracker
        .observe(run.at(8_000), Seen::BanResults, Some(Arc::new(3)), || {
            "unused".to_string()
        });
    run.record(ops);
    assert!(run.tracker.want(run.at(9_500)).roster);

    // Real HeroBan, then post-ban HeroSelect closes roster.
    run.tick(11_000, BAN, 4);
    run.tick(12_500, Seen::Other, 0);
    run.tick(20_000, SELECT, 5);
    assert!(!run.tracker.want(run.at(21_500)).roster);
    // A stray late HeroBan (> PHASE_FLICKER after HeroBan ended) must not
    // re-open roster.
    run.tick(30_000, BAN, 6);
    assert!(!run.tracker.want(run.at(31_500)).roster);

    // In a new game where roster already completed, a HeroBan flicker does
    // not re-open it.
    run.tick(50_000, VOTE, 7);
    run.tick(55_000, BAN, 8);
    run.tick(56_500, Seen::Other, 0);
    run.tick(58_000, Seen::Roster, 9);
    run.tick(59_500, Seen::Roster, 10);
    run.tick(61_000, BAN, 11);
    assert_eq!(run.written(ROSTER_NAME), vec![10]);
    assert!(!run.tracker.want(run.at(62_500)).roster);
}
