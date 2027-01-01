//! Log-only report bundles (report-bundle spec sections 2 and 7).
//!
//! A `crash`, `performance`, or `other` report from "Report a problem" holds
//! `manifest.json` and a scrubbed `log.txt`, and nothing else. There is no
//! game, no crops, and both name consents are false.
//!
//! [`build_log_report`] builds the zip in memory. The app shows the preview
//! from [`ReportZip`] (or by reading `bytes` back), and Send and Save report
//! use those same bytes.

use std::io::{self, Write};
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::fit::{CountKind, LeftOut, LeftOutReason, count_drops};
use super::marker::LastExit;
use super::scrub::{self, LogWindow, ScrubContext};
use crate::capture::CaptureBackend;
use crate::config::{OcrSetting, ReaderSetting};

pub use super::hash::sha256_hex;
pub use super::input::session_corrections;
pub use crate::capture::capture_backend_label;
pub use crate::host_probe::SessionType;
pub use crate::version::APP_VERSION;

/// `bundle_version` this build writes.
pub const BUNDLE_VERSION: u64 = 2;
/// `recognizers.ocr`.
pub const OCR_ID: &str = "ocr-v1";
/// `session_id` of a report that is not about one game.
pub const NO_SESSION: &str = "none";
/// Longest `reason.text`, in characters.
pub const REASON_TEXT_MAX_CHARS: usize = 500;

pub const MANIFEST_PATH: &str = "manifest.json";
pub const LOG_PATH: &str = "log.txt";

/// Report a problem categories. Game categories need a game report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogOnlyCategory {
    Crash,
    Performance,
    Other,
}

impl LogOnlyCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crash => "crash",
            Self::Performance => "performance",
            Self::Other => "other",
        }
    }
}

/// The manifest `system` object. Describes the setup, not the person.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemInfo {
    pub session_type: SessionType,
    pub capture_backend: CaptureBackend,
    /// Machine's available parallelism, at least 1.
    pub cpu_threads: u32,
    /// OCR worker count in use, at least 1.
    pub ocr_threads: u32,
    /// The reader that supplied saved stats: `new` when the daemon ran
    /// with OCR off, whatever the `reader` key says
    /// ([`crate::ocr_switch::effective_reader`]).
    pub reader: ReaderSetting,
    /// What the daemon ran with, from the status file it wrote
    /// ([`crate::ocr_switch::Status`]). On when no daemon wrote one: the
    /// config value alone never says off.
    pub ocr: OcrSetting,
    /// OCR calls the daemon's gate blocked, per call site
    /// ([`crate::ocr::gate::Site::key`]): at most
    /// [`OCR_BLOCKED_SITES_MAX`], the busiest first. Empty with OCR on.
    pub ocr_blocked_calls: Vec<(String, u32)>,
    pub shadow_recognizer: bool,
    /// True for the prerelease channel.
    pub prerelease: bool,
    pub daemon_running: bool,
    pub last_exit: LastExit,
    /// The `host` line ([`crate::host_probe::host_line`]): desktop,
    /// session type and GPU topology. It goes first in `log.txt`, not in
    /// the manifest, because the site rejects unknown `system` keys.
    /// `None` writes no line.
    pub host: Option<String>,
}

/// A damaged game list is not in `daemon.log`. The report says so in
/// `log.txt` so "Report a problem" carries the parse error. The note is
/// scrubbed, and it follows the host line when that line is already first
/// (`SystemInfo.host` stays line 1). `log_dir` finds `live_snapshot.json`
/// because both `from_config` inputs set it to `config.data_dir`.
fn with_snapshot_note(ctx: &ScrubContext, log_dir: &std::path::Path, log_text: String) -> String {
    let Err(crate::storage::SnapshotReadError::Unreadable(message)) =
        crate::storage::read_snapshot(log_dir)
    else {
        return log_text;
    };
    let note = scrub::scrub_text(ctx, &message.replace(['\n', '\r', '\0'], " "));
    if let Some((first, tail)) = log_text.split_once('\n')
        && first.starts_with("host ")
    {
        format!("{first}\n{note}\n{tail}")
    } else {
        format!("{note}\n{log_text}")
    }
}

/// `log.txt` with the scrubbed `host` line first, when there is one.
fn with_host_line(ctx: &ScrubContext, host: Option<&str>, log_text: String) -> String {
    match host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(host) => {
            let host = scrub::scrub_text(ctx, &host.replace(['\n', '\r', '\0'], " "));
            format!("{host}\n{log_text}")
        }
        None => log_text,
    }
}

/// Most call sites `system.ocr_blocked_calls` carries: the validator's cap.
pub const OCR_BLOCKED_SITES_MAX: usize = scuffed_types::stat_report::OCR_BLOCKED_SITES_MAX;

/// Capture size in pixels. Both edges must be positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

/// Everything [`build_log_report`] needs. Build it with
/// [`LogReportInput::from_config`] in the app; tests fill it by hand.
#[derive(Debug, Clone)]
pub struct LogReportInput {
    pub category: LogOnlyCategory,
    /// Member's free text. Scrubbed, then cut to 500 characters.
    pub text: String,
    /// Capture size of the selected output. The manifest field is required
    /// and positive even when the report has no frame.
    pub resolution: Resolution,
    /// What the member typed, or `None`.
    pub ui_scale: Option<f64>,
    pub system: SystemInfo,
    /// Training box. Off unless the member ticked it.
    pub training: bool,
    pub scrub: ScrubContext,
    pub window: LogWindow,
    /// Directory holding `daemon.log` and `daemon.log.1`.
    pub log_dir: PathBuf,
}

/// One `files` entry, as written into the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReportFile {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub role: &'static str,
    pub screen_class: Option<&'static str>,
}

/// A sealed report zip and what the preview lists.
#[derive(Debug, Clone)]
pub struct ReportZip {
    /// The zip that Send uploads and Save report writes.
    pub bytes: Vec<u8>,
    /// `manifest.json` exactly as stored in the zip.
    pub manifest_json: String,
    /// The manifest `files` list (every file except `manifest.json`).
    pub files: Vec<ReportFile>,
    /// `log.txt` exactly as stored in the zip, for the preview.
    pub log_text: String,
    /// Every image in the zip, the same bytes, for the preview.
    pub images: Vec<ReportImage>,
    /// Files left out to keep within the site's limits (sections 3 and 8),
    /// for the preview to say so. Empty on a log-only report.
    pub left_out: Vec<LeftOut>,
}

/// One image of a [`ReportZip`], as stored in the zip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportImage {
    pub path: String,
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub enum ReportError {
    InvalidInput(&'static str),
    Zip(String),
    Io(io::Error),
}

impl std::fmt::Display for ReportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(m) => write!(f, "invalid report input: {m}"),
            Self::Zip(m) => write!(f, "could not write the report zip: {m}"),
            Self::Io(e) => write!(f, "report i/o error: {e}"),
        }
    }
}

impl std::error::Error for ReportError {}

impl From<io::Error> for ReportError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<zip::result::ZipError> for ReportError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Zip(e.to_string())
    }
}

#[derive(Serialize)]
struct Manifest<'a> {
    bundle_version: u64,
    app_version: &'a str,
    recognizers: Recognizers,
    resolution: Resolution,
    ui_scale: Option<f64>,
    reason: Reason<'a>,
    system: SystemJson,
    session_id: &'a str,
    game: Option<GameJson<'a>>,
    reads: serde_json::Value,
    corrections: std::collections::BTreeMap<String, String>,
    consent: Consent,
    files: &'a [ReportFile],
}

#[derive(Serialize)]
struct GameJson<'a> {
    map: Option<&'a str>,
    mode: Option<&'a str>,
    result: Option<&'a str>,
    team_size: Option<u32>,
    captured_at: String,
}

#[derive(Serialize)]
struct Recognizers {
    matcher: &'static str,
    ocr: &'static str,
}

#[derive(Serialize)]
struct Reason<'a> {
    category: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
struct SystemJson {
    session_type: &'static str,
    capture_backend: &'static str,
    cpu_threads: u32,
    ocr_threads: u32,
    reader: &'static str,
    /// `off`, and only then. A tracker with classic OCR on writes the
    /// `system` object it always wrote, so a site from before the switch
    /// still takes its reports; the site reads a missing key as `on`.
    #[serde(skip_serializing_if = "Option::is_none")]
    ocr: Option<&'static str>,
    /// Written with `ocr`: call site to blocked calls.
    #[serde(skip_serializing_if = "Option::is_none")]
    ocr_blocked_calls: Option<std::collections::BTreeMap<String, u32>>,
    shadow_recognizer: bool,
    update_channel: &'static str,
    daemon_running: bool,
    last_exit: &'static str,
}

/// A read with no value: `value`, `confidence`, and `ocr_v1` null, and
/// `suspect` true (a null value is always suspect).
#[derive(Serialize)]
struct EmptyRead {
    value: Option<()>,
    confidence: Option<()>,
    suspect: bool,
    ocr_v1: Option<()>,
}

impl Default for EmptyRead {
    fn default() -> Self {
        Self {
            value: None,
            confidence: None,
            suspect: true,
            ocr_v1: None,
        }
    }
}

/// The nine `reads` keys of a log-only report, each an [`EmptyRead`].
#[derive(Serialize, Default)]
struct NullReads {
    mode: EmptyRead,
    result: EmptyRead,
    hero: EmptyRead,
    e: EmptyRead,
    a: EmptyRead,
    d: EmptyRead,
    dmg: EmptyRead,
    h: EmptyRead,
    mit: EmptyRead,
}

#[derive(Serialize)]
struct Consent {
    training: bool,
    own_name_included: bool,
    glyphs_included: bool,
}

impl From<&SystemInfo> for SystemJson {
    fn from(s: &SystemInfo) -> Self {
        Self {
            session_type: s.session_type.as_str(),
            capture_backend: capture_backend_label(s.capture_backend),
            cpu_threads: s.cpu_threads.max(1),
            ocr_threads: s.ocr_threads.max(1),
            reader: s.reader.as_str(),
            ocr: s.ocr.is_off().then_some(OcrSetting::OFF),
            ocr_blocked_calls: s
                .ocr
                .is_off()
                .then(|| s.ocr_blocked_calls.iter().cloned().collect()),
            shadow_recognizer: s.shadow_recognizer,
            update_channel: if s.prerelease { "prerelease" } else { "stable" },
            daemon_running: s.daemon_running,
            last_exit: s.last_exit.as_str(),
        }
    }
}

/// Scrubbed `reason.text`: section 6 rules, no NUL, at most 500 characters.
/// The cut comes after the scrub, so it never hides half a token from it.
pub fn scrub_reason_text(ctx: &ScrubContext, text: &str) -> String {
    scrub_and_cut_reason(ctx, text).0
}

/// [`scrub_reason_text`], and the preview note when the cut took something.
fn scrub_and_cut_reason(ctx: &ScrubContext, text: &str) -> (String, Option<LeftOut>) {
    let cleaned: String = text.chars().filter(|c| *c != '\0').collect();
    let scrubbed = scrub::scrub_text(ctx, &cleaned);
    let kept: String = scrubbed.chars().take(REASON_TEXT_MAX_CHARS).collect();
    let cut = (kept.len() < scrubbed.len()).then(LeftOut::end_of_note);
    (kept, cut)
}

/// Build a `crash`, `performance`, or `other` report zip.
pub fn build_log_report(input: &LogReportInput) -> Result<ReportZip, ReportError> {
    if input.resolution.width == 0 || input.resolution.height == 0 {
        return Err(ReportError::InvalidInput("resolution must be positive"));
    }
    if let Some(scale) = input.ui_scale
        && (!scale.is_finite() || scale <= 0.0 || scale > 200.0)
    {
        return Err(ReportError::InvalidInput("ui_scale must be in (0, 200]"));
    }

    let log_text = if input.category == LogOnlyCategory::Performance {
        // A Performance report carries the performance log and nothing else:
        // no daemon log lines, no board pictures, no crops.
        performance_log_text(&input.scrub, &crate::perf_log::read(&input.log_dir))
    } else {
        let raw_log = scrub::read_daemon_logs(&input.log_dir);
        scrub::scrub_log(&input.scrub, &input.window, &raw_log)
    };
    let log_text = with_host_line(&input.scrub, input.system.host.as_deref(), log_text);
    // A Performance report carries the performance log and nothing else.
    let log_text = if input.category == LogOnlyCategory::Performance {
        log_text
    } else {
        with_snapshot_note(&input.scrub, &input.log_dir, log_text)
    };
    let (reason_text, note_cut) = scrub_and_cut_reason(&input.scrub, &input.text);

    let files = vec![ReportFile {
        path: LOG_PATH.to_string(),
        sha256: sha256_hex(log_text.as_bytes()),
        bytes: log_text.len() as u64,
        role: "log",
        screen_class: None,
    }];
    let manifest = Manifest {
        bundle_version: BUNDLE_VERSION,
        app_version: APP_VERSION,
        recognizers: Recognizers {
            // OCR on or off is also in `system.ocr`; `ocr` stays ocr-v1.
            matcher: crate::shadow::digits::recognizer_id(input.system.ocr != OcrSetting::Off),
            ocr: OCR_ID,
        },
        resolution: input.resolution,
        ui_scale: input.ui_scale,
        reason: Reason {
            category: input.category.as_str(),
            text: &reason_text,
        },
        system: SystemJson::from(&input.system),
        session_id: NO_SESSION,
        game: None,
        reads: serde_json::to_value(NullReads::default())
            .map_err(|_| ReportError::InvalidInput("reads did not serialize"))?,
        corrections: Default::default(),
        consent: Consent {
            training: input.training,
            own_name_included: false,
            glyphs_included: false,
        },
        files: &files,
    };
    let mut manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|_| ReportError::InvalidInput("manifest did not serialize"))?;
    manifest_json.push('\n');

    let bytes = write_zip(&[
        (MANIFEST_PATH, manifest_json.as_bytes()),
        (LOG_PATH, log_text.as_bytes()),
    ])?;
    Ok(ReportZip {
        bytes,
        manifest_json,
        files,
        log_text,
        images: Vec::new(),
        left_out: note_cut.into_iter().collect(),
    })
}

/// The body of a Performance report's `log.txt`: the scrubbed `perf.log`,
/// newest lines kept within half the log size cap, the latest setup header
/// kept first. The report's `host` line goes before this body
/// ([`with_host_line`]).
pub fn performance_log_text(ctx: &ScrubContext, raw: &str) -> String {
    let raw = raw.replace('\0', "");
    if raw.trim().is_empty() {
        return "no performance log yet\n".to_string();
    }
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    let header = lines.iter().rev().find(|l| l.contains(" setup ")).copied();
    let cap = scrub::LOG_MAX_BYTES / 2;
    let mut kept: Vec<&str> = Vec::new();
    let mut total = header.map_or(0, |h| h.len() + 1);
    for l in lines.iter().rev() {
        if Some(*l) == header {
            continue;
        }
        if total + l.len() + 1 > cap {
            break;
        }
        total += l.len() + 1;
        kept.push(l);
    }
    kept.reverse();
    let mut out = String::with_capacity(total);
    for l in header.into_iter().chain(kept) {
        out.push_str(l);
        out.push('\n');
    }
    scrub::scrub_text(ctx, &out)
}

/// Deflated zip, every entry dated 1980-01-01 00:00:00, no comment, no
/// extra fields.
fn write_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, ReportError> {
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    let mut zw = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (path, data) in entries {
        zw.start_file(*path, opts)?;
        zw.write_all(data)?;
    }
    Ok(zw.finish()?.into_inner())
}

// --- Game reports (sections 2, 3, 7) ---

/// `reason.category` of a report about one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameCategory {
    WrongStats,
    WrongHero,
    WrongMap,
    WrongMode,
    WrongResult,
    MissedGame,
    Other,
}

impl GameCategory {
    pub const ALL: [Self; 7] = [
        Self::WrongStats,
        Self::WrongHero,
        Self::WrongMap,
        Self::WrongMode,
        Self::WrongResult,
        Self::MissedGame,
        Self::Other,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WrongStats => "wrong_stats",
            Self::WrongHero => "wrong_hero",
            Self::WrongMap => "wrong_map",
            Self::WrongMode => "wrong_mode",
            Self::WrongResult => "wrong_result",
            Self::MissedGame => "missed_game",
            Self::Other => "other",
        }
    }

    /// Text for the category chips.
    pub const fn label(self) -> &'static str {
        match self {
            Self::WrongStats => "Wrong stats",
            Self::WrongHero => "Wrong hero",
            Self::WrongMap => "Wrong map",
            Self::WrongMode => "Wrong mode",
            Self::WrongResult => "Wrong result",
            Self::MissedGame => "Missed game",
            Self::Other => "Other",
        }
    }
}

/// Everything [`build_game_report`] needs. Build it with
/// [`GameReportInput::from_config`] in the app; tests fill it by hand.
#[derive(Debug, Clone)]
pub struct GameReportInput {
    pub session_id: String,
    pub category: GameCategory,
    /// Member's free text. Scrubbed, then cut to 500 characters.
    pub text: String,
    pub resolution: Resolution,
    pub ui_scale: Option<f64>,
    pub system: SystemInfo,
    /// Training box. Off unless the member ticked it.
    pub training: bool,
    /// "Include rank screen" box. Off unless the member ticked it: only
    /// then does `crops/rank.png` leave the PC.
    pub rank_included: bool,
    pub scrub: ScrubContext,
    pub window: LogWindow,
    pub log_dir: PathBuf,
    /// The session's report kit (blanked crops and reads).
    pub kit: super::kit::Kit,
    /// The member's edits, by read key (`hero`, `result`, `e`, ...).
    pub corrections: std::collections::BTreeMap<String, String>,
    /// When the report was built. A missed game with no kit uses it as
    /// `game.captured_at`.
    pub built_at: DateTime<Utc>,
}

/// The zip may not be bigger than this (section 8).
pub const MAX_ZIP_BYTES: usize = 10 * 1024 * 1024;

/// Files in the zip besides `manifest.json` (the site's limit).
pub const MAX_FILES: usize = 30;

/// Widest and tallest picture the site accepts, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 7680;

/// Largest `crops/rank.png` or `crops/rank_banner.png`, in bytes. Mirrors
/// the site's per-file cap for the rank crops (2 MiB). A bigger crop is
/// left out of the report with a warning; the report is still built.
pub const RANK_CROP_MAX_BYTES: usize = 2 * 1024 * 1024;

/// The opt-in rank crop paths, `rank.png` then `rank_banner.png`. These two
/// always carry `rank_update` ([`RANK_SCREEN_CLASS`]), and no other file does.
pub const RANK_CROPS: [&str; 2] = ["crops/rank.png", "crops/rank_banner.png"];

/// `screen_class` of [`RANK_CROPS`].
pub const RANK_SCREEN_CLASS: &str = "rank_update";

/// Room kept in the zip for `manifest.json`, the zip headers and directory,
/// when [`build_game_report`] checks whether the rank crops still fit.
const ZIP_SLACK_BYTES: usize = 256 * 1024;

/// The pictures a game report for `kit` would carry, for a preview before
/// a report is built. Same rule as the report: only a trusted kit with
/// reads gives pictures, and an unreadable or oversized one is left out.
pub fn kit_preview_images(kit: &super::kit::Kit) -> Vec<ReportImage> {
    if kit.reads.is_none() || !super::kit::is_trusted(kit) {
        return Vec::new();
    }
    [
        ("crops/scoreboard.png", kit.scoreboard_png.as_ref()),
        ("crops/outcome.png", kit.outcome_png.as_ref()),
    ]
    .into_iter()
    .filter_map(|(path, png)| {
        let png = png?;
        let (width, height) = png_size(png).ok()?;
        (width <= MAX_IMAGE_SIDE && height <= MAX_IMAGE_SIDE).then(|| ReportImage {
            path: path.to_string(),
            png: png.clone(),
            width,
            height,
        })
    })
    .collect()
}

fn png_size(png: &[u8]) -> Result<(u32, u32), ReportError> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|_| ReportError::InvalidInput("a saved crop is not a PNG"))?;
    Ok((img.width(), img.height()))
}

/// Build a report about one game: the blanked scoreboard, the rank screen
/// result word when the tracker saw it, the scrubbed session log, the reads,
/// and the member's edits.
pub fn build_game_report(input: &GameReportInput) -> Result<ReportZip, ReportError> {
    if input.resolution.width == 0 || input.resolution.height == 0 {
        return Err(ReportError::InvalidInput("resolution must be positive"));
    }
    if let Some(scale) = input.ui_scale
        && (!scale.is_finite() || scale <= 0.0 || scale > 200.0)
    {
        return Err(ReportError::InvalidInput("ui_scale must be in (0, 200]"));
    }
    // R2-4 on #236: the same checks as `kit::load`, again at the sink. A kit
    // from another blank table, or a scoreboard that is not the one its
    // reads were written with, counts as no kit: none of its images or
    // reads go into the zip.
    let trusted = super::kit::is_trusted(&input.kit);
    if input.kit.reads.is_some() && !trusted && input.category != GameCategory::MissedGame {
        return Err(ReportError::InvalidInput(
            "the saved scoreboard does not match its reads or this blanker",
        ));
    }
    let reads = input.kit.reads.as_ref().filter(|_| trusted);
    if reads.is_none() && input.category != GameCategory::MissedGame {
        return Err(ReportError::InvalidInput("this game has no saved reads"));
    }

    // The journal is read from the game's own window start (section 6).
    let raw_log =
        scrub::read_daemon_logs_since(&input.log_dir, input.window.start(), input.window.end());
    let log_text = scrub::scrub_log(&input.scrub, &input.window, &raw_log);
    let log_text = with_host_line(&input.scrub, input.system.host.as_deref(), log_text);
    let log_text = with_snapshot_note(&input.scrub, &input.log_dir, log_text);
    let (reason_text, note_cut) = scrub_and_cut_reason(&input.scrub, &input.text);

    let mut images = Vec::new();
    for (path, png) in [
        ("crops/scoreboard.png", input.kit.scoreboard_png.as_ref()),
        ("crops/outcome.png", input.kit.outcome_png.as_ref()),
    ] {
        if let (Some(png), Some(_)) = (png, reads) {
            let (width, height) = png_size(png)?;
            if width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
                return Err(ReportError::InvalidInput(
                    "a picture is larger than 7680 px on a side",
                ));
            }
            images.push(ReportImage {
                path: path.to_string(),
                png: png.clone(),
                width,
                height,
            });
        }
    }
    let mut left_out: Vec<LeftOut> = note_cut.into_iter().collect();
    if input.rank_included && reads.is_some() {
        let (rank, dropped) = rank_crop_images(&input.kit);
        left_out.extend(dropped);
        // The rank crops are extra: a report they would push over the size
        // limit goes without them. Counted uncompressed, so this errs safe.
        let total: usize = log_text.len()
            + ZIP_SLACK_BYTES
            + images
                .iter()
                .chain(&rank)
                .map(|i| i.png.len())
                .sum::<usize>();
        if total > MAX_ZIP_BYTES {
            tracing::warn!("report: rank screen crops left out, the report would be over 10 MB");
            left_out.extend(rank.iter().map(|i| LeftOut {
                path: i.path.clone(),
                reason: LeftOutReason::ReportTooBig,
            }));
        } else {
            images.extend(rank);
        }
    }

    // Section 8: the file count is checked before the zip is built. Over
    // it, files leave in the spec's order (rank crops, then glyph pairs);
    // the log, scoreboard and outcome crop always stay.
    let kinds: Vec<CountKind> = std::iter::once(CountKind::Kept)
        .chain(images.iter().map(|i| {
            if RANK_CROPS.contains(&i.path.as_str()) {
                CountKind::Rank
            } else {
                CountKind::Kept
            }
        }))
        .collect();
    let mut drops = count_drops(&kinds, MAX_FILES)?;
    // Index 0 is the log, which is never dropped; image i is index i + 1.
    for &i in &drops {
        let path = images[i - 1].path.clone();
        tracing::warn!(path, "report: left out, too many files");
        left_out.push(LeftOut {
            path,
            reason: LeftOutReason::TooManyFiles,
        });
    }
    drops.sort_unstable();
    for i in drops.into_iter().rev() {
        images.remove(i - 1);
    }

    let mut files = vec![ReportFile {
        path: LOG_PATH.to_string(),
        sha256: sha256_hex(log_text.as_bytes()),
        bytes: log_text.len() as u64,
        role: "log",
        screen_class: None,
    }];
    for img in &images {
        files.push(ReportFile {
            path: img.path.clone(),
            sha256: sha256_hex(&img.png),
            bytes: img.png.len() as u64,
            role: "crop",
            screen_class: Some(if RANK_CROPS.contains(&img.path.as_str()) {
                RANK_SCREEN_CLASS
            } else if img.path == "crops/outcome.png" {
                "outcome"
            } else {
                "scoreboard"
            }),
        });
    }

    if files.len() > MAX_FILES {
        // Fail-safe: count_drops above already made the count fit.
        return Err(ReportError::InvalidInput("a report holds at most 30 files"));
    }

    // Every game category carries a game object. A missed game with no kit
    // has nothing read: empty fields, the build time, and empty reads.
    let secs = |t: DateTime<Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let game = Some(match reads {
        Some(r) => GameJson {
            map: r.map.as_deref(),
            mode: r.mode.as_deref(),
            result: r.result.as_deref(),
            team_size: r.team_size,
            captured_at: secs(r.captured_at),
        },
        None => GameJson {
            map: None,
            mode: None,
            result: None,
            team_size: None,
            captured_at: secs(input.built_at),
        },
    });
    let reads_json = match reads {
        Some(r) => {
            let mut map = serde_json::Map::new();
            for key in ["mode", "result", "hero", "e", "a", "d", "dmg", "h", "mit"] {
                let read = r.reads.get(key).cloned().unwrap_or(super::kit::KitRead {
                    value: None,
                    confidence: None,
                    ocr_v1: None,
                    suspect: true,
                });
                map.insert(
                    key.to_string(),
                    serde_json::to_value(read)
                        .map_err(|_| ReportError::InvalidInput("reads did not serialize"))?,
                );
            }
            serde_json::Value::Object(map)
        }
        None => serde_json::to_value(NullReads::default())
            .map_err(|_| ReportError::InvalidInput("reads did not serialize"))?,
    };
    let session_id = if reads.is_some() {
        input.session_id.as_str()
    } else {
        NO_SESSION
    };
    let corrections = if reads.is_some() {
        input.corrections.clone()
    } else {
        Default::default()
    };
    let manifest = Manifest {
        bundle_version: BUNDLE_VERSION,
        app_version: APP_VERSION,
        recognizers: Recognizers {
            // OCR on or off is also in `system.ocr`; `ocr` stays ocr-v1.
            matcher: crate::shadow::digits::recognizer_id(input.system.ocr != OcrSetting::Off),
            ocr: OCR_ID,
        },
        resolution: input.resolution,
        ui_scale: input.ui_scale,
        reason: Reason {
            category: input.category.as_str(),
            text: &reason_text,
        },
        system: SystemJson::from(&input.system),
        session_id,
        game,
        reads: reads_json,
        corrections,
        consent: Consent {
            training: input.training,
            own_name_included: false,
            glyphs_included: false,
        },
        files: &files,
    };
    let mut manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|_| ReportError::InvalidInput("manifest did not serialize"))?;
    manifest_json.push('\n');

    let mut entries: Vec<(&str, &[u8])> = vec![
        (MANIFEST_PATH, manifest_json.as_bytes()),
        (LOG_PATH, log_text.as_bytes()),
    ];
    for img in &images {
        entries.push((img.path.as_str(), img.png.as_slice()));
    }
    let bytes = write_zip(&entries)?;
    if bytes.len() > MAX_ZIP_BYTES {
        return Err(ReportError::InvalidInput("the report is bigger than 10 MB"));
    }
    Ok(ReportZip {
        bytes,
        manifest_json,
        files,
        log_text,
        images,
        left_out,
    })
}

/// The kit's rank panel for a report with "Include rank screen" ticked,
/// and the crop left out. `crops/rank_banner.png` never leaves: voice
/// overlays on that banner can show other people's names (#954). The
/// panel shows only the parts [`super::rank_privacy`] allows. A crop the
/// kit does not have is not listed (debug log only); one that is not a
/// readable PNG, is over [`MAX_IMAGE_SIDE`] or over [`RANK_CROP_MAX_BYTES`]
/// is left out with a warning and listed for the preview. Never an error.
pub fn rank_crop_images(kit: &super::kit::Kit) -> (Vec<ReportImage>, Vec<LeftOut>) {
    let mut out = Vec::new();
    let mut left_out = Vec::new();
    let path = super::rank_privacy::REPORT_RANK_CROPS[0];
    let Some(png) = kit.rank_png.as_ref() else {
        tracing::debug!(path, "report: no rank screen crop for this game");
        return (out, left_out);
    };
    if png.len() > RANK_CROP_MAX_BYTES {
        tracing::warn!(
            path,
            bytes = png.len(),
            "report: rank screen crop left out, over the size cap"
        );
        left_out.push(LeftOut {
            path: path.to_string(),
            reason: LeftOutReason::OverSizeLimit,
        });
        return (out, left_out);
    }
    let Some(blanked) = super::rank_privacy::blank_stored_rank_panel(png) else {
        tracing::warn!(
            path,
            "report: rank screen crop left out, not a readable picture"
        );
        left_out.push(LeftOut {
            path: path.to_string(),
            reason: LeftOutReason::NotReadable,
        });
        return (out, left_out);
    };
    if blanked.len() > RANK_CROP_MAX_BYTES {
        tracing::warn!(
            path,
            bytes = blanked.len(),
            "report: rank screen crop left out, over the size cap"
        );
        left_out.push(LeftOut {
            path: path.to_string(),
            reason: LeftOutReason::OverSizeLimit,
        });
        return (out, left_out);
    }
    match png_size(&blanked) {
        Ok((width, height)) if width <= MAX_IMAGE_SIDE && height <= MAX_IMAGE_SIDE => {
            out.push(ReportImage {
                path: path.to_string(),
                png: blanked,
                width,
                height,
            });
        }
        _ => {
            tracing::warn!(
                path,
                "report: rank screen crop left out, not a readable picture"
            );
            left_out.push(LeftOut {
                path: path.to_string(),
                reason: LeftOutReason::NotReadable,
            });
        }
    }
    (out, left_out)
}

#[cfg(test)]
mod snapshot_note_tests {
    use super::{
        LogOnlyCategory, LogReportInput, Resolution, SessionType, SystemInfo, build_log_report,
        with_snapshot_note,
    };
    use crate::report::scrub::ScrubContext;

    fn scrub() -> ScrubContext {
        ScrubContext {
            sync_token: None,
            server_url: None,
            home_dir: None,
            account_name: None,
            hostname: None,
            player_name: None,
            names: Vec::new(),
        }
    }

    #[test]
    fn an_unreadable_game_list_is_named_in_the_report_log() {
        let broken = tempfile::tempdir().unwrap();
        std::fs::write(broken.path().join("live_snapshot.json"), br#"{"matches":["#).unwrap();
        let text = with_snapshot_note(&scrub(), broken.path(), "log\n".into());
        assert!(
            text.starts_with("could not parse live_snapshot.json"),
            "{text}"
        );
        assert!(text.ends_with("log\n"), "{text}");

        let named = tempfile::tempdir().unwrap();
        std::fs::write(
            named.path().join("live_snapshot.json"),
            br#"{"matches":"Player#1234"}"#,
        )
        .unwrap();
        let text = with_snapshot_note(&scrub(), named.path(), "host desktop=KDE\nlog\n".into());
        assert!(text.starts_with("host desktop=KDE\n"), "{text}");
        assert!(text.contains("[battletag]"), "{text}");
        assert!(!text.contains("Player#1234"), "{text}");
        assert!(text.ends_with("log\n"), "{text}");

        let missing = tempfile::tempdir().unwrap();
        assert_eq!(
            with_snapshot_note(&scrub(), missing.path(), "log\n".into()),
            "log\n"
        );
    }

    /// A Performance report carries the performance log and nothing else,
    /// so a damaged game list adds no note to its `log.txt`. A crash report
    /// from the same folder does carry it (#1080 nit 1, #1145 nit 9).
    #[test]
    fn a_performance_report_leaves_the_game_list_note_out() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("live_snapshot.json"), br#"{"matches":["#).unwrap();
        let mut input = LogReportInput {
            category: LogOnlyCategory::Crash,
            text: String::new(),
            resolution: Resolution {
                width: 2560,
                height: 1440,
            },
            ui_scale: None,
            system: SystemInfo {
                session_type: SessionType::X11,
                capture_backend: crate::capture::CaptureBackend::X11,
                cpu_threads: 16,
                ocr_threads: 4,
                reader: crate::config::ReaderSetting::New,
                ocr: crate::config::OcrSetting::On,
                ocr_blocked_calls: Vec::new(),
                shadow_recognizer: false,
                prerelease: true,
                daemon_running: true,
                last_exit: crate::report::marker::LastExit::Crashed,
                host: None,
            },
            training: false,
            scrub: scrub(),
            window: crate::report::scrub::LogWindow::log_only(chrono::Utc::now()),
            log_dir: dir.path().to_path_buf(),
        };
        let crash = build_log_report(&input).unwrap().log_text;
        assert!(crash.contains("live_snapshot.json"), "{crash}");
        input.category = LogOnlyCategory::Performance;
        let performance = build_log_report(&input).unwrap().log_text;
        assert!(!performance.contains("live_snapshot.json"), "{performance}");
    }
}
