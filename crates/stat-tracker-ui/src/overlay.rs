//! P3 companion overlay, design-doc §4.6.
//!
//! The main window stays on `iced::daemon` + tray (P4). The overlay is a
//! same-binary `--companion` process on `iced_layershell` (`Layer::Overlay`,
//! keyboard none, exclusive zone 0) so the game keeps input. Parent starts
//! and stops that child from [`overlay_visible`]. Manual hide is session-scoped
//! ([`OverlayHold`]): it sticks until the game ends, then the next launch
//! auto-shows. Esc is N/A (`KeyboardInteractivity::None`). The show/hide
//! shortcut (Settings → Companion, default Super+Shift+C) is the same action
//! as tray **Hide / show overlay**, it toggles [`OverlayHold`] now. Hide
//! sticks until the game ends; show mid-session clears the hold.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, TimeDelta, Utc};
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Background, Border, Element, Fill, Padding, Shadow};
use scuffed_types::Season;
use stat_tracker::detect::MatchOutcome;
use stat_tracker::game_running::GameProcessGate;

use crate::aggregate::{Record, aggregate};
use crate::cli::{Cli, FixtureKind};
use crate::model::{Game, Outcome, Role, SeasonSel, display_hero_name};
use crate::overlay_marks::{
    indicator_labels, page_indicator_dots, safe_page_footer_label, tonight_strip_cells,
    tonight_strip_labels,
};
use crate::overlay_pages::{self, Page, PageState};
use crate::overview::tonight_games;
use crate::seasons;
use crate::snapshot::{self, games_from_snapshot};
use crate::theme::{
    self, FONT_BOLD, FONT_EXTRABOLD, FONT_MEDIUM, FONT_SEMIBOLD, GRID_GAP, PAD_INNER, SIZE_BODY,
    SIZE_LABEL, SIZE_META, SIZE_TITLE, STRIPE, TEXT, TEXT_2, TEXT_3,
};

/// UX Spec companion-spec: width 360, bottom-right, margins 24, exclusive zone 0.
pub const OVERLAY_WIDTH: u32 = 360;
pub const OVERLAY_MARGIN: i32 = 24;
pub const OVERLAY_EXCLUSIVE_ZONE: i32 = 0;
pub const OVERLAY_NAMESPACE: &str = "scuffed-companion";

const LAST_GAME_HEIGHT: f32 = 196.0;
const MINI_HERO_HEIGHT: f32 = 52.0;
const RESPAWN_GRACE: Duration = Duration::from_secs(2);
const PROCESS_SESSION_KEY: &str = "process";
const FIXTURE_SESSION_KEY: &str = "fixture";
/// Same default as `Config::session_window_secs`.
pub const DEFAULT_SESSION_WINDOW_SECS: u64 = 1800;

/// Manual hide is scoped to one live game. Auto-show resumes when that
/// process ends and the next one starts, we do not reopen mid-session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum OverlayHold {
    #[default]
    Auto,
    Hidden(String),
}

impl OverlayHold {
    pub fn from_persisted(key: Option<String>) -> Self {
        match key.filter(|k| !k.is_empty()) {
            Some(k) => Self::Hidden(k),
            None => Self::Auto,
        }
    }

    pub fn persisted_key(&self) -> Option<&str> {
        match self {
            Self::Auto => None,
            Self::Hidden(k) => Some(k.as_str()),
        }
    }
}

/// After [`reconcile_hold`]: show only when a game is live and the user has
/// not hidden this session.
pub fn overlay_visible(hold: &OverlayHold, game_running: bool) -> bool {
    game_running && matches!(hold, OverlayHold::Auto)
}

/// Bind / release a session hide. `key` is [`resolve_live_session_key`].
///
/// Hide sticks until the **process** ends (`key` is `None`). A new match id
/// or a `process` ↔ `session_id` swap while Overwatch is still up keeps the
/// hold, we do not reopen mid-session. Next launch (None, then a key) is Auto.
pub fn reconcile_hold(hold: OverlayHold, key: Option<&str>) -> OverlayHold {
    match (hold, key) {
        (OverlayHold::Auto, _) => OverlayHold::Auto,
        (OverlayHold::Hidden(_), None) => OverlayHold::Auto,
        (OverlayHold::Hidden(_), Some(c)) => OverlayHold::Hidden(c.to_string()),
    }
}

/// Tray / main-window toggle. No-op when no game is live (nothing to hide).
/// Hide while live sticks until [`reconcile_hold`] sees the game end.
pub fn toggle_hold(hold: OverlayHold, key: Option<&str>) -> OverlayHold {
    let Some(k) = key else {
        return OverlayHold::Auto;
    };
    match hold {
        OverlayHold::Auto => OverlayHold::Hidden(k.to_string()),
        OverlayHold::Hidden(_) => OverlayHold::Auto,
    }
}

/// Identity of the live game, if any.
///
/// Process-first: `active_game.json` never opens the gate. The daemon
/// leaves that file on disk after a match. Empty process names are not
/// running. While the process is live the file may supply a `session_id`
/// only for an unfinished game inside `window_secs`; otherwise the key
/// is `process` (hide before the first Tab).
pub fn resolve_live_session_key(
    data_dir: &Path,
    fixture: bool,
    window_secs: u64,
    now: DateTime<Utc>,
    process_running: bool,
) -> Option<String> {
    if fixture {
        return Some(FIXTURE_SESSION_KEY.into());
    }
    if !process_running {
        return None;
    }
    Some(
        live_active_game_key(data_dir, window_secs, now)
            .unwrap_or_else(|| PROCESS_SESSION_KEY.into()),
    )
}

/// Unfinished `active_game.json` session still inside the sitting window.
/// Decided outcomes and stale `last_activity` are ignored.
pub fn live_active_game_key(
    data_dir: &Path,
    window_secs: u64,
    now: DateTime<Utc>,
) -> Option<String> {
    let bytes = std::fs::read(data_dir.join("active_game.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let id = v.get("session_id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let outcome = v.get("outcome").and_then(|o| o.as_str()).unwrap_or("");
    if MatchOutcome::parse_lenient(outcome).is_decided() {
        return None;
    }
    let last = parse_last_activity(&v)?;
    let age = now.signed_duration_since(last);
    if age < TimeDelta::zero() || age > crate::aggregate::secs_delta(window_secs) {
        return None;
    }
    Some(id.to_string())
}

/// Games-tab session that should use the in-progress card.
///
/// Same file rules as [`live_active_game_key`]: a decided or stale
/// `active_game.json` is not live, and the game process has to be running.
pub fn in_progress_session_id(
    data_dir: &Path,
    window_secs: u64,
    now: DateTime<Utc>,
    process_running: bool,
) -> Option<String> {
    if !process_running {
        return None;
    }
    live_active_game_key(data_dir, window_secs, now)
}

/// Session the tracker still has open, including after the result is stored.
///
/// [`live_active_game_key`] drops a decided game, which is right for the
/// Playing card. The Rank cell still needs the open session through the
/// rank settle, so this keeps a decided `active_game.json` while it is
/// recent and the game process is running.
pub fn open_session_id(
    data_dir: &Path,
    window_secs: u64,
    now: DateTime<Utc>,
    process_running: bool,
) -> Option<String> {
    if !process_running {
        return None;
    }
    open_active_game_key(data_dir, window_secs, now)
}

/// `active_game.json` session still inside the sitting window, decided or not.
fn open_active_game_key(data_dir: &Path, window_secs: u64, now: DateTime<Utc>) -> Option<String> {
    let bytes = std::fs::read(data_dir.join("active_game.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let id = v.get("session_id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let last = parse_last_activity(&v)?;
    let age = now.signed_duration_since(last);
    if age < TimeDelta::zero() || age > crate::aggregate::secs_delta(window_secs) {
        return None;
    }
    Some(id.to_string())
}

fn parse_last_activity(v: &serde_json::Value) -> Option<DateTime<Utc>> {
    let raw = v.get("last_activity")?;
    if let Some(s) = raw.as_str() {
        return DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|dt| dt.with_timezone(&Utc));
    }
    None
}

pub fn active_game_session_id(data_dir: &Path) -> Option<String> {
    let bytes = std::fs::read(data_dir.join("active_game.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let id = v.get("session_id")?.as_str()?.trim();
    (!id.is_empty()).then(|| id.to_string())
}

/// One game-process gate for a GUI process. The main window polls about once
/// a second, and the companion refreshes when the snapshot changes. A new
/// gate on each call has no cache, so the on-change line fires every time.
/// Rebuild this only when the configured names change. The scan itself is
/// cached for about 5 seconds, so a start or an exit can show up that late,
/// plus the 1 second tick.
///
/// The line is debug ([`GameProcessGate::for_gui`]). The daemon's own gate
/// stays at info. Empty names are not running: the daemon treats empty as
/// "gate off, always capture", and the overlay must not stay up all day.
pub struct ProcessCheck {
    names: Vec<String>,
    gate: GameProcessGate,
}

impl ProcessCheck {
    pub fn new(names: &[String]) -> Self {
        Self {
            names: names.to_vec(),
            gate: GameProcessGate::for_gui(names),
        }
    }

    /// Whether a configured process is running. Empty `names` is false.
    pub fn is_running(&mut self, names: &[String]) -> bool {
        if self.names != names {
            self.names = names.to_vec();
            self.gate = GameProcessGate::for_gui(names);
        }
        if self.names.is_empty() {
            return false;
        }
        self.gate.is_running()
    }

    /// Live game from this gate. Fixture mode does not scan.
    pub fn detect(
        &mut self,
        data_dir: &Path,
        names: &[String],
        fixture: bool,
        window_secs: u64,
        now: DateTime<Utc>,
    ) -> bool {
        resolve_live_session_key(
            data_dir,
            fixture,
            window_secs,
            now,
            fixture || self.is_running(names),
        )
        .is_some()
    }
}

/// One-shot process scan, for tests only. Empty names mean not running.
///
/// A poll must keep a [`ProcessCheck`] and call it again. This builds a
/// fresh debug gate, so it logs the change every time it is called.
#[cfg(test)]
fn process_is_running(names: &[String]) -> bool {
    if names.is_empty() {
        return false;
    }
    GameProcessGate::for_gui(names).is_running()
}

/// Layer-shell numbers the runner applies. Kept free of Wayland types so
/// unit tests do not need a compositor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayShellSpec {
    pub width: u32,
    pub height: u32,
    pub margin: i32,
    /// Bottom-right, 24 px margin: clear of the pick and ban map name.
    pub anchor_bottom: bool,
    pub anchor_right: bool,
    pub exclusive_zone: i32,
    pub layer_overlay: bool,
    pub keyboard_none: bool,
    pub events_transparent: bool,
    /// Capture output name from config; `None` = compositor active output.
    pub output: Option<String>,
}

pub fn overlay_shell_spec(height: u32, capture_output: Option<&str>) -> OverlayShellSpec {
    OverlayShellSpec {
        width: OVERLAY_WIDTH,
        height: height.max(200),
        margin: OVERLAY_MARGIN,
        anchor_bottom: true,
        anchor_right: true,
        exclusive_zone: OVERLAY_EXCLUSIVE_ZONE,
        layer_overlay: true,
        keyboard_none: true,
        events_transparent: true,
        output: capture_output
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayLastGame {
    pub map_name: String,
    pub hero: String,
    pub role: Role,
    pub outcome: Outcome,
    pub elims: u32,
    pub deaths: u32,
    pub assists: u32,
    pub damage: u32,
    pub healing: u32,
    pub mitigation: u32,
    pub played_at: DateTime<Utc>,
}

impl OverlayLastGame {
    fn from_game(game: &Game) -> Self {
        Self {
            map_name: game.display_map(),
            hero: game.display_hero(),
            role: game.role,
            outcome: game.outcome,
            elims: game.elims,
            deaths: game.deaths,
            assists: game.assists,
            damage: game.damage,
            healing: game.healing,
            mitigation: game.mitigation,
            played_at: game.played_at,
        }
    }

    pub fn has_stat_line(&self) -> bool {
        self.elims + self.deaths + self.assists + self.damage + self.healing + self.mitigation > 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayHero {
    pub hero: String,
    pub role: Role,
    pub record: Record,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayModel {
    pub season_label: String,
    pub record: Record,
    pub last_game: Option<OverlayLastGame>,
    pub tonight_outcomes: Vec<Outcome>,
    pub top_heroes: Vec<OverlayHero>,
    pub last_tab: String,
    pub sync_label: String,
    pub live: bool,
    /// One-line footer when a companion shortcut is on. `None` when disabled.
    pub hotkey_hint: Option<String>,
    /// The page on show and the safe-page hold (`overlay_pages`).
    pub pages: PageState,
    /// The safe-page bind shown in the hold footer.
    pub safe_bind: String,
    /// `live_snapshot.json` is present and did not parse.
    pub list_unreadable: bool,
    /// Per-map records in the season window, for the Map vote page.
    pub map_stats: Vec<crate::per_map::MapStats>,
    /// The Map vote page from the read vote names and [`Self::map_stats`].
    pub map_vote: crate::overlay_map_vote::MapVotePage,
    /// The Bans and picks page for the locked map, or the unread-map line.
    pub bans_picks: crate::overlay_bans::BansPicksPage,
    /// The Matchup page for the locked map and current hero.
    pub matchup: crate::overlay_matchup::MatchupPage,
}

impl OverlayModel {
    pub fn win_rate_line(&self) -> String {
        format!(
            "{} · {:.0}% · {}",
            self.season_label,
            self.record.win_rate_pct(),
            self.record.wl_label()
        )
    }
}

pub fn build_model(
    games: &[Game],
    seasons: &[Season],
    season: &SeasonSel,
    clock: DateTime<Utc>,
    sync_on: bool,
    live: bool,
) -> OverlayModel {
    let window = seasons::window_for(season, seasons);
    let season_stats = aggregate(games, window, None);
    let in_window = crate::aggregate::filter_games(
        games,
        &crate::aggregate::GameFilter {
            window,
            ..Default::default()
        },
    );
    let tonight: Vec<&Game> = tonight_games(games, clock);
    let tonight_owned: Vec<Game> = tonight.iter().copied().cloned().collect();
    let tonight_stats = aggregate(&tonight_owned, None, None);

    let last_game = tonight
        .first()
        .copied()
        .or_else(|| games.first())
        .map(OverlayLastGame::from_game);

    let last_tab = last_game
        .as_ref()
        .map(|g| format!("Last Tab {}", crate::model::local_hm(g.played_at)))
        .unwrap_or_else(|| "No Tab yet".into());

    OverlayModel {
        season_label: season_label(season, seasons),
        record: season_stats.record,
        last_game,
        tonight_outcomes: tonight.iter().map(|g| g.outcome).collect(),
        top_heroes: tonight_stats
            .heroes
            .into_iter()
            .take(3)
            .map(|h| OverlayHero {
                hero: display_hero_name(&h.hero),
                role: h.role,
                record: h.record,
            })
            .collect(),
        last_tab,
        sync_label: if sync_on {
            "Sync on".into()
        } else {
            "Sync off".into()
        },
        live,
        hotkey_hint: None,
        pages: PageState::default(),
        safe_bind: overlay_pages::DEFAULT_SAFE_BIND.to_string(),
        list_unreadable: false,
        map_stats: crate::per_map::map_stats(&in_window),
        map_vote: Default::default(),
        bans_picks: crate::overlay_bans::build_page(
            &in_window.iter().copied().cloned().collect::<Vec<_>>(),
            None,
            true,
            false,
        ),
        matchup: crate::overlay_matchup::build_page(
            &in_window.iter().copied().cloned().collect::<Vec<_>>(),
            None,
            None,
            true,
        ),
    }
}

fn season_label(sel: &SeasonSel, seasons: &[Season]) -> String {
    match sel {
        SeasonSel::AllTime => "All time".into(),
        SeasonSel::Season(id) => seasons
            .iter()
            .find(|s| &s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Season".into()),
    }
}

/// Height of the layer surface. Layer-shell needs an explicit size; this
/// tracks the card stack so the panel is "height to content".
pub fn content_height(model: &OverlayModel) -> u32 {
    // The page indicator row, on every page.
    let mut h: u32 = 16 + 18 + 12;
    if model.pages.held {
        h += 22;
    }
    if model.pages.page != Page::Tonight {
        // Indicator and footer, plus the Map vote body on that page.
        h += 36 + 16;
        if model.pages.page == Page::MapVote {
            h += GRID_GAP as u32 + crate::overlay_map_vote::body_height(&model.map_vote);
        }
        if model.pages.page == Page::BansAndPicks {
            h += GRID_GAP as u32 + crate::overlay_bans::body_height(&model.bans_picks);
        }
        if model.pages.page == Page::Matchup {
            h += GRID_GAP as u32 + crate::overlay_matchup::body_height(&model.matchup);
        }
        if model.hotkey_hint.is_some() {
            h += 22;
        }
        return h.clamp(200, 900);
    }
    h += 48 + 12;
    h += if model.last_game.is_some() { 196 } else { 72 };
    h += 12 + 28;
    h += 12 + 18;
    if model.top_heroes.is_empty() {
        h += 36;
    } else {
        h += model.top_heroes.len() as u32 * 56;
    }
    h += 12 + 36 + 16;
    if model.hotkey_hint.is_some() {
        h += 22;
    }
    h.clamp(200, 900)
}

pub fn companion_copy(showing: bool, game_running: bool) -> &'static str {
    if showing {
        "Companion showing"
    } else if game_running {
        "Companion hidden"
    } else {
        "Companion waiting for game"
    }
}

// ── parent spawn ─────────────────────────────────────────────────────────

pub struct CompanionChild {
    child: Child,
    spawned_at: Instant,
}

impl Drop for CompanionChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn companion_pid_path(data_dir: &Path) -> PathBuf {
    data_dir.join("companion.pid")
}

fn cmdline_has_companion(pid: u32) -> bool {
    let path = format!("/proc/{pid}/cmdline");
    let Ok(raw) = std::fs::read(&path) else {
        return false;
    };
    raw.split(|b| *b == 0).any(|arg| arg == b"--companion")
}

fn stop_stale_companion(data_dir: &Path) {
    let path = companion_pid_path(data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(pid) = text.trim().parse::<u32>() else {
        let _ = std::fs::remove_file(&path);
        return;
    };
    if cmdline_has_companion(pid) {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
    let _ = std::fs::remove_file(&path);
}

pub fn spawn_companion(
    data_dir: &Path,
    fixture: Option<FixtureKind>,
) -> anyhow::Result<CompanionChild> {
    stop_stale_companion(data_dir);
    let child = companion_command(&std::env::current_exe()?, data_dir, fixture).spawn()?;
    let _ = std::fs::write(companion_pid_path(data_dir), child.id().to_string());
    Ok(CompanionChild {
        child,
        spawned_at: Instant::now(),
    })
}

/// `own_exe` is what `current_exe` says. After an update it ends in
/// ` (deleted)`, so the path without that is started.
pub(crate) fn companion_command(
    own_exe: &Path,
    data_dir: &Path,
    fixture: Option<FixtureKind>,
) -> Command {
    let mut cmd = Command::new(crate::instance::relaunch_path(own_exe));
    cmd.arg("--companion")
        .arg("--data-dir")
        .arg(data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Some(kind) = fixture {
        cmd.arg("--fixture").arg(kind.name());
    }
    cmd
}

pub fn stop_companion(child: &mut Option<CompanionChild>, data_dir: &Path) {
    if let Some(mut c) = child.take() {
        let _ = c.child.kill();
        let _ = c.child.wait();
    }
    let _ = std::fs::remove_file(companion_pid_path(data_dir));
}

/// Start / keep / stop the overlay process. Returns a user-facing error once
/// when the child dies immediately (typical on hosts with no compositor).
pub fn reconcile_companion(
    child: &mut Option<CompanionChild>,
    want: bool,
    data_dir: &Path,
    fixture: Option<FixtureKind>,
    spawn_blocked: &mut bool,
) -> Option<String> {
    if !want {
        *spawn_blocked = false;
        stop_companion(child, data_dir);
        return None;
    }
    if *spawn_blocked {
        return None;
    }
    if let Some(c) = child.as_mut() {
        match c.child.try_wait() {
            Ok(Some(status)) => {
                let quick = c.spawned_at.elapsed() < RESPAWN_GRACE;
                let _ = child.take();
                let _ = std::fs::remove_file(companion_pid_path(data_dir));
                if quick {
                    *spawn_blocked = true;
                    return Some(if status.success() {
                        "Companion overlay closed".into()
                    } else {
                        "Companion overlay needs a Wayland compositor with layer-shell".into()
                    });
                }
            }
            Ok(None) => return None,
            Err(_) => {
                stop_companion(child, data_dir);
            }
        }
    }
    match spawn_companion(data_dir, fixture) {
        Ok(c) => {
            *child = Some(c);
            None
        }
        Err(e) => {
            *spawn_blocked = true;
            Some(format!("Could not start companion overlay: {e}"))
        }
    }
}

// ── iced view (shared by the companion process) ──────────────────────────

#[derive(Debug, Clone, Copy)]
pub enum OverlayViewMessage {
    Tick,
}

pub fn view<'a>(model: &'a OverlayModel) -> Element<'a, OverlayViewMessage> {
    let mut body = column![page_indicator(&model.pages)]
        .spacing(GRID_GAP)
        .width(Fill);
    // Tonight, Map vote, Bans and picks, and Matchup have content; Tip
    // shows the indicator and the footer. Nothing hint-related is ever
    // drawn on Tonight.
    if model.pages.page == Page::MapVote {
        body = body.push(crate::overlay_map_vote::view(&model.map_vote));
    }
    if model.pages.page == Page::BansAndPicks {
        body = body.push(crate::overlay_bans::view(&model.bans_picks));
    }
    if model.pages.page == Page::Matchup {
        body = body.push(crate::overlay_matchup::view(&model.matchup));
    }
    if model.pages.page == Page::Tonight {
        body = body.push(header_row(model));
        body = body.push(last_game_card(
            model.last_game.as_ref(),
            model.list_unreadable,
        ));
        body = body.push(tonight_strip(&model.tonight_outcomes));
        body = body.push(heroes_block(&model.top_heroes, model.list_unreadable));
    }
    body = body.push(footer_row(model));

    container(body)
        .padding(PAD_INNER)
        .width(OVERLAY_WIDTH as f32)
        .style(theme::companion_panel)
        .clip(true)
        .into()
}

fn header_row(model: &OverlayModel) -> Element<'_, OverlayViewMessage> {
    row![
        status_dot(model.live),
        text(ellipsize(&model.win_rate_line(), 42))
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT)
            .width(Fill)
            .wrapping(iced::widget::text::Wrapping::None),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

fn status_dot<'a>(live: bool) -> Element<'a, OverlayViewMessage> {
    let color = if live { theme::OK } else { TEXT_3 };
    container(space().width(8).height(8))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Copy and ink for the empty last-game card. An unreadable list is the
/// warning color. A list that read and is empty stays quiet.
fn empty_card(list_unreadable: bool) -> (&'static str, iced::Color) {
    if list_unreadable {
        (crate::snapshot_notice::GAMES_LIST_WARNING, theme::WARN)
    } else {
        (
            "No games yet tonight. Press Tab in-game to capture the scoreboard.",
            TEXT_3,
        )
    }
}

fn last_game_card(
    game: Option<&OverlayLastGame>,
    list_unreadable: bool,
) -> Element<'_, OverlayViewMessage> {
    let Some(game) = game else {
        let (copy, ink) = empty_card(list_unreadable);
        return container(
            text(copy)
                .size(SIZE_BODY)
                .font(FONT_MEDIUM)
                .color(ink)
                .width(Fill)
                .wrapping(iced::widget::text::Wrapping::Word),
        )
        .padding(PAD_INNER)
        .width(Fill)
        .height(72.0)
        .style(theme::surface_panel)
        .clip(true)
        .into();
    };

    let mut col = column![
        label(game.role.label()),
        text(ellipsize(&game.map_name, 28))
            .size(SIZE_TITLE)
            .font(FONT_EXTRABOLD)
            .color(TEXT)
            .width(Fill)
            .wrapping(iced::widget::text::Wrapping::None),
        text(format!(
            "{}  ·  {}",
            ellipsize(&game.hero, 18),
            crate::model::local_hm(game.played_at)
        ))
        .size(SIZE_META)
        .font(FONT_MEDIUM)
        .color(TEXT_2),
        text(game.outcome.label().to_ascii_uppercase())
            .size(SIZE_LABEL)
            .font(FONT_BOLD)
            .color(theme::outcome_color(game.outcome)),
    ]
    .spacing(4);

    if game.has_stat_line() {
        col = col.push(stat_line(game));
    }

    overlay_card_shell(game.role, game.outcome, col.into(), LAST_GAME_HEIGHT)
}

fn stat_line(game: &OverlayLastGame) -> Element<'static, OverlayViewMessage> {
    // Two rows of three, a 6-across row crushes labels at 360px.
    column![
        row![
            stat_box("E", game.elims),
            stat_box("D", game.deaths),
            stat_box("A", game.assists),
        ]
        .spacing(6)
        .width(Fill),
        row![
            stat_box("DMG", game.damage),
            stat_box("HEAL", game.healing),
            stat_box("MIT", game.mitigation),
        ]
        .spacing(6)
        .width(Fill),
    ]
    .spacing(6)
    .width(Fill)
    .into()
}

fn stat_box(label_s: &'static str, value: u32) -> Element<'static, OverlayViewMessage> {
    container(
        column![
            text(label_s)
                .size(SIZE_LABEL)
                .font(FONT_SEMIBOLD)
                .color(TEXT_3),
            text(format_stat(value))
                .size(SIZE_META)
                .font(FONT_BOLD)
                .color(TEXT),
        ]
        .spacing(2)
        .align_x(Alignment::Center)
        .width(Fill),
    )
    .padding(Padding::from([4, 6]))
    .width(Fill)
    .style(theme::stat_box)
    .into()
}

fn format_stat(n: u32) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
}

/// The letter in a Tonight square, so the result is not colour alone. An
/// unknown result has no letter.
pub fn outcome_letter(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Win => "W",
        Outcome::Loss => "L",
        Outcome::Draw => "D",
        Outcome::Unknown => "",
    }
}

fn tonight_strip(outcomes: &[Outcome]) -> Element<'static, OverlayViewMessage> {
    let labels = tonight_strip_labels(outcomes);
    let mut row = row![label("Tonight")].spacing(6).align_y(Alignment::Center);
    if outcomes.is_empty() {
        row = row.push(
            text(labels[0].clone())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    } else {
        let (shown, _) = tonight_strip_cells(outcomes);
        for (outcome, letter) in shown.iter().zip(labels.iter()) {
            let mark = text(letter.clone())
                .size(SIZE_LABEL)
                .font(FONT_BOLD)
                .color(theme::BG);
            row = row.push(
                container(mark)
                    .center_x(14)
                    .center_y(16)
                    .style(theme::stripe(*outcome)),
            );
        }
        if let Some(plus) = labels.iter().find(|s| s.starts_with('+')) {
            row = row.push(
                text(plus.clone())
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT_2),
            );
        }
    }
    row.into()
}

/// Four dots and the page name in words, on every in-match page. The
/// Tonight pip carries a T, the lit dot is larger and filled, and the name
/// is spelled out, so colour is never the only cue. Tip shows only its
/// name. The hold adds its tag beside the name.
fn page_indicator(pages: &PageState) -> Element<'static, OverlayViewMessage> {
    let labels = indicator_labels(pages);
    let mut row = row![].spacing(6).align_y(Alignment::Center);
    for (i, lit) in page_indicator_dots(pages).into_iter().enumerate() {
        let dot = page_dot(lit);
        row = match labels.pip {
            Some(pip) if i == 0 => {
                let pip = text(pip).size(SIZE_LABEL).font(FONT_BOLD).color(if lit {
                    TEXT
                } else {
                    TEXT_3
                });
                row.push(row![pip, dot].spacing(3).align_y(Alignment::Center))
            }
            _ => row.push(dot),
        };
    }
    row = row.push(
        text(labels.name)
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT),
    );
    if let Some(tag) = labels.tag {
        row = row.push(
            container(text(tag).size(SIZE_LABEL).font(FONT_SEMIBOLD).color(TEXT))
                .padding(Padding::from([2, 8]))
                .style(|_t| container::Style {
                    background: Some(Background::Color(theme::ACCENT_SOFT)),
                    border: Border {
                        color: theme::ACCENT,
                        width: 1.0,
                        radius: theme::RADIUS_CHIP.into(),
                    },
                    ..container::Style::default()
                }),
        );
    }
    container(row).height(18).center_y(18).into()
}

fn page_dot(lit: bool) -> Element<'static, OverlayViewMessage> {
    let size = if lit { 8.0 } else { 6.0 };
    container(space().width(size).height(size))
        .style(move |_| container::Style {
            background: lit.then_some(Background::Color(theme::ACCENT)),
            border: Border {
                color: if lit { theme::ACCENT } else { TEXT_3 },
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// Whether the Top heroes block is left out: only for an empty hero list
/// read from an unreadable games list, where "No heroes yet" would be
/// wrong. The warning card above already says the list cannot be read.
fn heroes_hidden(heroes: &[OverlayHero], list_unreadable: bool) -> bool {
    heroes.is_empty() && list_unreadable
}

fn heroes_block(
    heroes: &[OverlayHero],
    list_unreadable: bool,
) -> Element<'static, OverlayViewMessage> {
    if heroes_hidden(heroes, list_unreadable) {
        return column![].into();
    }
    let mut col = column![label("Top heroes tonight")].spacing(8).width(Fill);
    if heroes.is_empty() {
        col = col.push(
            text("No heroes yet")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    } else {
        for h in heroes {
            col = col.push(mini_hero(h));
        }
    }
    col.into()
}

fn mini_hero(hero: &OverlayHero) -> Element<'static, OverlayViewMessage> {
    let body = row![
        column![
            label(hero.role.label()),
            text(ellipsize(&hero.hero, 18))
                .size(SIZE_BODY)
                .font(FONT_SEMIBOLD)
                .color(TEXT)
                .width(Fill)
                .wrapping(iced::widget::text::Wrapping::None),
        ]
        .spacing(2)
        .width(Fill),
        text(format!("{:.0}%", hero.record.win_rate_pct()))
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT),
        text(hero.record.games_label())
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    overlay_card_shell(hero.role, Outcome::Unknown, body.into(), MINI_HERO_HEIGHT)
}

fn footer_row(model: &OverlayModel) -> Element<'_, OverlayViewMessage> {
    let chips = row![
        chip(&model.last_tab),
        space().width(Fill),
        chip(&model.sync_label),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let safe = safe_page_footer_label(&model.pages, &model.safe_bind);
    let mut col = column![chips].spacing(6).width(Fill);
    for hint in [model.hotkey_hint.clone(), safe].into_iter().flatten() {
        col = col.push(
            text(hint)
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_3)
                .width(Fill),
        );
    }
    col.into()
}

fn chip<'a>(label_s: &'a str) -> Element<'a, OverlayViewMessage> {
    container(
        text(label_s.to_string())
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
    )
    .padding(Padding::from([6, 12]))
    .style(|_t| container::Style {
        background: Some(Background::Color(theme::SURFACE)),
        border: Border {
            color: theme::BORDER,
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
        shadow: Shadow::default(),
        ..container::Style::default()
    })
    .into()
}

/// One line at 360px, wrapping grew the stack past the computed height.
fn ellipsize(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let take = max_chars.saturating_sub(1);
    format!("{}…", s.chars().take(take).collect::<String>())
}

fn label(s: &str) -> text::Text<'static> {
    text(s.to_ascii_uppercase())
        .size(SIZE_LABEL)
        .font(FONT_SEMIBOLD)
        .color(TEXT_3)
}

fn overlay_card_shell(
    role: Role,
    outcome: Outcome,
    content: Element<'static, OverlayViewMessage>,
    height: f32,
) -> Element<'static, OverlayViewMessage> {
    container(
        row![
            container(space().width(STRIPE).height(height))
                .width(STRIPE)
                .height(height)
                .style(theme::stripe(outcome)),
            container(content)
                .padding(Padding::from([8, 10]))
                .width(Fill)
                .height(height),
        ]
        .spacing(0)
        .width(Fill)
        .height(height),
    )
    .style(theme::role_card(role))
    .width(Fill)
    .height(height)
    .clip(true)
    .into()
}

// ── companion process (`--companion`) ────────────────────────────────────

pub(crate) struct OverlayApp {
    data_dir: PathBuf,
    fixture: Option<FixtureKind>,
    pub(crate) model: OverlayModel,
    snapshot_mtime: Option<SystemTime>,
    clock: DateTime<Utc>,
    surface_height: u32,
    list_warn_logged: Option<String>,
    process_check: ProcessCheck,
    /// The tracker poll, for the vote stage freshness bound.
    pub(crate) poll: Duration,
    /// Last Bans and picks rebuild inputs. A tick that sees the same
    /// snapshot mtime, page, More maps and companion stage keeps the model.
    bans_key: Option<crate::overlay_bans_refresh::BansRefreshKey>,
    /// Last Matchup rebuild inputs, including season files and live map.
    matchup_key: Option<crate::overlay_matchup_refresh::MatchupRefreshKey>,
}

impl OverlayApp {
    pub(crate) fn load(cli: &Cli) -> Self {
        if let Some(kind) = cli.fixture {
            let _ = snapshot::install_fixture(&cli.data_dir, kind);
        }
        let mtime = snapshot::snapshot_mtime(&cli.data_dir);
        let loaded = snapshot::load_with_status(&cli.data_dir);
        let mut list_warn_logged = None;
        snapshot::log_unreadable_once(&mut list_warn_logged, loaded.unreadable.as_deref());
        let games = games_from_snapshot(&loaded.snapshot);
        let seasons = seasons::load_cache(&cli.data_dir);
        let persisted = seasons::load_ui_state(&cli.data_dir);
        let season = seasons::resolve_selection(persisted, &seasons.seasons);
        let clock = crate::fixtures::clock(cli.fixture, &games);
        let config = stat_tracker::config::Config::load().unwrap_or_default();
        let sync_on = config.sync.is_some();
        let mut process_check = ProcessCheck::new(&config.game_process_names);
        let mut model = build_model(
            &games,
            &seasons.seasons,
            &season,
            clock,
            sync_on,
            process_check.detect(
                &cli.data_dir,
                &config.game_process_names,
                cli.fixture.is_some(),
                DEFAULT_SESSION_WINDOW_SECS,
                clock,
            ),
        );
        model.hotkey_hint = seasons::load_overlay_hotkey(&cli.data_dir).footer_hint();
        let keys = crate::companion_keys::load_page_keys(&cli.data_dir);
        model.safe_bind = keys.safe_bind;
        model.pages = crate::companion_keys::start_companion_pages(&cli.data_dir);
        model.list_unreadable = loaded.unreadable.is_some();
        let poll = config.auto_detect.poll_interval(config.reader.is_new());
        model.map_vote = vote_page(&cli.data_dir, &model, poll);
        if cli.fixture == Some(FixtureKind::Sample) {
            model.pages.page = overlay_pages::Page::BansAndPicks;
            let _ = crate::companion_keys::save_page_state(&cli.data_dir, model.pages);
        }
        model.bans_picks = bans_page(BansPageInput {
            data_dir: &cli.data_dir,
            fixture: cli.fixture,
            model: &model,
            poll,
            games: &games,
            seasons: &seasons.seasons,
            season: &season,
            reader_on: config.bans_picks_reader,
        });
        model.matchup = matchup_page(MatchupPageInput {
            data_dir: &cli.data_dir,
            fixture: cli.fixture,
            model: &model,
            poll,
            games: &games,
            seasons: &seasons.seasons,
            season: &season,
            reader_on: config.bans_picks_reader,
        });
        let bans_key =
            crate::overlay_bans_refresh::BansRefreshKey::read(&cli.data_dir, mtime, &model.pages);
        let matchup_key = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
            &cli.data_dir,
            mtime,
            &model.pages,
            Utc::now().timestamp(),
            poll,
            config.bans_picks_reader,
        );
        let surface_height = content_height(&model);
        Self {
            data_dir: cli.data_dir.clone(),
            fixture: cli.fixture,
            model,
            snapshot_mtime: mtime,
            clock,
            surface_height,
            list_warn_logged,
            process_check,
            poll,
            bans_key: Some(bans_key),
            matchup_key: Some(matchup_key),
        }
    }

    /// After a model refresh, the layer size to apply (if it changed).
    pub(crate) fn take_size_change(&mut self) -> Option<(u32, u32)> {
        let height = content_height(&self.model);
        if height == self.surface_height {
            return None;
        }
        self.surface_height = height;
        Some((OVERLAY_WIDTH, height))
    }

    pub(crate) fn refresh(&mut self) {
        let hint = seasons::load_overlay_hotkey(&self.data_dir).footer_hint();
        let keys = crate::companion_keys::load_page_keys(&self.data_dir);
        if self.fixture.is_none() {
            let mtime = snapshot::snapshot_mtime(&self.data_dir);
            if mtime != self.snapshot_mtime {
                self.snapshot_mtime = mtime;
                let loaded = snapshot::load_with_status(&self.data_dir);
                snapshot::log_unreadable_once(
                    &mut self.list_warn_logged,
                    loaded.unreadable.as_deref(),
                );
                let games = games_from_snapshot(&loaded.snapshot);
                let seasons = seasons::load_cache(&self.data_dir);
                let persisted = seasons::load_ui_state(&self.data_dir);
                let season = seasons::resolve_selection(persisted, &seasons.seasons);
                self.clock = Utc::now();
                let config = stat_tracker::config::Config::load().unwrap_or_default();
                let live = self.process_check.detect(
                    &self.data_dir,
                    &config.game_process_names,
                    false,
                    DEFAULT_SESSION_WINDOW_SECS,
                    self.clock,
                );
                self.model = build_model(
                    &games,
                    &seasons.seasons,
                    &season,
                    self.clock,
                    config.sync.is_some(),
                    live,
                );
                self.model.list_unreadable = loaded.unreadable.is_some();
                self.poll = config.auto_detect.poll_interval(config.reader.is_new());
            }
        }
        if self.fixture.is_none() {
            crate::companion_overlay::apply_stage_on_overlay_tick(
                &self.data_dir,
                self.poll,
                keys.hold_stream_page,
            );
        }
        self.model.pages = crate::companion_keys::load_page_state(&self.data_dir);
        self.model.map_vote = vote_page(&self.data_dir, &self.model, self.poll);
        let bans_key = crate::overlay_bans_refresh::BansRefreshKey::read(
            &self.data_dir,
            self.snapshot_mtime,
            &self.model.pages,
        );
        if self.bans_key.as_ref() != Some(&bans_key) {
            let loaded = snapshot::load_with_status(&self.data_dir);
            let games = games_from_snapshot(&loaded.snapshot);
            let seasons = seasons::load_cache(&self.data_dir);
            let persisted = seasons::load_ui_state(&self.data_dir);
            let season = seasons::resolve_selection(persisted, &seasons.seasons);
            let reader_on = stat_tracker::config::Config::load()
                .unwrap_or_default()
                .bans_picks_reader;
            self.model.bans_picks = bans_page(BansPageInput {
                data_dir: &self.data_dir,
                fixture: self.fixture,
                model: &self.model,
                poll: self.poll,
                games: &games,
                seasons: &seasons.seasons,
                season: &season,
                reader_on,
            });
            self.bans_key = Some(bans_key);
        }
        let reader_on = stat_tracker::config::Config::load()
            .unwrap_or_default()
            .bans_picks_reader;
        let matchup_key = crate::overlay_matchup_refresh::MatchupRefreshKey::read(
            &self.data_dir,
            self.snapshot_mtime,
            &self.model.pages,
            Utc::now().timestamp(),
            self.poll,
            reader_on,
        );
        if self.matchup_key.as_ref() != Some(&matchup_key) {
            let loaded = snapshot::load_with_status(&self.data_dir);
            let games = games_from_snapshot(&loaded.snapshot);
            let seasons = seasons::load_cache(&self.data_dir);
            let persisted = seasons::load_ui_state(&self.data_dir);
            let season = seasons::resolve_selection(persisted, &seasons.seasons);
            self.model.matchup = matchup_page(MatchupPageInput {
                data_dir: &self.data_dir,
                fixture: self.fixture,
                model: &self.model,
                poll: self.poll,
                games: &games,
                seasons: &seasons.seasons,
                season: &season,
                reader_on,
            });
            self.matchup_key = Some(matchup_key);
        }
        self.model.safe_bind = keys.safe_bind;
        self.model.hotkey_hint = hint;
    }
}

/// The Map vote page from the status file's vote names (read only on that
/// page) and the model's per-map stats.
fn vote_page(
    data_dir: &Path,
    model: &OverlayModel,
    poll: Duration,
) -> crate::overlay_map_vote::MapVotePage {
    let now = Utc::now().timestamp();
    let names = crate::overlay_map_vote::vote_names(data_dir, &model.pages, now, poll);
    crate::overlay_map_vote::build_page(&model.map_stats, names.as_deref())
}

/// Games the Bans and picks page counts: the snapshot, plus the sample
/// companion history when that fixture is on, in the season window.
pub(crate) fn hint_games(
    games: &[Game],
    fixture: Option<FixtureKind>,
    seasons: &[Season],
    season: &SeasonSel,
) -> Vec<Game> {
    let mut all = games.to_vec();
    if fixture == Some(FixtureKind::Sample) {
        all.extend(crate::fixtures_companion::sample_games());
    }
    let window = seasons::window_for(season, seasons);
    crate::aggregate::filter_games(
        &all,
        &crate::aggregate::GameFilter {
            window,
            ..Default::default()
        },
    )
    .into_iter()
    .cloned()
    .collect()
}

struct BansPageInput<'a> {
    data_dir: &'a Path,
    fixture: Option<FixtureKind>,
    model: &'a OverlayModel,
    poll: Duration,
    games: &'a [Game],
    seasons: &'a [Season],
    season: &'a SeasonSel,
    reader_on: bool,
}

fn bans_page(input: BansPageInput<'_>) -> crate::overlay_bans::BansPicksPage {
    let now = Utc::now().timestamp();
    let locked = crate::overlay_bans::locked_map_name(
        input.data_dir,
        &input.model.pages,
        input.fixture,
        now,
        input.poll,
    );
    let hint = hint_games(input.games, input.fixture, input.seasons, input.season);
    crate::overlay_bans::build_page(
        &hint,
        locked.as_deref(),
        input.reader_on,
        input.model.pages.more_maps_open,
    )
}

struct MatchupPageInput<'a> {
    data_dir: &'a Path,
    fixture: Option<FixtureKind>,
    model: &'a OverlayModel,
    poll: Duration,
    games: &'a [Game],
    seasons: &'a [Season],
    season: &'a SeasonSel,
    reader_on: bool,
}

fn matchup_page(input: MatchupPageInput<'_>) -> crate::overlay_matchup::MatchupPage {
    let now = Utc::now().timestamp();
    let (locked, hero) = crate::overlay_matchup::live_context(
        input.data_dir,
        &input.model.pages,
        input.fixture,
        now,
        input.poll,
        DEFAULT_SESSION_WINDOW_SECS,
    );
    let hint = hint_games(input.games, input.fixture, input.seasons, input.season);
    crate::overlay_matchup::build_page(&hint, locked.as_deref(), hero.as_deref(), input.reader_on)
}

/// Layer-shell runner. Needs a Wayland compositor; this Cloud Agent VM does not
/// have one. FrozenTear accepts the overlay on niri.
#[cfg(feature = "companion")]
pub fn run_companion(cli: Cli) -> anyhow::Result<()> {
    crate::overlay_shell::run(cli)
}

#[cfg(not(feature = "companion"))]
pub fn run_companion(_cli: Cli) -> anyhow::Result<()> {
    anyhow::bail!(
        "this build was compiled without the `companion` feature (iced_layershell). Rebuild with --features companion."
    )
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
