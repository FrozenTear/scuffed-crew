//! How SurrealQL writes to the store: [`LocalStore::write`].
//!
//! `db.query(..).await?` succeeds even when a statement in it failed; the
//! error only sits in the response until `.check()` or `.take()` looks at it.
//! A write that forgot to look counted as saved: the edit was gone and the
//! caller deleted its command file. [`Write`] always looks, and always runs
//! its statements in one transaction, so they all land or none does.
//! `tests_writes.rs` fails on a `.query(` that writes without it.
//!
//! `insert_match` does not use it: the SDK's `.create()` stores one new row
//! and returns its own error. The guard does not look at such SDK calls.

use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::time::Duration;

use surrealdb::{Error, IndexedResults};
use surrealdb_types::{QueryError, SurrealValue, Variables};

use super::LocalStore;

/// Tries in all for a write that lost to another one. The sync task and a
/// capture write the same rows as the event loop, and the engine refuses the
/// second commit.
const CONFLICT_TRIES: u32 = 8;

/// The wait before try `n + 1` is `n` times this.
const CONFLICT_WAIT: Duration = Duration::from_millis(5);

/// Statements that land together or not at all. Await it to run them.
#[must_use = "a write does nothing until it is awaited"]
pub(super) struct Write<'s> {
    store: &'s LocalStore,
    sql: String,
    vars: Variables,
}

impl LocalStore {
    /// Start a write of one or more statements (`;` between them). The
    /// caller holds a rev guard, as for any write.
    ///
    /// The response also holds the transaction's own statements: `take(1)`
    /// is the result of the first statement in `sql`.
    ///
    /// Never `UPSERT .. WHERE`: when no row matches, SurrealDB 3.2 creates one
    /// and drops the error of that step, so a refused row looks stored.
    pub(super) fn write(&self, sql: impl Into<String>) -> Write<'_> {
        let sql = sql.into();
        debug_assert!(
            !sql.split(';')
                .any(|s| s.contains("UPSERT ") && s.contains(" WHERE ")),
            "UPSERT .. WHERE hides its errors: {sql}"
        );
        Write {
            store: self,
            sql,
            vars: Variables::new(),
        }
    }
}

impl Write<'_> {
    pub(super) fn bind(mut self, (name, value): (&'static str, impl SurrealValue)) -> Self {
        self.vars.insert(name, value);
        self
    }

    async fn run(self) -> Result<IndexedResults, Error> {
        let sql = format!(
            "BEGIN TRANSACTION; {}; COMMIT TRANSACTION;",
            self.sql.trim_end_matches([';', ' '])
        );
        let db = self.store.db().await;
        let mut tries = 1;
        loop {
            let response = db.query(sql.as_str()).bind(self.vars.clone()).await;
            let err = match response.and_then(checked) {
                Ok(response) => return Ok(response),
                Err(err) => err,
            };
            let conflict = matches!(err.query_details(), Some(QueryError::TransactionConflict));
            if !conflict || tries >= CONFLICT_TRIES {
                return Err(err);
            }
            tokio::time::sleep(CONFLICT_WAIT * tries).await;
            tries += 1;
        }
    }
}

impl<'s> IntoFuture for Write<'s> {
    type Output = Result<IndexedResults, Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 's>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.run())
    }
}

/// The response, or the error that failed the transaction.
///
/// `IndexedResults::check` returns the first error. In a failed transaction
/// every statement has one, and all but the failing statement's own say only
/// "not executed due to a failed transaction". So the first error with
/// another reason wins, else the last one (`Cannot COMMIT: ..`).
fn checked(mut response: IndexedResults) -> Result<IndexedResults, Error> {
    let mut errors: Vec<(usize, Error)> = response.take_errors().into_iter().collect();
    errors.sort_by_key(|(index, _)| *index);
    let cause = errors.iter().position(|(_, err)| {
        !matches!(
            err.query_details(),
            Some(QueryError::NotExecuted | QueryError::Cancelled)
        )
    });
    match cause {
        Some(at) => Err(errors.swap_remove(at).1),
        None => match errors.pop() {
            Some((_, err)) => Err(err),
            None => Ok(response),
        },
    }
}
