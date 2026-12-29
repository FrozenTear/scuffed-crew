// Query functions in this crate take many primitive columns by value, mirroring
// their SurrealDB table shape. Refactoring each into a parameter struct would add
// indirection without improving clarity, so we allow the lint crate-wide.
#![allow(clippy::too_many_arguments)]

mod client;
mod display_name;
mod errors;
pub mod migrations;
pub mod queries;
pub mod rewrap;
pub mod types;

pub use client::{
    database_boot_mode_or_exit, in_memory_dev_from_env, normalize_surrealdb_url,
    resolve_database_boot_mode, resolve_database_boot_mode_from_env, surrealdb_url_from_env,
    Database, DatabaseBootMode, DbConfig, SurrealAuthMode, PRODUCTION_WITHOUT_DATABASE_URL,
};
pub use display_name::{display_name_key, DisplayNameError};
pub use queries::daemon_tokens::DaemonTokenAuth;
pub use queries::personal_stats::{LegacyIdReuse, StatsQueueScope};
pub use queries::stat_reports::{retention_deadline, utc_day_start};
pub use rewrap::{rewrap_all_encrypted_fields, RewrapStats};
pub use scuffed_auth::is_production_env;
pub use types::*;

use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("Database error: {0}")]
    Surreal(#[from] surrealdb::Error),
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Conflict: {0}")]
    Conflict(String),
    /// The request cannot be carried out as asked (for example a bracket
    /// with fewer than 2 participants). Only the tournament routes
    /// (`site-server` `routes/tournaments.rs`) map this to HTTP 400 today;
    /// other routes' catch-all arms make it a 500.
    #[error("Invalid: {0}")]
    Invalid(String),
    #[error("Configuration error: {0}")]
    Config(String),
    #[error("Operation timed out")]
    Timeout,
    #[error("Encryption error: {0}")]
    Crypto(#[from] scuffed_auth::crypto::CryptoError),
    /// Display name is empty after normalization or contains a control character.
    /// HTTP 400 `{"error":"display_name_invalid"}`.
    #[error("display_name_invalid")]
    DisplayNameInvalid,
    /// Another member already owns this display name key.
    /// HTTP 409 `{"error":"display_name_taken"}`.
    #[error("display_name_taken")]
    DisplayNameTaken,
    /// A startup migration step failed. `step` names it (for example the DB7
    /// roster dedupe), so a boot panic does not read like a connect failure.
    #[error("{step} failed after {attempts} attempt(s): {source}")]
    Migration {
        step: &'static str,
        attempts: u32,
        source: Box<DbError>,
    },
}

pub type DbResult<T> = Result<T, DbError>;

const DEFAULT_QUERY_TIMEOUT: Duration = Duration::from_secs(10);

/// Stack size for every Tokio worker thread that may run the SurrealDB engine
/// or SDK: 10 MiB. SurrealDB 4.x recurses on the native stack (it dropped
/// `reblessive`), and its docs ask embedding programs for
/// `thread_stack_size(10 * 1024 * 1024)`; the official server image uses the
/// same default. `#[tokio::main]` cannot set it, so binaries build their
/// runtime with [`tokio_runtime`]. Tests get the same size from
/// `RUST_MIN_STACK` in `.cargo/config.toml`.
pub const RUNTIME_THREAD_STACK_SIZE: usize = 10 * 1024 * 1024;

/// The multi-thread runtime `#[tokio::main]` would build (default worker
/// count, all drivers on), with [`RUNTIME_THREAD_STACK_SIZE`] stacks.
pub fn tokio_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(RUNTIME_THREAD_STACK_SIZE)
        .build()
}

/// Extract a string from a `RecordIdKey` enum (SurrealDB v3).
pub(crate) fn record_id_key_to_string(key: surrealdb_types::RecordIdKey) -> String {
    match key {
        surrealdb_types::RecordIdKey::String(s) => s,
        surrealdb_types::RecordIdKey::Number(n) => n.to_string(),
        other => format!("{:?}", other),
    }
}

pub(crate) async fn with_timeout<T, F>(future: F) -> DbResult<T>
where
    F: std::future::Future<Output = DbResult<T>>,
{
    tokio::time::timeout(DEFAULT_QUERY_TIMEOUT, future)
        .await
        .map_err(|_| DbError::Timeout)?
}
