//! Pure model for the 0.6 Settings page (redesign variant A).
//!
//! Everyday sections sit in the left column and the Advanced rows in the
//! right one from [`TWO_COLUMN_MIN`] px of page width. Below that the page
//! is one column, no wider than [`SINGLE_COLUMN_MAX`] and centred between
//! the gutters. Advanced rows fold; [`AdvancedOpen`] remembers which are
//! open. Changes apply as they are made, so the page counts what waits for
//! a tracker restart ([`changes_waiting`]) against one list of keys only
//! this app reads ([`APP_ONLY_KEYS`]). Nothing here draws.

use stat_tracker::config::{
    CaptureMode, CaptureRoute, Config, PauseOverride, SCREENCAST_MAX_FPS_DEFAULT,
    SCREENCAST_MAX_FPS_MAX, SCREENCAST_MAX_FPS_MIN, ocr_threads_override,
};

pub use stat_tracker::config::OCR_THREADS_ENV;

use crate::settings::SessionKind;

/// Settings page width where it becomes two columns: the window less the
/// page gutters, not the window width the top bar breakpoints use.
pub const TWO_COLUMN_MIN: f32 = 1100.0;
/// Widest one column gets (spec `.setw`, 760 px). The classic page keeps
/// its own cap ([`crate::layout::SETTINGS_SINGLE_MAX`]).
pub const SINGLE_COLUMN_MAX: f32 = 760.0;
/// Gap between the two columns (spec 24 px).
pub const COLUMN_GAP: f32 = 24.0;
/// Widest the two-column page gets, so controls stay near their labels on
/// an ultrawide window. Left-aligned on the gutter (one column centres).
pub const PAGE_MAX: f32 = 2.0 * SINGLE_COLUMN_MAX + COLUMN_GAP;
/// Memory each OCR worker holds (one Tesseract instance with its model).
pub const OCR_WORKER_MB: usize = 23;
/// Most OCR workers the tracker runs ([`Config::ocr_threads_resolved`]).
pub const OCR_WORKERS_MAX: u32 = 8;

/// One or two columns for `content` px of width.
pub fn columns_for(content: f32) -> usize {
    if content.is_finite() && content >= TWO_COLUMN_MIN {
        2
    } else {
        1
    }
}

/// Width the page draws at for `content` px: the column cap in one
/// column, the two-column cap in two.
pub fn page_width(content: f32) -> f32 {
    let content = if content.is_finite() {
        content.max(0.0)
    } else {
        0.0
    };
    let cap = if columns_for(content) == 2 {
        PAGE_MAX
    } else {
        SINGLE_COLUMN_MAX
    };
    content.min(cap)
}

/// Config keys only this app reads, so a change to one never waits for a
/// tracker restart: the update channel, the setup flag, the session
/// window (Overview and Companion grouping), the reader pack address
/// (not used yet) and Report pictures (the app's misread report will read
/// it; nothing reads it yet, and the tracker never will). The waiting
/// count, the After restart tags and the legend all come from this list.
pub const APP_ONLY_KEYS: [&str; 5] = [
    "update_channel",
    "setup_completed",
    "session_window_secs",
    "reader_pack_url",
    "share_report_pictures",
];

/// Config keys whose Settings row is not shown: the upload switch, which
/// PR 560 wires. The key still loads and saves as before, and a hand-edited
/// value never shows in a summary, an After restart tag or the waiting count.
pub const HIDDEN_KEYS: [&str; 1] = ["live_upload"];

/// Shown rows whose key nothing reads yet: the row says so, has no After
/// restart tag, and a change to it is not counted as waiting. `rank_reader`
/// left after 0.6.0-alpha.3: the tracker reads it at start.
pub const NOT_READ_KEYS: [&str; 2] = ["share_stat_pictures", "share_report_pictures"];

/// Whether the Settings row for config key `key` is shown.
pub fn row_shown(key: &str) -> bool {
    !HIDDEN_KEYS.contains(&key)
}

/// `a` and `b` are the same in-game name: the same after the core's name
/// rule ([`stat_tracker::config::own_name`], which drops a `#1234` tag)
/// and Unicode lowercasing, as `Config::own_player_names` compares them.
pub fn same_name(a: &str, b: &str) -> bool {
    let key = |s: &str| {
        stat_tracker::config::own_name(s)
            .unwrap_or(s.trim())
            .to_lowercase()
    };
    key(a) == key(b)
}

/// True when `key` reaches the tracker only after it restarts: the tracker
/// reads config.toml once, at start. `sync` is the exception, see
/// [`sync_waits`].
pub fn needs_restart(key: &str) -> bool {
    !APP_ONLY_KEYS.contains(&key) && !NOT_READ_KEYS.contains(&key)
}

/// The tracker takes a Sign out or another token by itself, within seconds.
/// Only a tracker that started with no website still needs a restart after a
/// sign-in: its games upload, but it starts its reader pack downloads once.
pub(crate) fn sync_waits(running: &Config, saved: &Config) -> bool {
    running.sync.is_none() && saved.sync.is_some()
}

/// Left column, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EverydaySection {
    PlayerSessions,
    Companion,
    /// Holds the Sharing rows too (spec: inside the account card).
    WebsiteAccount,
    Updates,
}

impl EverydaySection {
    pub const ALL: [EverydaySection; 4] = [
        EverydaySection::PlayerSessions,
        EverydaySection::Companion,
        EverydaySection::WebsiteAccount,
        EverydaySection::Updates,
    ];

    pub fn title(self) -> &'static str {
        match self {
            EverydaySection::PlayerSessions => "Player and sessions",
            EverydaySection::Companion => "Companion",
            EverydaySection::WebsiteAccount => "Website account",
            EverydaySection::Updates => "Updates",
        }
    }
}

/// Folding rows under ADVANCED, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdvancedSection {
    CaptureReading,
    TrackerService,
    StoredData,
    WebsiteConnection,
    Troubleshooting,
}

impl AdvancedSection {
    pub const ALL: [AdvancedSection; 5] = [
        AdvancedSection::CaptureReading,
        AdvancedSection::TrackerService,
        AdvancedSection::StoredData,
        AdvancedSection::WebsiteConnection,
        AdvancedSection::Troubleshooting,
    ];

    pub fn title(self) -> &'static str {
        match self {
            AdvancedSection::CaptureReading => "Capture and reading",
            AdvancedSection::TrackerService => "Tracker service",
            AdvancedSection::StoredData => "Stored data",
            AdvancedSection::WebsiteConnection => "Website connection",
            AdvancedSection::Troubleshooting => "Troubleshooting",
        }
    }

    /// The config keys this row's controls write. Capture and reading
    /// lists its CAPTURE keys, then every reader switch (READERS).
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            AdvancedSection::CaptureReading => &[
                "capture_route",
                "capture_output",
                "capture_mode",
                "window_fullscreen_fallback",
                "game_process_names",
                "screencast_pause_between_grabs",
                "screencast_max_fps",
                "capture_only_on_screen",
                "mouse_telemetry",
                "reader",
                "ocr",
                "name_reader",
                "bans_picks_reader",
                "rank_reader",
                "hud_own_hero_reader",
                "board_hero_reader",
                "save_enemy_heroes",
                "shadow_recognizer",
                "ocr_threads",
                "share_report_pictures",
            ],
            AdvancedSection::TrackerService => &["auto_detect"],
            AdvancedSection::StoredData => &[],
            AdvancedSection::WebsiteConnection => &["sync"],
            AdvancedSection::Troubleshooting => &["debug_ocr", "debug_save_pregame_screens"],
        }
    }

    /// One line under the row: the current values, so a closed row says
    /// how it is set without opening it. It names only what the open row
    /// holds.
    pub fn summary(self, v: &AdvancedValues) -> String {
        match self {
            AdvancedSection::CaptureReading => {
                let mut line = format!(
                    "{} capture on {}, {}, extra number reader {}",
                    v.route,
                    v.monitor,
                    lower_first(v.reader.label()),
                    on_off(v.extra_reader)
                );
                if v.window {
                    line.push_str(", Overwatch window");
                }
                if row_shown("share_report_pictures") {
                    line.push_str(&format!(", report pictures {}", on_off(v.report_pictures)));
                }
                line
            }
            AdvancedSection::TrackerService => {
                let login = if v.autostart {
                    "Starts on login"
                } else {
                    "Does not start on login"
                };
                if v.auto_detect {
                    format!(
                        "{login}, watches for match start and end, checks every {}, waits {} s after a match",
                        duration_line(v.poll_ms),
                        v.cooldown_secs,
                    )
                } else {
                    format!("{login}, match watching off")
                }
            }
            // No size until measured, and none for an empty or missing store.
            AdvancedSection::StoredData => stored_data_line(v.games, v.store_bytes),
            AdvancedSection::WebsiteConnection => match &v.sync_host {
                Some(host) => {
                    format!("Uploads to {host}. Manual server and token, has its own Apply")
                }
                None => "Uploads off. Manual server and token, has its own Apply".to_string(),
            },
            AdvancedSection::Troubleshooting => {
                let mut parts = vec![
                    format!("Debug images {}", on_off(v.debug_images)),
                    format!("screens around each game {}", on_off(v.pregame_screens)),
                ];
                if let Some(frames) = v.compare_frames {
                    parts.push(format!("KDE compare frames {}", on_off(frames)));
                }
                parts.push("report a problem, about, uninstall".to_string());
                parts.join(", ")
            }
        }
    }

    /// Rows whose changes reach the tracker only after it restarts: any
    /// row with a key the tracker reads.
    ///
    /// Interpretation of spec p6 and p7, which tag only Capture and reading
    /// (and the Stream frame rate and Report pictures rows): the tag follows
    /// the keys, so Tracker service, Website connection and Troubleshooting
    /// carry it too, and so does In-game names. Each holds a key the
    /// tracker reads once at start, and an untagged row there would say its
    /// change applies at once when it does not.
    pub fn after_restart(self) -> bool {
        self.keys()
            .iter()
            .any(|key| needs_restart(key) && row_shown(key))
    }

    fn bit(self) -> u8 {
        match self {
            AdvancedSection::CaptureReading => 1,
            AdvancedSection::TrackerService => 1 << 1,
            AdvancedSection::StoredData => 1 << 2,
            AdvancedSection::WebsiteConnection => 1 << 3,
            AdvancedSection::Troubleshooting => 1 << 4,
        }
    }
}

/// Values the closed Advanced rows summarise, from the saved settings.
#[derive(Debug, Clone, PartialEq)]
pub struct AdvancedValues {
    pub route: &'static str,
    /// A monitor name, or "the Auto monitor" ([`monitor_phrase`]).
    pub monitor: String,
    pub reader: ReaderChoice,
    pub autostart: bool,
    pub auto_detect: bool,
    pub poll_ms: u64,
    pub cooldown_secs: u64,
    pub games: Option<usize>,
    /// Size of the stored data, once Settings has measured it.
    pub store_bytes: Option<u64>,
    /// The website's host while uploads are on.
    pub sync_host: Option<String>,
    pub debug_images: bool,
    /// Save screens around each game (`debug_save_pregame_screens`).
    pub pregame_screens: bool,
    /// KDE compare frames, on KDE only (`None` elsewhere).
    pub compare_frames: Option<bool>,
    pub extra_reader: bool,
    /// Report pictures (`share_report_pictures`).
    pub report_pictures: bool,
    /// `capture_mode` is the Overwatch window.
    pub window: bool,
}

fn lower_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn on_off(v: bool) -> &'static str {
    if v { "on" } else { "off" }
}

/// `800 ms`, `1.25 s`, `4 s`.
pub fn duration_line(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        let text = format!("{:.2}", ms as f64 / 1000.0);
        format!("{} s", text.trim_end_matches('0'))
    }
}

fn games_line(n: usize) -> String {
    if n == 1 {
        "1 game".to_string()
    } else {
        format!("{n} games")
    }
}

fn stored_data_line(games: Option<usize>, bytes: Option<u64>) -> String {
    let size = bytes
        .filter(|b| *b > 0)
        .map(|b| format!(", {}", crate::settings_open::size_line(b)))
        .unwrap_or_default();
    match games {
        None => format!("Can't read the game list{size}. Compact, Delete"),
        Some(n) => format!("{} on this computer{size}. Compact, Delete", games_line(n)),
    }
}

/// The host part of a website address, for the summary and the account
/// card: `https://ow.example.no/` gives `ow.example.no`.
pub fn url_host(url: &str) -> String {
    let rest = url.trim();
    let rest = rest.split_once("://").map_or(rest, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.to_string()
}

/// Which Advanced rows are open. All start closed, so the page opens on
/// the everyday settings. More than one row can be open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AdvancedOpen(u8);

impl AdvancedOpen {
    pub fn is_open(self, section: AdvancedSection) -> bool {
        self.0 & section.bit() != 0
    }

    pub fn toggle(&mut self, section: AdvancedSection) {
        self.0 ^= section.bit();
    }

    #[cfg(test)]
    pub fn any_open(self) -> bool {
        self.0 != 0
    }
}

/// The three reader setups the Reader radio list offers. They map onto two
/// config keys: `reader = "new"` and `ocr = "on"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReaderChoice {
    NewOnly,
    NewWithOcrBackup,
    ClassicOnly,
}

impl ReaderChoice {
    pub const ALL: [ReaderChoice; 3] = [
        ReaderChoice::NewOnly,
        ReaderChoice::NewWithOcrBackup,
        ReaderChoice::ClassicOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ReaderChoice::NewOnly => "New reader only",
            ReaderChoice::NewWithOcrBackup => "New reader with OCR backup",
            ReaderChoice::ClassicOnly => "Classic OCR only",
        }
    }

    /// What the two switches mean. OCR off always means the new reader, so
    /// new-reader-off with OCR off is new reader only.
    pub fn from_switches(new_reader: bool, classic_ocr: bool) -> Self {
        match (new_reader, classic_ocr) {
            (_, false) => ReaderChoice::NewOnly,
            (true, true) => ReaderChoice::NewWithOcrBackup,
            (false, true) => ReaderChoice::ClassicOnly,
        }
    }

    /// The choice a config stands for.
    pub fn of(config: &Config) -> Self {
        Self::from_switches(config.reader.is_new(), config.ocr.is_on())
    }

    /// `reader = "new"` for this choice.
    pub fn new_reader(self) -> bool {
        !matches!(self, ReaderChoice::ClassicOnly)
    }

    /// `ocr = "on"` for this choice. Turning it off goes through the reader
    /// pack check, which can refuse.
    pub fn classic_ocr(self) -> bool {
        !matches!(self, ReaderChoice::NewOnly)
    }
}

/// Session window presets for the dropdown, in seconds. The config still
/// stores seconds, so any value saved before (or typed in config.toml)
/// keeps working; one that is not a preset shows as its own entry.
pub const SESSION_WINDOW_PRESETS: [u64; 6] = [900, 1800, 3600, 7200, 10_800, 21_600];

/// One entry in the Session window dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionWindow(pub u64);

impl std::fmt::Display for SessionWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let secs = self.0;
        if secs == 0 {
            write!(f, "Off")
        } else if secs >= 3600 && secs.is_multiple_of(3600) {
            let h = secs / 3600;
            if h == 1 {
                write!(f, "1 hour")
            } else {
                write!(f, "{h} hours")
            }
        } else if secs >= 60 && secs.is_multiple_of(60) {
            write!(f, "{} min", secs / 60)
        } else {
            write!(f, "{secs} s")
        }
    }
}

/// The dropdown entries: the presets, plus the stored value when it is not
/// one (0 included, shown as "Off"), in order.
pub fn session_window_options(current: Option<u64>) -> Vec<SessionWindow> {
    let mut all: Vec<u64> = SESSION_WINDOW_PRESETS.to_vec();
    if let Some(c) = current
        && !all.contains(&c)
    {
        all.push(c);
        all.sort_unstable();
    }
    all.into_iter().map(SessionWindow).collect()
}

/// The chip lists on the Settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipList {
    /// In-game names. Config holds one (`player_name`).
    Names,
    /// Game processes (`game_process_names`).
    Processes,
}

/// Comma or newline list. Empty → empty vec (process gate off, as in Config).
pub fn parse_process_names(raw: &str) -> Vec<String> {
    raw.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// The form text after removing chip `index`.
pub fn without_chip(raw: &str, index: usize) -> String {
    let mut chips = parse_process_names(raw);
    if index < chips.len() {
        chips.remove(index);
    }
    chips.join(", ")
}

/// The form text after adding what was typed. A draft with commas or
/// line breaks adds each name; blank names and names already listed
/// (ignoring case) are skipped.
pub fn with_chip(raw: &str, draft: &str) -> String {
    let mut chips = parse_process_names(raw);
    for chip in parse_process_names(draft) {
        if !chips.iter().any(|c| c.eq_ignore_ascii_case(&chip)) {
            chips.push(chip);
        }
    }
    chips.join(", ")
}

/// An in-game name as typed, through [`stat_tracker::config::own_name`]:
/// trimmed and without a `#1234` tag (the help says to leave it out, and the
/// scoreboard never shows it). `None` when fewer than
/// [`stat_tracker::config::MIN_OWN_NAME_CHARS`] characters are left, the
/// names `own_player_names` drops.
pub fn name_chip(raw: &str) -> Option<String> {
    stat_tracker::config::own_name(raw).map(str::to_string)
}

/// `config` as the Settings form would write it back. A hand-edited value
/// the form normalises (a cleartext sync URL it drops, an empty
/// `capture_output`) then never counts as a change.
pub(crate) fn as_form_would_save(config: &Config) -> Config {
    crate::settings::SettingsForm::from_config_and_shadow(
        config,
        Config::shadow_control(config.shadow_recognizer, None),
    )
    .to_config(config)
}

/// How many settings differ between `running` (what the tracker started
/// with) and `saved` (config.toml now), leaving out [`APP_ONLY_KEYS`]. Each
/// changed setting counts once: one Reader pick changes `reader` and `ocr`
/// but counts as one, and so do the names ([`Config::own_player_names`]).
pub fn changes_waiting(running: &Config, saved: &Config) -> usize {
    let running = as_form_would_save(running);
    let saved = as_form_would_save(saved);
    let reader = usize::from(ReaderChoice::of(&running) != ReaderChoice::of(&saved))
        + usize::from(running.own_player_names() != saved.own_player_names());
    let (Ok(a), Ok(b)) = (serde_json::to_value(&running), serde_json::to_value(&saved)) else {
        return usize::from(running != saved);
    };
    match (a, b) {
        (serde_json::Value::Object(mut a), serde_json::Value::Object(mut b)) => {
            for key in APP_ONLY_KEYS
                .iter()
                .chain(&HIDDEN_KEYS)
                .chain(&NOT_READ_KEYS)
                .chain(&["reader", "ocr", "player_name", "player_names"])
            {
                a.remove(*key);
                b.remove(*key);
            }
            if !sync_waits(&running, &saved) {
                a.remove("sync");
                b.remove("sync");
            }
            reader + leaf_diffs(&serde_json::Value::Object(a), &serde_json::Value::Object(b))
        }
        (a, b) => usize::from(a != b),
    }
}

fn leaf_diffs(a: &serde_json::Value, b: &serde_json::Value) -> usize {
    use serde_json::Value;
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter()
                .map(|k| {
                    leaf_diffs(
                        x.get(k).unwrap_or(&Value::Null),
                        y.get(k).unwrap_or(&Value::Null),
                    )
                })
                .sum()
        }
        (x, y) => usize::from(x != y),
    }
}

/// The count and the words after it: (1, " change waiting").
pub fn changes_waiting_words(n: usize) -> (String, &'static str) {
    (
        n.to_string(),
        if n == 1 {
            " change waiting"
        } else {
            " changes waiting"
        },
    )
}

/// A setting the 0.6 page applies straight to config.toml. The rest go
/// through the shared form ([`crate::settings::SettingsForm`]); these have
/// no form field, and the classic page keeps them as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigEdit {
    /// Upload games after each match (`live_upload`).
    LiveUpload(bool),
    /// Read my rank after Comp games (`rank_reader`).
    RankReader(bool),
    /// Read my hero from the HUD (`hud_own_hero_reader`).
    HudOwnHeroReader(bool),
    /// Read teammate heroes from the Tab board (`board_hero_reader`).
    BoardHeroReader(bool),
    /// Save enemy heroes from the Tab board (`save_enemy_heroes`).
    SaveEnemyHeroes(bool),
    /// Share stat pictures (`share_stat_pictures`).
    ShareStatPictures(bool),
    /// Report pictures (`share_report_pictures`).
    ShareReportPictures(bool),
    /// Only capture while Overwatch is in front: Auto (`true`) or Off.
    CaptureOnlyOnScreen(bool),
    /// Another in-game name, kept in `player_names`.
    AddPlayerName(String),
    /// Drop these names from `player_names`, every spelling of each
    /// ([`same_name`]).
    RemovePlayerNames(Vec<String>),
    /// Stream frame rate. `None` is the default.
    FrameRate(Option<u32>),
    /// Pause between grabs. On leaves the choice to the tracker per desktop.
    PauseBetweenGrabs(bool),
    NameReader(bool),
    /// OCR workers. `None` is Auto.
    OcrWorkers(Option<u32>),
    /// Save screens around each game (`debug_save_pregame_screens`).
    SavePregameScreens(bool),
    /// Read bans and picks (`bans_picks_reader`).
    BansPicksReader(bool),
    /// Local mouse telemetry (`mouse_telemetry`).
    MouseTelemetry(bool),
    /// Capture the Overwatch window (`capture_mode = "window"`).
    CaptureWindow(bool),
    /// In window mode, capture the full screen if the window share stops.
    WindowFullscreenFallback(bool),
    /// Main account (`main_account`).
    MainAccount(String),
    /// Playing on (`playing_on`). `None` is automatic.
    PlayingOn(Option<String>),
}

impl ConfigEdit {
    /// Write this edit into `config`. A value equal to the default is
    /// stored as missing, so config.toml stays short.
    pub fn apply(self, config: &mut Config) {
        match self {
            ConfigEdit::FrameRate(fps) => {
                config.screencast_max_fps = fps
                    .map(|f| f.clamp(SCREENCAST_MAX_FPS_MIN, SCREENCAST_MAX_FPS_MAX))
                    .filter(|&f| f != SCREENCAST_MAX_FPS_DEFAULT);
            }
            ConfigEdit::PauseBetweenGrabs(on) => {
                config.screencast_pause_between_grabs = if on {
                    config.screencast_pause_between_grabs.filter(|&v| v)
                } else {
                    Some(false)
                };
            }
            ConfigEdit::NameReader(on) => config.name_reader = on,
            ConfigEdit::LiveUpload(on) => config.live_upload = on,
            ConfigEdit::RankReader(on) => config.rank_reader = on,
            ConfigEdit::HudOwnHeroReader(on) => config.hud_own_hero_reader = on,
            ConfigEdit::BoardHeroReader(on) => config.board_hero_reader = on,
            ConfigEdit::SaveEnemyHeroes(on) => config.save_enemy_heroes = on,
            ConfigEdit::ShareStatPictures(on) => config.share_stat_pictures = on,
            ConfigEdit::ShareReportPictures(on) => config.share_report_pictures = on,
            ConfigEdit::CaptureOnlyOnScreen(on) => config.capture_only_on_screen = on,
            ConfigEdit::SavePregameScreens(on) => config.debug_save_pregame_screens = on,
            ConfigEdit::BansPicksReader(on) => config.bans_picks_reader = on,
            ConfigEdit::MouseTelemetry(on) => config.mouse_telemetry = on,
            ConfigEdit::CaptureWindow(on) => {
                config.capture_mode = if on {
                    CaptureMode::Window
                } else {
                    CaptureMode::Screen
                };
            }
            ConfigEdit::WindowFullscreenFallback(on) => config.window_fullscreen_fallback = on,
            ConfigEdit::AddPlayerName(name) => {
                // The core's rule: trimmed, no #1234 tag, at least 3
                // characters. Anything else is not a name.
                let Some(name) = stat_tracker::config::own_name(&name) else {
                    return;
                };
                let known = config
                    .player_name
                    .iter()
                    .chain(config.player_names.iter())
                    .any(|n| same_name(n, name));
                if !known {
                    config.player_names.push(name.to_string());
                }
            }
            ConfigEdit::RemovePlayerNames(names) => {
                config
                    .player_names
                    .retain(|n| !names.iter().any(|gone| same_name(n, gone)));
            }
            ConfigEdit::OcrWorkers(n) => {
                config.ocr_threads = n.map(|n| n.clamp(1, OCR_WORKERS_MAX));
            }
            ConfigEdit::MainAccount(name) => {
                config.main_account = Some(name);
            }
            ConfigEdit::PlayingOn(name) => {
                config.playing_on = name;
            }
        }
    }
}

/// One entry in the Stream frame rate dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRate(pub u32);

impl std::fmt::Display for FrameRate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 == SCREENCAST_MAX_FPS_DEFAULT {
            write!(f, "{} fps (default)", self.0)
        } else {
            write!(f, "{} fps", self.0)
        }
    }
}

/// Every frame rate the tracker takes, 1 to 5.
pub fn frame_rate_options() -> Vec<FrameRate> {
    (SCREENCAST_MAX_FPS_MIN..=SCREENCAST_MAX_FPS_MAX)
        .map(FrameRate)
        .collect()
}

/// What Automatic pausing does on this desktop, as far as the app can
/// tell. The tracker decides once at start (`decide` in its capture
/// stream's `pause` module): on with KWin 6.1 or newer and on niri; off on
/// GNOME, Plasma 5, older KWin and other compositors. The app cannot read
/// KWin's version, so Plasma 6 is [`AutoPause::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoPause {
    On,
    /// Off here, and why, for the line under the switch.
    Off(&'static str),
    /// It depends on what only the tracker reads.
    Unknown(&'static str),
}

/// [`AutoPause`] from `XDG_CURRENT_DESKTOP` and `KDE_SESSION_VERSION`,
/// with the tracker's desktop-name rules.
pub fn auto_pause(desktop: &str, kde_session_version: Option<&str>) -> AutoPause {
    let has = |names: &[&str]| {
        desktop.split(':').any(|token| {
            let token = token.trim().to_ascii_lowercase();
            names.iter().any(|name| token.contains(name))
        })
    };
    if has(&["kde", "plasma", "kwin"]) {
        return if kde_session_version.map(str::trim) == Some("5") {
            AutoPause::Off("Off on Plasma 5 (Automatic).")
        } else {
            AutoPause::Unknown("Automatic: on with KWin 6.1 or newer, off on older KWin.")
        };
    }
    if has(&["niri"]) {
        return AutoPause::On;
    }
    if has(&["gnome"]) {
        return AutoPause::Off("Off on GNOME (Automatic).");
    }
    if has(&[
        "sway", "hyprland", "wayfire", "river", "labwc", "wlroots", "cosmic",
    ]) {
        return AutoPause::Off("Off on this desktop (Automatic).");
    }
    AutoPause::Unknown("Automatic: the tracker decides from the running compositor.")
}

/// The Pause between grabs switch: whether it shows On, whether the env
/// var fixes it outside the app (the switch is then locked), whether it
/// can be pressed, and the line that says what Automatic does here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseRow {
    pub on: bool,
    pub locked: bool,
    /// False where On would change nothing: Automatic is off here.
    pub can_toggle: bool,
    pub note: Option<&'static str>,
    /// The stream pauses here for sure, so the summary may say so.
    pub pauses: bool,
}

pub fn pause_row(pause: PauseOverride, auto: AutoPause) -> PauseRow {
    let fixed = |on: bool, locked: bool| PauseRow {
        on,
        locked,
        can_toggle: !locked,
        note: None,
        pauses: on,
    };
    match (pause, auto) {
        (PauseOverride::Auto, AutoPause::On) => fixed(true, false),
        (PauseOverride::Auto, AutoPause::Off(why)) => PauseRow {
            on: false,
            locked: false,
            can_toggle: false,
            note: Some(why),
            pauses: false,
        },
        (PauseOverride::Auto, AutoPause::Unknown(why)) => PauseRow {
            on: true,
            locked: false,
            can_toggle: true,
            note: Some(why),
            pauses: false,
        },
        (PauseOverride::ConfigOff, _) => fixed(false, false),
        (PauseOverride::EnvOn, _) => fixed(true, true),
        (PauseOverride::EnvOff, _) => fixed(false, true),
    }
}

/// One entry in the OCR workers dropdown. `None` is Auto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OcrWorkers(pub Option<u32>);

impl std::fmt::Display for OcrWorkers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            None => write!(f, "Auto"),
            Some(n) => write!(f, "{n}"),
        }
    }
}

/// Auto, then 1 to 8.
pub fn ocr_worker_options() -> Vec<OcrWorkers> {
    std::iter::once(OcrWorkers(None))
        .chain((1..=OCR_WORKERS_MAX).map(|n| OcrWorkers(Some(n))))
        .collect()
}

/// The count [`OCR_THREADS_ENV`] fixes, when its value is one the tracker
/// takes. Any other value (empty, "0", "abc", " 3") is ignored by the
/// tracker, so it does not lock the row.
pub fn ocr_env_lock(env: Option<&str>) -> Option<u32> {
    env.and_then(ocr_threads_override)
}

/// Help under OCR workers: the memory each one takes, and the count in
/// use when Auto picks it.
pub fn ocr_workers_help(resolved: usize, auto: bool) -> String {
    if auto {
        format!("About {OCR_WORKER_MB} MB each. Auto uses {resolved} on this computer.")
    } else {
        format!("About {OCR_WORKER_MB} MB each.")
    }
}

/// The monitor Auto captures, as far as this app can tell from the output
/// names: the only output, or the only one that is not a built-in panel
/// (eDP, LVDS, DSI). With several external monitors the tracker picks the
/// largest, which only it can see, so this is `None` ("Auto").
pub fn auto_monitor(outputs: &[String]) -> Option<&str> {
    let builtin = |name: &str| ["eDP", "LVDS", "DSI"].iter().any(|p| name.starts_with(p));
    if outputs.len() == 1 {
        return Some(&outputs[0]);
    }
    let mut external = outputs.iter().filter(|o| !builtin(o));
    match (external.next(), external.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// "Auto (DP-3)" when the Auto monitor is known, else "Auto".
pub fn auto_monitor_label(outputs: &[String]) -> String {
    match auto_monitor(outputs) {
        Some(name) => format!("Auto ({name})"),
        None => "Auto".to_string(),
    }
}

/// The monitor for a summary line: the chosen one, the Auto one when it is
/// known, or "the Auto monitor".
pub fn monitor_phrase(chosen: &str, outputs: &[String]) -> String {
    let chosen = chosen.trim();
    if !chosen.is_empty() {
        return chosen.to_string();
    }
    auto_monitor(outputs).map_or_else(|| "the Auto monitor".to_string(), str::to_string)
}

/// Whether the screen stream rows do anything here. `STAT_TRACKER_CAPTURE`
/// wins, then the saved route. The app's own detect at startup does not
/// outrank that route: a method change is what the tracker uses after it
/// restarts. Never on X11. A window stream exists only for the portal
/// screen stream.
pub fn stream_rows_apply(
    desktop: &str,
    session: SessionKind,
    route: CaptureRoute,
    capture_env: Option<&str>,
) -> bool {
    if session == SessionKind::X11 {
        return false;
    }
    if let Some(raw) = capture_env.map(str::trim).filter(|s| !s.is_empty()) {
        return stat_tracker::capture::env_selects_stream(raw);
    }
    match route {
        CaptureRoute::Screencast => true,
        CaptureRoute::Auto => {
            stat_tracker::capture::is_kde(desktop) || stat_tracker::capture::is_gnome(desktop)
        }
        CaptureRoute::Screenshot | CaptureRoute::Kwin => false,
    }
}

/// The version the strip shows: the installed tracker's, else this
/// build's tracker version. Never this UI crate's own version.
pub fn strip_version(installed: Option<&str>) -> String {
    installed
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map_or_else(crate::update::daemon_package_version, str::to_string)
}

/// A row whose value can differ from the default, for its changed dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultRow {
    SessionWindow,
    CaptureMethod,
    Monitor,
    GameProcesses,
    PauseBetweenGrabs,
    FrameRate,
    Reader,
    NameReader,
    OcrWorkers,
}

/// True when `config` holds something else than a fresh install for `row`.
pub fn differs_from_default(config: &Config, row: DefaultRow) -> bool {
    let d = Config::default();
    match row {
        DefaultRow::SessionWindow => config.session_window_secs != d.session_window_secs,
        DefaultRow::CaptureMethod => config.capture_route != d.capture_route,
        DefaultRow::Monitor => config
            .capture_output
            .as_deref()
            .is_some_and(|o| !o.trim().is_empty()),
        DefaultRow::GameProcesses => config.game_process_names != d.game_process_names,
        // Off by the file or by the env var; the env var is in effect too.
        DefaultRow::PauseBetweenGrabs => matches!(
            config.screencast_pause_override(),
            PauseOverride::ConfigOff | PauseOverride::EnvOff
        ),
        DefaultRow::FrameRate => config.screencast_max_fps() != SCREENCAST_MAX_FPS_DEFAULT,
        DefaultRow::Reader => ReaderChoice::of(config) != ReaderChoice::of(&d),
        DefaultRow::NameReader => config.name_reader != d.name_reader,
        // An explicit count, from the file or the env overlay of the shown
        // config, whatever this computer's Auto count is.
        DefaultRow::OcrWorkers => config.ocr_threads.is_some(),
    }
}

#[cfg(test)]
#[path = "settings_model_tests.rs"]
mod tests;
