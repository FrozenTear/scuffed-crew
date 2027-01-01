//! Report a problem (`crates/stat-tracker/docs/report-bundle.md` section 7).
//!
//! Log-only reports: the member picks `crash`, `performance`, or `other`,
//! types a short note, and reads a preview built from the exact zip that
//! would leave the PC. The dialog opens with nothing picked. Exactly one
//! kind is picked at a time: a log chip clears the game row (and the game
//! and its pictures), and a game chip clears the log row. `crash` and
//! `performance` never carry a game or pictures. The Send button names the
//! picked kind and says whether pictures go with it. A game report (Games tab and the game card) is the
//! same dialog for one session: no category is picked when it opens, the
//! member picks one before Send or Save, and the list leaves out `crash`
//! and `performance`. **Send** posts that zip to the
//! linked site with the tracker sync token (create only). **Save report**
//! writes the same zip to the Downloads folder after a private-file warning.
//! The daemon library builds the zip (`stat_tracker::report`). A game report
//! loads its kit with `kit::load`, which checks the blank-table version and
//! the scoreboard hash. This module is the dialog, the upload, the save
//! path, and the crash prompt.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use stat_tracker::capture::CaptureBackend;
use stat_tracker::config::Config;
use stat_tracker::report::bundle::REASON_TEXT_MAX_CHARS;
use stat_tracker::report::{
    GameReportInput, LogOnlyCategory, LogReportInput, ReportZip, Resolution,
};

use crate::app::Message;

#[path = "report_rank.rs"]
pub(crate) mod rank;
#[path = "report_answers.rs"]
pub(crate) mod report_answers;
#[path = "report_preview.rs"]
pub(crate) mod report_preview;
#[path = "report_view.rs"]
mod report_view;
pub use rank::{RANK_BOX_HINT, RANK_BOX_LABEL, left_out_lines};
pub use report_view::view;

/// A text edit waits this long before the preview is rebuilt.
pub const TEXT_REBUILD_DELAY: Duration = Duration::from_millis(700);

/// Used when the display size cannot be read. The manifest field is
/// required and must be positive.
pub const FALLBACK_RESOLUTION: Resolution = Resolution {
    width: 1920,
    height: 1080,
};

pub(crate) const PRIVATE_WARNING: &str = "This is a private report. Give it only to an officer, and \
     do not post it in a public channel. Once the file leaves this PC, the app cannot delete \
     the copy you gave away.";

pub(crate) const NAME_HINT: &str = "Do not type other players' names.";

/// Placeholder of the note box on a Crash or Performance report. The note
/// is optional and goes into the manifest's `reason.text`.
pub const LOG_NOTE_HINT: &str = "What did you notice? Stutter, FPS drops, high CPU, which hero?";

/// Placeholder of the note box on every other kind, and before a pick.
pub const NOTE_HINT: &str = "What happened? (optional)";

/// The note as it is kept and sent: NUL characters dropped, then cut to
/// [`REASON_TEXT_MAX_CHARS`] characters. The library scrubs it again when
/// the zip is built (`scrub_reason_text`).
pub fn clamp_note(value: &str) -> String {
    value
        .chars()
        .filter(|c| *c != '\0')
        .take(REASON_TEXT_MAX_CHARS)
        .collect()
}

/// Game-report categories. The manifest ids live in the tracker library.
pub use stat_tracker::report::GameCategory;

/// A missed game has no kit. Every other game category needs one.
pub trait GameReportCategory {
    fn allows_missing_kit(self) -> bool;
}

impl GameReportCategory for GameCategory {
    fn allows_missing_kit(self) -> bool {
        matches!(self, GameCategory::MissedGame)
    }
}

/// One row in the game picker. `has_kit` is [`stat_tracker::report::kit::has_kit`]:
/// a scoreboard `kit::load` accepts, not a bare file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameChoice {
    pub session_id: String,
    pub label: String,
    pub has_kit: bool,
}

/// A preview raster. The zip owns the PNG bytes; this is only the handle
/// iced draws, built once so redraws reuse it.
#[derive(Clone, PartialEq, Eq)]
pub struct KitImage {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub handle: iced::widget::image::Handle,
}

impl std::fmt::Debug for KitImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KitImage")
            .field("path", &self.path)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// True when [`stat_tracker::report::kit::load`] returns a scoreboard.
pub use stat_tracker::report::kit::has_kit;

/// Kit session ids, newest directory first. Each id passed [`has_kit`].
pub use stat_tracker::report::kit::sessions as kit_sessions;

/// Preview handles for the images stored in `zip`. The bytes stay in the zip.
pub fn kit_images_from_zip(zip: &ReportZip) -> Vec<KitImage> {
    zip.images
        .iter()
        .map(|image| KitImage {
            path: image.path.clone(),
            width: image.width,
            height: image.height,
            handle: iced::widget::image::Handle::from_bytes(image.png.clone()),
        })
        .collect()
}

/// Preview handles for `images` loaded straight from a game's kit.
pub fn kit_images_from_report_images(
    images: Vec<stat_tracker::report::bundle::ReportImage>,
) -> Vec<KitImage> {
    images
        .into_iter()
        .map(|image| KitImage {
            path: image.path,
            width: image.width,
            height: image.height,
            handle: iced::widget::image::Handle::from_bytes(image.png),
        })
        .collect()
}

/// Load a game's saved pictures without building a report, so a game
/// opened from its card shows them before a category is picked.
pub async fn load_kit_preview(
    data_dir: PathBuf,
    session_id: String,
) -> Vec<stat_tracker::report::bundle::ReportImage> {
    tokio::task::spawn_blocking(move || {
        let kit = stat_tracker::report::kit::load(&data_dir, &session_id);
        stat_tracker::report::bundle::kit_preview_images(&kit)
    })
    .await
    .unwrap_or_default()
}

/// Messages the dialog sends. Wrapped in [`Message::Report`].
#[derive(Debug, Clone)]
pub enum ReportMessage {
    /// Open the dialog, optionally with a category picked.
    Open(Option<LogOnlyCategory>),
    /// Open on a game. Training is visible and already ticked when `training` is set.
    OpenGame {
        session_id: Option<String>,
        /// `None` opens with no category picked; Send and Save wait for one.
        category: Option<GameCategory>,
        training: bool,
        choices: Vec<GameChoice>,
    },
    Close,
    Category(LogOnlyCategory),
    GameCategory(GameCategory),
    PickGame(String),
    ToggleImageScale,
    Text(String),
    RightValue(String),
    MissedWhen(String),
    MissedMap(String),
    ShowMoreGames,
    ToggleFileDetails,
    Training(bool),
    /// The "Include rank screen" box of a game report.
    RankIncluded(bool),
    ToggleLog,
    /// A finished build. The `u64` is the build generation; stale ones are dropped.
    Built(u64, Result<Arc<ReportZip>, String>),
    /// A game's pictures loaded before any build, for that generation.
    KitLoaded(u64, Vec<stat_tracker::report::bundle::ReportImage>),
    Send,
    Sent(SendOutcome),
    /// First press shows the private-file warning; the second saves.
    Save,
    CancelSave,
    Saved(Result<PathBuf, String>),
    OpenMyReports(String),
    /// Crash prompt answers.
    CrashYes,
    CrashNo,
}

/// What a send produced, already turned into what the dialog shows.
#[derive(Debug, Clone, PartialEq)]
pub enum SendOutcome {
    Sent {
        id: String,
        expires_at: Option<DateTime<Utc>>,
        reports_url: String,
    },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SendState {
    Idle,
    Sending,
    Done(SendOutcome),
}

/// The one kind of report the member picked: a chip in the top row
/// (log only, never a game or pictures) or a chip under About a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickedKind {
    Log(LogOnlyCategory),
    Game(GameCategory),
}

impl PickedKind {
    /// Every kind a member can pick, top row first.
    pub const ALL: [Self; 10] = [
        Self::Log(LogOnlyCategory::Crash),
        Self::Log(LogOnlyCategory::Performance),
        Self::Log(LogOnlyCategory::Other),
        Self::Game(GameCategory::WrongStats),
        Self::Game(GameCategory::WrongHero),
        Self::Game(GameCategory::WrongMap),
        Self::Game(GameCategory::WrongMode),
        Self::Game(GameCategory::WrongResult),
        Self::Game(GameCategory::MissedGame),
        Self::Game(GameCategory::Other),
    ];

    /// `reason.category` the uploaded manifest carries for this kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Log(c) => c.as_str(),
            Self::Game(c) => c.as_str(),
        }
    }

    pub const fn is_game(self) -> bool {
        matches!(self, Self::Game(_))
    }
}

/// What [`ReportDialog::build_plan`] says to do for the current inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildPlan {
    /// Nothing is picked and there is no game to show: no zip.
    Nothing,
    /// A game opened from its card with no kind picked yet: show its
    /// pictures, build nothing.
    LoadKit(String),
    /// A log-only zip. Never a game, never pictures.
    Log(LogOnlyCategory),
    /// A game zip for `session_id`.
    Game {
        session_id: String,
        category: GameCategory,
    },
}

#[derive(Debug, Clone)]
pub struct ReportDialog {
    /// The kind picked in the top row (log only). `None` when nothing is
    /// picked there. Set only together with `game_report == false` and no
    /// game category, so two rows are never picked at once.
    pub category: Option<LogOnlyCategory>,
    /// The report is about a game. Log chips are then unselected.
    pub game_report: bool,
    /// The game category the member picked. `None` on a game report until
    /// one is picked, and always on a log report.
    pub game_category: Option<GameCategory>,
    pub game_session: Option<String>,
    pub game_choices: Vec<GameChoice>,
    /// Handles for the images in the current preview zip.
    pub kit_images: Vec<KitImage>,
    /// Draw kit pictures at their pixel size. Off fits them to the dialog.
    pub image_actual: bool,
    pub text: String,
    /// What the right value should have been, on a game report that is
    /// not a missed game. Folded into `reason.text`.
    pub right_value: String,
    /// Roughly when a missed game was played. Folded into `reason.text`.
    pub missed_when: String,
    /// Which map a missed game was on. Folded into `reason.text`.
    pub missed_map: String,
    pub training: bool,
    /// "Include rank screen": the game's rank screen crops go in the zip.
    /// Off on every new dialog; only a ticked box sends them.
    pub rank_included: bool,
    /// The game list on this PC could not be read (#1074).
    pub list_unreadable: bool,
    /// The picker lists every stored choice, not just the newest few.
    pub show_all_games: bool,
    /// Paths and hashes are shown under the plain preview names.
    pub show_file_details: bool,
    /// Last finished build. Send and Save use exactly these bytes.
    pub built: Option<Result<Arc<ReportZip>, String>>,
    /// Generation of the build in flight, if any.
    pub building: Option<u64>,
    /// Generation of a picture load in flight (no category picked yet).
    pub kit_loading: Option<u64>,
    /// Generation the inputs are at. A build for an older one is stale.
    /// Drawn from [`next_generation`], so a build from a closed dialog can
    /// never match a newer dialog.
    pub generation: u64,
    /// Set by a text edit; the tick rebuilds once the typing pauses.
    pub text_edited_at: Option<Instant>,
    pub send: SendState,
    pub confirm_save: bool,
    pub saving: bool,
    pub saved: Option<Result<PathBuf, String>>,
    pub show_log: bool,
    /// The tracker has a sync token. Without one, Send is disabled.
    pub linked: bool,
}

impl ReportDialog {
    /// A log dialog with `category` picked, or nothing picked.
    pub fn new(category: Option<LogOnlyCategory>, linked: bool) -> Self {
        Self {
            category,
            game_report: false,
            game_category: None,
            game_session: None,
            game_choices: Vec::new(),
            kit_images: Vec::new(),
            image_actual: false,
            text: String::new(),
            right_value: String::new(),
            missed_when: String::new(),
            missed_map: String::new(),
            training: false,
            rank_included: false,
            list_unreadable: false,
            show_all_games: false,
            show_file_details: false,
            built: None,
            building: None,
            kit_loading: None,
            generation: 0,
            text_edited_at: None,
            send: SendState::Idle,
            confirm_save: false,
            saving: false,
            saved: None,
            show_log: false,
            linked,
        }
    }

    /// The preview matches the current inputs, so Send and Save may use it.
    pub fn preview_current(&self) -> bool {
        self.building.is_none()
            && self.text_edited_at.is_none()
            && matches!(self.built, Some(Ok(_)))
    }

    pub fn zip(&self) -> Option<Arc<ReportZip>> {
        match &self.built {
            Some(Ok(zip)) if self.preview_current() => Some(zip.clone()),
            _ => None,
        }
    }

    /// What [`build_game`] needs for `session_id` with this dialog's note
    /// and boxes.
    pub fn game_build_request(
        &self,
        config: Config,
        session_id: String,
        category: GameCategory,
        capture_backend: CaptureBackend,
    ) -> GameBuildRequest {
        GameBuildRequest {
            config,
            session_id,
            category,
            text: report_answers::composed_reason(self),
            training: self.training,
            rank_included: self.rank_included,
            capture_backend,
        }
    }

    /// A dialog about one game, opened with `category` picked or none.
    /// The top row starts with nothing picked.
    pub fn for_game(category: Option<GameCategory>, linked: bool) -> Self {
        let mut dialog = Self::new(None, linked);
        dialog.game_report = true;
        dialog.game_category = category;
        dialog
    }

    /// The report is about a game. A picked log kind always wins, so a
    /// stale game flag can never turn a log report into a game one.
    pub fn is_game(&self) -> bool {
        self.game_report && self.category.is_none()
    }

    /// Placeholder of the note box: [`LOG_NOTE_HINT`] while Crash or
    /// Performance is picked, [`NOTE_HINT`] otherwise.
    pub fn note_hint(&self) -> &'static str {
        match self.picked() {
            Some(PickedKind::Log(LogOnlyCategory::Crash | LogOnlyCategory::Performance)) => {
                LOG_NOTE_HINT
            }
            _ => NOTE_HINT,
        }
    }

    /// The one kind that would be sent, if any.
    pub fn picked(&self) -> Option<PickedKind> {
        if let Some(category) = self.category {
            return Some(PickedKind::Log(category));
        }
        if self.game_report {
            return self.game_category.map(PickedKind::Game);
        }
        None
    }

    /// Whether `kind`'s chip is drawn selected. At most one chip is.
    pub fn is_picked(&self, kind: PickedKind) -> bool {
        self.picked() == Some(kind)
    }

    /// Edits are off while sending or saving and after a send.
    fn locked(&self) -> bool {
        self.busy() || self.sent()
    }

    /// Pick a top-row kind. Clears the game row, the game, and its
    /// pictures: a log report never carries them. Returns true when the
    /// inputs changed and the preview must be rebuilt.
    pub fn pick_log(&mut self, category: LogOnlyCategory) -> bool {
        if self.locked() || self.picked() == Some(PickedKind::Log(category)) {
            return false;
        }
        self.category = Some(category);
        self.game_report = false;
        self.game_category = None;
        self.game_session = None;
        self.kit_images.clear();
        self.kit_loading = None;
        self.built = None;
        true
    }

    /// Pick a kind under About a game. Clears the top row. `choices` fills
    /// the game list when the dialog has none yet. Returns true when the
    /// inputs changed.
    pub fn pick_game(&mut self, category: GameCategory, choices: Vec<GameChoice>) -> bool {
        if self.locked() || self.picked() == Some(PickedKind::Game(category)) {
            return false;
        }
        self.category = None;
        self.game_report = true;
        self.game_category = Some(category);
        if self.game_choices.is_empty() {
            self.game_choices = choices;
        }
        if category.allows_missing_kit() {
            self.game_session = None;
        } else if self.game_session.is_none()
            && !self.list_unreadable
            && let Some(first) = self.game_choices.first()
        {
            // The approved mockup preselects the newest game.
            self.game_session = Some(first.session_id.clone());
        }
        self.kit_images.clear();
        self.built = None;
        true
    }

    /// Pick the game a game report is about. Ignored on a log report, so a
    /// game can never ride along with Crash or Performance.
    pub fn pick_session(&mut self, session_id: String) -> bool {
        if self.locked() || !self.is_game() {
            return false;
        }
        if self.game_session.as_deref() == Some(session_id.as_str()) {
            return false;
        }
        self.game_session = Some(session_id);
        self.kit_images.clear();
        self.built = None;
        true
    }

    /// What to build for the current inputs. The zip kind always follows
    /// [`Self::picked`].
    pub fn build_plan(&self) -> BuildPlan {
        match self.picked() {
            Some(PickedKind::Log(category)) => BuildPlan::Log(category),
            Some(PickedKind::Game(category))
                if !category.allows_missing_kit() && self.game_session.is_none() =>
            {
                BuildPlan::Nothing
            }
            Some(PickedKind::Game(category)) => BuildPlan::Game {
                session_id: self.game_session.clone().unwrap_or_default(),
                category,
            },
            None => match (&self.game_session, self.is_game()) {
                (Some(session_id), true) => BuildPlan::LoadKit(session_id.clone()),
                _ => BuildPlan::Nothing,
            },
        }
    }

    /// Pictures go with the report. From the built zip when there is a
    /// current one, else what the picked kind would carry.
    pub fn sends_pictures(&self) -> bool {
        match self.picked() {
            None | Some(PickedKind::Log(_)) => false,
            Some(PickedKind::Game(category)) => match &self.built {
                Some(Ok(zip)) if self.preview_current() => !zip.images.is_empty(),
                _ => !category.allows_missing_kit(),
            },
        }
    }

    /// The Send button's text: the picked kind and whether pictures go.
    pub fn send_label(&self) -> String {
        if matches!(self.send, SendState::Sending) {
            return "Sending...".into();
        }
        let again = matches!(self.send, SendState::Done(SendOutcome::Failed(_)));
        let Some(kind) = self.picked() else {
            return if again { "Send again" } else { "Send" }.into();
        };
        let what = match kind {
            PickedKind::Log(category) => format!("{} report", category_label(category)),
            PickedKind::Game(category) => format!("game report: {}", category.label()),
        };
        let pictures = if self.sends_pictures() {
            "with pictures"
        } else {
            "no pictures"
        };
        if again {
            format!("Send again: {what} ({pictures})")
        } else {
            format!("Send {what} ({pictures})")
        }
    }

    /// A game report needs a picked category before it is built or sent.
    pub fn needs_game_category(&self) -> bool {
        self.game_report && self.game_category.is_none()
    }

    /// The line shown where the pictures go when none are loaded. Only once
    /// the game's pictures were looked for (by a build, or by the picture
    /// load for a game opened from its card) and none came back.
    pub fn pictures_note(&self) -> Option<&'static str> {
        if !self.kit_images.is_empty()
            || !self.is_game()
            || self.building.is_some()
            || self.kit_loading.is_some()
            || self.text_edited_at.is_some()
            || self.game_category.is_some_and(|c| c.allows_missing_kit())
        {
            return None;
        }
        if self.needs_game_category() && self.game_session.is_none() {
            // Nothing picked and no game: there is nothing to look for yet.
            return None;
        }
        Some("No pictures for this game yet.")
    }

    /// Send posts the preview zip. A log zip is never sent from a game
    /// dialog, and a game zip is never sent from a log dialog.
    pub fn can_send(&self) -> bool {
        self.linked
            && self.picked().is_some()
            && self.preview_current()
            && self.preview_matches_kind()
            && !matches!(self.send, SendState::Sending)
            && !self.sent()
    }

    pub fn sent(&self) -> bool {
        matches!(self.send, SendState::Done(SendOutcome::Sent { .. }))
    }

    pub fn can_save(&self) -> bool {
        self.picked().is_some()
            && self.preview_current()
            && self.preview_matches_kind()
            && !self.saving
            && !self.sent()
    }

    /// The preview zip is the picked kind: its `reason.category` is the
    /// picked one, it has a game exactly when a game kind is picked, and a
    /// log kind carries no pictures. A zip left from an earlier pick is
    /// never sent.
    fn preview_matches_kind(&self) -> bool {
        let (Some(Ok(zip)), Some(kind)) = (&self.built, self.picked()) else {
            return false;
        };
        zip_matches_kind(zip, kind)
    }

    pub fn busy(&self) -> bool {
        matches!(self.send, SendState::Sending) || self.saving
    }

    /// Inputs changed: start a new generation and forget the old outcome,
    /// which described a different zip.
    pub fn bump(&mut self) -> u64 {
        self.generation = next_generation();
        self.confirm_save = false;
        self.saved = None;
        if !matches!(self.send, SendState::Sending) && !self.sent() {
            self.send = SendState::Idle;
        }
        self.generation
    }
}

/// `zip` is a report of `kind`: same `reason.category`, a game exactly
/// for a game kind, and no pictures for a log kind.
pub fn zip_matches_kind(zip: &ReportZip, kind: PickedKind) -> bool {
    if manifest_has_game(&zip.manifest_json) != kind.is_game() {
        return false;
    }
    if manifest_reason_category(&zip.manifest_json).as_deref() != Some(kind.as_str()) {
        return false;
    }
    kind.is_game()
        || (zip.images.is_empty() && !zip.files.iter().any(|f| f.path.starts_with("crops/")))
}

/// `manifest.reason.category`, if the manifest has one.
fn manifest_reason_category(manifest_json: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(manifest_json)
        .ok()?
        .get("reason")?
        .get("category")?
        .as_str()
        .map(str::to_string)
}

/// `manifest.game` is an object on a game report and null on a log report.
fn manifest_has_game(manifest_json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(manifest_json)
        .ok()
        .and_then(|value| value.get("game").cloned())
        .is_some_and(|game| !game.is_null())
}

/// Process-wide build counter. Starts at 1; 0 means no build yet.
pub fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Open-dialog state: the crash prompt, or the dialog itself.
#[derive(Debug, Clone)]
pub enum ReportUi {
    CrashPrompt { last_seen: Option<DateTime<Utc>> },
    Dialog(Box<ReportDialog>),
}

/// Crash prompt for app start: `Some` when `last_crash.marker` exists.
/// Sending or answering No removes the marker, so its existence means
/// the member has not answered for this crash yet.
pub fn crash_prompt(data_dir: &Path) -> Option<ReportUi> {
    let marker = stat_tracker::report::marker::read_last_crash(data_dir)?;
    Some(ReportUi::CrashPrompt {
        last_seen: marker.map(|m| m.last_seen),
    })
}

/// Everything the build needs, copied out of the app.
pub struct BuildRequest {
    pub config: Config,
    pub category: LogOnlyCategory,
    pub text: String,
    pub training: bool,
    pub resolution: Resolution,
    pub capture_backend: CaptureBackend,
}

/// Build the zip off the UI thread. The scrub list starts from the
/// configured name and the log's name fields are dropped by the scrubber.
pub async fn build(req: BuildRequest) -> Result<Arc<ReportZip>, String> {
    tokio::task::spawn_blocking(move || {
        let daemon_running = stat_tracker::report::daemon_running(&req.config.data_dir);
        let mut input = LogReportInput::from_config(
            &req.config,
            req.category,
            req.text,
            req.resolution,
            req.capture_backend,
            daemon_running,
            log_scrub_names(&req.config.data_dir),
            Utc::now(),
        );
        input.training = req.training;
        stat_tracker::report::build_log_report(&input)
            .map(Arc::new)
            .map_err(|e| format!("Could not build the report: {e}"))
    })
    .await
    .map_err(|_| "Could not build the report.".to_string())?
}

/// Everything a game-report build needs. The kit is not here: [`build_game`]
/// loads it with `kit::load` inside [`GameReportInput::from_config`].
pub struct GameBuildRequest {
    pub config: Config,
    pub session_id: String,
    pub category: GameCategory,
    pub text: String,
    pub training: bool,
    /// The "Include rank screen" box.
    pub rank_included: bool,
    pub capture_backend: CaptureBackend,
}

/// Build a game-report zip off the UI thread. The scoreboard bytes are the
/// ones `kit::load` hash-checked, never a picture the dialog read itself.
pub async fn build_game(req: GameBuildRequest) -> Result<Arc<ReportZip>, String> {
    tokio::task::spawn_blocking(move || {
        let daemon_running = stat_tracker::report::daemon_running(&req.config.data_dir);
        let mut input = GameReportInput::from_config(
            &req.config,
            &req.session_id,
            req.category,
            req.text,
            req.capture_backend,
            daemon_running,
            game_scrub_names(&req.config.data_dir, &req.session_id),
            Utc::now(),
        )
        .map_err(|e| format!("Could not build the report: {e}"))?;
        input.training = req.training;
        input.rank_included = req.rank_included;
        stat_tracker::report::build_game_report(&input)
            .map(Arc::new)
            .map_err(|e| format!("Could not build the report: {e}"))
    })
    .await
    .map_err(|_| "Could not build the report.".to_string())?
}

/// Scrub list for a log report: the player names stored with every recent
/// game's kit, since the log window can cover any of them.
pub fn log_scrub_names(data_dir: &Path) -> Vec<String> {
    stat_tracker::report::kit::all_names(data_dir)
}

/// Scrub list for a game report: the player names read on that game's
/// stored boards.
pub fn game_scrub_names(data_dir: &Path, session_id: &str) -> Vec<String> {
    stat_tracker::report::kit::names(data_dir, session_id)
}

/// `POST {base}/api/stat-reports` with the sync token.
pub fn create_url(server_url: &str) -> Result<String, String> {
    let base = crate::setup_guide::normalize_base(server_url)?;
    Ok(format!("{base}/api/stat-reports"))
}

pub fn my_reports_url(server_url: &str) -> Option<String> {
    crate::setup_guide::normalize_base(server_url)
        .ok()
        .map(|base| format!("{base}/reports"))
}

/// Upload the preview zip. Never retries on its own.
pub async fn send(server_url: String, token: String, bytes: Arc<ReportZip>) -> SendOutcome {
    let url = match create_url(&server_url) {
        Ok(url) => url,
        Err(e) => return SendOutcome::Failed(format!("The report was not sent. {e}")),
    };
    let client = match send_client(Duration::from_secs(15)) {
        Ok(client) => client,
        Err(_) => return SendOutcome::Failed(not_sent_unreachable()),
    };
    let response = client
        .post(&url)
        .bearer_auth(&token)
        .header(reqwest::header::CONTENT_TYPE, "application/zip")
        .body(bytes.bytes.clone())
        .send()
        .await;
    let response = match response {
        Ok(response) => response,
        Err(e) => return SendOutcome::Failed(send_error(&e)),
    };
    let status = response.status().as_u16();
    let retry_after = retry_after_secs(response.headers());
    let body = stat_tracker::sync::read_text_capped(response).await;
    outcome_for(status, retry_after, &body, my_reports_url(&server_url))
}

/// The upload's client. `connect` limits the lookup, the connection and the
/// TLS handshake. It is shorter than the whole upload's limit, so a stall
/// there counts as a failed connection, which sent nothing ([`send_error`]).
fn send_client(connect: Duration) -> reqwest::Result<reqwest::Client> {
    // The upload carries the sync token and the zip: a redirect is followed
    // only on the site's own scheme, host and port.
    reqwest::Client::builder()
        .connect_timeout(connect)
        .timeout(Duration::from_secs(60))
        .redirect(stat_tracker::sync::token_safe_redirects())
        .build()
}

/// What to say when the upload got no answer. Only a failed connection is
/// sure to have sent nothing: after a timeout or a dropped connection the
/// site may hold the report.
fn send_error(e: &reqwest::Error) -> String {
    // The report uses the Website URL saved in Settings.
    let field = stat_tracker::sync::WebsiteUrlField::Settings;
    match stat_tracker::sync::off_site_redirect_message(e, field) {
        Some(advice) => format!("The report was not sent. {advice}"),
        None if e.is_connect() || e.is_builder() => not_sent_unreachable(),
        None => maybe_sent(),
    }
}

fn maybe_sent() -> String {
    "The site did not answer, so the report may have been sent. Check My reports on the site \
     before sending again, or use Save report."
        .into()
}

fn not_sent_unreachable() -> String {
    "The report was not sent. Could not reach the site. Try again, or use Save report.".into()
}

fn retry_after_secs(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|raw| raw.trim().parse().ok())
}

#[derive(serde::Deserialize)]
struct Created {
    id: String,
    expires_at: Option<DateTime<Utc>>,
}

/// Map a create response to what the dialog says (section 7).
pub fn outcome_for(
    status: u16,
    retry_after: Option<u64>,
    body: &str,
    reports_url: Option<String>,
) -> SendOutcome {
    match status {
        201 | 200 => match serde_json::from_str::<Created>(body) {
            Ok(created) => SendOutcome::Sent {
                id: created.id,
                expires_at: created.expires_at,
                reports_url: reports_url.unwrap_or_default(),
            },
            Err(_) => SendOutcome::Failed(
                "The site answered, but the reply could not be read. Check My reports on the \
                 site before sending again."
                    .into(),
            ),
        },
        401 => SendOutcome::Failed(
            "The tracker link is no longer valid. Link the tracker again in Settings, or use \
             Save report."
                .into(),
        ),
        403 => SendOutcome::Failed(
            "Your account cannot send reports right now. Ask an officer, or use Save report."
                .into(),
        ),
        // The site refused the report's contents. Sending it again gives
        // the same answer. It happens when the site is older than the
        // tracker and does not know a field the report carries, and also
        // when the report itself is not valid: the text is true for both.
        400 => SendOutcome::Failed("The site did not accept this report. Use Save report.".into()),
        413 => SendOutcome::Failed("The report is too large to send. Use Save report.".into()),
        429 => {
            let wait = retry_after
                .filter(|secs| *secs > 0)
                .map(|secs| format!(" Try again in {}.", wait_text(secs)))
                .unwrap_or_default();
            // The site's own words, e.g. "Daily report limit reached".
            // Saved pictures stay; only a sent report removes them.
            let said = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .map(|e| e.trim().chars().take(120).collect::<String>())
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| "You have reached the daily report limit".into());
            let said = said.trim_end_matches('.');
            SendOutcome::Failed(format!(
                "{said}.{wait} This game stays saved, so you can send it tomorrow. Save report still works."
            ))
        }
        503 if body.contains("reports_disabled") => SendOutcome::Failed(
            "Reports are off right now. Try Send again later, or use Save report.".into(),
        ),
        // A proxy in front of the site gave up waiting for it.
        504 => SendOutcome::Failed(maybe_sent()),
        _ => SendOutcome::Failed(format!(
            "The report was not sent (HTTP {status}). Try again, or use Save report."
        )),
    }
}

fn wait_text(secs: u64) -> String {
    if secs < 90 {
        format!("{secs} seconds")
    } else if secs < 90 * 60 {
        format!("{} minutes", secs.div_ceil(60))
    } else {
        format!("{} hours", secs.div_ceil(3600))
    }
}

/// `XDG_DOWNLOAD_DIR` from `user-dirs.dirs`, else `$HOME/Downloads`.
pub fn download_dir(home: &Path, xdg_config_home: Option<&Path>) -> PathBuf {
    let config_home = xdg_config_home
        .filter(|p| p.is_absolute())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".config"));
    fs::read_to_string(config_home.join("user-dirs.dirs"))
        .ok()
        .and_then(|text| parse_download_dir(&text, home))
        .unwrap_or_else(|| home.join("Downloads"))
}

/// The `XDG_DOWNLOAD_DIR="..."` line, with `$HOME` expanded. Only an
/// absolute path or one under `$HOME` is accepted, as xdg-user-dirs writes.
pub fn parse_download_dir(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text.lines().rev().find_map(|line| {
        line.trim()
            .strip_prefix("XDG_DOWNLOAD_DIR=")
            .map(|v| v.trim().trim_matches('"').to_string())
    })?;
    let path = if let Some(rest) = value.strip_prefix("$HOME") {
        let rest = rest.trim_start_matches('/');
        if rest.is_empty() {
            return None;
        }
        home.join(rest)
    } else if value.starts_with('/') {
        PathBuf::from(value)
    } else {
        return None;
    };
    (path != home).then_some(path)
}

/// `scuffed-report-YYYYMMDDTHHMMSSZ.zip`.
pub fn report_file_name(now: DateTime<Utc>) -> String {
    format!("scuffed-report-{}.zip", now.format("%Y%m%dT%H%M%SZ"))
}

/// Write `bytes` into `dir` under `name`, or `name-2`, `name-3`, ... when
/// taken. Never overwrites. The file is private to this account.
pub fn save_zip(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let stem = name.strip_suffix(".zip").unwrap_or(name);
    for n in 1..1000u32 {
        let file = if n == 1 {
            format!("{stem}.zip")
        } else {
            format!("{stem}-{n}.zip")
        };
        let path = dir.join(file);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(mut out) => {
                return out
                    .write_all(bytes)
                    .and_then(|()| out.sync_all())
                    .map(|()| path.clone())
                    .map_err(|e| {
                        let _ = fs::remove_file(&path);
                        format!("Could not write {}: {e}", path.display())
                    });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Could not write {}: {e}", path.display())),
        }
    }
    Err(format!("Too many saved reports in {}.", dir.display()))
}

/// Save into the Downloads folder, falling back to `$HOME/Downloads` when
/// the XDG folder cannot be created.
pub async fn save(bytes: Arc<ReportZip>) -> Result<PathBuf, String> {
    tokio::task::spawn_blocking(move || {
        let home = dirs::home_dir().ok_or("Could not find your home folder.")?;
        let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
        let name = report_file_name(Utc::now());
        let dir = download_dir(&home, xdg.as_deref());
        match save_zip(&dir, &name, &bytes.bytes) {
            Ok(path) => Ok(path),
            Err(first) => {
                let fallback = home.join("Downloads");
                if fallback == dir {
                    return Err(first);
                }
                save_zip(&fallback, &name, &bytes.bytes)
            }
        }
    })
    .await
    .map_err(|_| "Could not save the report.".to_string())?
}

/// Physical size of the primary display, in pixels.
pub fn display_resolution() -> Resolution {
    use gtk::prelude::MonitorExt as _;
    // Without GTK (no display), `Display::default` panics.
    if !gtk::is_initialized() {
        return FALLBACK_RESOLUTION;
    }
    let Some(display) = gtk::gdk::Display::default() else {
        return FALLBACK_RESOLUTION;
    };
    let Some(monitor) = display.primary_monitor().or_else(|| display.monitor(0)) else {
        return FALLBACK_RESOLUTION;
    };
    let rect = monitor.geometry();
    let scale = monitor.scale_factor().max(1);
    let (Ok(width), Ok(height)) = (
        u32::try_from(rect.width() * scale),
        u32::try_from(rect.height() * scale),
    ) else {
        return FALLBACK_RESOLUTION;
    };
    if width == 0 || height == 0 {
        return FALLBACK_RESOLUTION;
    }
    // A rotated or portrait monitor reports its edges the other way round.
    // Overwatch runs landscape, so the long edge is the width.
    Resolution {
        width: width.max(height),
        height: width.min(height),
    }
}

pub fn category_label(category: LogOnlyCategory) -> &'static str {
    match category {
        LogOnlyCategory::Crash => "Crash",
        LogOnlyCategory::Performance => "Performance",
        LogOnlyCategory::Other => "Other",
    }
}

pub(crate) fn msg(m: ReportMessage) -> Message {
    Message::Report(m)
}

#[cfg(test)]
#[path = "report_send_tests.rs"]
mod send_tests;

#[cfg(test)]
#[path = "report_dialog_tests.rs"]
mod dialog_tests;
