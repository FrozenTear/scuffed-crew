//! Tests for the open game kept across a restart, next to `resume.rs`.

use super::*;
use crate::daemon::tests_pregame_dump::{frame, names_in};

const VOTE: Seen = Seen::Phase(PregamePhase::MapVote);
const BAN: Seen = Seen::Phase(PregamePhase::HeroBan);
const POLL: Duration = Duration::from_millis(1_500);
const FOLDER: &str = "20261207_221222";

/// The open game file under `data`, read back.
fn saved_file(data: &Path) -> SavedGame {
    let bytes = std::fs::read(data.join(OPEN_GAME_FILE)).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// The game folders under `data`'s pre-game root.
fn games(data: &Path) -> Vec<String> {
    names_in(&pregame_dir(data))
}

/// A run that shows the map vote in session `s1` and stops while it is up:
/// its one game folder.
async fn vote_then_stop(data: &Path) -> String {
    let mut dump = PregameDump::new(true, data, POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    dump.observe(t, VOTE, Some(frame(64, 36)));
    dump.observe(t + POLL, VOTE, Some(frame(48, 36)));
    assert!(dump.finish(Duration::from_secs(30)).await);
    let games = games(data);
    assert_eq!(games.len(), 1);
    games[0].clone()
}

/// The next run: the first tick in `session` reads the hero ban, then it
/// stops.
async fn ban_after_restart(data: &Path, session: Option<&str>) {
    let mut dump = PregameDump::new(true, data, POLL).unwrap();
    dump.set_session(session);
    dump.observe(Instant::now(), BAN, Some(frame(64, 36)));
    assert!(dump.finish(Duration::from_secs(30)).await);
}

/// A saved game in session `s1` whose last screen showed at `at`, with the
/// phase on screen then.
fn saved_game(
    folder: &str,
    firsts: u8,
    on_screen: Option<PregamePhase>,
    at: chrono::DateTime<Utc>,
) -> SavedGame {
    let mut last_seen = [None; PregamePhase::COUNT];
    for phase in PregamePhase::ALL {
        if firsts & phase.bit() != 0 {
            last_seen[phase.index()] = Some(at);
        }
    }
    SavedGame {
        game: GameKey {
            session_id: "s1".to_string(),
            folder: folder.to_string(),
            firsts,
            ban_results_saved: false,
            roster_done: false,
            roster_closed: false,
            on_screen,
            vote: None,
        },
        last_event: at,
        last_seen,
    }
}

/// A pre-game root under `dir` holding the game folder [`FOLDER`].
fn root_with_folder(dir: &Path) -> PathBuf {
    let root = pregame_dir(dir);
    std::fs::create_dir_all(root.join(FOLDER)).unwrap();
    root
}

/// One tracker tick that counts the folders it opens.
fn tick(
    t: &mut PregameTracker<Arc<u32>>,
    now: Instant,
    seen: Seen,
    opened: &mut usize,
) -> Vec<PregameOp<Arc<u32>>> {
    t.observe(now, seen, Some(Arc::new(1)), || {
        *opened += 1;
        "20261207_230000".to_string()
    })
}

fn saves_of(shots: &[PregameOp<Arc<u32>>], name: &str) -> usize {
    shots
        .iter()
        .filter(|op| matches!(op, PregameOp::Save(s) if s.name == name))
        .count()
}

#[tokio::test]
async fn a_restart_keeps_the_open_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = vote_then_stop(dir.path()).await;
    let saved = saved_file(dir.path());
    assert_eq!(saved.game.session_id, "s1");
    assert_eq!(saved.game.folder, folder);
    assert_eq!(saved.game.firsts, PregamePhase::MapVote.bit());
    assert_eq!(saved.game.on_screen, Some(PregamePhase::MapVote));

    ban_after_restart(dir.path(), Some("s1")).await;
    assert_eq!(games(dir.path()), std::slice::from_ref(&folder));
    assert_eq!(
        names_in(&pregame_dir(dir.path()).join(&folder)),
        [
            "heroban_first.png",
            "heroban_last.png",
            "mapvote_first.png",
            "mapvote_last.png"
        ]
    );
}

#[tokio::test]
async fn another_session_starts_a_new_folder() {
    for session in [Some("s2"), None] {
        let dir = tempfile::tempdir().unwrap();
        let folder = vote_then_stop(dir.path()).await;
        ban_after_restart(dir.path(), session).await;
        let games = games(dir.path());
        assert_eq!(games.len(), 2, "{session:?}");
        let new = games.iter().find(|g| **g != folder).unwrap();
        assert_eq!(
            names_in(&pregame_dir(dir.path()).join(new)),
            ["heroban_first.png", "heroban_last.png"]
        );
        assert_eq!(
            names_in(&pregame_dir(dir.path()).join(&folder)),
            ["mapvote_first.png", "mapvote_last.png"]
        );
    }
}

#[tokio::test]
async fn a_stale_open_game_starts_a_new_folder() {
    let dir = tempfile::tempdir().unwrap();
    vote_then_stop(dir.path()).await;
    let mut saved = saved_file(dir.path());
    let old = Utc::now() - chrono::Duration::minutes(6);
    saved.last_event = old;
    saved.last_seen = saved.last_seen.map(|w| w.map(|_| old));
    std::fs::write(
        dir.path().join(OPEN_GAME_FILE),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    ban_after_restart(dir.path(), Some("s1")).await;
    assert_eq!(games(dir.path()).len(), 2);

    // The rule alone, on fixed clocks.
    let root = pregame_dir(dir.path());
    let now_i = Instant::now();
    assert_eq!(
        restore_game(
            &saved,
            Some("s1"),
            &root,
            now_i,
            old + chrono::Duration::minutes(6)
        )
        .err(),
        Some("last screen too long ago")
    );
    assert_eq!(
        restore_game(
            &saved,
            Some("s1"),
            &root,
            now_i,
            old - chrono::Duration::seconds(1)
        )
        .err(),
        Some("last screen later than now (clock moved back)")
    );
    assert!(
        restore_game(
            &saved,
            Some("s1"),
            &root,
            now_i,
            old + chrono::Duration::seconds(30)
        )
        .is_ok()
    );
}

#[tokio::test]
async fn an_unreadable_file_or_a_gone_folder_starts_fresh() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(OPEN_GAME_FILE), b"not json").unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    dump.observe(t, BAN, Some(frame(64, 36)));
    dump.observe(t + POLL, BAN, Some(frame(64, 36)));
    assert!(dump.finish(Duration::from_secs(30)).await);
    let games = games(dir.path());
    assert_eq!(games.len(), 1);
    // The bad file is replaced by the open game.
    assert_eq!(saved_file(dir.path()).game.folder, games[0]);

    // A folder deleted between the runs: a new one opens.
    let dir = tempfile::tempdir().unwrap();
    let folder = vote_then_stop(dir.path()).await;
    let root = pregame_dir(dir.path());
    std::fs::remove_dir_all(root.join(&folder)).unwrap();
    let saved = saved_file(dir.path());
    assert_eq!(
        restore_game(&saved, Some("s1"), &root, Instant::now(), Utc::now()).err(),
        Some("folder gone")
    );
    ban_after_restart(dir.path(), Some("s1")).await;
    let games = names_in(&root);
    assert_eq!(games.len(), 1);
    assert_eq!(
        names_in(&root.join(&games[0])),
        ["heroban_first.png", "heroban_last.png"]
    );
}

#[test]
fn a_folder_name_from_the_file_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_folder(dir.path());
    let now_w = Utc::now();
    for folder in ["../x", "20261207_221222/..", "..", ""] {
        let saved = saved_game(folder, 1, None, now_w);
        assert_eq!(
            restore_game(&saved, Some("s1"), &root, Instant::now(), now_w).err(),
            Some("not a game folder name"),
            "{folder}"
        );
    }
    // An absolute path, even one to the real folder: `root.join` would take
    // it as it is, so the name check must turn it down first.
    let absolute = root.join(FOLDER);
    assert!(absolute.is_dir());
    for folder in [absolute.to_str().unwrap(), "/20261207_221222"] {
        let saved = saved_game(folder, 1, None, now_w);
        assert_eq!(
            restore_game(&saved, Some("s1"), &root, Instant::now(), now_w).err(),
            Some("not a game folder name"),
            "{folder}"
        );
    }
    let saved = saved_game(FOLDER, 1, None, now_w);
    assert!(restore_game(&saved, Some("s1"), &root, Instant::now(), now_w).is_ok());
}

/// A failed open-game write does not panic and is tried again, with the
/// same key and times, since nothing was written, once
/// [`OPEN_GAME_REFRESH`] has passed since the failure, not on every tick.
/// Once a write goes through, no temporary file is left behind.
#[test]
fn a_failed_open_game_write_is_tried_again() {
    let t = Instant::now();
    let open = || OpenGame {
        key: saved_game(FOLDER, 1, None, Utc::now()).game,
        last_event: t,
        last_seen: [Some(t), None, None, None],
    };

    // The data dir is missing: the temporary file cannot be written.
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("gone");
    let mut r = PregameResume::load(&data);
    r.note(Some(open()), t, false);
    assert!(!data.exists(), "a failed write makes no dir");
    std::fs::create_dir(&data).unwrap();
    // Right after the failure: not tried again yet.
    r.note(Some(open()), t + Duration::from_secs(1), false);
    assert!(
        !data.join(OPEN_GAME_FILE).exists(),
        "retried before the refresh"
    );
    r.note(Some(open()), t + OPEN_GAME_REFRESH, false);
    assert_eq!(saved_file(&data).game.folder, FOLDER);
    let tmp = data.join(OPEN_GAME_FILE).with_extension("json.tmp");
    assert!(!tmp.exists(), "no temporary file is left");

    // A directory in the file's place: the rename fails.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(OPEN_GAME_FILE);
    std::fs::create_dir(&path).unwrap();
    let mut r = PregameResume::load(dir.path());
    r.note(Some(open()), t, false);
    assert!(
        path.is_dir(),
        "the failed write changed nothing in its place"
    );
    std::fs::remove_dir(&path).unwrap();
    r.note(Some(open()), t + OPEN_GAME_REFRESH, false);
    assert_eq!(saved_file(dir.path()).game.folder, FOLDER);
    let tmp = path.with_extension("json.tmp");
    assert!(!tmp.exists(), "the retry renamed its temporary file");
}

#[test]
fn the_phase_on_screen_at_the_stop_is_no_late_return() {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_folder(dir.path());
    std::fs::write(
        root.join(FOLDER).join(PregamePhase::MapVote.first_name()),
        b"png",
    )
    .unwrap();
    let now_i = Instant::now();
    let now_w = Utc::now();
    let at = now_w - chrono::Duration::seconds(20);
    let vote = PregamePhase::MapVote;

    let saved = saved_game(FOLDER, vote.bit(), Some(vote), at);
    let game = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    let mut t = PregameTracker::<Arc<u32>>::new(POLL);
    t.set_session(Some("s1"));
    t.resume_game(game);
    let mut opened = 0;
    let shots = tick(&mut t, now_i + POLL, VOTE, &mut opened);
    assert_eq!(opened, 0);
    assert_eq!(saves_of(&shots, vote.first_name()), 0);
    assert_eq!(t.latest_game().map(|(f, _)| f), Some(FOLDER));

    // With no phase on screen at the stop, the vote is back 20 s after it
    // was last seen: a new game, as with no restart.
    let saved = saved_game(FOLDER, vote.bit(), None, at);
    let game = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    let mut t = PregameTracker::<Arc<u32>>::new(POLL);
    t.set_session(Some("s1"));
    t.resume_game(game);
    let mut opened = 0;
    let shots = tick(&mut t, now_i + POLL, VOTE, &mut opened);
    assert_eq!(opened, 1);
    assert_eq!(saves_of(&shots, vote.first_name()), 1);
}

#[test]
fn saved_once_flags_survive_the_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_folder(dir.path());
    for name in [
        PregamePhase::MapVote.first_name(),
        PregamePhase::HeroBan.first_name(),
        BAN_RESULTS_NAME,
    ] {
        std::fs::write(root.join(FOLDER).join(name), b"png").unwrap();
    }
    let now_i = Instant::now();
    let now_w = Utc::now();
    let firsts = PregamePhase::MapVote.bit() | PregamePhase::HeroBan.bit();
    let mut saved = saved_game(FOLDER, firsts, None, now_w - chrono::Duration::seconds(5));
    saved.game.ban_results_saved = true;
    saved.game.roster_done = true;
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    assert_eq!(restored.game.firsts, firsts);
    let mut t = PregameTracker::<Arc<u32>>::new(POLL);
    t.set_session(Some("s1"));
    t.resume_game(restored);

    let want = t.want(now_i);
    assert!(!want.loading);
    assert!(!want.roster);
    let mut opened = 0;
    let shots = tick(&mut t, now_i + POLL, BAN, &mut opened);
    assert_eq!(opened, 0);
    assert_eq!(saves_of(&shots, PregamePhase::HeroBan.first_name()), 0);
    let shots = tick(&mut t, now_i + POLL * 2, Seen::Other, &mut opened);
    assert_eq!(saves_of(&shots, PregamePhase::HeroBan.last_name()), 1);
    assert!(!t.want(now_i + POLL * 2).ban_title);
    assert_eq!(opened, 0);
}

#[tokio::test]
async fn the_file_follows_the_open_game() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(OPEN_GAME_FILE);
    let mut r = PregameResume::load(dir.path());
    let t = Instant::now();
    let open = |firsts: u8, at: Instant| OpenGame {
        key: saved_game(FOLDER, firsts, None, Utc::now()).game,
        last_event: at,
        last_seen: [Some(at), None, None, None],
    };
    r.note(Some(open(1, t)), t, false);
    assert!(path.exists());
    std::fs::remove_file(&path).unwrap();
    // Only the times moved, and not by much: not written again.
    let t2 = t + Duration::from_secs(2);
    r.note(Some(open(1, t2)), t2, false);
    assert!(!path.exists());
    // The key changed: written at once.
    r.note(Some(open(3, t2)), t2, false);
    assert_eq!(saved_file(dir.path()).game.firsts, 3);
    std::fs::remove_file(&path).unwrap();
    // The times moved by the refresh interval: written again.
    let t3 = t2 + OPEN_GAME_REFRESH;
    r.note(Some(open(3, t3)), t3, false);
    assert!(path.exists());
    // Forced (the shutdown write): written even with nothing new.
    std::fs::remove_file(&path).unwrap();
    r.note(Some(open(3, t3)), t3, true);
    assert!(path.exists());
    r.note(None, t3, false);
    assert!(!path.exists());

    // End to end: the game closes after the gap and the file goes.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(OPEN_GAME_FILE);
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.observe(t, VOTE, Some(frame(64, 36)));
    // No session yet: nothing to match a restart against.
    assert!(!path.exists());
    dump.set_session(Some("s1"));
    dump.observe(t + POLL, VOTE, Some(frame(64, 36)));
    assert_eq!(saved_file(dir.path()).game.session_id, "s1");
    let closed = t + POLL + PREGAME_GAME_GAP + Duration::from_secs(1);
    dump.observe(closed, Seen::Other, None);
    assert!(!path.exists());
    assert!(dump.finish(Duration::from_secs(30)).await);
}

#[tokio::test]
async fn the_shutdown_write_keeps_the_phase_on_screen() {
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    dump.observe(t, BAN, Some(frame(64, 36)));
    dump.observe(t + POLL, BAN, Some(frame(64, 36)));
    assert_eq!(
        dump.tracker().on_screen_phase(),
        Some(PregamePhase::HeroBan)
    );
    assert!(dump.finish(Duration::from_secs(30)).await);
    let saved = saved_file(dir.path());
    assert_eq!(saved.game.on_screen, Some(PregamePhase::HeroBan));
    assert_ne!(saved.game.firsts & PregamePhase::HeroBan.bit(), 0);
}

#[tokio::test]
async fn a_restart_at_the_end_of_the_ban_keeps_its_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    dump.observe(t, BAN, Some(frame(64, 36)));
    dump.observe(t + POLL, BAN, Some(frame(64, 36)));
    assert!(dump.finish(Duration::from_secs(30)).await);
    let folder = games(dir.path()).remove(0);

    // The ban ended during the restart: the first ticks show its results,
    // then the hero select.
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    assert!(dump.tracker().want(t + POLL).ban_title);
    dump.observe(t + POLL, Seen::BanResults, Some(frame(64, 36)));
    dump.observe(t + POLL * 2, Seen::SelectTitle, None);
    assert!(dump.finish(Duration::from_secs(30)).await);
    assert_eq!(games(dir.path()), std::slice::from_ref(&folder));
    assert!(
        names_in(&pregame_dir(dir.path()).join(&folder)).contains(&BAN_RESULTS_NAME.to_string())
    );
    assert!(saved_file(dir.path()).game.ban_results_saved);
}

#[test]
fn the_game_stays_open_through_a_long_restart_only_with_a_screen_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_folder(dir.path());
    let now_i = Instant::now();
    let now_w = Utc::now();
    // Past the game gap, inside the restart gap.
    let at = now_w - chrono::Duration::minutes(4);
    let vote = PregamePhase::MapVote;

    let saved = saved_game(FOLDER, vote.bit(), Some(vote), at);
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    assert_eq!(restored.ban_ended_at, None);
    let mut t = PregameTracker::<Arc<u32>>::new(POLL);
    t.set_session(Some("s1"));
    t.resume_game(restored);
    let mut opened = 0;
    let shots = tick(&mut t, now_i + POLL, BAN, &mut opened);
    assert_eq!(opened, 0);
    assert_eq!(saves_of(&shots, PregamePhase::HeroBan.first_name()), 1);
    assert_eq!(t.latest_game().map(|(f, _)| f), Some(FOLDER));

    // No screen on at the stop: the game closed at the gap, restart or not.
    let saved = saved_game(FOLDER, vote.bit(), None, at);
    assert_eq!(
        restore_game(&saved, Some("s1"), &root, now_i, now_w).err(),
        Some("no screen on at the stop, and the game gap passed")
    );

    // A ban on screen at the stop ends at the restore, unless its results
    // frame is saved.
    let ban = PregamePhase::HeroBan;
    let mut saved = saved_game(FOLDER, vote.bit() | ban.bit(), Some(ban), at);
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    assert_eq!(restored.ban_ended_at, Some(now_i));
    saved.game.ban_results_saved = true;
    std::fs::write(root.join(FOLDER).join(BAN_RESULTS_NAME), b"png").unwrap();
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    assert_eq!(restored.ban_ended_at, None);
}

#[tokio::test]
async fn a_second_stop_before_any_session_keeps_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = vote_then_stop(dir.path()).await;
    let before = std::fs::read(dir.path().join(OPEN_GAME_FILE)).unwrap();
    // A run that stops before its first pre-game tick knows no session.
    let dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    assert!(dump.finish(Duration::from_secs(30)).await);
    assert_eq!(
        std::fs::read(dir.path().join(OPEN_GAME_FILE)).unwrap(),
        before
    );
    ban_after_restart(dir.path(), Some("s1")).await;
    assert_eq!(games(dir.path()), std::slice::from_ref(&folder));
}

#[tokio::test]
async fn a_release_writes_the_file_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    dump.observe(t, BAN, Some(frame(64, 36)));
    dump.observe(t + POLL, BAN, Some(frame(64, 36)));
    assert_eq!(
        saved_file(dir.path()).game.on_screen,
        Some(PregamePhase::HeroBan)
    );
    // Overwatch closed: no tick may come before a crash, so the file
    // shows no screen on at once.
    dump.game_closed(t + POLL * 2);
    assert_eq!(saved_file(dir.path()).game.on_screen, None);
    assert!(dump.finish(Duration::from_secs(30)).await);
}

/// A vote tick read as `vote`, through the saver.
fn vote_tick(dump: &mut PregameDump, now: Instant, vote: VoteRead, width: u32) {
    let mut checked: Classified = VOTE.into();
    checked.vote = vote;
    dump.observe(now, checked, Some(frame(width, 36)));
}

/// The one game folder under `data`, and its `mapvote_last.png` width.
fn vote_last_width(data: &Path) -> (PathBuf, u32) {
    let games = games(data);
    assert_eq!(games.len(), 1);
    let folder = pregame_dir(data).join(&games[0]);
    let (width, _) = image::image_dimensions(folder.join("mapvote_last.png")).unwrap();
    (folder, width)
}

#[tokio::test]
async fn the_vote_end_survives_the_restart() {
    // The result read before the stop: a counting misread after the
    // restart is not kept, and the vote is not marked.
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    vote_tick(&mut dump, t, VoteRead::Open, 64);
    vote_tick(&mut dump, t + POLL, VoteRead::Result, 48);
    assert!(dump.finish(Duration::from_secs(30)).await);
    let key = saved_file(dir.path()).game.vote;
    assert_eq!(
        key,
        Some(VoteKey {
            read: true,
            result: true
        })
    );
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    vote_tick(&mut dump, t + POLL, VoteRead::Open, 32);
    dump.observe(t + POLL * 2, BAN, Some(frame(64, 36)));
    assert!(dump.finish(Duration::from_secs(30)).await);
    let (folder, width) = vote_last_width(dir.path());
    assert_eq!(width, 48);
    assert!(!folder.join(MAPVOTE_INCOMPLETE_NAME).exists());

    // Read but no result before the stop, none after: still marked.
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    vote_tick(&mut dump, t, VoteRead::Open, 64);
    vote_tick(&mut dump, t + POLL, VoteRead::Open, 48);
    assert!(dump.finish(Duration::from_secs(30)).await);
    ban_after_restart(dir.path(), Some("s1")).await;
    let (folder, _) = vote_last_width(dir.path());
    assert!(folder.join(MAPVOTE_INCOMPLETE_NAME).exists());
}

#[tokio::test]
async fn a_vote_result_back_after_a_cover_across_the_restart_ends_that_vote() {
    let dir = tempfile::tempdir().unwrap();
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now();
    vote_tick(&mut dump, t, VoteRead::Open, 64);
    // The Settings menu over the vote when the tracker stops.
    dump.observe(t + POLL, Seen::Other, None);
    assert!(dump.finish(Duration::from_secs(30)).await);
    assert_eq!(saved_file(dir.path()).game.on_screen, None);

    // The result back 20 s later: past a flicker, inside the vote's end.
    let mut dump = PregameDump::new(true, dir.path(), POLL).unwrap();
    dump.set_session(Some("s1"));
    let t = Instant::now() + Duration::from_secs(20);
    vote_tick(&mut dump, t, VoteRead::Result, 48);
    dump.observe(t + POLL, BAN, Some(frame(64, 36)));
    assert!(dump.finish(Duration::from_secs(30)).await);
    let (folder, width) = vote_last_width(dir.path());
    assert_eq!(width, 48);
    assert!(!folder.join(MAPVOTE_INCOMPLETE_NAME).exists());
}

/// A saved-once flag whose file never reached the folder (the writer had
/// not written it before the stop) is cleared on restore, so the save is
/// made again. A flag whose file is there stays.
#[test]
fn a_saved_once_flag_without_its_file_is_cleared_on_restore() {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_folder(dir.path());
    let now_i = Instant::now();
    let now_w = Utc::now();
    let vote = PregamePhase::MapVote;
    let ban = PregamePhase::HeroBan;
    let firsts = vote.bit() | ban.bit();
    let mut saved = saved_game(FOLDER, firsts, None, now_w - chrono::Duration::seconds(5));
    saved.game.ban_results_saved = true;
    // Only the map vote first frame reached disk.
    std::fs::write(root.join(FOLDER).join(vote.first_name()), b"png").unwrap();
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    assert_eq!(restored.game.firsts, vote.bit());
    assert!(!restored.game.ban_results_saved);

    std::fs::write(root.join(FOLDER).join(ban.first_name()), b"png").unwrap();
    std::fs::write(root.join(FOLDER).join(BAN_RESULTS_NAME), b"png").unwrap();
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    assert_eq!(restored.game.firsts, firsts);
    assert!(restored.game.ban_results_saved);

    // An older pregame_open_game.json that still carries `loading_saved`
    // deserializes cleanly across upgrades.
    let mut legacy = serde_json::to_value(&saved).unwrap();
    legacy["game"]["loading_saved"] = serde_json::Value::Bool(true);
    let parsed: SavedGame = serde_json::from_value(legacy).unwrap();
    assert_eq!(parsed.game, saved.game);
}

/// After a failed write, a changed key is written at once: the wait is
/// only for the same key.
#[test]
fn a_failed_open_game_write_does_not_hold_back_a_changed_key() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("gone");
    let mut r = PregameResume::load(&data);
    let t = Instant::now();
    let open = |firsts: u8| OpenGame {
        key: saved_game(FOLDER, firsts, None, Utc::now()).game,
        last_event: t,
        last_seen: [Some(t), None, None, None],
    };
    r.note(Some(open(1)), t, false);
    std::fs::create_dir(&data).unwrap();
    r.note(Some(open(3)), t + Duration::from_secs(1), false);
    assert_eq!(saved_file(&data).game.firsts, 3);
}

#[test]
fn roster_closed_survives_restart_and_ban_after_preferred_hero_keeps_roster_wanted() {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_folder(dir.path());
    let now_i = Instant::now();
    let now_w = Utc::now();
    let vote = PregamePhase::MapVote;
    let select = PregamePhase::HeroSelect;
    let ban = PregamePhase::HeroBan;
    for phase in [vote, select, ban] {
        std::fs::write(root.join(FOLDER).join(phase.first_name()), b"png").unwrap();
    }

    // Stopped during HeroBan after pre-ban preferred hero: roster_closed is
    // false, so the restored tracker still wants the post-ban roster.
    let mut saved = saved_game(
        FOLDER,
        vote.bit() | select.bit() | ban.bit(),
        Some(ban),
        now_w - chrono::Duration::seconds(5),
    );
    saved.game.roster_closed = false;
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    let mut t = PregameTracker::<Arc<u32>>::new(POLL);
    t.set_session(Some("s1"));
    t.resume_game(restored);
    assert!(t.want(now_i + POLL).roster);

    // Stopped after post-ban HeroSelect with no roster: roster_closed stays
    // true after restart.
    saved.game.on_screen = None;
    saved.game.roster_closed = true;
    let restored = restore_game(&saved, Some("s1"), &root, now_i, now_w).unwrap();
    let mut t = PregameTracker::<Arc<u32>>::new(POLL);
    t.set_session(Some("s1"));
    t.resume_game(restored);
    assert!(!t.want(now_i + POLL).roster);
}
