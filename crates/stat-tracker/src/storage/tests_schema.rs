//! The store schema runs with `.check()`: a failing statement fails the
//! open instead of leaving the store half defined, and a healthy store
//! (new or existing) still opens.

use super::*;

async fn raw_engine(dir: &Path) -> Surreal<surrealdb::engine::local::Db> {
    let path = dir.join("stats.surrealkv");
    std::fs::create_dir_all(&path).expect("store dir");
    let db = Surreal::new::<SurrealKv>(path.to_str().expect("utf-8 path"))
        .await
        .expect("open engine");
    db.use_ns("stat_tracker")
        .use_db("local")
        .await
        .expect("ns/db");
    db
}

#[tokio::test]
async fn store_schema_applies_cleanly_and_is_idempotent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = raw_engine(dir.path()).await;
    apply_store_schema(&db, STORE_SCHEMA)
        .await
        .expect("schema on a new store");
    apply_store_schema(&db, STORE_SCHEMA)
        .await
        .expect("schema again (every open runs it)");
}

#[tokio::test]
async fn a_failing_schema_statement_is_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = raw_engine(dir.path()).await;
    let broken = "DEFINE TABLE IF NOT EXISTS t SCHEMALESS; THROW 'schema statement failed';";
    // What the open did before: the response arrives fine, the statement
    // error only sits inside it.
    let unchecked = db.query(broken).await;
    assert!(
        unchecked.is_ok(),
        "without check() the statement error is not returned"
    );
    let err = apply_store_schema(&db, broken)
        .await
        .expect_err("check() must surface the failing statement");
    assert!(err.to_string().contains("schema statement failed"), "{err}");
}

#[tokio::test]
async fn a_failing_unique_index_definition_is_an_error() {
    // A real schema-shaped failure: the UNIQUE timeline index cannot be
    // defined over duplicate session ids.
    let dir = tempfile::tempdir().expect("tempdir");
    let db = raw_engine(dir.path()).await;
    db.query(
        "CREATE hero_timeline SET session_id = 'dup'; \
         CREATE hero_timeline SET session_id = 'dup';",
    )
    .await
    .expect("seed")
    .check()
    .expect("seed rows");
    let err = apply_store_schema(&db, STORE_SCHEMA)
        .await
        .expect_err("UNIQUE over duplicates must fail the schema");
    assert!(err.to_string().contains("idx_timeline_session"), "{err}");
}

#[tokio::test]
async fn a_healthy_store_opens_and_reopens() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = LocalStore::open(dir.path()).await.expect("first open");
        assert!(store.get_all_sessions().await.expect("sessions").is_empty());
    }
    // Let the engine release the directory before the second open.
    let store = super::tests::reopen_store(dir.path()).await;
    assert!(store.get_all_sessions().await.expect("sessions").is_empty());
}

#[tokio::test]
async fn open_fails_on_a_store_the_schema_rejects() {
    // Pins that `LocalStore::open` runs the checked schema, not only the
    // helper: duplicate timeline rows with no UNIQUE index yet, as an old
    // store could hold, must make the open fail.
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let db = raw_engine(dir.path()).await;
        db.query(
            "DEFINE TABLE hero_timeline SCHEMALESS; \
             CREATE hero_timeline SET session_id = 'dup'; \
             CREATE hero_timeline SET session_id = 'dup';",
        )
        .await
        .expect("seed")
        .check()
        .expect("seed rows");
    }
    // The engine may hold the directory for a moment after the drop, so
    // retry until the error is the schema one (not a busy directory).
    let mut last = String::new();
    for _ in 0..20 {
        match LocalStore::open(dir.path()).await {
            Ok(_) => panic!("open must fail when the UNIQUE timeline index cannot be defined"),
            Err(err) => {
                last = err.to_string();
                if last.contains("idx_timeline_session") {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
    panic!("open failed, but not on the schema: {last}");
}
