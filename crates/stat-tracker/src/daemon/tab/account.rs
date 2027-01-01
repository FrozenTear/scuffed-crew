//! Account tag for one Tab capture. The own-row name read runs in
//! `analyze_frame`; this only applies Playing on and decides whether that
//! extra read may run.

use stat_tracker::account::tag_capture;
use stat_tracker::account_tag::may_attempt;
use stat_tracker::storage::LocalStore;

/// True when this Tab may spend an own-row name read in `analyze_frame`.
pub(crate) async fn should_read_account(
    store: &LocalStore,
    session_id: &str,
    saved: &[String],
    playing_on: Option<&str>,
) -> bool {
    if playing_on
        .and_then(|raw| tag_capture(saved, None, Some(raw)))
        .is_some()
    {
        return false;
    }
    if saved.len() < 2 {
        return false;
    }
    let already = if session_id.is_empty() {
        false
    } else {
        store
            .get_session_snapshots(session_id)
            .await
            .is_ok_and(|snaps| {
                // The member's own choice wins over any read, "no account"
                // included, so another read has nothing to add.
                snaps.iter().any(|row| row.account_tag().set_by_member)
                    || stat_tracker::storage::resolve_upload_account(&snaps).is_some()
            })
    };
    may_attempt(session_id, already)
}

/// Playing on wins. Otherwise the canonical name `analyze_frame` carried out.
pub(crate) fn tag_parsed_account(
    saved: &[String],
    playing_on: Option<&str>,
    account_read: Option<String>,
) -> Option<String> {
    if let Some(name) = playing_on.and_then(|raw| tag_capture(saved, None, Some(raw))) {
        return Some(name);
    }
    account_read
}
