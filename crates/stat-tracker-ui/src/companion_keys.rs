//! Companion page keys and the "Hold the stream page" switch (0.7.1 C5).
//!
//! Settings live in `ui_state.json` with the hide bind, so they never count
//! as changes waiting: they are not `config.toml` keys. The desktop app
//! handles the evdev binds and the `companion_next`, `companion_prev` and
//! `companion_safe` file triggers, and writes those steps to
//! `<data_dir>/companion_page.json`. The overlay tick applies auto-advance
//! and auto-return from the status file's
//! `companion_stage` (the C3 shape), through `read_companion_stage` and the
//! C3 freshness bound (see [`stage_from_status`]). A missing pid, a pid
//! that does not match, a `seen` more than
//! [`stat_tracker::companion_stage::SEEN_FUTURE_SLACK_SECS`] ahead, or a
//! stale stage other than a lock is ignored, so the last page stays. A
//! stale lock is the match start: back to Tonight. The companion process
//! reads the page file on its tick.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use iced::{Subscription, Task};

use crate::app::{Message, TrackerApp};
use crate::hotkey::{self, HotkeyAction};
use crate::overlay_pages::{self, PageState, Stage, vote_maps_read};
use crate::seasons;

/// Q6 choice: next and previous are Super+Shift+N and Super+Shift+B, which
/// parse with the existing bind parser and are not stock niri default binds.
/// Safe-page is Super+Shift+G, not Super+Shift+T: T is toggle-window-floating
/// in the owner's niri config. Super+Shift+C is the hide bind and
/// is in use. Super+Shift+P is niri's power-off-monitors.
pub const DEFAULT_NEXT_BIND: &str = "Super+Shift+N";
pub const DEFAULT_PREV_BIND: &str = "Super+Shift+B";
/// The safe-page bind the spec names.
pub const DEFAULT_SAFE_BIND: &str = overlay_pages::DEFAULT_SAFE_BIND;

pub const NEXT_TRIGGER: &str = "companion_next";
pub const PREV_TRIGGER: &str = "companion_prev";
pub const SAFE_TRIGGER: &str = "companion_safe";

/// How often the companion overlay ticks: it re-reads the page file, applies
/// the status-file stage to the page, and refreshes the snapshot when its
/// mtime changed. Bans and picks rebuilds only when the snapshot mtime, the
/// page, More maps or the companion stage changed.
pub const COMPANION_TICK: std::time::Duration = std::time::Duration::from_millis(250);

/// Next, previous and safe-page binds, plus "Hold the stream page".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageKeys {
    pub next_bind: String,
    pub prev_bind: String,
    pub safe_bind: String,
    pub hold_stream_page: bool,
}

impl Default for PageKeys {
    fn default() -> Self {
        Self {
            next_bind: DEFAULT_NEXT_BIND.to_string(),
            prev_bind: DEFAULT_PREV_BIND.to_string(),
            safe_bind: DEFAULT_SAFE_BIND.to_string(),
            hold_stream_page: false,
        }
    }
}

impl PageKeys {
    /// Trim; blank or unparsable binds fall back to the default for that key.
    pub fn normalized(
        next_bind: &str,
        prev_bind: &str,
        safe_bind: &str,
        hold_stream_page: bool,
    ) -> Self {
        Self {
            next_bind: normalize_bind(next_bind, DEFAULT_NEXT_BIND),
            prev_bind: normalize_bind(prev_bind, DEFAULT_PREV_BIND),
            safe_bind: normalize_bind(safe_bind, DEFAULT_SAFE_BIND),
            hold_stream_page,
        }
    }
}

fn normalize_bind(raw: &str, default: &str) -> String {
    validate_bind("bind", raw, default).unwrap_or_else(|_| default.to_string())
}

fn validate_bind(name: &str, raw: &str, default: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(default.to_string());
    }
    hotkey::parse_bind(trimmed)
        .map(|bind| bind.to_string())
        .map_err(|e| format!("{name}: {e}"))
}

/// A next, previous or safe-page command from a key or a file trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageCmd {
    Next,
    Prev,
    Safe,
}

impl PageCmd {
    pub fn apply(self, state: PageState) -> PageState {
        self.apply_with_more_maps(state, false)
    }

    pub fn apply_with_more_maps(self, state: PageState, has_more_maps: bool) -> PageState {
        match self {
            PageCmd::Next => overlay_pages::next_page_with_more_maps(state, has_more_maps),
            PageCmd::Prev => overlay_pages::previous_page(state),
            PageCmd::Safe => overlay_pages::safe_page(state),
        }
    }
}

/// Last seen mtimes of the three page-file triggers.
#[derive(Debug, Clone, Default)]
pub struct TriggerMtimes {
    pub next: Option<SystemTime>,
    pub prev: Option<SystemTime>,
    pub safe: Option<SystemTime>,
}

pub fn page_file(data_dir: &Path) -> PathBuf {
    data_dir.join("companion_page.json")
}

pub fn trigger_path(data_dir: &Path, name: &str) -> PathBuf {
    data_dir.join(name)
}

/// Missing file / unreadable file -> the default Tonight page.
pub fn load_page_state(data_dir: &Path) -> PageState {
    let Ok(bytes) = std::fs::read(page_file(data_dir)) else {
        return PageState::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// Written to a temporary file in the same folder and renamed into place,
/// so the companion, which reads the file every tick, never sees a half
/// written file (a torn read loads as the default page). The tmp name
/// includes this process id and a counter, so the overlay and the GUI
/// never share one tmp file.
pub fn save_page_state(data_dir: &Path, state: PageState) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let bytes = serde_json::to_vec_pretty(&state)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let path = page_file(data_dir);
    let tmp = page_tmp_path(data_dir);
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

fn page_tmp_path(data_dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    data_dir.join(format!(
        "companion_page.json.{}.{n}.tmp",
        std::process::id()
    ))
}

pub fn load_page_keys(data_dir: &Path) -> PageKeys {
    seasons::load_page_keys(data_dir)
}

/// A new companion starts on Tonight, keeping the hold, the last stage
/// and `in_match`. Launch is when a stream is most likely up.
pub fn start_companion_pages(data_dir: &Path) -> PageState {
    let state = PageState {
        page: overlay_pages::Page::Tonight,
        more_maps_open: false,
        ..load_page_state(data_dir)
    };
    if let Err(e) = save_page_state(data_dir, state) {
        tracing::warn!(error = %e, "failed to write companion_page.json");
    }
    state
}

pub fn save_page_keys(data_dir: &Path, keys: &PageKeys) -> std::io::Result<()> {
    seasons::save_page_keys(data_dir, keys)
}

/// Hide bind plus the three page binds, when the companion is enabled.
pub fn hotkey_subscriptions(app: &TrackerApp) -> Vec<Subscription<Message>> {
    let mut out = Vec::new();
    if !app.companion_enabled() {
        return out;
    }
    if app.overlay_hotkey.enabled
        && let Ok(bind) = hotkey::parse_bind(&app.overlay_hotkey.bind)
    {
        out.push(hotkey::subscription(bind));
    }
    out.extend(page_subscriptions(&app.page_keys));
    out
}

/// The three page binds and the action each one fires, in next, previous,
/// safe-page order.
pub fn page_binds(keys: &PageKeys) -> [(&str, HotkeyAction); 3] {
    [
        (keys.next_bind.as_str(), HotkeyAction::NextPage),
        (keys.prev_bind.as_str(), HotkeyAction::PrevPage),
        (keys.safe_bind.as_str(), HotkeyAction::SafePage),
    ]
}

/// Evdev subscriptions for the three page binds. A bind that does not
/// parse subscribes nothing.
pub fn page_subscriptions(keys: &PageKeys) -> Vec<Subscription<Message>> {
    let mut out = Vec::new();
    for (bind, action) in page_binds(keys) {
        if let Ok(parsed) = hotkey::parse_bind(bind) {
            out.push(hotkey::subscription_with(parsed, action));
        }
    }
    out
}

/// True when `path` mtime advanced since `last`. An existing file at first
/// sight does not fire (startup), same as [`hotkey::consume_toggle`].
pub fn consume_trigger(path: &Path, last: &mut Option<SystemTime>) -> bool {
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    match (mtime, *last) {
        (Some(now), Some(prev)) if now > prev => {
            *last = Some(now);
            true
        }
        (Some(now), None) => {
            *last = Some(now);
            false
        }
        (None, _) => {
            *last = None;
            false
        }
        _ => false,
    }
}

/// The first page trigger whose file mtime advanced, in next, previous,
/// safe-page order.
pub fn consume_page_triggers(data_dir: &Path, last: &mut TriggerMtimes) -> Option<PageCmd> {
    if consume_trigger(&trigger_path(data_dir, NEXT_TRIGGER), &mut last.next) {
        return Some(PageCmd::Next);
    }
    if consume_trigger(&trigger_path(data_dir, PREV_TRIGGER), &mut last.prev) {
        return Some(PageCmd::Prev);
    }
    if consume_trigger(&trigger_path(data_dir, SAFE_TRIGGER), &mut last.safe) {
        return Some(PageCmd::Safe);
    }
    None
}

/// Map the status file's `companion_stage` (C3) to a page-model stage.
///
/// Reads through [`stat_tracker::companion_stage::read_companion_stage`].
/// Missing file, missing field, a file that does not parse, no live pid,
/// a pid that does not match, a `seen` more than
/// [`stat_tracker::companion_stage::SEEN_FUTURE_SLACK_SECS`] ahead, or
/// `unknown` -> `None`, so the last page stays.
///
/// A current hero ban is the lock the page jumps on: `MapLocked { map_read:
/// true }`, so the page auto-advances to Bans and picks. A current hero
/// select is `None` (no change): on ocr-v1, and on the default reader
/// without a `select_a_preferred_hero` mask (it falls back to the OCR
/// phrases while OCR is on), the hero select detector also confirms
/// Assemble Your Team, the in-match hero select, and the status file does
/// not say which screen it was, so a hero select never raises Bans and
/// picks. Detect publishes no loading or live-match phase (its
/// loading-screen check feeds only the pre-game screen watcher), so a hero
/// select or hero ban that is no longer
/// [`stat_tracker::companion_stage::stage_is_current`] (the screen went
/// away and no known screen followed) is `MatchStart`, and the page goes
/// back to Tonight. A stale hero select before any ban maps to
/// `MatchStart`; `overlay_pages::on_stage` leaves `in_match` clear, so a
/// later current hero ban can still jump. Any other stage that is no
/// longer current is `None`. A current `match_end` is `MatchEnd`.
///
/// How late that return is: `seen` trails the last tick that saw the
/// screen by up to 4 s ([`stat_tracker::companion_stage::SEEN_REFRESH_SECS`]
/// less 1 s), the screen leaves up to one poll after that tick, and the
/// stage reads as stale from `seen` plus the bound
/// ([`stat_tracker::companion_stage::seen_current_for_secs`]) plus 1 s, on
/// the app's next 1 s tick. So Tonight comes back from the bound less 4 s
/// less one poll to the bound plus 2 s after the screen leaves: about 4.5
/// to 12 s at the new reader's automatic 1.5 s poll (bound 10 s) and about
/// 6 to 16 s at classic OCR's automatic 4 s poll (bound 14 s).
pub fn stage_from_status(
    data_dir: &Path,
    live_pid: Option<u32>,
    now: i64,
    poll_interval: Duration,
) -> Option<Stage> {
    use stat_tracker::companion_stage::{StageKind, stage_is_current};
    let pid = live_pid?;
    let stage = stat_tracker::companion_stage::read_companion_stage(data_dir, pid)?;
    let locked = matches!(stage.kind, StageKind::HeroSelect | StageKind::HeroBan);
    if !stage_is_current(stage.seen, now, poll_interval) {
        // Too old, not too far ahead: a `seen` from the future is not
        // trusted at all.
        return (locked && stage.seen < now).then_some(Stage::MatchStart);
    }
    match stage.kind {
        StageKind::MapVote => Some(Stage::MapVote {
            maps_read: vote_maps_read(&stage.maps),
        }),
        StageKind::HeroBan => Some(Stage::MapLocked { map_read: true }),
        // ocr-v1, or the default reader without a select_a_preferred_hero
        // mask: may be the in-match Assemble Your Team screen.
        StageKind::HeroSelect => None,
        StageKind::InGame => Some(Stage::MatchStart),
        StageKind::MatchEnd => Some(Stage::MatchEnd),
        StageKind::Unknown => None,
    }
}

pub fn apply_status(
    state: PageState,
    data_dir: &Path,
    live_pid: Option<u32>,
    now: i64,
    poll_interval: Duration,
    hold_stream_page: bool,
) -> PageState {
    match stage_from_status(data_dir, live_pid, now, poll_interval) {
        Some(stage) => overlay_pages::on_stage(state, stage, hold_stream_page),
        None => state,
    }
}

/// True when the Bans and picks card currently has a More maps list.
/// Uses the same season-filtered [`crate::overlay::hint_games`] as the overlay.
pub(crate) fn companion_has_more_maps(app: &TrackerApp, state: PageState) -> bool {
    if state.page != overlay_pages::Page::BansAndPicks {
        return false;
    }
    let poll = app
        .saved_config
        .auto_detect
        .poll_interval(app.saved_config.reader.is_new());
    let now = chrono::Utc::now().timestamp();
    let locked =
        crate::overlay_bans::locked_map_name(&app.data_dir, &state, app.fixture, now, poll);
    let games =
        crate::overlay::hint_games(&app.games, app.fixture, &app.seasons.seasons, &app.season);
    let page = crate::overlay_bans::build_page(
        &games,
        locked.as_deref(),
        app.saved_config.bans_picks_reader,
        false,
    );
    !page.more_maps.is_empty()
}

impl TrackerApp {
    /// Apply a page command and write the page file at once.
    pub(crate) fn apply_companion_page(&mut self, cmd: PageCmd) -> Task<Message> {
        let current = load_page_state(&self.data_dir);
        let has_more_maps = companion_has_more_maps(self, current);
        let state = cmd.apply_with_more_maps(current, has_more_maps);
        if let Err(e) = save_page_state(&self.data_dir, state) {
            tracing::warn!(error = %e, "failed to write companion_page.json");
        }
        Task::none()
    }

    /// File triggers for next, previous and safe page. The overlay tick
    /// owns the status-file stage switch, so this tick does not write
    /// auto-advance or auto-return.
    pub(crate) fn tick_companion_pages(&mut self) {
        if let Some(cmd) = consume_page_triggers(&self.data_dir, &mut self.page_triggers) {
            let _ = self.apply_companion_page(cmd);
        }
    }
}

/// A bind the Settings page is editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageBind {
    Next,
    Prev,
    Safe,
}

impl PageBind {
    pub fn get(self, keys: &PageKeys) -> &str {
        match self {
            PageBind::Next => &keys.next_bind,
            PageBind::Prev => &keys.prev_bind,
            PageBind::Safe => &keys.safe_bind,
        }
    }

    pub fn set(self, keys: &mut PageKeys, value: String) {
        match self {
            PageBind::Next => keys.next_bind = value,
            PageBind::Prev => keys.prev_bind = value,
            PageBind::Safe => keys.safe_bind = value,
        }
    }

    fn draft(self, drafts: &PageBindDrafts) -> Option<&str> {
        match self {
            PageBind::Next => drafts.next.as_deref(),
            PageBind::Prev => drafts.prev.as_deref(),
            PageBind::Safe => drafts.safe.as_deref(),
        }
    }

    pub fn set_draft(self, drafts: &mut PageBindDrafts, value: String) {
        match self {
            PageBind::Next => drafts.next = Some(value),
            PageBind::Prev => drafts.prev = Some(value),
            PageBind::Safe => drafts.safe = Some(value),
        }
    }

    pub fn clear_draft(self, drafts: &mut PageBindDrafts) {
        match self {
            PageBind::Next => drafts.next = None,
            PageBind::Prev => drafts.prev = None,
            PageBind::Safe => drafts.safe = None,
        }
    }

    /// The field text: a draft while typing, otherwise the committed bind.
    pub fn shown<'a>(self, keys: &'a PageKeys, drafts: &'a PageBindDrafts) -> &'a str {
        self.draft(drafts).unwrap_or_else(|| self.get(keys))
    }
}

/// Typed page-bind fields that are not yet committed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageBindDrafts {
    pub next: Option<String>,
    pub prev: Option<String>,
    pub safe: Option<String>,
}

fn bind_key(raw: &str) -> Option<String> {
    hotkey::parse_bind(raw).ok().map(|b| b.to_string())
}

/// Commit one page bind. A blank draft is refused, and a bind that matches
/// the hide bind or another page bind is refused.
pub fn commit_page_bind(
    keys: &PageKeys,
    kind: PageBind,
    raw: &str,
    hide_bind: &str,
) -> Result<PageKeys, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("The shortcut cannot be blank.".into());
    }
    let parsed = hotkey::parse_bind(trimmed)?;
    let parsed = parsed.to_string();
    if bind_key(hide_bind).as_deref() == Some(parsed.as_str()) {
        return Err("That shortcut is already the hide bind.".into());
    }
    for other in [PageBind::Next, PageBind::Prev, PageBind::Safe] {
        if other != kind && bind_key(other.get(keys)).as_deref() == Some(parsed.as_str()) {
            return Err("That shortcut is already used by another page key.".into());
        }
    }
    let mut next = keys.clone();
    kind.set(&mut next, parsed);
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay_pages::Page;

    fn parse_ok(raw: &str) -> String {
        hotkey::parse_bind(raw).expect(raw).to_string()
    }

    #[test]
    fn default_binds_parse_and_normalize() {
        assert_eq!(parse_ok(DEFAULT_NEXT_BIND), "Super+Shift+N");
        assert_eq!(parse_ok(DEFAULT_PREV_BIND), "Super+Shift+B");
        assert_eq!(parse_ok(DEFAULT_SAFE_BIND), "Super+Shift+G");
        let keys = PageKeys::normalized(" super+shift+n ", "", "nope", true);
        assert_eq!(keys.next_bind, "Super+Shift+N");
        assert_eq!(keys.prev_bind, DEFAULT_PREV_BIND);
        assert_eq!(keys.safe_bind, DEFAULT_SAFE_BIND);
        assert!(keys.hold_stream_page);
        let keys = PageKeys::default();
        assert_eq!(
            commit_page_bind(&keys, PageBind::Next, "  ", "Super+Shift+C").unwrap_err(),
            "The shortcut cannot be blank."
        );
        assert_eq!(
            commit_page_bind(&keys, PageBind::Next, "Super+Shift+C", "Super+Shift+C").unwrap_err(),
            "That shortcut is already the hide bind."
        );
        assert_eq!(
            commit_page_bind(&keys, PageBind::Prev, DEFAULT_SAFE_BIND, "Super+Shift+C")
                .unwrap_err(),
            "That shortcut is already used by another page key."
        );
        let saved =
            commit_page_bind(&keys, PageBind::Next, "Super+Shift+J", "Super+Shift+C").unwrap();
        assert_eq!(saved.next_bind, "Super+Shift+J");
        assert_eq!(saved.prev_bind, DEFAULT_PREV_BIND);
    }

    #[test]
    fn file_triggers_fire_on_a_later_mtime() {
        // The README documents these names for compositor binds
        // (`touch <data_dir>/companion_safe`), so a rename would silently
        // break user setups.
        assert_eq!(NEXT_TRIGGER, "companion_next");
        assert_eq!(PREV_TRIGGER, "companion_prev");
        assert_eq!(SAFE_TRIGGER, "companion_safe");
        let dir = tempfile::tempdir().unwrap();
        let mut last = TriggerMtimes::default();
        assert_eq!(consume_page_triggers(dir.path(), &mut last), None);
        let next = trigger_path(dir.path(), NEXT_TRIGGER);
        std::fs::write(&next, b"").unwrap();
        // First sight of an existing file does not fire.
        assert_eq!(consume_page_triggers(dir.path(), &mut last), None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&next, b"").unwrap();
        assert_eq!(
            consume_page_triggers(dir.path(), &mut last),
            Some(PageCmd::Next)
        );
        assert_eq!(consume_page_triggers(dir.path(), &mut last), None);

        let prev = trigger_path(dir.path(), PREV_TRIGGER);
        std::fs::write(&prev, b"").unwrap();
        assert_eq!(consume_page_triggers(dir.path(), &mut last), None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&prev, b"").unwrap();
        assert_eq!(
            consume_page_triggers(dir.path(), &mut last),
            Some(PageCmd::Prev)
        );

        let safe = trigger_path(dir.path(), SAFE_TRIGGER);
        std::fs::write(&safe, b"").unwrap();
        assert_eq!(consume_page_triggers(dir.path(), &mut last), None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&safe, b"").unwrap();
        assert_eq!(
            consume_page_triggers(dir.path(), &mut last),
            Some(PageCmd::Safe)
        );
    }

    /// A page key press should show on the companion within a quarter
    /// second, and the companion only sees it on its next page-file read.
    #[test]
    fn the_companion_tick_is_at_most_a_quarter_second() {
        assert!(
            COMPANION_TICK <= Duration::from_millis(250),
            "COMPANION_TICK is {COMPANION_TICK:?}: a page key press should show on the \
             companion within a quarter second"
        );
    }

    #[test]
    fn page_binds_map_each_bind_to_its_own_action() {
        let keys = PageKeys {
            next_bind: "Super+Shift+J".into(),
            prev_bind: "Super+Shift+K".into(),
            safe_bind: "Super+Shift+L".into(),
            hold_stream_page: false,
        };
        assert_eq!(
            page_binds(&keys),
            [
                ("Super+Shift+J", HotkeyAction::NextPage),
                ("Super+Shift+K", HotkeyAction::PrevPage),
                ("Super+Shift+L", HotkeyAction::SafePage),
            ]
        );
        let cmds: Vec<PageCmd> = page_binds(&keys)
            .iter()
            .map(|(_, action)| match action.message() {
                Message::CompanionPage(cmd) => cmd,
                other => panic!("{action:?} sends {other:?}, not a page command"),
            })
            .collect();
        assert_eq!(cmds, [PageCmd::Next, PageCmd::Prev, PageCmd::Safe]);
        assert_eq!(page_subscriptions(&keys).len(), 3);
        // A letter with no modifier is not a valid bind: no listener.
        let bad = PageKeys {
            next_bind: "N".into(),
            ..keys
        };
        assert_eq!(page_subscriptions(&bad).len(), 2);
    }

    #[test]
    fn hold_plus_next_page_clears_the_hold() {
        let held = overlay_pages::safe_page(PageState::default());
        assert!(held.held);
        assert_eq!(held.page, Page::Tonight);
        let next = PageCmd::Next.apply(held);
        assert!(!next.held);
        assert_eq!(next.page, Page::MapVote);
    }

    const LIVE_PID: u32 = 7;
    const NOW: i64 = 1_000;

    fn poll() -> std::time::Duration {
        stat_tracker::config::NEW_READER_POLL_INTERVAL
    }

    fn write_stage(dir: &std::path::Path, pid: u32, kind: &str, maps: &str, seen: i64) {
        let status = stat_tracker::ocr_status::status_path(dir);
        std::fs::write(
            status,
            format!(
                r#"{{"pid":{pid},"companion_stage":{{"kind":"{kind}","maps":{maps},"since":{seen},"seen":{seen}}}}}"#
            ),
        )
        .unwrap();
    }

    fn apply_now(state: PageState, dir: &std::path::Path, hold: bool) -> PageState {
        apply_status(state, dir, Some(LIVE_PID), NOW, poll(), hold)
    }

    #[test]
    fn hold_the_stream_page_suppresses_auto_advance() {
        let dir = tempfile::tempdir().unwrap();
        write_stage(
            dir.path(),
            LIVE_PID,
            "map_vote",
            r#"["Busan","Ilios","Lijiang Tower"]"#,
            NOW,
        );
        let start = PageState::default();
        let held = apply_now(start, dir.path(), true);
        assert_eq!(held.page, Page::Tonight);
        assert_eq!(held.stage, Stage::MapVote { maps_read: true });
        let advanced = apply_now(start, dir.path(), false);
        assert_eq!(advanced.page, Page::MapVote);
    }

    #[test]
    fn status_maps_lock_and_match_start() {
        let dir = tempfile::tempdir().unwrap();
        // A current hero select changes nothing (it may be the in-match
        // Assemble Your Team screen on ocr-v1); the ban is the lock.
        write_stage(dir.path(), LIVE_PID, "hero_select", "[]", NOW);
        let start = PageState::default();
        assert_eq!(apply_now(start, dir.path(), false), start);
        write_stage(dir.path(), LIVE_PID, "hero_ban", "[]", NOW);
        let locked = apply_now(start, dir.path(), false);
        assert_eq!(locked.page, Page::BansAndPicks);
        assert_eq!(locked.stage, Stage::MapLocked { map_read: true });

        write_stage(dir.path(), LIVE_PID, "in_game", "[]", NOW);
        let back = apply_now(locked, dir.path(), true);
        assert_eq!(back.page, Page::Tonight);
        assert_eq!(back.stage, Stage::MatchStart);
    }

    #[test]
    fn hero_ban_then_unread_vote_leaves_tonight() {
        let dir = tempfile::tempdir().unwrap();
        write_stage(dir.path(), LIVE_PID, "hero_ban", "[]", NOW);
        let s = apply_now(PageState::default(), dir.path(), false);
        assert_eq!(s.page, Page::BansAndPicks);
        // A new vote (unread) means the old lock is over: Tonight.
        write_stage(dir.path(), LIVE_PID, "map_vote", "[]", NOW);
        let s = apply_now(s, dir.path(), false);
        assert_eq!(s.page, Page::Tonight);
        assert!(!s.in_match);
    }

    #[test]
    fn page_file_round_trips_and_unknown_status_leaves_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let state = overlay_pages::safe_page(PageState {
            page: Page::Tonight,
            held: false,
            stage: Stage::MapVote { maps_read: true },
            ..PageState::default()
        });
        save_page_state(dir.path(), state).unwrap();
        assert_eq!(load_page_state(dir.path()), state);

        write_stage(dir.path(), LIVE_PID, "unknown", "[]", NOW);
        assert_eq!(apply_now(state, dir.path(), false), state);
        std::fs::write(stat_tracker::ocr_status::status_path(dir.path()), r#"{}"#).unwrap();
        assert_eq!(apply_now(state, dir.path(), false), state);
    }

    #[test]
    fn a_stale_seen_or_wrong_pid_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let start = PageState::default();
        let bound = stat_tracker::companion_stage::seen_current_for_secs(poll());
        // Age bound+1 is stale (10 s at the new reader's 1.5 s poll, then +1).
        write_stage(
            dir.path(),
            LIVE_PID,
            "map_vote",
            r#"["Busan","Ilios","Lijiang Tower"]"#,
            NOW - (bound + 1),
        );
        assert_eq!(apply_now(start, dir.path(), false), start);

        write_stage(
            dir.path(),
            LIVE_PID,
            "map_vote",
            r#"["Busan","Ilios","Lijiang Tower"]"#,
            NOW,
        );
        let wrong = apply_status(start, dir.path(), Some(LIVE_PID + 1), NOW, poll(), false);
        assert_eq!(wrong, start);
        let none = apply_status(start, dir.path(), None, NOW, poll(), false);
        assert_eq!(none, start);
        let current = apply_now(start, dir.path(), false);
        assert_eq!(current.page, Page::MapVote);
    }

    #[test]
    fn a_seen_further_ahead_than_the_slack_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let start = PageState::default();
        let slack = stat_tracker::companion_stage::SEEN_FUTURE_SLACK_SECS;
        write_stage(
            dir.path(),
            LIVE_PID,
            "map_vote",
            r#"["Busan","Ilios","Lijiang Tower"]"#,
            NOW + slack + 1,
        );
        assert_eq!(apply_now(start, dir.path(), false), start);

        write_stage(
            dir.path(),
            LIVE_PID,
            "map_vote",
            r#"["Busan","Ilios","Lijiang Tower"]"#,
            NOW + 1,
        );
        let within = apply_now(start, dir.path(), false);
        assert_eq!(within.page, Page::MapVote);
    }

    /// The page file is replaced by a rename, never rewritten in place: a
    /// reader holding the old file still sees the old, whole state, and no
    /// temporary file is left behind.
    #[test]
    fn the_page_file_is_replaced_by_a_rename() {
        use std::io::Read;
        let dir = tempfile::tempdir().unwrap();
        let first = PageState {
            page: Page::BansAndPicks,
            held: false,
            ..PageState::default()
        };
        save_page_state(dir.path(), first).unwrap();
        let mut old = std::fs::File::open(page_file(dir.path())).unwrap();
        let second = PageState {
            page: Page::Matchup,
            ..PageState::default()
        };
        save_page_state(dir.path(), second).unwrap();
        let mut text = String::new();
        old.read_to_string(&mut text).unwrap();
        let held: PageState = serde_json::from_str(&text).unwrap();
        assert_eq!(held, first, "the old file was rewritten in place");
        assert_eq!(load_page_state(dir.path()), second);
        assert!(!dir.path().join("companion_page.json.tmp").exists());
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name())
            .filter(|name| {
                let name = name.to_string_lossy();
                name.starts_with("companion_page.json.") && name.ends_with(".tmp")
            })
            .collect();
        assert!(leftovers.is_empty(), "tmp leftovers: {leftovers:?}");
    }

    /// Overlay and GUI are two processes. A leftover shared tmp must not be
    /// renamed over the page, and this process's tmp name includes its pid.
    #[test]
    fn page_writes_use_a_per_process_tmp_name() {
        let dir = tempfile::tempdir().unwrap();
        let first = PageState {
            page: Page::BansAndPicks,
            held: true,
            ..PageState::default()
        };
        save_page_state(dir.path(), first).unwrap();
        std::fs::write(dir.path().join("companion_page.json.tmp"), b"{not json").unwrap();
        let second = PageState {
            page: Page::Matchup,
            held: true,
            ..PageState::default()
        };
        save_page_state(dir.path(), second).unwrap();
        assert_eq!(load_page_state(dir.path()), second);
        assert_eq!(
            std::fs::read(dir.path().join("companion_page.json.tmp")).unwrap(),
            b"{not json",
            "save must not rename a shared companion_page.json.tmp"
        );
        let name = page_tmp_path(dir.path())
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            name.contains(&std::process::id().to_string()),
            "tmp name {name} should include the pid"
        );
        assert_ne!(name, "companion_page.json.tmp");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| {
                n.starts_with("companion_page.json.")
                    && n.ends_with(".tmp")
                    && n != "companion_page.json.tmp"
            })
            .collect();
        assert!(leftovers.is_empty(), "tmp leftovers: {leftovers:?}");
    }

    #[test]
    fn more_maps_follows_the_selected_season_window() {
        let (_dir, mut app) = crate::fixtures::test_app();
        app.fixture = Some(crate::cli::FixtureKind::Sample);
        app.games = Vec::new();
        app.seasons.seasons = serde_json::from_str(crate::fixtures::sample_seasons_json()).unwrap();
        let bans = PageState {
            page: Page::BansAndPicks,
            ..PageState::default()
        };
        // Sample companion bans sit in October 2026, inside season 17.
        app.season = crate::model::SeasonSel::Season("season-17".into());
        assert!(companion_has_more_maps(&app, bans));
        // Season 16 has none of that ban history, so the card has no list.
        app.season = crate::model::SeasonSel::Season("season-16".into());
        assert!(!companion_has_more_maps(&app, bans));
        let next =
            overlay_pages::next_page_with_more_maps(bans, companion_has_more_maps(&app, bans));
        assert_eq!(next.page, Page::Matchup);
        assert!(!next.more_maps_open);
    }

    #[test]
    fn more_maps_follows_the_live_locked_map_from_status() {
        let (dir, mut app) = crate::fixtures::test_app();
        app.fixture = None;
        app.games = crate::fixtures_companion::sample_games();
        app.season = crate::model::SeasonSel::AllTime;
        let bans = PageState {
            page: Page::BansAndPicks,
            ..PageState::default()
        };
        let now = chrono::Utc::now().timestamp();
        std::fs::write(dir.path().join("daemon.pid"), format!("{LIVE_PID}\n")).unwrap();
        write_stage(
            dir.path(),
            LIVE_PID,
            "hero_ban",
            r#"["Circuit Royal"]"#,
            now,
        );
        assert_eq!(
            crate::overlay_bans::locked_map_name(dir.path(), &bans, None, now, poll()).as_deref(),
            Some("Circuit Royal")
        );
        assert!(companion_has_more_maps(&app, bans));
        write_stage(dir.path(), LIVE_PID, "hero_ban", "[]", now);
        assert_eq!(
            crate::overlay_bans::locked_map_name(dir.path(), &bans, None, now, poll()),
            None
        );
        assert!(!companion_has_more_maps(&app, bans));
    }
}
