//! Tests for `errors.rs`: typed errors built directly, the anchored text
//! fallbacks, the 4.x `IndexBuildFailed` wording, and real in-memory
//! violations for the indexes that had no such test.

use super::*;
use crate::Database;

/// 4.x wording for a UNIQUE index whose build failed. Names the index and
/// the word UNIQUE, but is not a duplicate value and not a race.
fn index_build_failed(index: &str) -> String {
    format!(
        "Database index `{index}` on table `t` failed to build, so it cannot enforce \
         UNIQUE for this write: fix the duplicate values and run REBUILD INDEX, or REMOVE INDEX"
    )
}

fn typed_conflict() -> surrealdb::Error {
    surrealdb::Error::query(
        "Transaction conflict: Transaction write conflict. This transaction can be retried".into(),
        QueryError::TransactionConflict,
    )
}

fn record_exists(id: &str) -> surrealdb::Error {
    surrealdb::Error::already_exists(
        format!("Database record `{id}` already exists"),
        AlreadyExistsError::Record { id: id.into() },
    )
}

#[test]
fn typed_conflict_is_a_conflict_whatever_the_message() {
    assert!(is_txn_conflict(&typed_conflict()));
    // A future wording change does not matter while the kind is typed.
    let reworded = surrealdb::Error::query(
        "write-write clash on key".into(),
        QueryError::TransactionConflict,
    );
    assert!(is_txn_conflict(&reworded));
    // Found through the cause chain too.
    let wrapped = surrealdb::Error::internal("outer".into()).with_cause(reworded);
    assert!(is_txn_conflict(&wrapped));
    assert!(is_db_txn_conflict(&DbError::Surreal(typed_conflict())));
    assert!(!is_db_txn_conflict(&DbError::Timeout));
}

#[test]
fn conflict_text_fallback_and_its_limits() {
    for text in [
        "Transaction conflict: Resource busy. This transaction can be retried",
        "Transaction conflict: Write conflict. This transaction can be retried",
        "Transaction conflict: Transaction write conflict. This transaction can be retried",
        "Cannot COMMIT: Transaction conflict: write conflict. This transaction can be retried",
    ] {
        assert!(is_txn_conflict_text(text), "{text}");
        assert!(
            is_txn_conflict(&surrealdb::Error::thrown(text.into())),
            "{text}"
        );
    }
    // The RocksDB-only reason on its own is not enough any more.
    assert!(!is_txn_conflict_text("Resource busy"));
    // Either phrase alone is not enough: a stored value can echo one of them.
    assert!(!is_txn_conflict_text("can be retried"));
    assert!(!is_txn_conflict_text(
        "found value 'this can be retried later'"
    ));
    assert!(!is_txn_conflict_text("transaction conflict"));
    for text in [
        "Database index `plays_on_member_team_idx` already contains [member:a, team:t]",
        &index_build_failed("plays_on_member_team_idx"),
        "The query was not executed due to a failed transaction",
        "Operation timed out",
    ] {
        assert!(!is_txn_conflict_text(text), "{text}");
    }
    let not_executed = surrealdb::Error::query(
        "The query was not executed due to a failed transaction".into(),
        QueryError::NotExecuted,
    );
    assert!(!is_txn_conflict(&not_executed));
}

#[test]
fn unique_conflict_needs_the_anchored_index_message() {
    let idx = "poll_vote_unique_idx";
    let hit = format!(
        "Database index `{idx}` already contains ['p', 'o', 'm'], with record `poll_vote:x`"
    );
    assert!(is_unique_conflict_text_on(&hit, idx));
    assert!(is_unique_conflict_text_on(&hit.to_ascii_uppercase(), idx));
    // 4.x hides the value for some callers; still the same violation.
    assert!(is_unique_conflict_text_on(
        &format!("Database index `{idx}` already contains a conflicting value in another record"),
        idx
    ));
    assert!(is_unique_conflict_on(
        &surrealdb::Error::internal(hit.clone()),
        idx
    ));

    for miss in [
        // Another index.
        "Database index `member_user_idx` already contains 'u', with record `member:x`".to_string(),
        // Bare needles the old matchers accepted.
        "already contains".to_string(),
        format!("unique constraint on {idx}"),
        format!("IndexExists {{ index: \"{idx}\" }}"),
        // 4.x: the index failed to build. Not a duplicate.
        index_build_failed(idx),
        // 4.x: the table is missing. Not a duplicate.
        "The table 'poll_vote' does not exist".to_string(),
    ] {
        assert!(!is_unique_conflict_text_on(&miss, idx), "{miss}");
        assert!(
            !is_unique_conflict_on(&surrealdb::Error::internal(miss.clone()), idx),
            "{miss}"
        );
    }
}

#[test]
fn record_exists_is_typed_or_anchored_and_per_table() {
    assert!(is_record_exists_in(
        &record_exists("plays_on:5_alice_t1"),
        "plays_on"
    ));
    assert!(!is_record_exists_in(
        &record_exists("member:alice"),
        "plays_on"
    ));
    // Typed with a reworded message.
    let reworded = surrealdb::Error::already_exists(
        "record is taken".into(),
        AlreadyExistsError::Record {
            id: "bootstrap_lock:setup".into(),
        },
    );
    assert!(is_record_exists_in(&reworded, "bootstrap_lock"));
    // A table or namespace that already exists is not a record.
    let table = surrealdb::Error::already_exists(
        "The table 'plays_on' already exists".into(),
        AlreadyExistsError::Table {
            name: "plays_on".into(),
        },
    );
    assert!(!is_record_exists_in(&table, "plays_on"));
    // Text fallback.
    assert!(is_record_exists_text_in(
        "Database record `plays_on:x` already exists",
        "plays_on"
    ));
    assert!(!is_record_exists_text_in(
        "Database record `member:x` already exists",
        "plays_on"
    ));
    assert!(!is_record_exists_text_in(
        "The table 'plays_on' does not exist",
        "plays_on"
    ));
}

#[test]
fn placeholders_are_typed_or_anchored_but_never_a_real_commit_error() {
    let failed = surrealdb::Error::query(
        "The query was not executed due to a failed transaction".into(),
        QueryError::NotExecuted,
    );
    let cancelled = surrealdb::Error::query(
        "The query was not executed due to a cancelled transaction".into(),
        QueryError::Cancelled,
    );
    let aborted = surrealdb::Error::query(
        "Cannot COMMIT: the transaction was aborted due to a prior error".into(),
        QueryError::NotExecuted,
    );
    // Typed placeholder with wording this crate has not seen.
    let reworded = surrealdb::Error::query("skipped".into(), QueryError::NotExecuted);
    for e in [&failed, &cancelled, &aborted, &reworded] {
        assert!(is_txn_placeholder(e), "{e}");
    }
    // Untyped placeholder text (kind lost): still a placeholder.
    assert!(is_txn_placeholder(&surrealdb::Error::thrown(
        "The query was not executed due to a failed transaction".into()
    )));

    // A COMMIT that failed for a real reason is typed NotExecuted too.
    let commit_unique = surrealdb::Error::query(
        "Cannot COMMIT: Database index `plays_on_member_team_idx` already contains x".into(),
        QueryError::NotExecuted,
    );
    assert!(!is_txn_placeholder(&commit_unique));
    // A conflict is never a placeholder, typed or not.
    assert!(!is_txn_placeholder(&typed_conflict()));
    let commit_conflict = surrealdb::Error::query(
        "Cannot COMMIT: Transaction conflict: write conflict. This transaction can be retried"
            .into(),
        QueryError::TransactionConflict,
    );
    assert!(!is_txn_placeholder(&commit_conflict));
    // The real cause of a failed transaction.
    assert!(!is_txn_placeholder(&surrealdb::Error::thrown(
        "An error occurred: db7 injected write failure".into()
    )));
    assert!(!is_txn_placeholder(&surrealdb::Error::internal(
        index_build_failed("x")
    )));
}

/// A fresh in-memory database with the production schema (indexes and the
/// `bootstrap_lock:setup` sentinel come from the migrations).
async fn migrated_db() -> Database {
    let db = Database::connect_memory().await.expect("mem db");
    crate::migrations::run_migrations(&db.client)
        .await
        .expect("migrations");
    db
}

/// The first error of `sql`.
async fn real_error(db: &Database, sql: &str) -> surrealdb::Error {
    db.client
        .query(sql)
        .await
        .expect("query sent")
        .check()
        .expect_err(sql)
}

const PM_ROW: &str = "hero = 'Ana', map_name = 'Oasis', game_mode = 'control', role = 'Support', \
                      outcome = 'victory', elims = 3, deaths = 1, assists = 1, damage = 1, \
                      healing = 1, mitigation = 0, played_at = time::now(), uploaded_at = time::now()";

#[tokio::test]
async fn real_pm_session_violation_is_matched() {
    let db = migrated_db().await;
    let first = format!("CREATE personal_match SET member_id = 'm1', session_id = 's1', {PM_ROW}");
    db.client.query(&first).await.unwrap().check().unwrap();
    let err = real_error(&db, &first).await;
    assert!(
        is_unique_conflict_on(&err, crate::queries::personal_stats::PM_SESSION_INDEX),
        "{err}"
    );
    assert!(!is_unique_conflict_on(&err, "pm_member_idx"), "{err}");
    assert!(!is_txn_conflict(&err), "{err}");
}

#[tokio::test]
async fn real_bootstrap_lock_duplicates_are_matched() {
    // Migrations already created the `bootstrap_lock:setup` sentinel.
    let db = migrated_db().await;
    let same_id = real_error(&db, "CREATE bootstrap_lock:setup SET slot = 'setup'").await;
    assert!(is_record_exists_in(&same_id, "bootstrap_lock"), "{same_id}");
    assert!(
        crate::queries::members::is_bootstrap_lock_taken(&same_id),
        "{same_id}"
    );
    let same_slot = real_error(&db, "CREATE bootstrap_lock:other SET slot = 'setup'").await;
    assert!(
        is_unique_conflict_on(
            &same_slot,
            crate::queries::members::BOOTSTRAP_LOCK_SLOT_INDEX
        ),
        "{same_slot}"
    );
    assert!(
        crate::queries::members::is_bootstrap_lock_taken(&same_slot),
        "{same_slot}"
    );
    // Text the old "already" / "unique" / "exists" check accepted but that is
    // not the lock: another table's record, another index's violation.
    for sql in [
        "THROW 'Database record `member:x` already exists'",
        "THROW 'Database index `other_idx` already contains [\\'setup\\'], with record `other:x`'",
    ] {
        let other = real_error(&db, sql).await;
        assert!(
            !crate::queries::members::is_bootstrap_lock_taken(&other),
            "{other}"
        );
    }
}

#[tokio::test]
async fn real_record_exists_is_typed() {
    let db = migrated_db().await;
    let err = real_error(&db, "CREATE bootstrap_lock:setup SET slot = 'setup'").await;
    assert!(
        matches!(
            err.already_exists_details(),
            Some(AlreadyExistsError::Record { id }) if id.starts_with("bootstrap_lock:")
        ),
        "the in-memory engine must return the typed kind: {err:?}"
    );
}
