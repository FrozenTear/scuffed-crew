//! Tests for the end of the map vote, next to `vote_end.rs`.

use super::*;
use crate::daemon::tests_pregame_dump::{frame, names_in};
use stat_tracker::shadow::result::phrase::PhraseRead;

const VOTE: Seen = Seen::Phase(PregamePhase::MapVote);
const BAN: Seen = Seen::Phase(PregamePhase::HeroBan);
const OTHER: Seen = Seen::Other;
const POLL: Duration = Duration::from_millis(1_500);
const OPEN: VoteRead = VoteRead::Open;
const RESULT: VoteRead = VoteRead::Result;
const UNREAD: VoteRead = VoteRead::Unread;

/// Drives a tracker the way the poll loop does, with each tick's vote read:
/// a tick hands its frame only when [`keeps_frame`] says so. Every op is
/// kept in order.
struct Votes {
    tracker: PregameTracker<u32>,
    start: Instant,
    games: usize,
    ops: Vec<PregameOp<u32>>,
}

impl Votes {
    fn new() -> Self {
        Self {
            tracker: PregameTracker::new(POLL),
            start: Instant::now(),
            games: 0,
            ops: Vec::new(),
        }
    }

    /// One tick `ms` after the start, showing `seen` read as `vote`.
    fn tick(&mut self, ms: u64, seen: Seen, vote: VoteRead, frame: u32) {
        let now = self.start + Duration::from_millis(ms);
        let frame = keeps_frame(self.tracker.want(now), seen).then_some(frame);
        let checked = Classified {
            seen,
            rejects: Rejects::default(),
            vote,
            ban_slots: None,
        };
        let games = &mut self.games;
        let ops = self.tracker.observe_checked(now, checked, frame, || {
            *games += 1;
            format!("game{games}")
        });
        self.ops.extend(ops);
    }

    /// Plain frames (the Settings menu over the screen), one a poll, from
    /// `from_ms` to `to_ms`.
    fn other(&mut self, from_ms: u64, to_ms: u64) {
        let mut ms = from_ms;
        while ms <= to_ms {
            self.tick(ms, OTHER, UNREAD, 0);
            ms += POLL.as_millis() as u64;
        }
    }

    /// The frames saved as `name`, in order, with their folders.
    fn written(&self, name: &str) -> Vec<(String, u32)> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                PregameOp::Save(s) if s.name == name => Some((s.folder.clone(), s.frame)),
                _ => None,
            })
            .collect()
    }

    /// The folders marked, in order.
    fn marks(&self) -> Vec<String> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                PregameOp::Mark { folder, name, text } => {
                    assert_eq!(*name, MAPVOTE_INCOMPLETE_NAME);
                    assert_eq!(*text, MAPVOTE_INCOMPLETE_TEXT);
                    Some(folder.clone())
                }
                _ => None,
            })
            .collect()
    }
}

fn game1(frame: u32) -> Vec<(String, u32)> {
    vec![("game1".to_string(), frame)]
}

fn gap_ms() -> u64 {
    PREGAME_GAME_GAP.as_millis() as u64
}

/// The vote read once, then the Settings menu over it for 18 s, then the
/// hero ban: the vote's end was never on a frame the tracker read.
fn covered_vote(v: &mut Votes, vote: VoteRead) {
    v.tick(0, VOTE, vote, 1);
    v.other(1_500, 18_000);
    v.tick(19_500, BAN, UNREAD, 2);
    v.tick(21_000, BAN, UNREAD, 3);
    v.tick(22_500, OTHER, UNREAD, 0);
}

#[test]
fn a_vote_covered_before_its_end_is_marked_incomplete_at_the_next_screen() {
    let mut v = Votes::new();
    v.tick(0, VOTE, OPEN, 1);
    v.other(1_500, 18_000);
    assert!(v.marks().is_empty(), "nothing marked while the cover is up");
    v.tick(19_500, BAN, UNREAD, 2);
    assert_eq!(v.marks(), vec!["game1".to_string()]);
    v.tick(21_000, BAN, UNREAD, 3);
    v.other(22_500, 30_000);
    v.other(30_000 + gap_ms(), 40_000 + gap_ms());
    assert_eq!(v.marks(), vec!["game1".to_string()], "marked once");
    // The game and its other files are kept.
    assert_eq!(v.written(PregamePhase::MapVote.first_name()), game1(1));
    assert_eq!(v.written(PregamePhase::HeroBan.first_name()), game1(2));
    assert_eq!(v.written(PregamePhase::HeroBan.last_name()), game1(3));
    assert!(v.written(PregamePhase::MapVote.last_name()).is_empty());
    assert_eq!(v.games, 1);
}

#[test]
fn a_vote_covered_until_its_folder_closes_is_marked_incomplete() {
    // The 20261207_222312 game: one counting vote frame, then the Settings
    // menu over everything after it.
    let mut v = Votes::new();
    v.tick(0, VOTE, OPEN, 1);
    v.other(1_500, gap_ms());
    assert!(v.marks().is_empty(), "the folder is still open");
    v.tick(gap_ms() + 1_500, OTHER, UNREAD, 0);
    assert_eq!(v.marks(), vec!["game1".to_string()]);
    v.other(gap_ms() + 3_000, gap_ms() + 60_000);
    assert_eq!(v.marks(), vec!["game1".to_string()], "marked once");
    let saves: Vec<_> = v
        .ops
        .iter()
        .filter(|op| matches!(op, PregameOp::Save(_)))
        .collect();
    assert_eq!(saves.len(), 1);
    assert_eq!(v.written(PregamePhase::MapVote.first_name()), game1(1));
    assert_eq!(v.games, 1);
}

#[test]
fn the_final_result_frame_is_kept_over_a_mid_count_frame() {
    let mut v = Votes::new();
    v.tick(0, VOTE, OPEN, 1);
    v.tick(1_500, VOTE, OPEN, 2);
    v.tick(3_000, VOTE, RESULT, 3);
    // A misread of the same screen after its result.
    v.tick(4_500, VOTE, OPEN, 4);
    // A flicker, and a counting read back within it.
    v.tick(6_000, OTHER, UNREAD, 0);
    v.tick(7_500, VOTE, OPEN, 5);
    v.tick(9_000, BAN, UNREAD, 6);
    v.other(10_500, 12_000);
    assert_eq!(v.written(PregamePhase::MapVote.last_name()), game1(3));
    assert_eq!(v.written(PregamePhase::MapVote.first_name()), game1(1));
    assert!(v.marks().is_empty());
    assert_eq!(v.games, 1);
}

#[test]
fn a_result_frame_after_a_long_cover_ends_the_same_vote() {
    let mut v = Votes::new();
    v.tick(0, VOTE, OPEN, 1);
    // Longer than a flicker.
    v.other(1_500, 15_000);
    v.tick(16_500, VOTE, RESULT, 2);
    v.tick(18_000, VOTE, RESULT, 3);
    v.tick(19_500, BAN, UNREAD, 4);
    assert_eq!(v.games, 1);
    assert_eq!(v.written(PregamePhase::MapVote.first_name()), game1(1));
    assert_eq!(v.written(PregamePhase::MapVote.last_name()), game1(3));
    assert_eq!(v.written(PregamePhase::HeroBan.first_name()), game1(4));
    assert!(v.marks().is_empty());
}

#[test]
fn a_counting_vote_back_late_is_still_a_new_game() {
    // A counting frame back after more than a flicker: a requeue's vote.
    let mut v = Votes::new();
    v.tick(0, VOTE, OPEN, 1);
    v.other(1_500, 13_500);
    v.tick(15_000, VOTE, OPEN, 2);
    assert_eq!(v.games, 2);
    assert_eq!(
        v.written(PregamePhase::MapVote.first_name()),
        vec![("game1".to_string(), 1), ("game2".to_string(), 2)]
    );
    assert_eq!(v.marks(), vec!["game1".to_string()]);

    // A result frame back later than VOTE_RESULT_BACK is a new game too.
    let mut v = Votes::new();
    v.tick(0, VOTE, OPEN, 1);
    v.other(1_500, 45_000);
    let late = (VOTE_RESULT_BACK + Duration::from_secs(1)).as_millis() as u64;
    v.tick(late, VOTE, RESULT, 2);
    assert_eq!(v.games, 2);
    assert_eq!(
        v.written(PregamePhase::MapVote.first_name()),
        vec![("game1".to_string(), 1), ("game2".to_string(), 2)]
    );
    assert_eq!(v.marks(), vec!["game1".to_string()]);
}

#[test]
fn a_vote_whose_result_shows_is_not_marked() {
    let mut v = Votes::new();
    v.tick(0, VOTE, OPEN, 1);
    v.tick(1_500, VOTE, RESULT, 2);
    v.tick(3_000, BAN, UNREAD, 3);
    v.tick(4_500 + gap_ms(), OTHER, UNREAD, 0);
    assert_eq!(v.written(PregamePhase::MapVote.last_name()), game1(2));
    assert!(v.marks().is_empty());
}

#[test]
fn without_the_selecting_map_mask_nothing_is_marked() {
    let mut v = Votes::new();
    covered_vote(&mut v, UNREAD);
    v.other(24_000 + gap_ms(), 30_000 + gap_ms());
    assert!(v.marks().is_empty());

    // The same ticks fed as before the vote was read: the same ops.
    let mut plain = PregameTracker::<u32>::new(POLL);
    let start = v.start;
    let mut ops = Vec::new();
    let mut games = 0;
    let mut feed = |ms: u64, seen: Seen, frame: u32| {
        let now = start + Duration::from_millis(ms);
        let frame = keeps_frame(plain.want(now), seen).then_some(frame);
        ops.extend(plain.observe(now, seen, frame, || {
            games += 1;
            format!("game{games}")
        }));
    };
    feed(0, VOTE, 1);
    for ms in (1_500..=18_000).step_by(1_500) {
        feed(ms, OTHER, 0);
    }
    feed(19_500, BAN, 2);
    feed(21_000, BAN, 3);
    feed(22_500, OTHER, 0);
    for ms in (24_000 + gap_ms()..=30_000 + gap_ms()).step_by(1_500) {
        feed(ms, OTHER, 0);
    }
    assert_eq!(v.ops, ops);
}

#[test]
fn vote_read_takes_only_a_sure_selecting_map_on_a_vote_frame() {
    assert_eq!(vote_read(VOTE, || Some(PhraseRead::Sure(0.9))), RESULT);
    assert_eq!(vote_read(VOTE, || Some(PhraseRead::Suspect(0.5))), OPEN);
    assert_eq!(vote_read(VOTE, || Some(PhraseRead::Absent(0.1))), OPEN);
    assert_eq!(vote_read(VOTE, || None), UNREAD);
    for seen in [BAN, OTHER, Seen::Phase(PregamePhase::HeroSelect)] {
        let read = || -> Option<PhraseRead> { panic!("read on a frame that is no vote") };
        assert_eq!(vote_read(seen, read), UNREAD);
    }
}

/// Every name in `dir`, dot names too, sorted.
fn all_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_marker_goes_into_the_game_folder_and_never_makes_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pregame");
    let folder = "20261207_222312";
    let mark = |folder: &str| PregameOp::Mark {
        folder: folder.to_string(),
        name: MAPVOTE_INCOMPLETE_NAME,
        text: MAPVOTE_INCOMPLETE_TEXT,
    };
    let ops = vec![
        PregameOp::Save(PregameShot {
            folder: folder.to_string(),
            name: PregamePhase::MapVote.first_name(),
            frame: frame(16, 9),
        }),
        mark(folder),
    ];
    let mut made = Vec::new();
    write_pregame_ops(&root, &ops, PREGAME_KEEP_GAMES, &mut made);
    let game = root.join(folder);
    assert_eq!(
        all_names(&game),
        vec!["mapvote_first.png", MAPVOTE_INCOMPLETE_NAME]
    );
    let text = std::fs::read_to_string(game.join(MAPVOTE_INCOMPLETE_NAME)).unwrap();
    assert_eq!(text, MAPVOTE_INCOMPLETE_TEXT);

    // No folder: nothing is made, under the root or in it.
    let before = all_names(&root);
    write_pregame_ops(
        &root,
        &[mark("20261207_222400")],
        PREGAME_KEEP_GAMES,
        &mut made,
    );
    assert_eq!(all_names(&root), before);
    assert!(!root.join("20261207_222400").exists());
    assert_eq!(all_names(&game).len(), 2);
}

#[tokio::test]
async fn a_missed_vote_end_on_disk_keeps_every_other_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    let t = Instant::now();
    let vote = Classified {
        seen: VOTE,
        rejects: Rejects::default(),
        vote: OPEN,
        ban_slots: None,
    };
    dump.observe(t, vote, Some(frame(64, 36)));
    for k in 1..=12 {
        dump.observe(t + POLL * k, OTHER, None);
    }
    dump.observe(t + Duration::from_secs(20), BAN, Some(frame(32, 36)));
    assert!(dump.finish(Duration::from_secs(30)).await);
    let root = pregame_dir(dir.path());
    let games = names_in(&root);
    assert_eq!(games.len(), 1);
    let game = root.join(&games[0]);
    assert_eq!(
        names_in(&game),
        vec![
            "heroban_first.png",
            "heroban_last.png",
            "mapvote_first.png",
            MAPVOTE_INCOMPLETE_NAME,
        ]
    );
    let first = image::open(game.join("mapvote_first.png")).unwrap();
    assert_eq!(first.width(), 64);
}
