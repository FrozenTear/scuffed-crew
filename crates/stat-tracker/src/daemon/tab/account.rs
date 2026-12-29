//! Account tag for one Tab capture. The own-row name read lives in
//! `stat_tracker::account_tag`; this only decides whether that read may run.

use stat_tracker::account::tag_capture;
use stat_tracker::account_tag::{
    match_index_for_own_row, may_attempt, note_attempt, read_own_row_account,
};
use stat_tracker::detect::own_row::OwnRow;
use stat_tracker::names::NameSwitch;
use stat_tracker::parse::NameMatch;
use stat_tracker::storage::LocalStore;

#[allow(clippy::too_many_arguments)]
pub(crate) async fn tag_parsed_account(
    store: &LocalStore,
    session_id: &str,
    saved: &[String],
    playing_on: Option<&str>,
    name_match: Option<&NameMatch>,
    own_row_idx: Option<usize>,
    own_row: Option<&OwnRow>,
    scoreboard: &image::DynamicImage,
    team_size: usize,
    names: &NameSwitch,
) -> Option<String> {
    if let Some(name) = playing_on.and_then(|raw| tag_capture(saved, None, Some(raw))) {
        return Some(name);
    }
    let suspect = own_row.is_some_and(|row| row.suspect());
    if let Some(index) = match_index_for_own_row(name_match, own_row_idx, suspect) {
        return tag_capture(saved, Some(index), None);
    }
    if saved.len() < 2 || suspect {
        return None;
    }
    let already = if session_id.is_empty() {
        false
    } else {
        store
            .get_session_snapshots(session_id)
            .await
            .ok()
            .and_then(|snaps| {
                stat_tracker::account::resolve_game_account(
                    snaps.iter().map(|row| row.account.as_deref()),
                )
            })
            .is_some()
    };
    if !may_attempt(session_id, already) {
        return None;
    }
    let row_idx = own_row_idx?;
    note_attempt(session_id);
    read_own_row_account(scoreboard, team_size, row_idx, saved, names)
}
