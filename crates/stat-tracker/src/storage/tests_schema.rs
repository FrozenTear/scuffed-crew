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

/// The schema before 0.7: the same statements as [`STORE_SCHEMA`] without
/// the two `outcome_source` field definitions and the `account` one (0.8).
const SCHEMA_BEFORE_OUTCOME_SOURCE: &str = "
            DEFINE TABLE IF NOT EXISTS personal_match SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_synced ON personal_match FIELDS synced;
            DEFINE INDEX IF NOT EXISTS idx_played_at ON personal_match FIELDS played_at;
            DEFINE INDEX IF NOT EXISTS idx_session_id ON personal_match FIELDS session_id;
            DEFINE TABLE IF NOT EXISTS match_session SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_session_id ON match_session FIELDS session_id;
            DEFINE INDEX IF NOT EXISTS idx_last_capture ON match_session FIELDS last_capture_at;
            DEFINE TABLE IF NOT EXISTS deleted_session SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_deleted_sid ON deleted_session FIELDS session_id;
            DEFINE FIELD IF NOT EXISTS recognizer ON personal_match TYPE string DEFAULT 'ocr-v1';
            DEFINE FIELD IF NOT EXISTS suspect_fields ON personal_match TYPE array<string> DEFAULT [];
            DEFINE FIELD IF NOT EXISTS name_recognizer ON personal_match TYPE option<string>;
            DEFINE FIELD IF NOT EXISTS bans_picks ON personal_match TYPE option<string>;
            DEFINE TABLE IF NOT EXISTS hero_timeline SCHEMALESS;
            DEFINE INDEX IF NOT EXISTS idx_timeline_session ON hero_timeline FIELDS session_id UNIQUE;
            DEFINE TABLE IF NOT EXISTS store_meta SCHEMALESS;
";

const OLD_GAMES: [(&str, &str); 3] = [("old1", "victory"), ("old2", "defeat"), ("old3", "unknown")];

#[tokio::test]
async fn rows_written_before_outcome_source_still_load_after_open() {
    // Guard: the old schema is the current one minus the fields added since,
    // so this test keeps describing a real pre-0.7 store.
    let without_new_fields: String = STORE_SCHEMA
        .lines()
        .filter(|l| !l.contains("outcome_source") && !l.contains("FIELD IF NOT EXISTS account "))
        .collect::<Vec<_>>()
        .join("\n");
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(
        norm(&without_new_fields),
        norm(SCHEMA_BEFORE_OUTCOME_SOURCE),
        "STORE_SCHEMA changed; update SCHEMA_BEFORE_OUTCOME_SOURCE"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    {
        let db = raw_engine(dir.path()).await;
        apply_store_schema(&db, SCHEMA_BEFORE_OUTCOME_SOURCE)
            .await
            .expect("old schema");
        for (i, (sid, outcome)) in OLD_GAMES.iter().enumerate() {
            let mut row = super::tests::snap(sid, 3 + i as u32);
            row.outcome = (*outcome).into();
            row.outcome_source = None;
            let _: Option<PersonalMatch> = db
                .create("personal_match")
                .content(row)
                .await
                .expect("old match row");
            let mut session = super::tests::session_row(sid, outcome);
            session.outcome_source = None;
            let _: Option<MatchSession> = db
                .create("match_session")
                .content(session)
                .await
                .expect("old session row");
        }
        // The old rows carry no outcome_source at all.
        let mut res = db
            .query(
                "SELECT count() AS total FROM personal_match WHERE outcome_source != NONE GROUP ALL; \
                 SELECT count() AS total FROM match_session WHERE outcome_source != NONE GROUP ALL;",
            )
            .await
            .expect("count sourced");
        for i in 0..2 {
            let c: Option<OldCount> = res.take(i).expect("count");
            assert_eq!(c.map(|c| c.total).unwrap_or(0), 0);
        }
    }

    let store = super::tests::reopen_store(dir.path()).await;
    let rows = store.get_all_matches().await.expect("old matches load");
    assert_eq!(rows.len(), 3, "no old game is dropped");
    for (i, (sid, outcome)) in OLD_GAMES.iter().enumerate() {
        let row = rows
            .iter()
            .find(|r| r.session_id == *sid)
            .unwrap_or_else(|| panic!("{sid} missing"));
        assert_eq!(row.outcome, *outcome, "{sid} keeps its stored result");
        assert_eq!(row.outcome_source, None, "{sid} has no source");
        assert_eq!(row.elims, 3 + i as u32);
    }
    let sessions = store.get_all_sessions().await.expect("old sessions load");
    assert_eq!(sessions.len(), 3, "no old session is dropped");
    for (sid, outcome) in OLD_GAMES {
        let s = sessions
            .iter()
            .find(|s| s.session_id == sid)
            .unwrap_or_else(|| panic!("session {sid} missing"));
        assert_eq!(s.final_outcome, outcome, "session {sid} keeps its result");
        assert_eq!(s.outcome_source, None, "session {sid} has no source");
    }

    // The open added the new field definitions.
    let mut res = store
        .db()
        .await
        .query("INFO FOR TABLE personal_match; INFO FOR TABLE match_session;")
        .await
        .expect("info");
    for i in 0..2 {
        let info: Option<surrealdb_types::Value> = res.take(i).expect("info row");
        let text = format!("{info:?}");
        assert!(text.contains("outcome_source"), "field not defined: {text}");
        if i == 0 {
            assert!(text.contains("account"), "field not defined: {text}");
        }
    }
}

#[derive(serde::Deserialize, surrealdb_types::SurrealValue)]
struct OldCount {
    total: usize,
}
