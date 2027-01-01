//! The `sync_auth.json` pause file and the status text the GUI shows for
//! it: a refused or expired token, or a pending stats delete.

use std::path::Path;

use crate::config::normalize_server_url;

use super::backoff::SYNC_FORBIDDEN_RETRY;

/// Overview health copy when the server refused the bearer token.
/// The GUI shows this string; the hint is the Settings path.
pub const SYNC_TOKEN_REJECTED_STATUS: &str = "Sync token rejected: update the token in Settings";

/// Overview health copy when the server says the bearer token has expired.
/// The GUI shows this string; the member relinks from Settings.
pub const SYNC_TOKEN_EXPIRED_STATUS: &str = "Sync token expired, relink in Settings";

/// Overview health copy while a stats delete is pending. The GUI shows this
/// string. Automatic sync stays off until a new token is saved. Undoing the
/// delete does not restore the old token.
pub const SYNC_STATS_DELETE_PENDING_STATUS: &str = "Your site stats are scheduled for deletion. To resume syncing, undo it on the website account page, then make a new sync token there and paste it into the app.";

/// Overview health copy after an HTTP 403, with the site's own `reason` when
/// it gave one. It names no token: the token is not what was refused.
pub fn forbidden_status(reason: Option<&str>) -> String {
    let said = match reason {
        Some(reason) => format!("The website said: {reason}."),
        None => "The website refused them and gave no reason.".to_string(),
    };
    format!("Uploads are on hold. {said} The tracker tries again about every hour.")
}

/// How long after a 403 it still counts: the wait before the next attempt,
/// and time for that attempt to answer.
const FORBIDDEN_COUNTS_SECS: i64 = SYNC_FORBIDDEN_RETRY.as_secs() as i64 + 10 * 60;

/// JSON `code` on HTTP 409 while a stats delete is pending.
pub(super) const STATS_DELETE_PENDING_CODE: &str = "stats_delete_pending";

pub(super) const AUTH_PAUSE_FILE: &str = "sync_auth.json";

/// Why periodic sync is paused for this URL and token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthPauseReason {
    /// HTTP 401, other than `token_expired`.
    Rejected,
    /// HTTP 401 with code `token_expired`.
    Expired,
    /// HTTP 409 with code `stats_delete_pending`. No automatic retry.
    /// Sync resumes when a new token is saved.
    DeletePending,
    /// HTTP 403. Sync tries again by itself (`SyncAttempt::Forbidden`), and
    /// at once after a restart. Recorded for the GUI only, and it stops
    /// counting on its own once that retry is over.
    Forbidden,
}

fn auth_pause_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join(AUTH_PAUSE_FILE)
}

/// Stable equality token for the bearer. Not a password hash, the file is
/// mode 0600 beside `config.toml`, which already stores the token. It only
/// answers "did this exact token change?".
pub(super) fn token_fingerprint(token: &str) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for (i, byte) in token.as_bytes().iter().enumerate() {
        h1 ^= u64::from(*byte);
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 ^= u64::from(*byte).wrapping_add(i as u64);
        h2 = h2.wrapping_mul(0xcbf29ce484222325);
    }
    format!("{h1:016x}{h2:016x}")
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct AuthPauseFile {
    server_url: String,
    token_fingerprint: String,
    /// `"rejected"` for [`AuthPauseReason::Rejected`]. `"expired"` for
    /// [`AuthPauseReason::Expired`]. `"stats_delete_pending"` for
    /// [`AuthPauseReason::DeletePending`]. `"forbidden"` for
    /// [`AuthPauseReason::Forbidden`]. Absent on a 401 or 403 an older
    /// tracker recorded ([`drop_unnamed_auth_pause`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// Raw `stats_delete_scheduled_at` from the 409 body. Formatted when the
    /// status line is read, so the date follows the machine's locale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stats_delete_scheduled_at: Option<String>,
    /// The site's reason for a 403, made safe to show (`shown_reason`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    forbidden_reason: Option<String>,
    /// When a 403 came, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    forbidden_at: Option<i64>,
}

/// Remember that this URL + token was refused (401). Mode 0600.
pub fn write_auth_pause(data_dir: &Path, server_url: &str, token: &str) -> std::io::Result<()> {
    write_auth_pause_reason(data_dir, server_url, token, AuthPauseReason::Rejected)
}

/// [`write_auth_pause`], with the GUI copy selected by `reason`.
pub fn write_auth_pause_reason(
    data_dir: &Path,
    server_url: &str,
    token: &str,
    reason: AuthPauseReason,
) -> std::io::Result<()> {
    write_auth_pause_file(data_dir, server_url, token, reason, None)
}

/// Remember a 403 for the GUI, with the site's own reason if it gave one.
pub fn write_forbidden(
    data_dir: &Path,
    server_url: &str,
    token: &str,
    why: Option<&str>,
) -> std::io::Result<()> {
    write_auth_pause_file(data_dir, server_url, token, AuthPauseReason::Forbidden, why)
}

/// [`write_auth_pause_reason`] for a stats delete, keeping the server's
/// `stats_delete_scheduled_at` so the status line can show the local date.
pub fn write_delete_pending_pause(
    data_dir: &Path,
    server_url: &str,
    token: &str,
    scheduled_at: Option<&str>,
) -> std::io::Result<()> {
    write_auth_pause_file(
        data_dir,
        server_url,
        token,
        AuthPauseReason::DeletePending,
        scheduled_at,
    )
}

fn write_auth_pause_file(
    data_dir: &Path,
    server_url: &str,
    token: &str,
    reason: AuthPauseReason,
    detail: Option<&str>,
) -> std::io::Result<()> {
    if let Some(parent) = auth_pause_path(data_dir).parent() {
        std::fs::create_dir_all(parent)?;
        crate::data_files::tighten_data_dir_root(parent);
    }
    let detail = detail
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let (scheduled_at, forbidden_reason) = match reason {
        AuthPauseReason::DeletePending => (detail, None),
        AuthPauseReason::Forbidden => (None, detail),
        AuthPauseReason::Rejected | AuthPauseReason::Expired => (None, None),
    };
    let file = AuthPauseFile {
        server_url: server_url.to_string(),
        token_fingerprint: token_fingerprint(token),
        reason: Some(
            match reason {
                AuthPauseReason::Rejected => "rejected",
                AuthPauseReason::Expired => "expired",
                AuthPauseReason::DeletePending => STATS_DELETE_PENDING_CODE,
                AuthPauseReason::Forbidden => "forbidden",
            }
            .to_string(),
        ),
        stats_delete_scheduled_at: scheduled_at,
        forbidden_reason,
        forbidden_at: (reason == AuthPauseReason::Forbidden)
            .then(|| chrono::Utc::now().timestamp()),
    };
    let path = auth_pause_path(data_dir);
    let bytes = serde_json::to_vec(&file).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    crate::fs_mode::tighten_private_file(&tmp);
    std::fs::rename(&tmp, &path)?;
    crate::fs_mode::tighten_private_file(&path);
    Ok(())
}

pub fn clear_auth_pause(data_dir: &Path) {
    let _ = std::fs::remove_file(auth_pause_path(data_dir));
}

/// Clear a pause with no reason in it. Older trackers wrote one for a
/// 401 and for a 403 alike, and it would stop uploads for good. The daemon
/// calls this at start, so the pair gets one more try; a 401 then writes its
/// pause again, by name.
pub fn drop_unnamed_auth_pause(data_dir: &Path) {
    if read_auth_pause(data_dir).is_some_and(|file| file.reason.is_none()) {
        clear_auth_pause(data_dir);
    }
}

fn read_auth_pause(data_dir: &Path) -> Option<AuthPauseFile> {
    let bytes = std::fs::read(auth_pause_path(data_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// True when this saved pair is still paused until the member changes it. A
/// 403 is not such a pause: sync tries again by itself.
///
/// A stats-delete pause matches the token alone, because a URL change does
/// not restore the old token. Other pauses match the URL and the token.
pub fn auth_pause_matches(data_dir: &Path, server_url: &str, token: &str) -> bool {
    auth_pause_reason(data_dir, server_url, token)
        .is_some_and(|reason| reason != AuthPauseReason::Forbidden)
}

/// Why this saved pair is paused. `None` when sync should keep running. A
/// 403 is [`AuthPauseReason::Forbidden`] for a little over an hour.
///
/// A stats-delete pause stays in force for the same token even if the saved
/// URL changed. A new token clears it.
pub fn auth_pause_reason(
    data_dir: &Path,
    server_url: &str,
    token: &str,
) -> Option<AuthPauseReason> {
    let file = read_auth_pause(data_dir)?;
    let token_ok = file.token_fingerprint == token_fingerprint(token);
    // A file from before URLs were normalised may hold the slash at the end.
    let url_ok = normalize_server_url(&file.server_url) == normalize_server_url(server_url);
    let reason = match file.reason.as_deref() {
        Some("expired") => AuthPauseReason::Expired,
        Some(STATS_DELETE_PENDING_CODE) => AuthPauseReason::DeletePending,
        Some("forbidden") => {
            let age = chrono::Utc::now().timestamp() - file.forbidden_at?;
            if age.abs() >= FORBIDDEN_COUNTS_SECS {
                return None;
            }
            AuthPauseReason::Forbidden
        }
        _ => AuthPauseReason::Rejected,
    };
    match reason {
        AuthPauseReason::DeletePending if token_ok => Some(AuthPauseReason::DeletePending),
        AuthPauseReason::DeletePending => None,
        other if token_ok && url_ok => Some(other),
        _ => None,
    }
}

/// GUI health line when this URL and token are paused. `None` when sync
/// should keep running. A stats-delete pause includes the local calendar
/// date when the pause file stored `stats_delete_scheduled_at`.
pub fn auth_pause_status(data_dir: &Path, server_url: &str, token: &str) -> Option<String> {
    let reason = auth_pause_reason(data_dir, server_url, token)?;
    let file = read_auth_pause(data_dir);
    Some(match reason {
        AuthPauseReason::Rejected => SYNC_TOKEN_REJECTED_STATUS.to_string(),
        AuthPauseReason::Expired => SYNC_TOKEN_EXPIRED_STATUS.to_string(),
        AuthPauseReason::DeletePending => {
            delete_pending_status(file.and_then(|f| f.stats_delete_scheduled_at).as_deref())
        }
        AuthPauseReason::Forbidden => {
            forbidden_status(file.and_then(|f| f.forbidden_reason).as_deref())
        }
    })
}

/// Status sentence for a pending stats delete. `scheduled_at` is the raw
/// server timestamp. A missing or unparseable value keeps the sentence
/// without a date.
pub fn delete_pending_status(scheduled_at: Option<&str>) -> String {
    match scheduled_at.and_then(format_local_date) {
        Some(date) => format!(
            "Your site stats are scheduled for deletion on {date}. To resume syncing, undo it on the website account page, then make a new sync token there and paste it into the app."
        ),
        None => SYNC_STATS_DELETE_PENDING_STATUS.to_string(),
    }
}

/// English calendar date: full month name, day, and year, for example
/// October 26, 2026. The day is the machine's local calendar day, with no
/// clock time. `None` when `raw` is not an RFC3339 timestamp.
pub fn format_local_date(raw: &str) -> Option<String> {
    let parsed = chrono::DateTime::parse_from_rfc3339(raw.trim()).ok()?;
    let formatted = parsed
        .with_timezone(&chrono::Local)
        .format("%B %-d, %Y")
        .to_string();
    if formatted.is_empty() {
        None
    } else {
        Some(formatted)
    }
}
