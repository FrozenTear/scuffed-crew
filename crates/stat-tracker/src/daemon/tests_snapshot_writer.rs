//! Tests for the background `live_snapshot.json` writer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::snapshot_policy::{DEBOUNCE, MUST_SETTLE};
use super::snapshot_writer::SnapshotWriter;

async fn store() -> (tempfile::TempDir, stat_tracker::storage::LocalStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = stat_tracker::storage::LocalStore::open(dir.path())
        .await
        .unwrap();
    (dir, store)
}

fn file(dir: &tempfile::TempDir) -> std::path::PathBuf {
    dir.path().join("live_snapshot.json")
}

fn writer_with_gui(
    store: &stat_tracker::storage::LocalStore,
    dir: &tempfile::TempDir,
    gui: Arc<AtomicBool>,
) -> SnapshotWriter {
    let writer = SnapshotWriter::new();
    let flag = Arc::clone(&gui);
    writer.bind(
        store.clone(),
        dir.path().to_path_buf(),
        Arc::new(move || flag.load(Ordering::Relaxed)),
    );
    writer
}

async fn wait_until_writing(writer: &SnapshotWriter) {
    let start = Instant::now();
    loop {
        if writer.writing() {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "rewrite never started"
        );
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn callers_do_not_wait_for_a_rewrite() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = Arc::new(writer_with_gui(&store, &dir, gui));
    let hold = writer.hold_writes();
    writer.mark(false);
    let writing = {
        let writer = Arc::clone(&writer);
        tokio::spawn(async move { writer.write_if_due(false).await })
    };
    wait_until_writing(&writer).await;
    writer.mark(false);
    assert!(writer.writing(), "the rewrite is still held");
    hold.notify_one();
    writer.release_writes();
    writing.await.unwrap();
    writer.wait_idle().await;
}

#[tokio::test]
async fn marks_during_a_rewrite_become_one_follow_up() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = Arc::new(writer_with_gui(&store, &dir, gui));
    let t0 = Instant::now();
    writer.set_clock(t0);
    let hold = writer.hold_writes();
    writer.mark(false);
    let first = {
        let writer = Arc::clone(&writer);
        tokio::spawn(async move { writer.write_if_due(false).await })
    };
    wait_until_writing(&writer).await;
    writer.mark(false);
    writer.mark(false);
    writer.mark(false);
    hold.notify_one();
    writer.release_writes();
    assert!(first.await.unwrap());
    assert_eq!(writer.writes(), 1);
    // The in-flight rewrite already saw those marks' generation, so they
    // stay dirty. The store did not change, so the follow-up is skipped.
    writer.set_clock(t0 + DEBOUNCE);
    assert!(!writer.write_if_due(false).await);
    assert_eq!(writer.writes(), 1);
    store
        .insert_match(crate::main_tests::test_match("g2", "defeat"))
        .await
        .unwrap();
    writer.mark(false);
    writer.mark(false);
    writer.mark(false);
    writer.set_clock(t0 + DEBOUNCE + DEBOUNCE);
    assert!(writer.write_if_due(false).await);
    assert_eq!(
        writer.writes(),
        2,
        "three marks after the rewrite, one follow-up"
    );
    assert!(!writer.write_if_due(false).await);
}

#[tokio::test]
async fn debounce_waits_from_the_end_of_the_rewrite() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = writer_with_gui(&store, &dir, gui);
    let t0 = Instant::now();
    writer.set_clock(t0);
    writer.mark(false);
    assert!(writer.write_if_due(false).await);
    store
        .insert_match(crate::main_tests::test_match("g2", "defeat"))
        .await
        .unwrap();
    writer.mark(false);
    writer.set_clock(t0 + Duration::from_millis(500));
    assert!(!writer.write_if_due(false).await);
    writer.set_clock(t0 + DEBOUNCE);
    assert!(writer.write_if_due(false).await);
}

#[tokio::test]
async fn an_unchanged_store_skips_the_rewrite() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = writer_with_gui(&store, &dir, gui);
    let t0 = Instant::now();
    writer.set_clock(t0);
    writer.note_startup_write(&store);
    let before = std::fs::read(file(&dir)).unwrap();
    writer.mark(false);
    writer.set_clock(t0 + DEBOUNCE);
    assert!(!writer.write_if_due(false).await);
    assert_eq!(writer.writes(), 0);
    assert_eq!(std::fs::read(file(&dir)).unwrap(), before);
    assert!(!writer.dirty());
}

#[tokio::test]
async fn a_finished_game_is_written_with_no_gui_once_it_settles() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    let gui = Arc::new(AtomicBool::new(false));
    let writer = writer_with_gui(&store, &dir, gui);
    let t0 = Instant::now();
    writer.set_clock(t0);
    writer.mark(true);
    assert!(!writer.write_if_due(false).await, "settling");
    writer.set_clock(t0 + MUST_SETTLE);
    assert!(writer.write_if_due(false).await, "owed write");
    assert!(file(&dir).exists());
}

#[tokio::test]
async fn shutdown_writes_a_dirty_snapshot_without_a_gui() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    let gui = Arc::new(AtomicBool::new(false));
    let writer = writer_with_gui(&store, &dir, gui);
    writer.mark(false);
    assert!(!file(&dir).exists());
    writer.flush_dirty(Duration::from_secs(2)).await;
    assert!(file(&dir).exists());
}

#[tokio::test]
async fn a_failed_write_keeps_the_dirty_mark() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = SnapshotWriter::new();
    let flag = Arc::clone(&gui);
    let bad = dir.path().join("not-a-dir");
    std::fs::write(&bad, b"x").unwrap();
    writer.bind(
        store.clone(),
        bad,
        Arc::new(move || flag.load(Ordering::Relaxed)),
    );
    writer.mark(false);
    assert!(!writer.write_if_due(false).await);
    assert!(writer.dirty(), "a failed write keeps the dirty mark");
}

#[tokio::test]
async fn a_vacuum_swap_does_not_race_a_snapshot_write() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("swap-snap", "victory"))
        .await
        .unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    let before = std::fs::read(file(&dir)).unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = writer_with_gui(&store, &dir, gui);
    let t0 = Instant::now();
    writer.set_clock(t0);
    writer.note_startup_write(&store);
    store
        .insert_match(crate::main_tests::test_match("swap-snap-2", "defeat"))
        .await
        .unwrap();
    writer.mark(false);

    let release = store.hold_swap_for_test();
    let abort = store.compact_abort();
    let compact_store = store.clone();
    store.set_compact_task(tokio::spawn(async move {
        let _ = stat_tracker::storage::idle_vacuum::compact_open_store(
            &compact_store,
            &abort,
            || async {},
        )
        .await;
    }));
    let wait_until = Instant::now() + Duration::from_secs(5);
    while !store.swap_in_progress() {
        assert!(
            Instant::now() < wait_until,
            "compact never reached the swap"
        );
        tokio::task::yield_now().await;
    }
    assert!(
        !writer.write_if_due(true).await,
        "no snapshot export during a swap"
    );
    writer.flush_dirty(Duration::from_millis(50)).await;
    assert_eq!(
        std::fs::read(file(&dir)).unwrap(),
        before,
        "shutdown flush skips the export during a swap"
    );
    release.notify_one();
    let done = Instant::now() + Duration::from_secs(5);
    while store.compact_task_running() || store.swap_in_progress() {
        assert!(Instant::now() < done, "swap did not finish");
        tokio::task::yield_now().await;
    }
    writer.set_clock(t0 + DEBOUNCE);
    assert!(writer.write_if_due(false).await, "write after the swap");
}

#[tokio::test]
async fn a_missing_snapshot_file_is_rewritten_even_when_the_store_is_unchanged() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = writer_with_gui(&store, &dir, gui);
    let t0 = Instant::now();
    writer.set_clock(t0);
    writer.note_startup_write(&store);
    std::fs::remove_file(file(&dir)).unwrap();
    writer.mark(false);
    writer.set_clock(t0 + DEBOUNCE);
    assert!(writer.write_if_due(false).await);
    assert!(file(&dir).exists());
}

#[tokio::test]
async fn shutdown_during_compact_waits_and_then_writes() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("g1", "victory"))
        .await
        .unwrap();
    let gui = Arc::new(AtomicBool::new(false));
    let writer = writer_with_gui(&store, &dir, gui);
    writer.mark(false);
    let abort = store.compact_abort();
    abort.store(false, Ordering::Release);
    let flag = abort.clone();
    store.set_compact_task(tokio::spawn(async move {
        while !flag.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }));
    store.abort_idle_compact();
    writer.flush_dirty(Duration::from_secs(2)).await;
    assert!(
        file(&dir).exists(),
        "shutdown writes after the aborted compact stops"
    );
}

#[tokio::test]
async fn a_gui_command_is_removed_when_applied_and_is_not_applied_again() {
    let (dir, store) = store().await;
    store
        .insert_match(crate::main_tests::test_match("gone", "victory"))
        .await
        .unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    let gui = Arc::new(AtomicBool::new(true));
    let writer = writer_with_gui(&store, &dir, gui);
    writer.note_startup_write(&store);
    stat_tracker::storage::queue_command(
        dir.path(),
        &stat_tracker::storage::StoreCommand::DeleteSession {
            session_id: "gone".into(),
        },
    )
    .unwrap();
    let mut st = crate::main_tests::session(None, crate::main_tests::test_now());
    let backoff = Arc::new(std::sync::Mutex::new(
        stat_tracker::sync::SyncBackoff::default(),
    ));
    let mut sync_task = None;
    crate::apply_queued_commands(&mut st, &store, dir.path(), &mut sync_task, &backoff, None).await;
    assert!(
        stat_tracker::storage::read_commands(dir.path()).is_empty(),
        "the command file is removed when the command is applied"
    );
    assert_eq!(store.get_pending_tombstones().await.unwrap(), ["gone"]);
    // Restart without a snapshot flush: the file is already gone, so the
    // delete is not applied again.
    crate::apply_queued_commands(&mut st, &store, dir.path(), &mut sync_task, &backoff, None).await;
    assert_eq!(
        store.get_pending_tombstones().await.unwrap(),
        ["gone"],
        "a restart does not insert a second deleted_session row"
    );
    writer.mark(false);
    writer.flush_dirty(Duration::from_secs(2)).await;
    let snap = stat_tracker::storage::read_snapshot(dir.path()).unwrap();
    assert!(snap.matches.iter().all(|m| m.session_id != "gone"));
}
