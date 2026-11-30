//! Tracker health line. A game list that did not parse is an error, not
//! "Ready": the file existing is not proof it can be read.

use crate::model::Game;

pub(crate) const HEALTH_READY: &str = "Ready";
pub(crate) const HEALTH_WAITING: &str = "Waiting for a capture";
/// `live_snapshot.json` is present and could not be parsed.
pub(crate) const HEALTH_CANT_READ: &str = "Can't read games";

/// Tracker health with a notice: the tracker's own (`settings::daemon_health_notice`)
/// or a declined screen share. It takes the place of the two idle lines;
/// after a sync problem, an unreadable game list, or an earlier notice it
/// starts a new line, as the keyboard notice ends with a shell command.
pub(crate) fn health_with_ocr_notice(base: String, notice: Option<&str>) -> String {
    match notice {
        None => base,
        Some(notice) if base == HEALTH_READY || base == HEALTH_WAITING => notice.to_string(),
        Some(notice) => format!("{base}\n{notice}"),
    }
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
