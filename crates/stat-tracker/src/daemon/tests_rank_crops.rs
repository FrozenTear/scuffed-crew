//! The background writer of the rank screen crops ([`super`]).

use super::*;
use crate::daemon::record_rank_crops;
use crate::daemon::tests_report_kit::recorded_game;
use stat_tracker::report::kit;

/// Every third tick has no `rank.png`, every fourth no `rank_banner.png`:
/// such a tick leaves the file of an earlier one as it was.
fn crops(tick: u8) -> RankScreenPngs {
    RankScreenPngs {
        outcome: vec![b'o', tick],
        rank: (tick % 3 != 0).then(|| vec![b'r', tick]),
        rank_banner: (tick % 4 != 0).then(|| vec![b'b', tick]),
    }
}

fn files(data_dir: &Path, session: &str) -> [Option<Vec<u8>>; 3] {
    let dir = kit::session_dir(data_dir, session).unwrap();
    [kit::OUTCOME_PNG, kit::RANK_PNG, kit::RANK_BANNER_PNG]
        .map(|name| std::fs::read(dir.join(name)).ok())
}

/// The crops end up exactly as the old write on the loop left them, also
/// when the disk is slow and the ticks pile up.
#[tokio::test]
async fn queued_crops_end_up_as_the_write_on_the_loop_left_them() {
    let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let game = recorded_game("ranked");
    let writer = RankCropWriter::default();
    let slow_disk = Arc::clone(&writer.0);
    let held = lock(&slow_disk.writing);
    let mut tasks = Vec::new();
    for tick in 1..=24 {
        record_rank_crops(old.path(), Some(&game), Some(&crops(tick)));
        tasks.extend(writer.queue(new.path(), Some(&game), Some(crops(tick))));
    }
    assert_eq!(tasks.len(), 24);
    assert!(
        !kit::kit_root(new.path()).exists(),
        "the loop goes on while the disk is busy"
    );
    drop(held);
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(files(new.path(), "ranked"), files(old.path(), "ranked"));
    assert_eq!(files(new.path(), "ranked")[0], Some(vec![b'o', 24]));
}

#[tokio::test]
async fn a_tick_with_nothing_to_write_queues_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let writer = RankCropWriter::default();
    let game = recorded_game("ranked");
    assert!(writer.queue(dir.path(), Some(&game), None).is_none());
    assert!(writer.queue(dir.path(), None, Some(crops(1))).is_none());
    assert!(lock(&writer.0.jobs).is_empty());
}

#[test]
fn the_poll_loop_queues_the_crops() {
    let src: String = include_str!("event_loop.rs").split_whitespace().collect();
    assert_eq!(
        src.matches("rank_crops.queue(data_dir,st.active_game.as_ref(),rank_pngs);")
            .count(),
        1
    );
    assert!(!src.contains("write_rank_crops("), "no write on the loop");
}
