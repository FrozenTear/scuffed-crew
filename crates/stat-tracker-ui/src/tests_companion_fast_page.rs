//! Overlay 250 ms tick applies the stage-to-page switch, the GUI tick does
//! not rewrite the same page file, and Bans and picks rebuilds only when
//! the snapshot, page, More maps, companion stage or remembered locked map
//! changed.

use std::path::Path;
use std::time::SystemTime;

use crate::cli::Cli;
use crate::companion_keys::{load_page_keys, load_page_state, save_page_keys, save_page_state};
use crate::overlay::OverlayApp;
use crate::overlay_pages::{Page, PageState, Stage};

const PID: u32 = 7;

fn companion_cli(data_dir: &Path) -> Cli {
    Cli {
        data_dir: data_dir.to_path_buf(),
        fixture: None,
        seasons_url: None,
        companion: true,
        help: false,
        version: false,
        replace: false,
    }
}

fn write_pid(dir: &Path) {
    std::fs::write(dir.join("daemon.pid"), format!("{PID}\n")).unwrap();
}

fn write_stage(dir: &Path, kind: &str, maps: &str, seen: i64) {
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir),
        format!(
            r#"{{"pid":{PID},"companion_stage":{{"kind":"{kind}","maps":{maps},"since":{seen},"seen":{seen}}}}}"#
        ),
    )
    .unwrap();
}

fn page_mtime(dir: &Path) -> SystemTime {
    std::fs::metadata(dir.join("companion_page.json"))
        .unwrap()
        .modified()
        .unwrap()
}

fn live_overlay(dir: &Path) -> OverlayApp {
    OverlayApp::load(&companion_cli(dir))
}

#[test]
fn overlay_tick_jumps_to_bans_and_picks_without_the_gui_tick() {
    let dir = tempfile::tempdir().unwrap();
    write_pid(dir.path());
    let mut overlay = live_overlay(dir.path());
    assert_eq!(load_page_state(dir.path()).page, Page::Tonight);

    let now = chrono::Utc::now().timestamp();
    write_stage(dir.path(), "hero_ban", "[]", now);
    overlay.refresh();

    assert_eq!(overlay.model.pages.page, Page::BansAndPicks);
    assert_eq!(load_page_state(dir.path()).page, Page::BansAndPicks);
}

#[test]
fn overlay_tick_keeps_hold_hero_select_and_map_vote_rules() {
    let dir = tempfile::tempdir().unwrap();
    write_pid(dir.path());
    let mut overlay = live_overlay(dir.path());
    let now = chrono::Utc::now().timestamp();

    write_stage(
        dir.path(),
        "map_vote",
        r#"["Busan","Ilios","Lijiang Tower"]"#,
        now,
    );
    overlay.refresh();
    assert_eq!(overlay.model.pages.page, Page::MapVote);

    write_stage(dir.path(), "hero_select", "[]", now);
    overlay.refresh();
    assert_eq!(
        overlay.model.pages.page,
        Page::MapVote,
        "hero_select makes no change"
    );

    write_stage(dir.path(), "hero_ban", "[]", now);
    overlay.refresh();
    assert_eq!(overlay.model.pages.page, Page::BansAndPicks);

    let held_dir = tempfile::tempdir().unwrap();
    write_pid(held_dir.path());
    let mut keys = load_page_keys(held_dir.path());
    keys.hold_stream_page = true;
    save_page_keys(held_dir.path(), &keys).unwrap();
    let mut held = live_overlay(held_dir.path());
    write_stage(held_dir.path(), "hero_ban", "[]", now);
    held.refresh();
    assert_eq!(held.model.pages.page, Page::Tonight);
    assert_eq!(held.model.pages.stage, Stage::MapLocked { map_read: true });
}

#[test]
fn a_new_companion_still_starts_on_tonight() {
    let dir = tempfile::tempdir().unwrap();
    save_page_state(
        dir.path(),
        PageState {
            page: Page::BansAndPicks,
            ..PageState::default()
        },
    )
    .unwrap();
    let overlay = live_overlay(dir.path());
    assert_eq!(overlay.model.pages.page, Page::Tonight);
    assert_eq!(load_page_state(dir.path()).page, Page::Tonight);
}

#[test]
fn gui_tick_does_not_rewrite_the_page_the_overlay_already_wrote() {
    let (dir, mut app) = crate::fixtures::test_app();
    app.fixture = None;
    app.daemon.pid = Some(PID);
    write_pid(dir.path());
    let mut overlay = live_overlay(dir.path());
    let now = chrono::Utc::now().timestamp();
    write_stage(dir.path(), "hero_ban", "[]", now);

    overlay.refresh();
    assert_eq!(load_page_state(dir.path()).page, Page::BansAndPicks);
    let written = page_mtime(dir.path());
    std::thread::sleep(std::time::Duration::from_millis(20));

    app.tick_companion_pages();
    assert_eq!(load_page_state(dir.path()).page, Page::BansAndPicks);
    assert_eq!(
        page_mtime(dir.path()),
        written,
        "GUI tick rewrote companion_page.json after the overlay already applied the stage"
    );

    overlay.refresh();
    assert_eq!(
        page_mtime(dir.path()),
        written,
        "a second overlay tick rewrote companion_page.json with the same stage"
    );
}

#[test]
fn bans_and_picks_does_not_rebuild_when_nothing_changed() {
    let dir = tempfile::tempdir().unwrap();
    write_pid(dir.path());
    save_page_state(
        dir.path(),
        PageState {
            page: Page::BansAndPicks,
            ..PageState::default()
        },
    )
    .unwrap();
    let mut overlay = live_overlay(dir.path());
    overlay.model.pages.page = Page::BansAndPicks;
    save_page_state(dir.path(), overlay.model.pages).unwrap();
    overlay.refresh();
    let built = overlay.model.bans_picks.clone();
    overlay.model.bans_picks.missing_map = Some("sentinel-not-rebuilt".into());

    overlay.refresh();
    assert_eq!(
        overlay.model.bans_picks.missing_map.as_deref(),
        Some("sentinel-not-rebuilt"),
        "Bans and picks rebuilt even though snapshot, page, More maps and stage were unchanged"
    );

    overlay.model.bans_picks = built;
    let now = chrono::Utc::now().timestamp();
    write_stage(dir.path(), "hero_ban", r#"["Circuit Royal"]"#, now);
    overlay.refresh();
    assert_ne!(
        overlay.model.bans_picks.missing_map.as_deref(),
        Some("sentinel-not-rebuilt"),
        "a companion stage change must rebuild Bans and picks"
    );
}

fn tracker_standin() -> std::path::PathBuf {
    use std::sync::OnceLock;
    static BIN: OnceLock<std::path::PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!(
            "scuffed-stat-tracker-standin-ui-page-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("standin.c");
        let bin = dir.join("scuffed-stat-tracker");
        std::fs::write(
            &src,
            "#include <unistd.h>\nint main(void){for(;;)pause();}\n",
        )
        .unwrap();
        let status = std::process::Command::new("cc")
            .args(["-O2", "-o"])
            .arg(&bin)
            .arg(&src)
            .status()
            .expect("cc");
        assert!(status.success(), "stand-in compile failed");
        bin
    })
    .clone()
}

struct LiveDaemon {
    child: std::process::Child,
}

impl Drop for LiveDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_live_daemon(dir: &Path) -> LiveDaemon {
    let mut child = std::process::Command::new(tracker_standin())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(
        child.try_wait().unwrap().is_none(),
        "stand-in tracker exited immediately"
    );
    let pid = child.id();
    let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
    std::fs::write(dir.join("daemon.pid"), format!("{pid}\n{ticks}\n")).unwrap();
    LiveDaemon { child }
}

#[test]
fn bans_and_picks_rebuilds_when_the_remembered_locked_map_changes() {
    let dir = tempfile::tempdir().unwrap();
    let _daemon = write_live_daemon(dir.path());
    save_page_state(
        dir.path(),
        PageState {
            page: Page::BansAndPicks,
            ..PageState::default()
        },
    )
    .unwrap();
    let mut overlay = live_overlay(dir.path());
    overlay.model.pages.page = Page::BansAndPicks;
    save_page_state(dir.path(), overlay.model.pages).unwrap();
    overlay.refresh();
    overlay.model.bans_picks.missing_map = Some("sentinel-not-rebuilt".into());

    let pid = std::process::id();
    let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
    let now = chrono::Utc::now().timestamp();
    let body = serde_json::json!({
        "ow_pid": pid,
        "ow_start_ticks": ticks,
        "locked_map": "Circuit Royal",
        "updated_at": now,
    });
    std::fs::write(
        dir.path().join(stat_tracker::companion_game::FILE_NAME),
        serde_json::to_vec(&body).unwrap(),
    )
    .unwrap();
    overlay.refresh();
    assert_ne!(
        overlay.model.bans_picks.missing_map.as_deref(),
        Some("sentinel-not-rebuilt"),
        "a remembered locked map appearing must rebuild Bans and picks"
    );

    overlay.model.bans_picks.missing_map = Some("sentinel-not-rebuilt".into());
    std::fs::remove_file(dir.path().join(stat_tracker::companion_game::FILE_NAME)).unwrap();
    overlay.refresh();
    assert_ne!(
        overlay.model.bans_picks.missing_map.as_deref(),
        Some("sentinel-not-rebuilt"),
        "a remembered locked map going away must rebuild Bans and picks"
    );
}

#[test]
fn bans_and_picks_rebuilds_when_the_page_or_more_maps_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut overlay = live_overlay(dir.path());
    overlay.model.pages.page = Page::BansAndPicks;
    save_page_state(dir.path(), overlay.model.pages).unwrap();
    overlay.refresh();
    overlay.model.bans_picks.missing_map = Some("sentinel-not-rebuilt".into());

    overlay.model.pages.more_maps_open = true;
    save_page_state(dir.path(), overlay.model.pages).unwrap();
    overlay.refresh();
    assert_ne!(
        overlay.model.bans_picks.missing_map.as_deref(),
        Some("sentinel-not-rebuilt"),
        "opening More maps must rebuild Bans and picks"
    );

    overlay.model.bans_picks.missing_map = Some("sentinel-not-rebuilt".into());
    overlay.model.pages.page = Page::Tonight;
    overlay.model.pages.more_maps_open = false;
    save_page_state(dir.path(), overlay.model.pages).unwrap();
    overlay.refresh();
    overlay.model.pages.page = Page::BansAndPicks;
    save_page_state(dir.path(), overlay.model.pages).unwrap();
    overlay.model.bans_picks.missing_map = Some("sentinel-not-rebuilt".into());
    overlay.refresh();
    assert_ne!(
        overlay.model.bans_picks.missing_map.as_deref(),
        Some("sentinel-not-rebuilt"),
        "returning to Bans and picks must rebuild the page"
    );
}
