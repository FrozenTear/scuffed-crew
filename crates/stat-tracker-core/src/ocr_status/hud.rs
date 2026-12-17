//! The HUD hero portrait reader's line in the status file
//! ([`super::Status::hud_own_hero_notice`]), kept like the bans and picks
//! line: a process-wide copy that later status writes keep, and a write of
//! the file when it changes.

use std::path::Path;

use super::{STATUS_WRITE, read_status, write_status};

static HUD_OWN_HERO_NOTICE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn hud_own_hero_notice() -> String {
    HUD_OWN_HERO_NOTICE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone()
}

/// Write the HUD hero reader's sentence into the status file (empty clears
/// it), keeping everything else there. Later status writes keep it too.
pub fn publish_hud_own_hero_notice(data_dir: &Path, notice: &str) {
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    *HUD_OWN_HERO_NOTICE
        .lock()
        .unwrap_or_else(|err| err.into_inner()) = notice.to_string();
    let mut status = read_status(data_dir).unwrap_or_default();
    if status.hud_own_hero_notice == notice {
        return;
    }
    status.hud_own_hero_notice = notice.to_string();
    let _ = write_status(data_dir, &status);
}

#[cfg(test)]
mod tests {
    use super::super::Status;
    use super::*;

    /// Tracker health shows the HUD hero line after the bans and picks
    /// line, and on its own; an old status file has none.
    #[test]
    fn health_shows_the_hud_line_after_the_bans_line() {
        let mut s = Status::default();
        assert_eq!(s.health_notice(), None);
        s.hud_own_hero_notice = "Hero portrait reader stopped.".into();
        assert_eq!(
            s.health_notice().as_deref(),
            Some("Hero portrait reader stopped.")
        );
        s.bans_picks_notice = "Bans and picks were not read.".into();
        assert_eq!(
            s.health_notice().as_deref(),
            Some("Bans and picks were not read. Hero portrait reader stopped.")
        );
        let old: Status = serde_json::from_str("{\"pid\": 3}").unwrap();
        assert_eq!(old.hud_own_hero_notice, "");
    }

    /// The publish writes the line into the status file, keeping the rest,
    /// and an empty line clears it.
    #[test]
    fn publish_writes_the_line_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let before = Status {
            input_notice: "keep me".into(),
            ..Status::default()
        };
        write_status(dir.path(), &before).unwrap();
        publish_hud_own_hero_notice(dir.path(), "stopped");
        let after = read_status(dir.path()).unwrap();
        assert_eq!(after.hud_own_hero_notice, "stopped");
        assert_eq!(after.input_notice, "keep me");
        publish_hud_own_hero_notice(dir.path(), "");
        assert_eq!(read_status(dir.path()).unwrap().hud_own_hero_notice, "");
    }
}
