//! Tracker health line. A game list that did not parse is an error, not
//! "Ready": the file existing is not proof it can be read.

use crate::model::Game;

pub(crate) const HEALTH_READY: &str = "Ready";
pub(crate) const HEALTH_WAITING: &str = "Waiting for a capture";
/// `live_snapshot.json` is present and could not be parsed.
pub(crate) const HEALTH_CANT_READ: &str = "Can't read games";

/// Tracker health plus one notice, including a declined share or a capture
/// route line. A sentence already on the line is not repeated. An idle
/// Ready or Waiting line is replaced; a sync pause or an unreadable game
/// list stays, with the notice on the next line.
pub(crate) fn health_with_ocr_notice(base: String, notice: Option<&str>) -> String {
    crate::focus_status::health_line(base, notice, HEALTH_READY, HEALTH_WAITING)
}

/// `games_unreadable` is set when the game list file did not parse. That
/// replaces Ready. A missing file stays "Waiting for a capture". A sync
/// pause stays, with "Can't read games" on the next line.
pub(crate) fn health_status_for(
    data_dir: &std::path::Path,
    games: &[Game],
    sync: Option<(&str, &str)>,
    games_unreadable: bool,
) -> String {
    let mut base = None;
    if let Some((url, token)) = sync {
        let url = url.trim();
        if !url.is_empty()
            && let Err(e) = stat_tracker::config::validate_sync_server_url(url)
        {
            base = Some(format!("Sync paused: {}", e.message()));
        } else if !url.is_empty()
            && let Some(status) = stat_tracker::sync::auth_pause_status(data_dir, url, token)
        {
            base = Some(status.to_string());
        }
    }
    let base = base.unwrap_or_else(|| {
        if games_unreadable {
            HEALTH_CANT_READ.into()
        } else if data_dir.join("live_snapshot.json").exists() || !games.is_empty() {
            HEALTH_READY.into()
        } else {
            HEALTH_WAITING.into()
        }
    });
    if games_unreadable && base != HEALTH_CANT_READ {
        format!("{base}\n{HEALTH_CANT_READ}")
    } else {
        base
    }
}
