//! Classify SurrealDB errors: typed kinds first, anchored text second.
//!
//! The SDK error carries a typed kind for the cases this crate retries or
//! maps: `QueryError::TransactionConflict` (a retryable write conflict),
//! `QueryError::NotExecuted` / `QueryError::Cancelled` (the placeholders a
//! failed BEGIN/COMMIT puts in the slots that did not fail) and
//! `AlreadyExistsError::Record` (a CREATE or RELATE onto an existing id).
//! These kinds exist with the same shape in SurrealDB 3.2 and 4.0 and survive
//! the WebSocket round trip, so they are checked first.
//!
//! A unique-index violation has no typed detail in either version, so it is
//! matched on its message, anchored on the index name:
//! "Database index `X` already contains ...". The anchor matters on 4.x,
//! whose `IndexBuildFailed` message ("Database index `X` on table `T` failed
//! to build, so it cannot enforce UNIQUE for this write") names the index and
//! the word UNIQUE but is neither a race nor a duplicate value.
//!
//! The text fallbacks also cover errors whose kind was lost on the way, such
//! as a `THROW` with the same wording.

use surrealdb_types::{AlreadyExistsError, QueryError};

use crate::DbError;

/// `err` and every error in its `cause` chain, outermost first.
fn chain(err: &surrealdb::Error) -> impl Iterator<Item = &surrealdb::Error> {
    std::iter::successors(Some(err), |e| e.cause())
}

/// True for a retryable transaction (write) conflict.
pub(crate) fn is_txn_conflict(err: &surrealdb::Error) -> bool {
    chain(err).any(|e| {
        matches!(e.query_details(), Some(QueryError::TransactionConflict))
            || is_txn_conflict_text(e.message())
    })
}

/// [`is_txn_conflict`] for a crate error. Only [`DbError::Surreal`] can be a
/// conflict.
pub(crate) fn is_db_txn_conflict(err: &DbError) -> bool {
    match err {
        DbError::Surreal(e) => is_txn_conflict(e),
        _ => false,
    }
}

/// Text fallback for [`is_txn_conflict`]. SurrealDB words a conflict as
/// "Transaction conflict: <reason>. This transaction can be retried" in 3.x
/// and 4.x (RocksDB said "Resource busy", SurrealKV says "Transaction write
/// conflict"; the reason is not matched). Both phrases are required so a
/// user value that only echoes "can be retried" is not treated as a conflict.
pub(crate) fn is_txn_conflict_text(text: &str) -> bool {
    let msg = text.to_ascii_lowercase();
    msg.contains("transaction conflict") && msg.contains("can be retried")
}

/// True when `err` is the unique-index rejection for `index`.
pub(crate) fn is_unique_conflict_on(err: &surrealdb::Error, index: &str) -> bool {
    chain(err).any(|e| is_unique_conflict_text_on(e.message(), index))
}

/// Text check behind [`is_unique_conflict_on`]: the message must contain
/// "Database index `<index>` already contains" (any case). A bare "already
/// contains", the index name alone, or the word "unique" is not enough.
pub(crate) fn is_unique_conflict_text_on(text: &str, index: &str) -> bool {
    let anchor = format!("database index `{index}` already contains").to_ascii_lowercase();
    text.to_ascii_lowercase().contains(&anchor)
}

/// True when `err` says a record in `table` already exists: the typed
/// `AlreadyExistsError::Record { id }` with `id` in `table`, or the message
/// "Database record `<table>:...` already exists".
pub(crate) fn is_record_exists_in(err: &surrealdb::Error, table: &str) -> bool {
    let prefix = format!("{table}:");
    chain(err).any(|e| {
        matches!(
            e.already_exists_details(),
            Some(AlreadyExistsError::Record { id }) if id.starts_with(&prefix)
        ) || is_record_exists_text_in(e.message(), table)
    })
}

/// Text check behind [`is_record_exists_in`].
pub(crate) fn is_record_exists_text_in(text: &str, table: &str) -> bool {
    let msg = text.to_ascii_lowercase();
    let anchor = format!("database record `{table}:").to_ascii_lowercase();
    msg.contains(&anchor) && msg.contains("` already exists")
}

/// True for the placeholder SurrealDB writes into a slot of a failed or
/// cancelled transaction that did not cause the failure.
///
/// A conflict is never a placeholder. Typed `NotExecuted` / `Cancelled`
/// counts, except on a "Cannot COMMIT: <reason>" row: a commit that failed
/// for a real reason (for example a unique index checked at commit) is typed
/// `NotExecuted` too, and must stay visible. The aborted-COMMIT row ("Cannot
/// COMMIT: the transaction was aborted ...") is a placeholder by its text.
pub(crate) fn is_txn_placeholder(err: &surrealdb::Error) -> bool {
    if is_txn_conflict(err) {
        return false;
    }
    let msg = err.message();
    if is_txn_placeholder_text(msg) {
        return true;
    }
    matches!(
        err.query_details(),
        Some(QueryError::NotExecuted | QueryError::Cancelled)
    ) && !msg.to_ascii_lowercase().starts_with("cannot commit:")
}

/// Text check behind [`is_txn_placeholder`]. Same wording in 3.2 and 4.0.
pub(crate) fn is_txn_placeholder_text(text: &str) -> bool {
    let msg = text.to_ascii_lowercase();
    msg.contains("not executed due to a failed transaction")
        || msg.contains("not executed due to a cancelled transaction")
        || msg.contains("cannot commit: the transaction was aborted")
}

#[cfg(test)]
#[path = "errors_tests.rs"]
mod tests;
