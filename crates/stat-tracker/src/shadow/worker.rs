//! The shadow worker: one background thread that runs the digit matcher on
//! accepted scoreboards and logs how it compares with ocr-v1, then (when hero
//! templates are installed) the hero matcher, logged to `heroes.jsonl`.
//!
//! Guardrails:
//! - Fed by a bounded channel of capacity 1 through `try_send`. When the
//!   worker is busy and a job is already queued, the new job is dropped and
//!   counted. The capture path never blocks or awaits on it.
//! - A job holds an `Arc` of the scoreboard crop the capture already made, so
//!   queueing or dropping one never copies pixels.
//! - Each board gets a [`FRAME_BUDGET`] passed to `read_board`.
//! - Shutdown never joins the thread. Dropping [`ShadowWorker`] drops the
//!   sender; the thread ends after its current job, or with the process. A
//!   slow frame can not delay the final session save.
//! - Thread priority is left alone: `libc` is not a dependency of this crate.
//! - Frame-to-frame confirmation ([`super::confirm`]) needs the next frame,
//!   so a successful read is logged when the next board arrives, after
//!   [`CONFIRM_WAIT`] without one, or when the feed closes. A read still
//!   waiting when the process exits is lost; an error is logged at once.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use image::DynamicImage;

use super::confirm::{self, Frame};
use super::digits::{self, BoardRead, FIELDS, ShadowError};
use super::heroes::{
    HERO_RECOGNIZER_ID, HeroBoard, HeroError, HeroPack, HeroRecord, HeroRowLog, HeroTemplates,
    HeroVoter,
};
use super::log::{CellDiff, ShadowLog, ShadowRecord};
use crate::model::RowOcrResult;

/// Matcher time allowed per board.
pub const FRAME_BUDGET: Duration = Duration::from_millis(300);
/// How long a read waits for the next board before it is logged without
/// frame-to-frame confirmation.
pub const CONFIRM_WAIT: Duration = Duration::from_secs(30);

/// What frame analysis hands to the accept path when shadow mode is on.
#[derive(Debug, Clone)]
pub struct ShadowInput {
    /// The same crop ocr-v1 read, shared, not copied.
    pub scoreboard: Arc<DynamicImage>,
    pub team_size: usize,
    /// Full frame height (the log's `resolution`).
    pub frame_height: u32,
}

impl ShadowInput {
    /// `Some` only when shadow mode is on. Off, it costs nothing.
    pub fn when(
        enabled: bool,
        scoreboard: &Arc<DynamicImage>,
        team_size: usize,
        frame_height: u32,
    ) -> Option<Self> {
        enabled.then(|| Self {
            scoreboard: Arc::clone(scoreboard),
            team_size,
            frame_height,
        })
    }
}

/// One accepted board for the worker.
#[derive(Debug, Clone)]
pub struct ShadowJob {
    pub scoreboard: Arc<DynamicImage>,
    pub team_size: usize,
    pub frame_height: u32,
    pub owner_row: Option<usize>,
    /// ocr-v1 values per row in [`FIELDS`] order.
    pub ocr_values: Vec<[Option<u32>; 6]>,
    /// ocr-v1 Tesseract confidence per cell, `None` where no cell was read.
    pub ocr_conf: Vec<[Option<i32>; 6]>,
    pub session: String,
    pub captured_at: DateTime<Utc>,
}

impl ShadowJob {
    pub fn new(
        input: &ShadowInput,
        rows: &[RowOcrResult],
        owner_row: Option<usize>,
        session: &str,
        captured_at: DateTime<Utc>,
    ) -> Self {
        let ocr_values = rows
            .iter()
            .map(|r| std::array::from_fn(|i| r.stats.get(i).and_then(|c| cell_number(&c.value))))
            .collect();
        let ocr_conf = rows
            .iter()
            .map(|r| std::array::from_fn(|i| r.stats.get(i).map(|c| c.confidence)))
            .collect();
        Self {
            scoreboard: Arc::clone(&input.scoreboard),
            team_size: input.team_size,
            frame_height: input.frame_height,
            owner_row,
            ocr_values,
            ocr_conf,
            session: session.to_string(),
            captured_at,
        }
    }
}

/// Same rule as the tracker's stat-cell parse: keep the digits, read a u32.
fn cell_number(s: &str) -> Option<u32> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

type ReadFn = dyn Fn(&DynamicImage, usize, Duration) -> Result<BoardRead, ShadowError> + Send;
type SinkFn = dyn FnMut(ShadowRecord) + Send;
type HeroSinkFn = dyn FnMut(HeroRecord) + Send;
type LateHeroesFn = dyn Fn() -> Option<HeroStage> + Send;

/// The optional hero stage: runs after the digit matcher on the same board.
pub struct HeroStage {
    templates: HeroTemplates,
    voter: HeroVoter,
    sink: Box<HeroSinkFn>,
    budget: Duration,
}

impl std::fmt::Debug for HeroStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeroStage")
            .field("classes", &self.templates.class_count())
            .finish_non_exhaustive()
    }
}

impl HeroStage {
    pub fn new(templates: HeroTemplates, sink: Box<HeroSinkFn>) -> Self {
        Self {
            templates,
            voter: HeroVoter::default(),
            sink,
            budget: FRAME_BUDGET,
        }
    }

    /// Hero stage for the config, or `None` when the template directory is
    /// missing or empty.
    fn from_config(config: &crate::config::Config) -> Option<Self> {
        let dir = HeroTemplates::dir_in(&config.data_dir);
        let templates = HeroTemplates::load_dir(&dir)?;
        let log = ShadowLog::heroes(&config.data_dir);
        tracing::info!(
            heroes = templates.hero_count(),
            log = %log.path().display(),
            "shadow hero recognizer on (log only)"
        );
        Some(Self::new(templates, Box::new(move |r| log.append(&r))))
    }

    fn process(&mut self, job: &ShadowJob) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.templates
                .read_board(&job.scoreboard, job.team_size, self.budget)
        }))
        .unwrap_or(Err(HeroError::Unsupported("matcher panicked")));
        let record = hero_record(job, result, &mut self.voter);
        (self.sink)(record);
    }
}

/// Build the hero log line for one job and advance the session vote.
pub fn hero_record(
    job: &ShadowJob,
    result: Result<HeroBoard, HeroError>,
    voter: &mut HeroVoter,
) -> HeroRecord {
    let mut record = HeroRecord {
        ts: job.captured_at.to_rfc3339_opts(SecondsFormat::Millis, true),
        session: job.session.clone(),
        recognizer: HERO_RECOGNIZER_ID,
        // the log-only stage reads heroes-v1 on the fixed crop
        hero_pack: HeroPack::V1,
        recropped: false,
        resolution: job.frame_height,
        team_size: job.team_size,
        owner_row: job.owner_row,
        elapsed_us: None,
        error: None,
        rows: Vec::new(),
    };
    match result {
        Ok(board) => {
            let voted = voter.update(&job.session, &board.rows);
            record.elapsed_us = Some(board.elapsed_us);
            record.rows = board
                .rows
                .into_iter()
                .map(|read| HeroRowLog {
                    voted: voted.get(read.row).cloned().flatten(),
                    read,
                })
                .collect();
        }
        Err(e) => record.error = Some(e.to_string()),
    }
    record
}

/// Handle to the running worker. Dropping it stops the feed; nothing waits.
#[derive(Debug)]
pub struct ShadowWorker {
    tx: SyncSender<ShadowJob>,
    dropped: Arc<AtomicU64>,
}

impl ShadowWorker {
    /// Spawn the worker only when the config flag is on.
    pub fn start_if_enabled(config: &crate::config::Config) -> Option<Self> {
        Self::start_for_reader(config, config.reader)
    }

    /// [`Self::start_if_enabled`] for the reader the daemon runs with
    /// (`ocr = "off"` implies the new reader, whatever `reader` says:
    /// [`crate::ocr_switch::Decision::reader`]). The log runs when its own
    /// flag is on or saved stats use the new reader.
    pub fn start_for_reader(
        config: &crate::config::Config,
        reader: crate::config::ReaderSetting,
    ) -> Option<Self> {
        if !(config.shadow_recognizer_enabled() || reader.is_new()) {
            return None;
        }
        let log = ShadowLog::new(&config.data_dir);
        tracing::info!(log = %log.path().display(), "shadow digit recognizer on (log only)");
        let heroes = HeroStage::from_config(config);
        if heroes.is_none() {
            tracing::info!("no hero templates yet, shadow hero recognizer waits for them");
        }
        let config = config.clone();
        Self::spawn_with(
            Box::new(digits::read_board),
            Box::new(move |r| log.append(&r)),
            heroes,
            Box::new(move || HeroStage::from_config(&config)),
        )
    }

    /// Spawn with a custom matcher and sink, no hero stage. Tests use this.
    #[cfg(test)]
    fn spawn(read: Box<ReadFn>, sink: Box<SinkFn>) -> Option<Self> {
        Self::spawn_with(read, sink, None, Box::new(|| None))
    }

    /// Spawn with a custom matcher, sink and optional hero stage. Without
    /// one, `late_heroes` is asked on every board: on a first install the
    /// hero pack comes after the start.
    fn spawn_with(
        read: Box<ReadFn>,
        sink: Box<SinkFn>,
        heroes: Option<HeroStage>,
        late_heroes: Box<LateHeroesFn>,
    ) -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<ShadowJob>(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let worker_dropped = Arc::clone(&dropped);
        let spawned = std::thread::Builder::new()
            .name("shadow-digits".into())
            .spawn(move || run(rx, read, sink, heroes, late_heroes, worker_dropped));
        match spawned {
            Ok(_detached) => Some(Self { tx, dropped }),
            Err(e) => {
                tracing::debug!(error = %e, "shadow worker failed to start");
                None
            }
        }
    }

    /// Queue a job without blocking. Returns false when it was dropped.
    pub fn try_submit(&self, job: ShadowJob) -> bool {
        match self.tx.try_send(job) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                tracing::debug!("shadow worker busy, board dropped");
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                tracing::debug!("shadow worker gone, board dropped");
                false
            }
        }
    }
}

/// The last read, held until the next board can confirm its unsure cells.
struct Held {
    prev: Option<Frame>,
    pending: Option<(ShadowRecord, Frame)>,
}

impl Held {
    /// Log the pending read. `next` is the following read, when there is one.
    fn release(&mut self, next: Option<&Frame>, sink: &mut SinkFn) {
        if let Some((mut record, frame)) = self.pending.take() {
            if let (Some(prev), Some(next)) = (&self.prev, next) {
                mark_confirmed(&mut record, &confirm::confirmed(prev, &frame, next));
            }
            sink(record);
            self.prev = Some(frame);
        }
    }
}

fn run(
    rx: Receiver<ShadowJob>,
    read: Box<ReadFn>,
    mut sink: Box<SinkFn>,
    mut heroes: Option<HeroStage>,
    late_heroes: Box<LateHeroesFn>,
    dropped: Arc<AtomicU64>,
) {
    let mut held = Held {
        prev: None,
        pending: None,
    };
    loop {
        let job = match rx.recv_timeout(CONFIRM_WAIT) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                held.release(None, &mut *sink);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => {
                held.release(None, &mut *sink);
                return;
            }
        };
        let dropped_since_last = dropped.swap(0, Ordering::Relaxed);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            read(&job.scoreboard, job.team_size, FRAME_BUDGET)
        }))
        .unwrap_or(Err(ShadowError::Layout("matcher panicked")));
        let frame = result.as_ref().ok().map(|board| Frame {
            session: job.session.clone(),
            at: job.captured_at,
            team_size: job.team_size,
            board: board.clone(),
        });
        let record = compare(&job, result, dropped_since_last);
        if heroes.is_none() {
            heroes = late_heroes();
        }
        if let Some(stage) = heroes.as_mut() {
            stage.process(&job);
        }
        held.release(frame.as_ref(), &mut *sink);
        match frame {
            Some(frame) => held.pending = Some((record, frame)),
            None => {
                sink(record);
                held.prev = None;
            }
        }
    }
}

/// Set `confirmed` on the listed `(row, field)` cells of a record.
fn mark_confirmed(record: &mut ShadowRecord, cells: &[(usize, usize)]) {
    for d in record.diffs.iter_mut() {
        if cells
            .iter()
            .any(|&(r, k)| r == d.row && FIELDS[k] == d.field)
        {
            d.confirmed = true;
        }
    }
}

/// Build the log record for one job: per-cell agreement with ocr-v1, plus
/// every disagreeing or suspect cell.
///
/// A job with no ocr-v1 cell at all (`reader = "new"` reads none, so every
/// `ocr_conf` is `None`) has nothing to agree or disagree with: `agree`
/// stays 0 and only the suspect cells are listed, where every cell would
/// otherwise be logged as a disagreement with a number that was never read.
pub fn compare(
    job: &ShadowJob,
    result: Result<BoardRead, ShadowError>,
    dropped_since_last: u64,
) -> ShadowRecord {
    let mut record = ShadowRecord {
        ts: job.captured_at.to_rfc3339_opts(SecondsFormat::Millis, true),
        recognizer: crate::ocr_switch::live_recognizer_id(),
        session: job.session.clone(),
        resolution: job.frame_height,
        team_size: job.team_size,
        owner_row: job.owner_row,
        elapsed_ms: None,
        dropped_since_last,
        cells: 0,
        agree: 0,
        error: None,
        diffs: Vec::new(),
    };
    let board = match result {
        Ok(b) => b,
        Err(e) => {
            record.error = Some(e.to_string());
            return record;
        }
    };
    record.elapsed_ms = Some(board.elapsed_ms);
    let has_ocr = job
        .ocr_conf
        .iter()
        .any(|row| row.iter().any(Option::is_some));
    for (row, (read, ocr)) in board.rows.iter().zip(&job.ocr_values).enumerate() {
        for (i, cell) in read.cells.iter().enumerate() {
            record.cells += 1;
            let same = !has_ocr || cell.value == ocr[i];
            if has_ocr && same {
                record.agree += 1;
            }
            if !same || cell.suspect {
                record.diffs.push(CellDiff {
                    row,
                    field: FIELDS[i],
                    ocr: ocr[i],
                    ocr_conf: job.ocr_conf.get(row).and_then(|c| c[i]),
                    matcher: cell.value,
                    conf: cell.confidence,
                    suspect: cell.suspect,
                    confirmed: false,
                });
            }
        }
    }
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CellOcrResult;
    use crate::shadow::digits::{CellRead, RowRead};
    use std::sync::Mutex;
    use std::sync::mpsc;

    fn input() -> ShadowInput {
        ShadowInput {
            scoreboard: Arc::new(DynamicImage::new_rgb8(4, 4)),
            team_size: 5,
            frame_height: 1440,
        }
    }

    fn job(session: &str) -> ShadowJob {
        ShadowJob {
            scoreboard: Arc::clone(&input().scoreboard),
            team_size: 5,
            frame_height: 1440,
            owner_row: Some(0),
            ocr_values: vec![[Some(1), Some(2), Some(3), Some(4000), Some(0), Some(77)]],
            ocr_conf: vec![[Some(90); 6]],
            session: session.into(),
            captured_at: Utc::now(),
        }
    }

    fn cell(value: Option<u32>, suspect: bool) -> CellRead {
        CellRead {
            value,
            confidence: 0.9,
            suspect,
        }
    }

    #[test]
    fn flag_off_never_spawns_and_never_builds_input() {
        let config = crate::config::Config {
            reader: crate::config::ReaderSetting::OcrV1,
            ..crate::config::Config::default()
        };
        assert!(!config.shadow_recognizer);
        assert!(!config.uses_new_reader());
        assert!(ShadowWorker::start_if_enabled(&config).is_none());
        let board = Arc::new(DynamicImage::new_rgb8(4, 4));
        assert!(ShadowInput::when(false, &board, 5, 1440).is_none());
        assert_eq!(Arc::strong_count(&board), 1, "no extra reference when off");
        let on = ShadowInput::when(true, &board, 6, 1080).unwrap();
        assert!(Arc::ptr_eq(&on.scoreboard, &board), "shared, not copied");
    }

    #[test]
    fn reader_new_spawns_the_log_even_when_the_shadow_flag_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let config = crate::config::Config {
            data_dir: dir.path().to_path_buf(),
            reader: crate::config::ReaderSetting::New,
            ..crate::config::Config::default()
        };
        assert!(!config.shadow_recognizer);
        assert!(config.shadow_log_enabled());
        assert!(ShadowWorker::start_if_enabled(&config).is_some());
    }

    #[test]
    fn the_log_follows_the_reader_in_use_not_only_the_reader_key() {
        use crate::config::{OcrSetting, ReaderSetting};
        let dir = tempfile::tempdir().unwrap();
        let config = crate::config::Config {
            data_dir: dir.path().to_path_buf(),
            ocr: OcrSetting::Off,
            reader: ReaderSetting::OcrV1,
            ..crate::config::Config::default()
        };
        // `reader` is still ocr-v1 in the file, as the Settings switch leaves it.
        assert!(config.reader.is_ocr_v1() && !config.shadow_recognizer);
        assert!(ShadowWorker::start_if_enabled(&config).is_none());
        // OCR off granted: the new reader is in use, so the log runs.
        let granted = crate::ocr_switch::effective_reader(OcrSetting::Off, config.reader);
        assert_eq!(granted, ReaderSetting::New);
        assert!(ShadowWorker::start_for_reader(&config, granted).is_some());
        // OCR off refused: the file's reader, so no log.
        let refused = crate::ocr_switch::effective_reader(OcrSetting::On, config.reader);
        assert!(ShadowWorker::start_for_reader(&config, refused).is_none());
    }

    #[test]
    fn flag_on_runs_the_real_matcher_and_writes_one_log_line() {
        let dir = tempfile::tempdir().unwrap();
        let config = crate::config::Config {
            data_dir: dir.path().to_path_buf(),
            shadow_recognizer: true,
            ..crate::config::Config::default()
        };
        let worker = ShadowWorker::start_if_enabled(&config).expect("flag on spawns");
        // A blank board: the matcher must answer (error or read), never hang.
        assert!(worker.try_submit(job("e2e")));
        // A read waits for the next board; closing the feed logs it.
        drop(worker);
        let log = ShadowLog::new(dir.path());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let line_written = || std::fs::read_to_string(log.path()).is_ok_and(|t| t.ends_with('\n'));
        while !line_written() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let text = std::fs::read_to_string(log.path()).expect("one line written");
        let v: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(v["session"], "e2e");
        assert_eq!(v["resolution"], 1440);
        // No templates installed: the hero stage is skipped, no hero log.
        assert!(!ShadowLog::heroes(dir.path()).path().exists());
    }

    fn install_heroes(templates: &tempfile::TempDir, data_dir: &std::path::Path) {
        let dest = HeroTemplates::dir_in(data_dir);
        std::fs::create_dir_all(&dest).unwrap();
        for e in std::fs::read_dir(templates.path()).unwrap() {
            let e = e.unwrap();
            std::fs::copy(e.path(), dest.join(e.file_name())).unwrap();
        }
    }

    /// First install: heroes-v1 is downloaded after the daemon started.
    #[test]
    fn the_hero_stage_starts_when_its_pack_comes_after_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let config = crate::config::Config {
            data_dir: dir.path().to_path_buf(),
            shadow_recognizer: true,
            ..crate::config::Config::default()
        };
        let worker = ShadowWorker::start_if_enabled(&config).expect("flag on spawns");
        install_heroes(
            &crate::shadow::tests_fixtures::heroes::template_dir(&[1, 2]),
            dir.path(),
        );
        assert!(worker.try_submit(job("late")));
        let log = ShadowLog::heroes(dir.path());
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let text = || std::fs::read_to_string(log.path()).unwrap_or_default();
        while !text().ends_with('\n') && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(text().contains("\"late\""), "{:?}", text());
    }

    #[test]
    fn hero_stage_reads_installed_templates_and_logs_votes() {
        use crate::shadow::tests_fixtures::heroes::{TEAL, YELLOW, board, template_dir};
        let ids: Vec<u32> = (1..=12).collect();
        let dir = tempfile::tempdir().unwrap();
        install_heroes(&template_dir(&ids), dir.path());
        let config = crate::config::Config {
            data_dir: dir.path().to_path_buf(),
            shadow_recognizer: true,
            ..crate::config::Config::default()
        };
        let mut stage = HeroStage::from_config(&config).expect("templates installed");
        stage.budget = Duration::from_secs(30); // unoptimised test build
        let mut j = job("hero");
        j.team_size = 6;
        j.scoreboard = Arc::new(DynamicImage::ImageRgb8(board(&ids, 6, 76, [YELLOW, TEAL])));
        stage.process(&j);
        stage.process(&j);
        let text = std::fs::read_to_string(ShadowLog::heroes(dir.path()).path()).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        let rows = lines[1]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 12, "{}", lines[1]);
        for (i, r) in rows.iter().enumerate() {
            let want = format!("hero-{}", ids[i]);
            assert_eq!(r["hero"], want.as_str());
            assert_eq!(r["voted"], want.as_str());
            assert_eq!(r["suspect"], false);
        }
        assert_eq!(lines[0]["recognizer"], "hero-v1.4");
        assert_eq!(lines[0]["hero_pack"], "heroes-v1");
        assert_eq!(lines[0]["recropped"], false);
        assert!(lines[0]["elapsed_us"].as_u64().is_some());
    }

    #[test]
    fn hero_record_carries_errors_without_rows() {
        let mut voter = HeroVoter::default();
        let r = hero_record(&job("e"), Err(HeroError::NoHeader), &mut voter);
        assert_eq!(r.error.as_deref(), Some("no header bar"));
        assert!(r.rows.is_empty() && r.elapsed_us.is_none());
    }

    #[test]
    fn job_reads_ocr_values_like_the_tracker_parse() {
        let c = |v: &str, conf| CellOcrResult {
            value: v.into(),
            confidence: conf,
            suspect: false,
        };
        let rows = vec![RowOcrResult {
            name: None,
            name_alternates: Vec::new(),
            stats: vec![
                c("12", 90),
                c("0", 88),
                c("", 0),
                c("12,345", 70),
                c("9", 80),
            ],
            mean_confidence: 80,
        }];
        let j = ShadowJob::new(&input(), &rows, Some(0), "s", Utc::now());
        assert_eq!(
            j.ocr_values,
            vec![[Some(12), Some(0), None, Some(12345), Some(9), None]]
        );
        assert_eq!(j.ocr_conf[0][3], Some(70));
        assert_eq!(j.ocr_conf[0][5], None);
    }

    #[test]
    fn compare_counts_agreement_and_lists_disagreeing_and_suspect_cells() {
        let board = BoardRead {
            rows: vec![RowRead {
                cells: [
                    cell(Some(1), false),
                    cell(Some(2), true),
                    cell(Some(8), false),
                    cell(Some(4000), false),
                    cell(None, true),
                    cell(Some(77), false),
                ],
            }],
            elapsed_ms: 12,
            header_dimmed: false,
        };
        let board_clone = board.clone();
        let r = compare(&job("s1"), Ok(board), 3);
        assert_eq!(r.recognizer, digits::RECOGNIZER_ID);
        assert_eq!((r.cells, r.agree), (6, 4));
        assert_eq!(r.dropped_since_last, 3);
        assert_eq!(r.elapsed_ms, Some(12));
        let fields: Vec<_> = r.diffs.iter().map(|d| d.field).collect();
        assert_eq!(fields, ["A", "D", "H"]);
        assert_eq!(r.diffs[1].ocr, Some(3));
        assert_eq!(r.diffs[1].matcher, Some(8));

        // reader = "new" hands over rows with no stat cell: there is no
        // ocr-v1 side, so only the two suspect cells are listed
        let rows = crate::ocr::unread_rows(5);
        let cv_only = ShadowJob::new(&input(), &rows, Some(0), "s3", Utc::now());
        let r = compare(&cv_only, Ok(board_clone), 0);
        assert_eq!((r.cells, r.agree), (6, 0));
        let fields: Vec<_> = r.diffs.iter().map(|d| d.field).collect();
        assert_eq!(fields, ["A", "H"]);
        assert_eq!((r.diffs[0].ocr, r.diffs[0].ocr_conf), (None, None));

        let err = compare(&job("s2"), Err(ShadowError::OverBudget), 0);
        assert_eq!(err.error.as_deref(), Some("over budget"));
        assert_eq!(err.recognizer, digits::RECOGNIZER_ID);
        assert_eq!((err.cells, err.agree), (0, 0));
    }

    type Gated = (
        ShadowWorker,
        mpsc::Receiver<()>,
        mpsc::Sender<()>,
        Arc<Mutex<Vec<ShadowRecord>>>,
    );

    /// A matcher that blocks until released, so the queue state is exact.
    fn gated_worker() -> Gated {
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let records = Arc::new(Mutex::new(Vec::new()));
        let sink_records = Arc::clone(&records);
        let worker = ShadowWorker::spawn(
            Box::new(move |_, _, _| {
                let _ = started_tx.send(());
                let _ = release_rx.lock().unwrap().recv();
                Err(ShadowError::Unsupported("test"))
            }),
            Box::new(move |r| sink_records.lock().unwrap().push(r)),
        )
        .unwrap();
        (worker, started_rx, release_tx, records)
    }

    #[test]
    fn drops_new_jobs_when_full_and_reports_the_count() {
        let (worker, started, release, records) = gated_worker();
        assert!(worker.try_submit(job("a")));
        started.recv().unwrap(); // worker is inside the matcher on "a"
        assert!(worker.try_submit(job("b")), "one job may wait");
        assert!(!worker.try_submit(job("c")), "full: dropped");
        assert!(!worker.try_submit(job("d")), "full: dropped");
        release.send(()).unwrap();
        started.recv().unwrap(); // now on "b"
        release.send(()).unwrap();
        drop(worker);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while records.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        let got = records.lock().unwrap();
        let sessions: Vec<_> = got.iter().map(|r| r.session.as_str()).collect();
        assert_eq!(sessions, ["a", "b"], "dropped jobs never run");
        assert_eq!(got[0].dropped_since_last, 0);
        assert_eq!(got[1].dropped_since_last, 2);
    }

    #[test]
    fn dropping_the_handle_never_waits_for_a_busy_worker() {
        let (worker, started, release, _records) = gated_worker();
        assert!(worker.try_submit(job("slow")));
        started.recv().unwrap();
        let t = std::time::Instant::now();
        drop(worker); // the shutdown path: matcher still blocked
        assert!(t.elapsed() < Duration::from_millis(50));
        drop(release);
    }

    #[test]
    fn a_panicking_matcher_is_logged_not_fatal() {
        let records = Arc::new(Mutex::new(Vec::new()));
        let sink_records = Arc::clone(&records);
        let worker = ShadowWorker::spawn(
            Box::new(|_, _, _| panic!("boom")),
            Box::new(move |r| sink_records.lock().unwrap().push(r)),
        )
        .unwrap();
        let wait_for = |n: usize| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while records.lock().unwrap().len() < n && std::time::Instant::now() < deadline {
                std::thread::yield_now();
            }
        };
        assert!(worker.try_submit(job("p1")));
        wait_for(1);
        assert!(worker.try_submit(job("p2")), "worker survives the panic");
        wait_for(2);
        let got = records.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|r| r.error.is_some()));
    }

    /// Board with sure 1s everywhere, D of row 0 as given.
    fn board_with_d(value: u32, suspect: bool) -> BoardRead {
        let mut cells: [CellRead; 6] = std::array::from_fn(|_| cell(Some(1), false));
        cells[2] = CellRead {
            value: Some(value),
            confidence: if suspect { 0.3 } else { 0.9 },
            suspect,
        };
        BoardRead {
            rows: vec![RowRead { cells }],
            elapsed_ms: 5,
            header_dimmed: false,
        }
    }

    #[test]
    fn unsure_cell_between_sure_neighbours_is_logged_confirmed() {
        // matcher output per job, in order: sure 0, unsure 0, sure 0, an error, unsure 0
        let script = Mutex::new(
            vec![
                Ok(board_with_d(0, false)),
                Ok(board_with_d(0, true)),
                Ok(board_with_d(0, false)),
                Err(ShadowError::OverBudget),
                Ok(board_with_d(0, true)),
            ]
            .into_iter(),
        );
        let (tx, rx) = mpsc::sync_channel::<ShadowJob>(8);
        let t0 = Utc::now();
        for i in 0..5 {
            let mut j = job("m");
            j.ocr_values = vec![[Some(1), Some(1), Some(0), Some(1), Some(1), Some(1)]];
            j.captured_at = t0 + chrono::TimeDelta::seconds(5 * i);
            tx.send(j).unwrap();
        }
        drop(tx);
        let records = Arc::new(Mutex::new(Vec::new()));
        let sink_records = Arc::clone(&records);
        run(
            rx,
            Box::new(move |_, _, _| script.lock().unwrap().next().unwrap()),
            Box::new(move |r| sink_records.lock().unwrap().push(r)),
            None,
            Box::new(|| None),
            Arc::new(AtomicU64::new(0)),
        );
        let got = records.lock().unwrap();
        assert_eq!(got.len(), 5, "every job logged once, in order");
        let d_diff = |i: usize| got[i].diffs.iter().find(|d| d.field == "D").cloned();
        assert!(d_diff(0).is_none(), "sure and agreeing: not listed");
        let mid = d_diff(1).unwrap();
        assert!(mid.suspect && mid.confirmed, "{mid:?}");
        assert_eq!(mid.matcher, Some(0), "value untouched");
        assert!(d_diff(2).is_none());
        assert_eq!(got[3].error.as_deref(), Some("over budget"));
        // after an error there is no previous frame, and the feed then closed
        let last = d_diff(4).unwrap();
        assert!(last.suspect && !last.confirmed);
    }
}
