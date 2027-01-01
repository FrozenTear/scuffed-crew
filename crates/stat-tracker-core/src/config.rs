use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod capture;
mod edit;
mod file;
mod merge;
mod parse_error;
mod poll;
mod reader;
mod report_kit;
mod sync;

pub use capture::{
    CAPTURE_ENV, CaptureMode, CaptureRoute, PauseOverride, SCREENCAST_MAX_FPS_DEFAULT,
    SCREENCAST_MAX_FPS_MAX, SCREENCAST_MAX_FPS_MIN, SCREENCAST_PAUSE_ENV, clamp_screencast_max_fps,
    environment_d_capture_files, screencast_pause_override, winning_env_assignment,
};
pub use edit::SetupDiskPatch;
pub use file::EnvOverlay;
pub use poll::{
    AutoDetectConfig, CLASSIC_POLL_INTERVAL, LEGACY_DEFAULT_POLL_SECS, NEW_READER_POLL_INTERVAL,
    POLL_INTERVAL_MS_MAX, POLL_INTERVAL_MS_MIN,
};
pub use reader::{
    OCR_ENV, OCR_THREADS_ENV, OcrControl, OcrSetting, ReaderSetting, ShadowRecognizerControl,
    ocr_threads_override,
};
pub use report_kit::{DEFAULT_MAX_GAMES, DEFAULT_MAX_MB, Retention};
pub use sync::{
    SYNC_URL_HTTPS_REQUIRED, SYNC_URL_INVALID, SyncConfig, SyncUrlReject, normalize_server_url,
    validate_sync_server_url,
};

/// The settings in `config.toml`, in `$XDG_CONFIG_HOME/scuffed-stat-tracker/`
/// (usually `~/.config/scuffed-stat-tracker/`; see [`Config::config_path`]).
///
/// The Config table in `crates/stat-tracker/README.md` is the reference for
/// what each key does. The field docs here are the schema: what the key is,
/// its default, its env or CLI override, where it matters whether it is left
/// out of the file, and the code that applies it. They do not repeat the
/// README.
///
/// Field order is the file's key order, and the serde attributes are its
/// format; `config/tests_pins.rs` pins both byte for byte.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Config {
    pub data_dir: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_output: Option<String>,
    /// Portal image source: `auto` (also when missing), `screencast`,
    /// `screenshot` or `kwin` (KDE direct). A non-empty [`CAPTURE_ENV`] wins over
    /// this key. A full save leaves `auto` out; when this is the only change it
    /// is edited in place, and the new word is written, `auto` included. The
    /// daemon passes it to `stat_tracker::capture` in `CapturePrefs`.
    #[serde(default, skip_serializing_if = "CaptureRoute::is_auto")]
    pub capture_route: CaptureRoute,
    /// What the screen stream shares: the monitor (`screen`, also when
    /// missing) or the Overwatch window (`window`). Remembered, so a
    /// recording starts in the last mode. Not written while `screen`.
    /// The daemon reads it when it starts.
    #[serde(default, skip_serializing_if = "capture_mode_is_screen")]
    pub capture_mode: CaptureMode,
    /// In window mode, a failed window share may capture the full screen.
    /// Off by default and not written while off. While it is on, the
    /// tracker says so for as long as that shot is standing in. Off, the
    /// failure pauses capture and says so, and the full screen is not recorded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub window_fullscreen_fallback: bool,
    /// Save stream/screenshot Tab pairs under `{data_dir}/debug/portal-compare/`.
    /// Off by default and not written while off. Also
    /// `STAT_TRACKER_DEBUG_PORTAL_FRAMES=1`, which is not
    /// stored here ([`Self::debug_portal_frames_enabled`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub debug_portal_frames: bool,
    /// Screen-stream cap in frames per second. Missing means
    /// [`SCREENCAST_MAX_FPS_DEFAULT`]; clamped to 1..=5 ([`Self::screencast_max_fps`]).
    /// Not written unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screencast_max_fps: Option<u32>,
    /// Pause the screen stream between grabs. Missing or `true` lets
    /// `stat_tracker::capture` decide per compositor; `false` keeps the stream
    /// running everywhere. [`SCREENCAST_PAUSE_ENV`] wins over this key and is not
    /// stored ([`Self::screencast_pause_override`]). Not written unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screencast_pause_between_grabs: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_name: Option<String>,
    /// `[sync]`. Missing, or a table without a non-empty `token`, means sync
    /// is off (`sync::deserialize_sync`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "sync::deserialize_sync"
    )]
    pub sync: Option<SyncConfig>,
    #[serde(default)]
    pub auto_detect: AutoDetectConfig,
    #[serde(default = "default_session_window_secs")]
    pub session_window_secs: u64,
    /// Quiet time after the last activity before a finished game is closed and
    /// uploaded. Missing means [`FINISHED_GAME_CLOSE_DEFAULT_SECS`]. The daemon
    /// never waits less than its 75-second post-match grace. Config-file only:
    /// Settings keeps the value from the file.
    #[serde(default = "default_finished_game_close_secs")]
    pub finished_game_close_secs: u64,
    /// Process names (as in `/proc/<pid>/comm`) that must be running for
    /// captures and auto-detect polling. An empty list disables the gate.
    #[serde(default = "default_game_process_names")]
    pub game_process_names: Vec<String>,
    /// More window ids (Wayland app id or X11 `WM_CLASS`) that are the game,
    /// for a start the tracker does not know, such as Battle.net through
    /// Lutris. Matched exactly, ignoring case, beside the built-in ones
    /// (`stat_tracker::game_window`). Empty (also when missing) and not
    /// written while empty. Config-file only. Read once at daemon start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_window_ids: Vec<String>,
    /// Debug image dumps under `{data_dir}/debug/`, including the unblanked
    /// `debug/accepted/` and `debug/rejected/` rings. Off by default: the
    /// dumps slow Tab captures and the rings show other players' names. Also
    /// env `STAT_TRACKER_DEBUG_OCR=1` ([`Self::debug_ocr_enabled`]).
    #[serde(default)]
    pub debug_ocr: bool,
    /// Save full-size PNGs of the pre-game screens (map vote, hero ban, hero
    /// select, the ban results, the roster, the loading screen, and the last
    /// turned-down frame of each check as `rejected_<label>.png`) and the
    /// screens after
    /// each match (`postgame_NN.png` and `postgame.json`) under
    /// `{data_dir}/debug/pregame/<YYYYMMDD_HHMMSS>/` (UTC), newest 20 games
    /// kept (and apart from them the newest 5 folders holding only
    /// `rejected_<label>.png`). Off by default and not written while off;
    /// turning it off leaves the folder. Local only: nothing reads, uploads or syncs the
    /// files. Also set by Save screens around each game in Settings,
    /// Troubleshooting (After restart). Read at start. The ban results are
    /// told by a built-in title shape rule, or, when
    /// `{data_dir}/templates/pregame/ban_results/` holds example
    /// screenshots (`.png` only, read at start), by matching those. The
    /// daemon applies it in `daemon::pregame_dump` and
    /// `daemon::postgame_dump`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub debug_save_pregame_screens: bool,
    /// Most games whose report pictures are kept in `report-kit/`. Missing
    /// means [`DEFAULT_MAX_GAMES`] (300). Oldest go first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_kit_max_games: Option<usize>,
    /// Total size cap of `report-kit/` in MB. Missing means
    /// [`DEFAULT_MAX_MB`] (500). The newest game is kept
    /// even when it alone is larger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_kit_max_mb: Option<u64>,
    /// Parallel OCR workers. Missing means automatic; clamped to 1..=8
    /// ([`Self::ocr_threads_resolved`]). Overlay: CLI `--ocr-threads N`, then env
    /// `STAT_TRACKER_OCR_THREADS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr_threads: Option<u32>,
    /// The shadow recognizer's log under `{data_dir}/shadow/` (log only). Off by
    /// default, and a full save leaves `false` out. The daemon also runs the
    /// log whenever the reader in effect is the new one (`reader = "new"`, or
    /// a granted `ocr = "off"`), whatever this says
    /// (`stat_tracker::shadow::worker::ShadowWorker::start_for_reader`). Env
    /// `SCUFFED_SHADOW_RECOGNIZER=1` also turns it on and is never stored
    /// ([`Self::shadow_recognizer_control`]). When this is the only change it
    /// is edited in place, and `true` or `false` is written.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadow_recognizer: bool,
    /// `prerelease` opts the desktop updater into alphas and rcs. Any other
    /// set value means stable. Missing or empty follows the installed build:
    /// a release install is not offered an alpha, and an alpha or rc install
    /// keeps getting newer alphas and rcs. Edited in place when this is the
    /// only change.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub update_channel: String,
    /// First-run guide finished or skipped. Missing means not completed, so
    /// the desktop app shows the guide. The guide writes this with the same
    /// in-place edit as `shadow_recognizer`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_completed: bool,
    /// Not used. Reader packs come from the signed-in site
    /// (`GET /api/tracker/packs`, see `stat_tracker::packs`) and the setup guide
    /// always shows its pack step. Kept so a config.toml that still sets it
    /// parses and saves back unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_pack_url: Option<String>,
    /// Which reader supplies saved and uploaded stats: `"new"` (also when
    /// missing, the default from alpha.12) or `"ocr-v1"` (Tesseract). A full
    /// save leaves `"new"` out and writes `"ocr-v1"`, so a switch back survives
    /// a reload. Not consulted while `ocr = "off"` is granted
    /// (`stat_tracker::ocr_switch`). Edited in place when it is the only change
    /// (or with `shadow_recognizer`). What each value reads, including which
    /// screens come from the reader packs: the README `reader` row.
    #[serde(default, skip_serializing_if = "ReaderSetting::is_default")]
    pub reader: ReaderSetting,
    /// Whether classic OCR (Tesseract) may run: `"on"` (also when missing) or
    /// `"off"`. `off` implies the new reader and is granted only when nothing
    /// would go unread; otherwise the tracker keeps OCR on for the run and logs
    /// why (`stat_tracker::ocr_switch`). Read when the tracker starts. Env
    /// [`OCR_ENV`] overrides it for one run and is never stored
    /// ([`Self::ocr_control`]). A full save leaves `"on"` out; when this is the
    /// only change it is edited in place, and `"on"` or `"off"` is written.
    #[serde(default, skip_serializing_if = "OcrSetting::is_on")]
    pub ocr: OcrSetting,
    /// Letter-template names (the `names-v1` pack) for the player's own row: on
    /// unless the file says `false`, with either [`Self::reader`]. Not written
    /// while on.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub name_reader: bool,
    /// The bans and picks reader (`cv-v1`, the `bans-picks-v1` pack): on
    /// unless the file says `false`. The ban results, the hero select and the
    /// ban vote of each game are read from the screens kept around the game
    /// and stored with it, locally. Env `STAT_TRACKER_BANS_PICKS_RECOGNIZER`
    /// set to `off`, `0`, `false` or `no` turns it off for one run and is never
    /// stored. Not written while on.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub bans_picks_reader: bool,
    /// More in-game names that are all this member's (alts, a renamed
    /// account), as shown in-game without the `#1234`. Every entry counts as
    /// the member's own name, the same as [`Self::player_name`]. Empty (also
    /// when missing, so a 0.5.0 file loads unchanged) and not written while
    /// empty. [`Self::own_player_names`] is the merged list.
    ///
    /// The Tab reader's name match and its name fallback try every name of
    /// [`Self::own_player_names`] (a whole word, then a substring, then a
    /// fuzzy read that clearly leads), read once at daemon start. The
    /// raw-text fallback tries every name only when there is no own row;
    /// beside an own row it tries that row's one name, and none when the
    /// row's name names no saved name. The report scrubber drops these
    /// names too.
    ///
    /// TODO: when two rows each match a different saved name, take the
    /// highlighted row whose hero matches the hero panel. Today that board
    /// is a tie: no row is named by name, and ocr-v1 takes the highlight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub player_names: Vec<String>,
    /// Upload each game to the site after it closes ("Upload games after
    /// each match"). On (also when missing) and not written while on. Only
    /// matters when `[sync]` has a token; off keeps games local and queued.
    ///
    /// The daemon reads it at start: off leaves it with no upload client
    /// (`daemon::live_upload`), so no path sends a game.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub live_upload: bool,
    /// Opt-in rank reader ("Read my rank after Comp games"): saves rank, rank
    /// change and its label from the next game. Off (also when missing) and
    /// not written while off.
    ///
    /// The daemon reads it at start and it drives both rank-v1 readers, the
    /// rank update screen and the queue title. `STAT_TRACKER_RANK_RECOGNIZER`
    /// and `STAT_TRACKER_QUEUE_TITLE_RECOGNIZER`, when set and not blank,
    /// override it for their reader (`RankSetting::for_config` and
    /// `QueueTitleSetting::for_config` in the stat-tracker crate).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rank_reader: bool,
    /// Opt-in HUD hero portrait reader ("Read my hero from the HUD"):
    /// learns the hero portrait in the HUD's bottom-left corner from the
    /// heroes the scoreboard names, then follows hero switches during a
    /// game. Its learned pictures stay on this computer
    /// (`<data_dir>/private/hud-own-hero`); nothing it reads is stored with
    /// a game or uploaded. Off (also when missing) and not written while
    /// off. The daemon reads it at start.
    /// `STAT_TRACKER_HUD_OWN_HERO_RECOGNIZER`, when set and not blank,
    /// overrides it (`HudOwnHeroSetting::for_config` in the stat-tracker
    /// crate).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hud_own_hero_reader: bool,
    /// Opt-in Tab board teammate hero reader ("Read teammate heroes from
    /// the Tab board"): reads teammate hero portraits from the Tab board
    /// and stores them on the game. Portraits only, never names. Off (also
    /// when missing) and not written while off. The daemon reads it at
    /// start. `STAT_TRACKER_BOARD_HERO_RECOGNIZER`, when set and not blank,
    /// overrides it (`BoardHeroSetting::for_config` in the stat-tracker
    /// crate).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub board_hero_reader: bool,
    /// Opt-in local save of enemy heroes from the Tab board ("Save enemy
    /// heroes from the Tab board"): stores enemy hero portraits on the
    /// game. Heroes only, never names. Needs [`Self::board_hero_reader`]
    /// (or its env override) on, because the slots come from that board
    /// read. Off (also when missing) and not written while off. The
    /// daemon reads it at start. Nothing here is uploaded or exported.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub save_enemy_heroes: bool,
    /// Opt-in "Share stat pictures": upload the grayscale stat area after
    /// each game to help train the reader (no names, kept 30 days on the
    /// server). Separate from [`Self::share_report_pictures`]. Off (also when
    /// missing) and not written while off.
    ///
    /// TODO(0.6): the upload path does not exist yet; nothing reads this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share_stat_pictures: bool,
    /// "Report pictures" (Settings, Advanced): whether the stat-area crops
    /// on a misread report start ticked. Off (also when missing): a report
    /// shows them unticked and sends none unless the member ticks one. Not
    /// written while off. The zoomed scoreboard on the report is never sent
    /// either way.
    ///
    /// TODO(0.6): the misread report screen does not read this yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share_report_pictures: bool,
    /// The focus gate: poll and
    /// Tab reads pause while a good read says another window is focused,
    /// except a screencast poll during the pre-game, which keeps reading and
    /// drops any frame that is not an Overwatch pre-game screen. A screenshot
    /// route still pauses. While another window is known to have focus, a
    /// screencast grab that would fall back to a screenshot is skipped, so
    /// no fallback screenshot is written to a file. On
    /// ("Auto" in Settings, Only capture while Overwatch is in front, also
    /// when missing) and not written while on;
    /// `false` turns the gate off, the focused window is never read and
    /// capture runs whenever a game process runs, as in 0.5. When the
    /// tracker cannot tell which window is focused (no source for the
    /// desktop, an error, a timeout), capture goes on as `false` does and
    /// the status file says `unreadable`, a warning: it never stops capture
    /// on an unknown. niri is read over its IPC socket, KDE Plasma Wayland
    /// through a KWin script, X11 through `_NET_ACTIVE_WINDOW`. Read once
    /// at daemon start.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub capture_only_on_screen: bool,
    /// The saved in-game name shown as the main account. Missing means the
    /// first name of [`Self::own_player_names`]. If the chosen name is
    /// removed, reads fall back to the first saved name. Not written while
    /// missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_account: Option<String>,
    /// Manual "playing on" override: new games are tagged with this saved
    /// name. Missing means automatic tagging from the scoreboard name
    /// match. If the chosen name is removed, reads fall back to automatic.
    /// Not written while missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing_on: Option<String>,
    /// Opt-in local mouse movement stats. Off (also when missing) and not
    /// written while off. When off, the daemon opens no mouse device and
    /// starts no capture thread. Summaries stay on this PC.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mouse_telemetry: bool,
    /// Optional mouse device selector (`/dev/input/eventN`, a name, or a
    /// physical path). Missing means every mouse that passes the filter.
    /// Not written unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouse_device: Option<String>,
}

fn capture_mode_is_screen(mode: &CaptureMode) -> bool {
    mode.is_screen()
}

fn default_true() -> bool {
    true
}

fn is_true(on: &bool) -> bool {
    *on
}

/// Shortest name [`own_name`] accepts, so the shortest one
/// [`Config::own_player_names`] keeps. BattleTag names are 3 to 12
/// characters.
pub const MIN_OWN_NAME_CHARS: usize = 3;

/// `raw` as one of this member's in-game names: trimmed, without a trailing
/// `#` and digits (the BattleTag number, which the scoreboard never shows).
/// `None` when fewer than [`MIN_OWN_NAME_CHARS`] characters are left, so a
/// stray letter can never claim a stranger's row. The 0.6 Settings name
/// chip and [`Config::own_player_names`] both use this, so they agree on
/// what a name is.
pub fn own_name(raw: &str) -> Option<&str> {
    let raw = raw.trim();
    let name = match raw.rsplit_once('#') {
        Some((name, tag)) if !tag.is_empty() && tag.chars().all(|c| c.is_ascii_digit()) => {
            name.trim()
        }
        _ => raw,
    };
    (name.chars().count() >= MIN_OWN_NAME_CHARS).then_some(name)
}

fn default_session_window_secs() -> u64 {
    1800
}

/// Default quiet period before the last finished game of a session is
/// closed and uploaded, counted from the last capture.
pub const FINISHED_GAME_CLOSE_DEFAULT_SECS: u64 = 180;

fn default_finished_game_close_secs() -> u64 {
    FINISHED_GAME_CLOSE_DEFAULT_SECS
}

fn default_game_process_names() -> Vec<String> {
    vec!["Overwatch.exe".to_string()]
}

impl Config {
    /// Every saved in-game name of this member: [`Self::player_name`] first,
    /// then [`Self::player_names`] in file order, each through [`own_name`]
    /// (trimmed, no `#1234` tag, names too short dropped). A repeat
    /// (ignoring case, any script: `Ö` and `ö` are one name, as in the name
    /// matcher) is kept once.
    pub fn own_player_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for name in self.player_name.iter().chain(self.player_names.iter()) {
            let Some(name) = own_name(name) else {
                continue;
            };
            let key = name.to_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                out.push(name.to_string());
            }
        }
        out
    }

    /// True when `update_channel` is the prerelease opt-in.
    pub fn wants_prerelease_updates(&self) -> bool {
        self.update_channel
            .trim()
            .eq_ignore_ascii_case("prerelease")
    }

    fn env_truthy(key: &str) -> bool {
        Self::truthy(std::env::var(key).ok().as_deref())
    }

    fn truthy(value: Option<&str>) -> bool {
        matches!(value, Some("1" | "true" | "TRUE" | "yes" | "YES"))
    }
}

impl Default for Config {
    fn default() -> Self {
        let data_dir = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("scuffed-stat-tracker");

        Self {
            data_dir,
            capture_output: None,
            capture_route: CaptureRoute::Auto,
            capture_mode: CaptureMode::Screen,
            window_fullscreen_fallback: false,
            debug_portal_frames: false,
            screencast_max_fps: None,
            screencast_pause_between_grabs: None,
            player_name: None,
            sync: None,
            auto_detect: AutoDetectConfig::default(),
            session_window_secs: default_session_window_secs(),
            finished_game_close_secs: default_finished_game_close_secs(),
            game_process_names: default_game_process_names(),
            game_window_ids: Vec::new(),
            debug_ocr: false,
            debug_save_pregame_screens: false,
            report_kit_max_games: None,
            report_kit_max_mb: None,
            ocr_threads: None,
            shadow_recognizer: false,
            update_channel: String::new(),
            setup_completed: false,
            reader_pack_url: None,
            reader: ReaderSetting::New,
            ocr: OcrSetting::On,
            name_reader: true,
            bans_picks_reader: true,
            player_names: Vec::new(),
            live_upload: true,
            rank_reader: false,
            hud_own_hero_reader: false,
            board_hero_reader: false,
            save_enemy_heroes: false,
            share_stat_pictures: false,
            share_report_pictures: false,
            capture_only_on_screen: true,
            main_account: None,
            playing_on: None,
            mouse_telemetry: false,
            mouse_device: None,
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_edit;

#[cfg(test)]
mod tests_format;

#[cfg(test)]
mod tests_merge;

#[cfg(test)]
mod tests_overlay;

#[cfg(test)]
mod tests_parse_error;

#[cfg(test)]
mod tests_pins;

#[cfg(test)]
mod tests_settings_keys;

#[cfg(test)]
mod tests_sync_off;

#[cfg(test)]
mod tests_sync_url;
