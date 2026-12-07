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

/// Bind / release a session hide. `key` is [`live_session_key`].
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
/// **Process-first:** `active_game.json` never opens the gate, the daemon
/// leaves that file on disk after a match (FrozenTear's last-night Defeat). Empty
/// process names are not running. While the process is live the file may
/// supply a `session_id` only for an *unfinished* game inside `window_secs`;
/// otherwise the key is `process` (hide-before-first-Tab).
pub fn live_session_key(
    data_dir: &Path,
    process_names: &[String],
    fixture: bool,
    window_secs: u64,
) -> Option<String> {
    resolve_live_session_key(
        data_dir,
        fixture,
        window_secs,
        Utc::now(),
        fixture || process_is_running(process_names),
    )
}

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
/// Rebuild this only when the configured names change.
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

/// One-shot process scan. Empty names mean not running.
///
/// A poll must keep a [`ProcessCheck`] and call it again. This builds a
/// fresh debug gate, so it logs the change every time it is called.
pub fn process_is_running(names: &[String]) -> bool {
    if names.is_empty() {
        return false;
    }
    GameProcessGate::for_gui(names).is_running()
}

/// Fixture mode pretends the game is running so the toggle can open the
/// overlay for layout shots. Live mode is the configured process scan only;
/// a leftover `active_game.json` does not count.
pub fn detect_game_running(data_dir: &Path, process_names: &[String], fixture: bool) -> bool {
    ProcessCheck::new(process_names).detect(
        data_dir,
        process_names,
        fixture,
        DEFAULT_SESSION_WINDOW_SECS,
        Utc::now(),
    )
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
    /// `live_snapshot.json` is present and did not parse.
    pub list_unreadable: bool,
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
        list_unreadable: false,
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
        // Pages other than Tonight are stubs for now: indicator and footer.
        h += 36 + 16;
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
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("--companion")
        .arg("--data-dir")
        .arg(data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Some(kind) = fixture {
        cmd.arg("--fixture").arg(kind.name());
    }
    let child = cmd.spawn()?;
    let _ = std::fs::write(companion_pid_path(data_dir), child.id().to_string());
    Ok(CompanionChild {
        child,
        spawned_at: Instant::now(),
    })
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
    // Only Tonight has its content yet; the other pages show the indicator
    // and the footer. Nothing hint-related is ever drawn on Tonight.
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

fn last_game_card(
    game: Option<&OverlayLastGame>,
    list_unreadable: bool,
) -> Element<'_, OverlayViewMessage> {
    let Some(game) = game else {
        let copy = if list_unreadable {
            crate::snapshot_notice::GAMES_LIST_WARNING
        } else {
            "No games yet tonight. Press Tab in-game to capture the scoreboard."
        };
        return container(
            text(copy)
                .size(SIZE_BODY)
                .font(FONT_MEDIUM)
                .color(TEXT_3)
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

use crate::overlay_marks::{page_indicator_labels, tonight_strip_cells, tonight_strip_labels};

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
    let ind = overlay_pages::indicator(pages);
    let labels = page_indicator_labels(pages);
    let mut row = row![].spacing(6).align_y(Alignment::Center);
    let mut label_i = 0;
    if let Some(lit) = ind.dot {
        for i in 0..Page::IN_MATCH.len() {
            let dot = page_dot(i == lit);
            row = if i == 0 {
                let pip = text(labels[label_i])
                    .size(SIZE_LABEL)
                    .font(FONT_BOLD)
                    .color(if lit == 0 { TEXT } else { TEXT_3 });
                label_i += 1;
                row.push(row![pip, dot].spacing(3).align_y(Alignment::Center))
            } else {
                row.push(dot)
            };
        }
    }
    row = row.push(
        text(labels[label_i])
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT),
    );
    label_i += 1;
    if ind.held {
        row = row.push(
            container(
                text(labels[label_i])
                    .size(SIZE_LABEL)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT),
            )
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

fn heroes_block(
    heroes: &[OverlayHero],
    list_unreadable: bool,
) -> Element<'static, OverlayViewMessage> {
    if heroes.is_empty() && list_unreadable {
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

    let safe = crate::overlay_marks::safe_page_footer_label(
        &model.pages,
        overlay_pages::DEFAULT_SAFE_BIND,
    );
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
        model.list_unreadable = loaded.unreadable.is_some();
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
        if self.fixture.is_some() {
            self.model.hotkey_hint = hint;
            return;
        }
        let mtime = snapshot::snapshot_mtime(&self.data_dir);
        if mtime != self.snapshot_mtime {
            self.snapshot_mtime = mtime;
            let loaded = snapshot::load_with_status(&self.data_dir);
            snapshot::log_unreadable_once(&mut self.list_warn_logged, loaded.unreadable.as_deref());
            let games = games_from_snapshot(&loaded.snapshot);
            let seasons = seasons::load_cache(&self.data_dir);
            let persisted = seasons::load_ui_state(&self.data_dir);
            let season = seasons::resolve_selection(persisted, &seasons.seasons);
            self.clock = Utc::now();
            let config = stat_tracker::config::Config::load().unwrap_or_default();
            let pages = self.model.pages;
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
            self.model.pages = pages;
            self.model.list_unreadable = loaded.unreadable.is_some();
        }
        self.model.hotkey_hint = hint;
    }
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
mod tests {
    use super::*;
    use crate::cli::FixtureKind;
    use crate::fixtures;
    use crate::model::Game;
    use crate::overlay_marks::{
        TONIGHT_PIP, TONIGHT_STRIP_MAX, page_indicator_labels, safe_page_footer_label,
        tonight_strip_labels,
    };
    use crate::snapshot::games_from_snapshot;
    use chrono::{TimeZone, Utc};

    fn sample_games() -> Vec<Game> {
        games_from_snapshot(&fixtures::snapshot(FixtureKind::Sample))
    }

    fn sample_seasons() -> Vec<Season> {
        serde_json::from_str(fixtures::sample_seasons_json()).unwrap()
    }

    #[test]
    fn visible_only_when_game_live_and_not_session_hidden() {
        assert!(!overlay_visible(&OverlayHold::Auto, false));
        assert!(overlay_visible(&OverlayHold::Auto, true));
        assert!(!overlay_visible(
            &OverlayHold::Hidden("sess-1".into()),
            true
        ));
        assert!(!overlay_visible(
            &OverlayHold::Hidden("sess-1".into()),
            false
        ));
    }

    #[test]
    fn manual_hide_sticks_until_game_ends_then_next_launch_shows() {
        let key = Some("sess-1");
        let hidden = toggle_hold(OverlayHold::Auto, key);
        assert_eq!(hidden, OverlayHold::Hidden("sess-1".into()));
        assert!(!overlay_visible(&hidden, true));

        let still = reconcile_hold(hidden.clone(), key);
        assert_eq!(still, hidden, "do not reopen mid-session");
        assert!(!overlay_visible(&still, true));

        let ended = reconcile_hold(still, None);
        assert_eq!(ended, OverlayHold::Auto);
        assert!(!overlay_visible(&ended, false));

        let next = reconcile_hold(ended, Some("sess-2"));
        assert_eq!(next, OverlayHold::Auto);
        assert!(overlay_visible(&next, true));
    }

    #[test]
    fn hide_before_first_tab_survives_session_id() {
        let hidden = toggle_hold(OverlayHold::Auto, Some("process"));
        let upgraded = reconcile_hold(hidden, Some("sess-tab"));
        assert_eq!(upgraded, OverlayHold::Hidden("sess-tab".into()));
        assert!(!overlay_visible(&upgraded, true));
    }

    #[test]
    fn new_match_while_process_up_keeps_hide() {
        let hold = OverlayHold::Hidden("sess-old".into());
        let next = reconcile_hold(hold, Some("sess-new"));
        assert_eq!(next, OverlayHold::Hidden("sess-new".into()));
        assert!(!overlay_visible(&next, true));
        let menu = reconcile_hold(next, Some("process"));
        assert_eq!(menu, OverlayHold::Hidden("process".into()));
        assert!(!overlay_visible(&menu, true));
    }

    #[test]
    fn unhide_mid_session_and_toggle_without_game() {
        let hidden = OverlayHold::Hidden("sess-1".into());
        assert_eq!(toggle_hold(hidden, Some("sess-1")), OverlayHold::Auto);
        assert_eq!(
            toggle_hold(OverlayHold::Hidden("x".into()), None),
            OverlayHold::Auto
        );
    }

    #[test]
    fn empty_process_names_are_not_running() {
        assert!(!process_is_running(&[]));
        assert!(!process_is_running(&["no-such-process-zzz.exe".into()]));
    }

    /// The window keeps one gate. A second check with the same names must
    /// reuse it: the cache stamp holds and the change is logged once, at
    /// debug. A new name list builds a new gate and logs once more.
    #[test]
    fn repeated_checks_reuse_the_gate_and_log_debug_once() {
        let names = vec!["no-such-process-zzz.exe".to_string()];
        let mut check = ProcessCheck::new(&names);
        let log = capture_log(|| {
            assert!(!check.is_running(&names));
            let cached = check.gate.cached_scan().expect("first scan is cached");
            assert!(!cached.1);
            assert!(!check.is_running(&names));
            assert_eq!(
                check.gate.cached_scan(),
                Some(cached),
                "same names reuse the gate and its cache"
            );
            assert!(!check.is_running(&[]));
            assert!(
                check.gate.cached_scan().is_none(),
                "empty names do not scan"
            );
            let renamed = vec!["also-missing-process-zzz.exe".to_string()];
            assert!(!check.is_running(&renamed));
            let again = check.gate.cached_scan().expect("rebuilt gate scanned");
            assert_ne!(again.0, cached.0, "a new name list rebuilds the gate");
        });
        let lines: Vec<_> = log
            .lines()
            .filter(|line| line.contains("game process"))
            .collect();
        assert_eq!(lines.len(), 2, "one line per gate, not per check: {log}");
        assert!(
            lines
                .iter()
                .all(|line| line.contains("DEBUG") && !line.contains("INFO")),
            "gui check logs at debug: {log}"
        );
    }

    fn capture_log(f: impl FnOnce()) -> String {
        let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let writer = buf.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || {
                struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
                impl std::io::Write for Buf {
                    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                        self.0.lock().unwrap().extend_from_slice(data);
                        Ok(data.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Ok(())
                    }
                }
                Buf(writer.clone())
            })
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .finish();
        static KEEP_TWO: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
        KEEP_TWO
            .get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            f();
        });
        String::from_utf8(buf.lock().unwrap().clone()).unwrap()
    }

    #[test]
    fn fixture_counts_as_game_running() {
        let dir = std::env::temp_dir().join(format!(
            "sst-overlay-fix-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(detect_game_running(&dir, &[], true));
        assert!(!detect_game_running(&dir, &[], false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_active_game_json_does_not_open_the_gate() {
        let dir = std::env::temp_dir().join(format!(
            "sst-overlay-ag-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 9, 2, 20, 0, 0).unwrap();
        std::fs::write(
            dir.join("active_game.json"),
            r#"{"session_id":"s1","outcome":"defeat","session_created":false,"last_activity":"2026-09-01T18:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(active_game_session_id(&dir).as_deref(), Some("s1"));
        assert_eq!(live_active_game_key(&dir, 1800, now), None);
        assert_eq!(
            resolve_live_session_key(&dir, false, 1800, now, false),
            None,
            "no process → not running, file ignored"
        );
        assert_eq!(
            resolve_live_session_key(&dir, false, 1800, now, true).as_deref(),
            Some("process"),
            "process live + decided leftover → process key, not last night's id"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unfinished_recent_active_game_supplies_key_only_while_process_live() {
        let dir = std::env::temp_dir().join(format!(
            "sst-overlay-ag-live-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 9, 2, 20, 0, 0).unwrap();
        std::fs::write(
            dir.join("active_game.json"),
            r#"{"session_id":"sess-tab","outcome":"unknown","last_activity":"2026-09-02T19:55:00Z"}"#,
        )
        .unwrap();
        assert_eq!(
            live_active_game_key(&dir, 1800, now).as_deref(),
            Some("sess-tab")
        );
        assert_eq!(
            live_active_game_key(&dir, 1800, now + chrono::Duration::hours(1)),
            None,
            "last_activity older than session window"
        );
        assert_eq!(
            resolve_live_session_key(&dir, false, 1800, now, false),
            None
        );
        assert_eq!(
            resolve_live_session_key(&dir, false, 1800, now, true).as_deref(),
            Some("sess-tab")
        );
        assert_eq!(
            in_progress_session_id(&dir, 1800, now, true).as_deref(),
            Some("sess-tab")
        );
        assert_eq!(in_progress_session_id(&dir, 1800, now, false), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_spec_matches_design_doc() {
        let spec = overlay_shell_spec(412, Some("DP-1"));
        assert_eq!(spec.width, 360);
        assert_eq!(spec.margin, 24);
        assert!(spec.anchor_bottom, "bottom-right, not top-right");
        assert!(spec.anchor_right, "bottom-right, not top-right");
        assert_eq!(spec.exclusive_zone, 0);
        assert!(spec.layer_overlay);
        assert!(spec.keyboard_none);
        assert!(spec.events_transparent);
        assert_eq!(spec.output.as_deref(), Some("DP-1"));
        assert_eq!(overlay_shell_spec(100, Some("  ")).output, None);
        assert_eq!(overlay_shell_spec(100, None).height, 200);
    }

    #[test]
    fn sample_model_has_header_last_game_strip_and_heroes() {
        let games = sample_games();
        let seasons = sample_seasons();
        // Newest game's instant, 22:00 UTC is already 00:00 in Europe/Oslo
        // and drops the Sept 2 evening games off "tonight".
        let clock = games[0].played_at;
        let model = build_model(
            &games,
            &seasons,
            &SeasonSel::Season("season-17".into()),
            clock,
            true,
            true,
        );
        assert_eq!(model.season_label, "Season 17");
        assert_eq!(model.record.wins, 2);
        assert_eq!(model.record.losses, 1);
        assert!(
            model.win_rate_line().contains("67%"),
            "{}",
            model.win_rate_line()
        );
        assert!(
            model.win_rate_line().contains("2-1"),
            "{}",
            model.win_rate_line()
        );
        let last = model.last_game.as_ref().expect("last game");
        assert_eq!(last.map_name, "King's Row");
        assert_eq!(last.hero, "Junker Queen");
        assert_eq!(last.outcome, Outcome::Win);
        assert!(last.has_stat_line());
        assert_eq!(model.tonight_outcomes.len(), 3);
        assert_eq!(
            model.tonight_outcomes,
            vec![Outcome::Win, Outcome::Loss, Outcome::Win]
        );
        assert_eq!(model.top_heroes.len(), 3);
        let names: Vec<&str> = model.top_heroes.iter().map(|h| h.hero.as_str()).collect();
        assert_eq!(names, ["Ana", "Ashe", "Junker Queen"]);
        // Stored 21:14Z; the strip shows it in the machine's zone.
        assert_eq!(games[0].played_at.format("%H:%M").to_string(), "21:14");
        let expected = crate::model::local_hm(games[0].played_at);
        assert_eq!(model.last_tab, format!("Last Tab {expected}"));
        assert_eq!(model.sync_label, "Sync on");
        assert!(content_height(&model) >= 200);
        assert!(content_height(&model) <= 900);
    }

    #[test]
    fn empty_model_copy() {
        let clock = Utc.with_ymd_and_hms(2026, 9, 2, 22, 0, 0).unwrap();
        let model = build_model(&[], &[], &SeasonSel::AllTime, clock, false, false);
        assert_eq!(model.season_label, "All time");
        assert!(model.last_game.is_none());
        assert!(model.tonight_outcomes.is_empty());
        assert!(model.top_heroes.is_empty());
        assert_eq!(model.last_tab, "No Tab yet");
        assert_eq!(model.sync_label, "Sync off");
        assert_eq!(companion_copy(false, false), "Companion waiting for game");
        assert_eq!(companion_copy(false, true), "Companion hidden");
        assert_eq!(companion_copy(true, true), "Companion showing");
        assert_eq!(model.hotkey_hint, None);
        let with_hint = OverlayModel {
            hotkey_hint: Some("Hide or show with Super+Shift+C".into()),
            ..model
        };
        assert!(content_height(&with_hint) > content_height(&empty_without_hint(&clock)));
        let _ = view(&with_hint);
    }

    fn empty_without_hint(clock: &DateTime<Utc>) -> OverlayModel {
        build_model(&[], &[], &SeasonSel::AllTime, *clock, false, false)
    }

    #[test]
    fn overlay_view_builds_for_empty_and_sample() {
        let games = sample_games();
        let clock = games[0].played_at;
        let empty = build_model(&[], &[], &SeasonSel::AllTime, clock, false, false);
        let _ = view(&empty);
        let sample = build_model(
            &games,
            &sample_seasons(),
            &SeasonSel::Season("season-17".into()),
            clock,
            true,
            true,
        );
        let _ = view(&sample);
    }

    #[test]
    fn tonight_squares_carry_a_letter() {
        assert_eq!(outcome_letter(Outcome::Win), "W");
        assert_eq!(outcome_letter(Outcome::Loss), "L");
        assert_eq!(outcome_letter(Outcome::Draw), "D");
        assert_eq!(outcome_letter(Outcome::Unknown), "");
        let games = sample_games();
        let model = build_model(
            &games,
            &sample_seasons(),
            &SeasonSel::AllTime,
            games[0].played_at,
            true,
            true,
        );
        let _ = view(&model);
        // tonight_strip_labels is what the view is given for the strip.
        assert_eq!(
            tonight_strip_labels(&model.tonight_outcomes),
            vec!["W".to_string(), "L".to_string(), "W".to_string()],
        );
        assert!(page_indicator_labels(&model.pages).contains(&TONIGHT_PIP));
    }

    #[test]
    fn tonight_strip_shows_newest_13_and_plus_n() {
        // Newest first: W, D, then 13 L. Taking the oldest 13 would be
        // all L, so the first two labels would not be W and D.
        let mut outcomes = vec![Outcome::Win, Outcome::Draw];
        outcomes.extend(vec![Outcome::Loss; 13]);
        let labels = tonight_strip_labels(&outcomes);
        assert_eq!(&labels[..2], ["W", "D"]);
        assert_eq!(labels[TONIGHT_STRIP_MAX], "+2");
        let mut model = build_model(
            &sample_games(),
            &sample_seasons(),
            &SeasonSel::AllTime,
            sample_games()[0].played_at,
            true,
            true,
        );
        model.tonight_outcomes = outcomes;
        let _ = view(&model);
        assert_eq!(tonight_strip_labels(&[Outcome::Win; 13]).len(), 13);
    }

    #[test]
    fn every_page_and_the_hold_build_a_view() {
        let games = sample_games();
        let clock = games[0].played_at;
        let tonight = build_model(
            &games,
            &sample_seasons(),
            &SeasonSel::AllTime,
            clock,
            true,
            true,
        );
        let tonight_h = content_height(&tonight);
        let _ = view(&tonight);
        assert_eq!(
            page_indicator_labels(&tonight.pages),
            vec![TONIGHT_PIP, "Tonight"]
        );
        for page in [Page::MapVote, Page::PicksAndBans, Page::Matchup, Page::Tip] {
            let model = OverlayModel {
                pages: PageState {
                    page,
                    ..PageState::default()
                },
                ..tonight.clone()
            };
            let _ = view(&model);
            let labels = page_indicator_labels(&model.pages);
            if page == Page::Tip {
                assert_eq!(labels, vec!["Tip"], "{page:?}");
            } else {
                assert!(labels.contains(&TONIGHT_PIP), "{page:?}");
                assert!(labels.contains(&page.name()), "{page:?}");
            }
            // A stub page draws no Tonight content.
            assert!(content_height(&model) < tonight_h, "{page:?}");
        }
        let held = OverlayModel {
            pages: overlay_pages::safe_page(PageState::default()),
            ..tonight.clone()
        };
        let _ = view(&held);
        assert_eq!(
            page_indicator_labels(&held.pages),
            vec![TONIGHT_PIP, "Tonight", overlay_pages::HELD_TAG]
        );
        assert_eq!(
            safe_page_footer_label(&held.pages, overlay_pages::DEFAULT_SAFE_BIND).as_deref(),
            Some("Safe page with Super+Shift+T")
        );
        assert_eq!(
            safe_page_footer_label(&tonight.pages, overlay_pages::DEFAULT_SAFE_BIND),
            None
        );
    }

    #[test]
    fn tonight_heroes_survive_utc_offsets() {
        use chrono::FixedOffset;
        let games = sample_games();
        let clock = games[0].played_at;
        for hours in [-12, -5, 0, 2, 9, 12] {
            let tz = FixedOffset::east_opt(hours * 3600).unwrap();
            let today = clock.with_timezone(&tz).date_naive();
            let tonight: Vec<Game> = games
                .iter()
                .filter(|g| g.played_at.with_timezone(&tz).date_naive() == today)
                .cloned()
                .collect();
            assert_eq!(tonight.len(), 3, "offset {hours}h tonight count");
            let stats = crate::aggregate::aggregate(&tonight, None, None);
            assert_eq!(
                stats.heroes.len(),
                3,
                "offset {hours}h heroes (aggregation is not TZ-dated)"
            );
        }
    }

    #[test]
    fn ellipsize_caps_one_line() {
        assert_eq!(ellipsize("King's Row", 28), "King's Row");
        assert_eq!(ellipsize("abcdefghij", 8), "abcdefg…");
    }
}
