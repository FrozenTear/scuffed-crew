//! The store closes at a stop: nothing in the daemon keeps a handle to it,
//! and the last snapshot reads only the games that changed.

use std::sync::Arc;
use std::time::Duration;

use super::snapshot_writer::SnapshotWriter;
use crate::main_tests::{fn_source, o8_ctx, test_match};
use crate::*;
use stat_tracker::storage::SnapshotBuild;

fn writer_on(store: &storage::LocalStore, dir: &std::path::Path) -> Arc<SnapshotWriter> {
    let writer = Arc::new(SnapshotWriter::new());
    writer.bind(store.clone(), dir.to_path_buf(), Arc::new(|| false));
    writer
}

/// The writer's task runs until the process ends, and holds the store.
#[tokio::test]
async fn the_store_closes_while_the_snapshot_writer_runs() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Arc::new(o8_ctx(dir.path(), false).await);
    let writer = writer_on(&ctx.store, dir.path());
    let task = tokio::spawn(Arc::clone(&writer).run_loop());
    ctx.store
        .insert_match(test_match("s1", "victory"))
        .await
        .unwrap();
    writer.flush_dirty(Duration::from_secs(5)).await;
    assert_eq!(
        close_store_within(ctx, &writer, Duration::from_secs(5)).await,
        StoreClose::Closed
    );
    assert!(!task.is_finished(), "the task does not end by itself");
    // A late mark does not bring the store back.
    writer.mark(true);
    assert!(!writer.write_if_due(true).await);
    task.abort();
}

/// The close takes the handle of the writer the daemon uses, and the query
/// server's, which a run loop that ended early leaves running.
#[test]
fn the_daemon_closes_with_its_own_writer() {
    let close = fn_source("close_store_before_exit");
    assert!(close.contains("query_server::stop(&ctx.data_dir);"));
    assert!(close.contains("close_store_within(ctx, &daemon::snapshot_writer::LIVE, within)"));
}

#[tokio::test]
async fn the_last_snapshot_reads_only_the_changed_game() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    for sid in ["s1", "s2"] {
        store
            .insert_match(test_match(sid, "victory"))
            .await
            .unwrap();
    }
    store.export_snapshot(dir.path()).await.unwrap();
    let writer = writer_on(&store, dir.path());
    writer.note_startup_write(&store);

    writer.flush_dirty(Duration::from_secs(5)).await;
    assert_eq!(writer.writes(), 0, "nothing changed, nothing is written");

    store
        .insert_match(test_match("s3", "defeat"))
        .await
        .unwrap();
    writer.flush_dirty(Duration::from_secs(5)).await;
    assert_eq!(writer.writes(), 1);
    assert_eq!(
        store.last_snapshot_build(),
        SnapshotBuild::Incremental { dirty: 1 }
    );
    let shown = storage::read_snapshot(dir.path()).unwrap();
    assert_eq!(shown.matches.len(), 3);
}
