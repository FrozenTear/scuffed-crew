//! A Tab's stored board whose report no open game takes.

use crate::*;

/// Another game opened while a Tab was read, so its report is not applied
/// and the session it stored would stay as an extra game. Remove it. The Tab
/// was pressed moments before that game opened, so its board is most likely
/// that game's own, and the next Tab reads the stats again.
///
/// Not when the game that opened has a result already: an end screen opened
/// it, and this board can be the only one of that match. Then the row stays.
/// Returns whether the session was removed.
pub(crate) async fn remove_dropped_session(
    st: &SessionState,
    store: &storage::LocalStore,
    data_dir: &std::path::Path,
    session_id: &str,
) -> bool {
    if st.active_game.as_ref().is_none_or(ActiveGame::finished) {
        return false;
    }
    if let Err(e) = store.delete_session(session_id).await {
        tracing::warn!(target: "scuffed_stat_tracker", error = %e, session_id, "the board of a dropped Tab report was not removed: it stays as its own game");
        return false;
    }
    stat_tracker::report::kit::remove(
        data_dir,
        session_id,
        stat_tracker::report::kit::KitRemoval::GameDeleted,
    );
    tracing::info!(target: "scuffed_stat_tracker", session_id, "removed the board of a dropped Tab report: no extra game");
    refresh_snapshot(store, data_dir).await;
    true
}

#[cfg(test)]
#[path = "tests_dropped_tab.rs"]
mod tests;
