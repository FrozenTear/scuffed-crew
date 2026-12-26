//! Tests for which ban-results frame is saved by its ban slots
//! ([`super::super::ban_results`]): plain frame values with slot reads
//! built by hand, and one end-to-end run that writes the PNGs.

use super::*;
use crate::daemon::pregame_ban_title::BAN_RESULTS_TITLE;
use image::{Rgb, RgbImage};

const BAN: Seen = Seen::Phase(PregamePhase::HeroBan);
const SELECT: Seen = Seen::Phase(PregamePhase::HeroSelect);
const POLL: Duration = Duration::from_millis(1_500);
const REJECTED: &str = "rejected_ban_results.png";

const ALL: [Option<u8>; 4] = [Some(1), Some(2), Some(3), Some(4)];
const THREE: [Option<u8>; 4] = [Some(1), Some(2), Some(3), None];

/// Drives a tracker the way the poll loop does, with each tick's checks
/// (a check runs only when the tracker wants it, a tick hands its frame
/// only when [`keeps_checked`] says so). Saved files are in `shots`
/// (rejected ones too), staged ones in `staged` until promoted, and every
/// frame ever staged in `stages`. Every tick checks the tracker holds at
/// most one frame.
struct Disk {
    tracker: PregameTracker<Arc<u32>>,
    start: Instant,
    games: usize,
    made: Vec<Arc<u32>>,
    shots: Vec<(String, &'static str, u32)>,
    staged: Vec<(String, &'static str, u32)>,
    stages: Vec<u32>,
}

impl Disk {
    fn new() -> Self {
        Self {
            tracker: PregameTracker::new(POLL),
            start: Instant::now(),
            games: 0,
            made: Vec::new(),
            shots: Vec::new(),
            staged: Vec::new(),
            stages: Vec::new(),
        }
    }

    /// A ban read at 0 and 1.5 s: the results may come from 3 s on.
    fn after_ban() -> Self {
        let mut disk = Self::new();
        disk.tick(0, BAN, 1);
        disk.tick(1_500, BAN, 2);
        disk
    }

    fn tick(&mut self, ms: u64, checked: impl Into<Classified>, frame: u32) {
        let ops = self.feed(ms, checked.into(), frame);
        self.record(ops);
    }

    /// [`Self::tick`] whose batch the writer's full queue drops, as
    /// `PregameDump::send` does: nothing of it reaches the disk, and each
    /// stage in it is reported lost.
    fn tick_lost_stages(&mut self, ms: u64, checked: Classified, frame: u32) {
        let ops = self.feed(ms, checked, frame);
        for op in &ops {
            if let PregameOp::Stage(shot) = op {
                self.tracker.stage_lost(shot.name);
            }
        }
        drop(ops);
        self.record(Vec::new());
    }

    fn feed(&mut self, ms: u64, mut checked: Classified, frame: u32) -> Vec<PregameOp<Arc<u32>>> {
        let now = self.start + Duration::from_millis(ms);
        let want = self.tracker.want(now);
        checked.seen = match checked.seen {
            Seen::SelectTitle if !want.select_title => Seen::Other,
            Seen::BanResults if !want.ban_title => Seen::Other,
            Seen::Roster if !want.roster => Seen::Other,
            seen => seen,
        };
        if checked.seen != Seen::BanResults {
            checked.ban_slots = None;
        }
        let frame = keeps_checked(want, &checked).then(|| Arc::new(frame));
        if let Some(f) = &frame {
            self.made.push(Arc::clone(f));
        }
        let games = &mut self.games;
        self.tracker.observe_checked(now, checked, frame, || {
            *games += 1;
            format!("game{games}")
        })
    }

    fn release(&mut self, ms: u64) {
        let ops = self.tracker.release(self.start + Duration::from_millis(ms));
        self.record(ops);
    }

    fn record(&mut self, ops: Vec<PregameOp<Arc<u32>>>) {
        for op in ops {
            match op {
                PregameOp::Save(s) => self.shots.push((s.folder, s.name, *s.frame)),
                PregameOp::Stage(s) => {
                    self.stages.push(*s.frame);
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
                PregameOp::Mark { folder, name, .. } | PregameOp::Adopt { folder, name } => {
                    self.shots.push((folder, name, 0));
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

    /// The frames written as `name`, in order.
    fn written(&self, name: &str) -> Vec<u32> {
        self.shots
            .iter()
            .filter(|(_, n, _)| *n == name)
            .map(|(_, _, f)| *f)
            .collect()
    }
}

/// The grey cells of hero icon `id`: four quadrants, a level each.
fn cut(id: u8) -> [u8; 64] {
    let levels = [20 + id * 10, 200 - id * 10, 120, 60 + id * 5];
    std::array::from_fn(|i| levels[usize::from(i / 8 >= 4) * 2 + usize::from(i % 8 >= 4)])
}

/// [`cut`] two cells to the left: the icon moved.
fn moved(id: u8) -> [u8; 64] {
    let c = cut(id);
    std::array::from_fn(|i| c[i / 8 * 8 + (i % 8 + 2) % 8])
}

fn slots(icons: [Option<u8>; 4], cells: fn(u8) -> [u8; 64]) -> BanSlots {
    BanSlots {
        row: 0,
        cuts: icons.map(|i| i.map(cells)),
    }
}

/// A frame that passed the ban-results title, with `icons` in its slots.
fn results(icons: [Option<u8>; 4]) -> Classified {
    Classified {
        ban_slots: Some(slots(icons, cut)),
        ..Seen::BanResults.into()
    }
}

/// [`results`] with every icon moved.
fn results_moved(icons: [Option<u8>; 4]) -> Classified {
    Classified {
        ban_slots: Some(slots(icons, moved)),
        ..Seen::BanResults.into()
    }
}

#[test]
fn the_hand_built_slots_read_as_meant() {
    assert!(slots(ALL, cut).holds(&slots(THREE, cut)));
    assert!(!slots(ALL, moved).holds(&slots(THREE, cut)));
    assert!(slots(ALL, cut).complete() && !slots(THREE, cut).complete());
}

#[test]
fn a_complete_frame_after_a_mid_reveal_one_is_saved_before_a_select_read() {
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(6_000, SELECT, 6);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert!(disk.staged.is_empty(), "{:?}", disk.staged);
    assert!(disk.written(REJECTED).is_empty());
}

#[test]
fn a_complete_frame_in_the_same_second_wins() {
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(3_600, results(ALL), 4);
    disk.tick(4_500, SELECT, 6);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert!(disk.staged.is_empty());
    // A plain frame between (the roster path) does not confirm the last
    // frame, but its four icons held still.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(3_600, results(ALL), 4);
    disk.tick(4_500, Seen::Other, 5);
    disk.tick(6_000, SELECT, 6);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert!(disk.staged.is_empty());
    assert!(disk.written(REJECTED).is_empty());
}

#[test]
fn a_loading_pass_after_the_results_saves_the_complete_frame() {
    // The 7 Dec run: the results, then a frame that passed the loading
    // check before the roster.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(6_000, Seen::Loading, 5);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert!(disk.written("loading.png").is_empty());
    assert!(disk.staged.is_empty());
    assert!(disk.written(REJECTED).is_empty());
}

#[test]
fn an_accepted_roster_after_the_results_saves_the_complete_frame() {
    // 1.5 s polls need two roster samples. The first is not accepted, so
    // it must not settle; the second is the next screen and saves.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(6_000, Seen::Roster, 5);
    assert!(
        disk.tracker.holds_frame(),
        "one roster sample is not accepted"
    );
    assert!(disk.written(BAN_RESULTS_NAME).is_empty());
    disk.tick(7_500, Seen::Roster, 6);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert_eq!(disk.written(ROSTER_NAME), [6]);
    assert!(disk.staged.iter().all(|(_, n, _)| *n != BAN_RESULTS_NAME));
    assert!(disk.written(REJECTED).is_empty());
}

#[test]
fn a_complete_held_frame_is_saved_when_the_window_runs_out() {
    // Confirmed: a later plain frame, then no next screen.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(6_000, Seen::Other, 5);
    disk.tick(21_000, Seen::Other, 6);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert!(disk.written(REJECTED).is_empty());
    assert!(!disk.tracker.holds_frame());

    // Steady: the same four icons as the frame it replaced, never confirmed.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(21_000, Seen::Other, 5);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert!(disk.written(REJECTED).is_empty());
}

#[test]
fn a_complete_staged_frame_is_promoted_when_the_window_runs_out() {
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(6_000, results(THREE), 5);
    assert!(disk.tracker.owes_frame());
    disk.tick(21_000, Seen::Other, 6);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert_eq!(disk.written(REJECTED), [5]);
    assert!(disk.staged.is_empty());
    assert!(!disk.tracker.holds_frame());
}

#[test]
fn an_incomplete_or_unconfirmed_candidate_is_dropped_when_the_window_runs_out() {
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, Seen::Other, 4);
    disk.tick(21_000, Seen::Other, 5);
    assert!(disk.written(BAN_RESULTS_NAME).is_empty());
    assert_eq!(disk.written(REJECTED), [3]);
    assert!(!disk.tracker.holds_frame());

    // The replacement shows four bans, but its icons moved, so it is not
    // steady and the timeout tick does not confirm it.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results_moved(ALL), 4);
    disk.tick(21_000, Seen::Other, 5);
    assert!(disk.written(BAN_RESULTS_NAME).is_empty());
    assert_eq!(disk.written(REJECTED), [4]);
    assert!(disk.staged.is_empty());
}

#[test]
fn a_complete_staged_frame_wins_over_a_later_frame_with_fewer() {
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(6_000, results(THREE), 5);
    // The select title on the next tick confirms 5, but it shows fewer.
    disk.tick(7_500, Seen::SelectTitle, 0);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert_eq!(disk.written(REJECTED), [5]);
    assert!(disk.staged.is_empty());

    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.tick(6_000, results(THREE), 5);
    disk.tick(7_500, results(THREE), 6);
    disk.tick(9_000, Seen::SelectTitle, 0);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert_eq!(disk.written(REJECTED), [6]);
    // 5 was never staged over the complete 4.
    assert_eq!(disk.stages, [3, 4]);
    assert!(disk.staged.is_empty());
}

#[test]
fn a_complete_frame_whose_icons_moved_is_not_trusted() {
    // It may be the select sliding in under the results title.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results_moved(ALL), 4);
    disk.tick(6_000, SELECT, 6);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [3]);
    assert_eq!(disk.written(REJECTED), [4]);
    assert!(disk.staged.is_empty());
}

#[test]
fn with_no_complete_frame_the_latest_passing_frame_is_kept() {
    let one = [Some(1), None, None, None];
    let two = [Some(1), Some(2), None, None];
    let run = |end: Classified| {
        let mut disk = Disk::after_ban();
        disk.tick(3_000, results(one), 3);
        disk.tick(4_500, results(two), 4);
        disk.tick(6_000, results(THREE), 5);
        disk.tick(7_500, end, 6);
        assert!(disk.staged.is_empty());
        (disk.written(BAN_RESULTS_NAME), disk.written(REJECTED))
    };
    // The select read lags a poll: 5 may be the select, 4 is confirmed.
    assert_eq!(run(SELECT.into()), (vec![4], vec![5]));
    // The select title on the next tick confirms 5.
    assert_eq!(run(Seen::SelectTitle.into()), (vec![5], vec![]));
}

#[test]
fn a_lone_complete_first_candidate_before_a_select_read_is_still_dropped() {
    // No frame before it shows that it held still.
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(ALL), 3);
    disk.tick(4_500, SELECT, 4);
    assert!(disk.written(BAN_RESULTS_NAME).is_empty());
    assert!(disk.staged.is_empty());
    assert_eq!(disk.written(REJECTED), [3]);
}

#[test]
fn a_release_saves_a_steady_complete_frame() {
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    disk.release(5_000);
    assert_eq!(disk.written(BAN_RESULTS_NAME), [4]);
    assert!(disk.staged.is_empty());
    assert!(!disk.tracker.holds_frame());
}

#[test]
fn a_lost_stage_brings_back_whether_the_staged_frame_was_complete() {
    let mut disk = Disk::after_ban();
    disk.tick(3_000, results(THREE), 3);
    disk.tick(4_500, results(ALL), 4);
    // The stage of 4 is dropped with its batch: 3 is still on disk.
    disk.tick_lost_stages(6_000, results(THREE), 5);
    assert_eq!(disk.staged.iter().map(|s| s.2).collect::<Vec<_>>(), [3]);
    disk.tick(7_500, Seen::SelectTitle, 0);
    // 5 is confirmed and the staged 3 has fewer bans: 5 is saved, not a
    // promote of the 3 on disk taken for the complete 4.
    assert_eq!(disk.written(BAN_RESULTS_NAME), [5]);
    assert!(disk.staged.is_empty());
}

// ---- end to end: classified PNG frames through the saver ----

const GROUND: [u8; 3] = [18, 20, 26];
const TEXT: [u8; 3] = [238, 238, 242];

/// Paint `rgb` over the fractions `(fx0, fy0, fx1, fy1)` of the 16:9 frame.
fn fill(img: &mut RgbImage, (fx0, fy0, fx1, fy1): (f32, f32, f32, f32), rgb: [u8; 3]) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    for y in (h * fy0) as u32..(h * fy1) as u32 {
        for x in (w * fx0) as u32..(w * fx1) as u32 {
            img.put_pixel(x, y, Rgb(rgb));
        }
    }
}

/// A 1280x720 ban-results screen: the title, and `icons` at the slots as
/// 6x6 patterns of levels that differ per id.
fn screen(icons: [Option<u8>; 4]) -> RgbImage {
    let mut img = RgbImage::from_pixel(1280, 720, Rgb(GROUND));
    let [x0, y0, x1, y1] = BAN_RESULTS_TITLE;
    let (rw, rh) = (x1 - x0, y1 - y0);
    for k in 0..14 {
        let x = x0 + rw * (0.15 + 0.05 * k as f32);
        fill(
            &mut img,
            (x, y0 + rh * 0.3, x + rw * 0.046, y0 + rh * 0.7),
            TEXT,
        );
    }
    for (k, id) in icons.into_iter().enumerate() {
        let Some(id) = id else { continue };
        let cx = [645.0, 1068.0, 1493.0, 1918.0][k] / 2560.0;
        let (fx, fy) = (cx - 0.035, 645.0 / 1440.0 - 0.06);
        for v in 0..6u8 {
            for u in 0..6u8 {
                let level = 30 + (u * 5 + v * 3 + id) % 7 * 32;
                let at = (
                    fx + 0.07 * f32::from(u) / 6.0,
                    fy + 0.12 * f32::from(v) / 6.0,
                );
                let to = (at.0 + 0.07 / 6.0, at.1 + 0.12 / 6.0);
                fill(
                    &mut img,
                    (at.0, at.1, to.0, to.1),
                    [level, level / 2, 255 - level],
                );
            }
        }
    }
    img
}

fn shown(rgb: &RgbImage) -> Arc<image::DynamicImage> {
    Arc::new(image::DynamicImage::ImageRgb8(rgb.clone()))
}

#[tokio::test]
async fn the_complete_frame_is_the_saved_ban_results_png_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let ban = RgbImage::from_pixel(64, 36, Rgb([40, 20, 20]));
    dump.observe(at(0), BAN, Some(shown(&ban)));
    dump.observe(at(1_500), BAN, Some(shown(&ban)));
    let examples = dump.examples();
    let unknown = stat_tracker::detect::GamePhase::Unknown;
    for (ms, icons, filled) in [(3_000, THREE, 3), (4_500, ALL, 4)] {
        let rgb = screen(icons);
        let want = dump.want(at(ms));
        let checked = classify_checked_with(want, &unknown, &rgb, |_| false, |f| examples.check(f));
        assert_eq!(checked.seen, Seen::BanResults, "{filled} icons");
        assert_eq!(checked.ban_slots.map(|s| s.filled()), Some(filled));
        let frame = keeps_checked(want, &checked).then(|| shown(&rgb));
        dump.observe(at(ms), checked, frame);
    }
    // The select read, with no title frame first.
    let select = RgbImage::from_pixel(1280, 720, Rgb([30, 34, 44]));
    dump.observe(at(6_000), SELECT, Some(shown(&select)));
    assert!(dump.finish(Duration::from_secs(30)).await);

    let games: Vec<_> = std::fs::read_dir(pregame_dir(dir.path()))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    assert_eq!(games.len(), 1);
    let saved = image::open(games[0].join(BAN_RESULTS_NAME))
        .unwrap()
        .to_rgb8();
    assert!(saved == screen(ALL), "the four-icon frame is saved");
    assert!(!games[0].join(staged_name(BAN_RESULTS_NAME)).exists());
    assert!(!games[0].join(REJECTED).exists());
}
