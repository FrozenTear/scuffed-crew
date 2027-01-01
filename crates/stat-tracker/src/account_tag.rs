//! Tag one capture with a saved in-game name.
//!
//! Under the new reader the own row is usually chosen by highlight or seed,
//! so `name_match` is empty. When two or more names are saved, playing-on is
//! automatic, and the own row is trusted, this reads only that row's name
//! and matches it with the strict saved-name matcher. The raw read is never
//! stored or logged.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use image::DynamicImage;

use crate::account::{canonical_saved_name, tag_capture};
use crate::model::{CellOcrResult, RowOcrResult};
use crate::names::{self, NameSwitch};
use crate::ocr;
use crate::parse::{self, NameMatch};

/// Extra own-row name reads allowed in one session after the first miss.
pub const MAX_TAG_ATTEMPTS: u8 = 3;

/// Sessions kept in the attempt map. Older ids are dropped so the map
/// cannot grow for the life of the process.
const MAX_TRACKED_SESSIONS: usize = 64;

fn attempts() -> &'static Mutex<HashMap<String, u8>> {
    static ATTEMPTS: OnceLock<Mutex<HashMap<String, u8>>> = OnceLock::new();
    ATTEMPTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// True when this session may still spend an own-row name read.
pub fn may_attempt(session_id: &str, already_tagged: bool) -> bool {
    if already_tagged || session_id.is_empty() {
        return false;
    }
    let map = attempts().lock().unwrap_or_else(|e| e.into_inner());
    map.get(session_id).copied().unwrap_or(0) < MAX_TAG_ATTEMPTS
}

/// Count one own-row name read for `session_id`.
pub fn note_attempt(session_id: &str) {
    if session_id.is_empty() {
        return;
    }
    let mut map = attempts().lock().unwrap_or_else(|e| e.into_inner());
    if !map.contains_key(session_id) && map.len() >= MAX_TRACKED_SESSIONS {
        map.clear();
    }
    let n = map.entry(session_id.to_string()).or_insert(0);
    *n = n.saturating_add(1);
}

/// How many sessions the attempt map currently holds. Tests only.
#[cfg(test)]
pub fn tracked_sessions() -> usize {
    attempts().lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// Attempts already counted for `session_id`. Tests only.
#[cfg(test)]
pub fn attempts_for(session_id: &str) -> u8 {
    attempts()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(session_id)
        .copied()
        .unwrap_or(0)
}

/// Count an attempt only when an own-row name read was made and the capture
/// passed the trust gate and produced a parsed row.
pub fn note_kept_read(session_id: &str, read_made: bool, trust_passed: bool, parsed_row: bool) {
    if read_made && trust_passed && parsed_row {
        note_attempt(session_id);
    }
}

/// Use `name_match` only when it named the chosen own row and that row is
/// trusted.
pub fn match_index_for_own_row(
    name_match: Option<&NameMatch>,
    own_row: Option<usize>,
    own_row_suspect: bool,
) -> Option<usize> {
    if own_row_suspect {
        return None;
    }
    let found = name_match?;
    (Some(found.row) == own_row).then_some(found.name)
}

/// Canonical saved name for one trusted own-row read, or `None` when the
/// match is missing or ambiguous.
pub fn tag_from_own_row_read(
    row: &RowOcrResult,
    row_idx: usize,
    saved: &[String],
) -> Option<String> {
    let found = parse::match_row_by_names(row, row_idx, saved)?;
    canonical_saved_name(saved, found.name).map(str::to_string)
}

/// Canonical saved name for this Tab's own row. A trusted `name_match` on
/// that row wins. Under ocr-v1 (or an ocr-v1 fallback) the rows already
/// read are reused. Otherwise only that row is read, from the unpadded
/// scoreboard. A panic or a failed read leaves the capture untagged.
#[allow(clippy::too_many_arguments)]
pub fn account_from_frame(
    scoreboard: &DynamicImage,
    team_size: usize,
    row_idx: Option<usize>,
    own_row_suspect: bool,
    name_match: Option<&NameMatch>,
    rows: &[RowOcrResult],
    names_already_read: bool,
    read_account: bool,
    saved: &[String],
    names: &NameSwitch,
) -> Option<String> {
    account_read_from_frame(
        scoreboard,
        team_size,
        row_idx,
        own_row_suspect,
        name_match,
        rows,
        names_already_read,
        read_account,
        saved,
        names,
    )
    .name
}

/// The canonical name, and whether an own-row name read was actually made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRead {
    pub name: Option<String>,
    pub spent: bool,
}

/// Same as [`account_from_frame`], and reports whether the extra read ran.
#[allow(clippy::too_many_arguments)]
pub fn account_read_from_frame(
    scoreboard: &DynamicImage,
    team_size: usize,
    row_idx: Option<usize>,
    own_row_suspect: bool,
    name_match: Option<&NameMatch>,
    rows: &[RowOcrResult],
    names_already_read: bool,
    read_account: bool,
    saved: &[String],
    names: &NameSwitch,
) -> AccountRead {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        account_from_frame_inner(
            scoreboard,
            team_size,
            row_idx,
            own_row_suspect,
            name_match,
            rows,
            names_already_read,
            read_account,
            saved,
            names,
        )
    }))
    .unwrap_or(AccountRead {
        name: None,
        spent: false,
    })
}

#[allow(clippy::too_many_arguments)]
fn account_from_frame_inner(
    scoreboard: &DynamicImage,
    team_size: usize,
    row_idx: Option<usize>,
    own_row_suspect: bool,
    name_match: Option<&NameMatch>,
    rows: &[RowOcrResult],
    names_already_read: bool,
    read_account: bool,
    saved: &[String],
    names: &NameSwitch,
) -> AccountRead {
    #[cfg(test)]
    if PANIC_ON_READ.with(std::cell::Cell::get) {
        panic!("account read");
    }
    if let Some(index) = match_index_for_own_row(name_match, row_idx, own_row_suspect) {
        return AccountRead {
            name: tag_capture(saved, Some(index), None),
            spent: false,
        };
    }
    if !read_account || own_row_suspect || saved.len() < 2 {
        return AccountRead {
            name: None,
            spent: false,
        };
    }
    let Some(row_idx) = row_idx else {
        return AccountRead {
            name: None,
            spent: false,
        };
    };
    if names_already_read {
        let Some(row) = rows.get(row_idx) else {
            return AccountRead {
                name: None,
                spent: false,
            };
        };
        return AccountRead {
            name: tag_from_own_row_read(row, row_idx, saved),
            spent: true,
        };
    }
    let spent = crate::frame::geometry::crop_player_row(scoreboard, row_idx, team_size).is_some()
        && (names.pack().is_some() || !ocr::gate::is_off());
    AccountRead {
        name: spent
            .then(|| read_own_row_account(scoreboard, team_size, row_idx, saved, names))
            .flatten(),
        spent,
    }
}

#[cfg(test)]
thread_local! {
    static PANIC_ON_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Read only `row_idx` and match it against `saved`. Prefers names-v1 when
/// the pack is loaded. Falls back to a single-row Tesseract read only when
/// OCR is on. Returns the canonical saved name, never the raw read.
/// `scoreboard` must be the unpadded crop: rows are placed from its height.
pub fn read_own_row_account(
    scoreboard: &DynamicImage,
    team_size: usize,
    row_idx: usize,
    saved: &[String],
    names: &NameSwitch,
) -> Option<String> {
    if saved.len() < 2 {
        return None;
    }
    let row_img = crate::frame::geometry::crop_player_row(scoreboard, row_idx, team_size)?;
    if let Some(pack) = names.pack()
        && let Some(read) =
            names::read_row_name(&row_img, scoreboard.height(), team_size, pack.as_ref())
    {
        let row = row_from_text(&read.text);
        return tag_from_own_row_read(&row, row_idx, saved);
    }
    if ocr::gate::is_off() {
        return None;
    }
    let row = tesseract_one_row(&row_img, team_size)?;
    tag_from_own_row_read(&row, row_idx, saved)
}

/// Tag this capture. Playing-on wins. Otherwise a trusted `name_match` on
/// the chosen row, else an own-row name read when the caller asked for one.
pub fn tag_snapshot(
    saved: &[String],
    playing_on: Option<&str>,
    name_match: Option<&NameMatch>,
    own_row: Option<usize>,
    own_row_suspect: bool,
    own_row_read: Option<String>,
) -> Option<String> {
    if let Some(name) = playing_on.and_then(|raw| tag_capture(saved, None, Some(raw))) {
        return Some(name);
    }
    if let Some(index) = match_index_for_own_row(name_match, own_row, own_row_suspect) {
        return tag_capture(saved, Some(index), None);
    }
    if own_row_suspect {
        return None;
    }
    own_row_read
}

fn row_from_text(text: &str) -> RowOcrResult {
    RowOcrResult {
        name: Some(CellOcrResult {
            value: text.to_string(),
            confidence: 100,
            suspect: false,
        }),
        name_alternates: Vec::new(),
        stats: Vec::new(),
        mean_confidence: 0,
    }
}

fn tesseract_one_row(row_img: &DynamicImage, team_size: usize) -> Option<RowOcrResult> {
    let crops = ocr::preprocess::crop_name_cells(row_img, team_size);
    if crops.is_empty() {
        return None;
    }
    let mut reads: Vec<Option<CellOcrResult>> = crops
        .iter()
        .map(|crop| ocr::recognize_name(crop).ok())
        .collect();
    let name = reads.remove(0);
    Some(RowOcrResult {
        name,
        name_alternates: reads,
        stats: Vec::new(),
        mean_confidence: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> Vec<String> {
        vec!["PlayerOne".into(), "PlayerTwo".into()]
    }

    fn named_row(text: &str) -> RowOcrResult {
        row_from_text(text)
    }

    #[test]
    fn trusted_own_row_read_tags_the_canonical_saved_name() {
        let row = named_row("PlayerOne");
        assert_eq!(
            tag_from_own_row_read(&row, 2, &saved()).as_deref(),
            Some("PlayerOne")
        );
        assert_eq!(
            tag_snapshot(
                &saved(),
                None,
                None,
                Some(2),
                false,
                Some("PlayerOne".into())
            )
            .as_deref(),
            Some("PlayerOne")
        );
    }

    #[test]
    fn suspect_own_row_does_not_tag() {
        let hit = NameMatch {
            row: 2,
            window: 0,
            sole_window: true,
            name: 0,
        };
        assert_eq!(
            tag_snapshot(
                &saved(),
                None,
                Some(&hit),
                Some(2),
                true,
                Some("PlayerOne".into())
            ),
            None
        );
        assert_eq!(match_index_for_own_row(Some(&hit), Some(2), true), None);
    }

    #[test]
    fn ambiguous_own_row_read_does_not_tag() {
        let row = named_row("Player");
        assert_eq!(tag_from_own_row_read(&row, 0, &saved()), None);
    }

    #[test]
    fn ocr_v1_reuses_the_row_already_read() {
        let board = DynamicImage::new_rgb8(8, 8);
        let rows = vec![named_row("Other"), named_row("PlayerTwo")];
        assert_eq!(
            account_from_frame(
                &board,
                5,
                Some(1),
                false,
                None,
                &rows,
                true,
                true,
                &saved(),
                &NameSwitch::off(),
            )
            .as_deref(),
            Some("PlayerTwo")
        );
    }

    #[test]
    fn a_panic_in_the_account_read_leaves_the_capture_untagged() {
        struct ClearPanic;
        impl Drop for ClearPanic {
            fn drop(&mut self) {
                PANIC_ON_READ.with(|flag| flag.set(false));
            }
        }
        let _clear = ClearPanic;
        PANIC_ON_READ.with(|flag| flag.set(true));
        let board = DynamicImage::new_rgb8(8, 8);
        let rows = vec![named_row("PlayerOne")];
        let read = account_read_from_frame(
            &board,
            5,
            Some(0),
            false,
            None,
            &rows,
            true,
            true,
            &saved(),
            &NameSwitch::off(),
        );
        assert_eq!(read.name, None);
        assert!(!read.spent);
    }

    /// The attempt map is shared by the whole process, and filling it clears
    /// it, so the tests that count in it take turns.
    static COUNTING: Mutex<()> = Mutex::new(());

    #[test]
    fn rejected_or_rowless_frames_do_not_spend_attempts() {
        let _alone = COUNTING.lock().unwrap_or_else(|e| e.into_inner());
        let session = "no-spend";
        let board = DynamicImage::new_rgb8(8, 8);
        let rowless = account_read_from_frame(
            &board,
            5,
            None,
            false,
            None,
            &[],
            true,
            true,
            &saved(),
            &NameSwitch::off(),
        );
        assert!(!rowless.spent);
        note_kept_read(session, rowless.spent, true, true);
        assert_eq!(attempts_for(session), 0);

        let suspect = account_read_from_frame(
            &board,
            5,
            Some(0),
            true,
            None,
            &[named_row("PlayerOne")],
            true,
            true,
            &saved(),
            &NameSwitch::off(),
        );
        assert!(!suspect.spent);
        note_kept_read(session, suspect.spent, true, true);
        assert_eq!(attempts_for(session), 0);

        let read = account_read_from_frame(
            &board,
            5,
            Some(0),
            false,
            None,
            &[named_row("PlayerOne")],
            true,
            true,
            &saved(),
            &NameSwitch::off(),
        );
        assert!(read.spent);
        note_kept_read(session, read.spent, false, true);
        assert_eq!(attempts_for(session), 0);
        note_kept_read(session, read.spent, true, false);
        assert_eq!(attempts_for(session), 0);
        note_kept_read(session, read.spent, true, true);
        assert_eq!(attempts_for(session), 1);
    }

    #[test]
    fn the_attempt_map_stays_bounded() {
        let _alone = COUNTING.lock().unwrap_or_else(|e| e.into_inner());
        for i in 0..(MAX_TRACKED_SESSIONS + 8) {
            note_attempt(&format!("bound-{i}"));
        }
        assert!(tracked_sessions() <= MAX_TRACKED_SESSIONS);
    }

    #[test]
    fn name_match_on_another_row_is_ignored() {
        let hit = NameMatch {
            row: 1,
            window: 0,
            sole_window: true,
            name: 0,
        };
        assert_eq!(match_index_for_own_row(Some(&hit), Some(2), false), None);
        assert_eq!(
            tag_snapshot(&saved(), None, Some(&hit), Some(2), false, None),
            None
        );
    }
}
