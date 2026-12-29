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
    let n = map.entry(session_id.to_string()).or_insert(0);
    *n = n.saturating_add(1);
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

/// Read only `row_idx` and match it against `saved`. Prefers names-v1 when
/// the pack is loaded. Falls back to a single-row Tesseract read only when
/// OCR is on. Returns the canonical saved name, never the raw read.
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
