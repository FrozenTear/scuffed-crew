//! Teammate hero slots stored on a game (`PersonalMatch::teammate_heroes`).
//!
//! Heroes only: a reader tag, one slot per teammate in board row order with
//! the member's own row left out, and per slot a hero key, confidence,
//! agreeing reads and board frames. Names, BattleTags, member ids and the
//! reader's pre-gate guess never belong here. [`validate_board_heroes`] and
//! [`validate_board_heroes_json`] are the privacy gate at the write and
//! upload boundary.

use serde::{Deserialize, Serialize};
use surrealdb_types::SurrealValue;

/// Reader tag written by the Tab board hero reader.
pub const BOARD_V1: &str = "board-v1";

/// Reader tags a stored or uploaded payload may name.
pub const ALLOWED_READERS: &[&str] = &[BOARD_V1];

/// Slot counts for 5v5 and 6v6 after the own row is left out.
pub const TEAMMATE_SLOTS_5V5: usize = 4;
pub const TEAMMATE_SLOTS_6V6: usize = 5;

const TOP_KEYS: &[&str] = &["reader", "slots"];
const SLOT_KEYS: &[&str] = &["hero", "confidence", "reads", "frames"];

/// One game's teammate heroes (`board-v1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, SurrealValue)]
#[surreal(crate = "::surrealdb_types")]
pub struct BoardHeroes {
    /// Reader that produced the slots, for example [`BOARD_V1`].
    pub reader: String,
    /// Board row order, own row excluded. Always 4 slots (5v5) or 5 (6v6).
    pub slots: Vec<BoardHeroSlot>,
}

/// One teammate slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, SurrealValue)]
#[surreal(crate = "::surrealdb_types")]
pub struct BoardHeroSlot {
    /// Canonical hero key when a board frame passed for this slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[surreal(default)]
    pub hero: Option<String>,
    /// Match score of [`Self::hero`], 0 to 1, two decimal places. `0.0`
    /// when [`Self::hero`] is `None`.
    pub confidence: f32,
    /// Board frames that agreed on the last-seen hero.
    pub reads: u16,
    /// Board frames read for this slot.
    pub frames: u16,
}

impl BoardHeroes {
    /// Hero keys of each slot, `None` where that slot was not read. The
    /// Heroes page pairing counts use this list.
    pub fn slot_heroes(&self) -> impl Iterator<Item = Option<&str>> {
        self.slots.iter().map(|s| s.hero.as_deref())
    }

    /// Board frames folded into this list. A later aggregation of the same
    /// game never has fewer frames than an earlier one.
    pub fn board_frames(&self) -> u16 {
        self.slots.iter().map(|s| s.frames).max().unwrap_or(0)
    }
}

/// Keep `stored` when it is a later aggregation than `incoming`.
pub fn fresher_teammate_heroes(
    incoming: Option<BoardHeroes>,
    stored: Option<BoardHeroes>,
) -> Option<BoardHeroes> {
    match (incoming, stored) {
        (None, Some(old)) => Some(old),
        (Some(new), Some(old)) if old.board_frames() > new.board_frames() => Some(old),
        (new, _) => new,
    }
}

/// Round a confidence to two decimal places.
pub fn round_confidence(c: f32) -> f32 {
    (c * 100.0).round() / 100.0
}

/// Why a [`BoardHeroes`] payload failed the privacy gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardHeroesReject {
    Reader,
    SlotCount,
    HeroKey,
    Confidence,
    ReadsFrames,
    ExtraKey,
    Shape,
}

impl std::fmt::Display for BoardHeroesReject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Reader => "reader tag is not allowed",
            Self::SlotCount => "slot count is not 4 or 5",
            Self::HeroKey => "hero is not a canonical hero key",
            Self::Confidence => "confidence is not a finite 0 to 1 value with two decimals",
            Self::ReadsFrames => "reads and frames are not valid counts",
            Self::ExtraKey => "payload has a key that is not allowed",
            Self::Shape => "payload is not a BoardHeroes object",
        })
    }
}

/// True when `key` is a canonical hero key from the known registry.
pub fn is_canonical_hero_key(key: &str) -> bool {
    if key.is_empty() || key.chars().any(char::is_whitespace) || key.contains('#') {
        return false;
    }
    scuffed_types::hero_key(key) == Some(key)
}

fn confidence_ok(hero: Option<&str>, confidence: f32) -> bool {
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        return false;
    }
    if hero.is_none() {
        return confidence == 0.0;
    }
    (confidence - round_confidence(confidence)).abs() < 1e-6
}

/// Check a stored [`BoardHeroes`] value.
pub fn validate_board_heroes(value: &BoardHeroes) -> Result<(), BoardHeroesReject> {
    if !ALLOWED_READERS.contains(&value.reader.as_str()) {
        return Err(BoardHeroesReject::Reader);
    }
    if value.slots.len() != TEAMMATE_SLOTS_5V5 && value.slots.len() != TEAMMATE_SLOTS_6V6 {
        return Err(BoardHeroesReject::SlotCount);
    }
    for slot in &value.slots {
        if let Some(hero) = slot.hero.as_deref()
            && !is_canonical_hero_key(hero)
        {
            return Err(BoardHeroesReject::HeroKey);
        }
        if !confidence_ok(slot.hero.as_deref(), slot.confidence) {
            return Err(BoardHeroesReject::Confidence);
        }
        if slot.reads > slot.frames {
            return Err(BoardHeroesReject::ReadsFrames);
        }
        if slot.hero.is_some() && slot.reads == 0 {
            return Err(BoardHeroesReject::ReadsFrames);
        }
        if slot.hero.is_none() && slot.reads != 0 {
            return Err(BoardHeroesReject::ReadsFrames);
        }
    }
    let json = serde_json::to_value(value).map_err(|_| BoardHeroesReject::Shape)?;
    validate_board_heroes_json(&json)
}

/// Check a JSON payload: allowed keys only, then the same field rules as
/// [`validate_board_heroes`].
pub fn validate_board_heroes_json(json: &serde_json::Value) -> Result<(), BoardHeroesReject> {
    let obj = json.as_object().ok_or(BoardHeroesReject::Shape)?;
    for key in obj.keys() {
        if !TOP_KEYS.contains(&key.as_str()) {
            return Err(BoardHeroesReject::ExtraKey);
        }
    }
    if !obj.contains_key("reader") || !obj.contains_key("slots") {
        return Err(BoardHeroesReject::Shape);
    }
    let slots = obj
        .get("slots")
        .and_then(|s| s.as_array())
        .ok_or(BoardHeroesReject::Shape)?;
    for slot in slots {
        let slot = slot.as_object().ok_or(BoardHeroesReject::Shape)?;
        for key in slot.keys() {
            if !SLOT_KEYS.contains(&key.as_str()) {
                return Err(BoardHeroesReject::ExtraKey);
            }
        }
        if !slot.contains_key("confidence")
            || !slot.contains_key("reads")
            || !slot.contains_key("frames")
        {
            return Err(BoardHeroesReject::Shape);
        }
    }
    let parsed: BoardHeroes =
        serde_json::from_value(json.clone()).map_err(|_| BoardHeroesReject::Shape)?;
    // Field rules without re-serializing, so this function stays the JSON
    // entry and [`validate_board_heroes`] stays the typed entry.
    if !ALLOWED_READERS.contains(&parsed.reader.as_str()) {
        return Err(BoardHeroesReject::Reader);
    }
    if parsed.slots.len() != TEAMMATE_SLOTS_5V5 && parsed.slots.len() != TEAMMATE_SLOTS_6V6 {
        return Err(BoardHeroesReject::SlotCount);
    }
    for slot in &parsed.slots {
        if let Some(hero) = slot.hero.as_deref()
            && !is_canonical_hero_key(hero)
        {
            return Err(BoardHeroesReject::HeroKey);
        }
        if !confidence_ok(slot.hero.as_deref(), slot.confidence) {
            return Err(BoardHeroesReject::Confidence);
        }
        if slot.reads > slot.frames {
            return Err(BoardHeroesReject::ReadsFrames);
        }
        if slot.hero.is_some() && slot.reads == 0 {
            return Err(BoardHeroesReject::ReadsFrames);
        }
        if slot.hero.is_none() && slot.reads != 0 {
            return Err(BoardHeroesReject::ReadsFrames);
        }
    }
    Ok(())
}

/// Keep `value` when it passes [`validate_board_heroes`]. On failure log a
/// warning and return `None` so the game is still recorded.
pub fn keep_valid_teammate_heroes(value: Option<BoardHeroes>) -> Option<BoardHeroes> {
    let value = value?;
    match validate_board_heroes(&value) {
        Ok(()) => Some(value),
        Err(reason) => {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                reason = %reason,
                "teammate_heroes failed the privacy check and was dropped"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn slot(hero: Option<&str>, confidence: f32, reads: u16, frames: u16) -> BoardHeroSlot {
        BoardHeroSlot {
            hero: hero.map(str::to_string),
            confidence,
            reads,
            frames,
        }
    }

    fn five(slots: Vec<BoardHeroSlot>) -> BoardHeroes {
        BoardHeroes {
            reader: BOARD_V1.into(),
            slots,
        }
    }

    fn valid_5v5() -> BoardHeroes {
        five(vec![
            slot(Some("reinhardt"), 0.91, 2, 2),
            slot(Some("ana"), 0.88, 1, 2),
            slot(None, 0.0, 0, 2),
            slot(Some("kiriko"), 0.77, 2, 2),
        ])
    }

    fn valid_6v6() -> BoardHeroes {
        BoardHeroes {
            reader: BOARD_V1.into(),
            slots: vec![
                slot(Some("dva"), 0.90, 1, 1),
                slot(Some("soldier-76"), 0.85, 1, 1),
                slot(Some("cassidy"), 0.80, 1, 1),
                slot(Some("lucio"), 0.82, 1, 1),
                slot(Some("mercy"), 0.79, 1, 1),
            ],
        }
    }

    #[test]
    fn valid_5v5_and_6v6_pass() {
        validate_board_heroes(&valid_5v5()).unwrap();
        validate_board_heroes(&valid_6v6()).unwrap();
        validate_board_heroes_json(&serde_json::to_value(valid_5v5()).unwrap()).unwrap();
        validate_board_heroes_json(&serde_json::to_value(valid_6v6()).unwrap()).unwrap();
    }

    #[test]
    fn invalid_hero_keys_battletags_and_member_ids_fail() {
        for bad in [
            "Reinhardt",
            "Name#1234",
            "member-42",
            "not a hero",
            " ana",
            "best_class",
            "",
        ] {
            let mut v = valid_5v5();
            v.slots[0].hero = Some(bad.into());
            assert_eq!(
                validate_board_heroes(&v),
                Err(BoardHeroesReject::HeroKey),
                "{bad}"
            );
        }
    }

    #[test]
    fn unrounded_nan_and_out_of_range_confidence_fail() {
        let mut v = valid_5v5();
        v.slots[0].confidence = 0.911;
        assert_eq!(
            validate_board_heroes(&v),
            Err(BoardHeroesReject::Confidence)
        );
        v.slots[0].confidence = f32::NAN;
        assert_eq!(
            validate_board_heroes(&v),
            Err(BoardHeroesReject::Confidence)
        );
        v.slots[0].confidence = 1.2;
        assert_eq!(
            validate_board_heroes(&v),
            Err(BoardHeroesReject::Confidence)
        );
        v.slots[0].hero = None;
        v.slots[0].reads = 0;
        v.slots[0].confidence = 0.5;
        assert_eq!(
            validate_board_heroes(&v),
            Err(BoardHeroesReject::Confidence)
        );
    }

    #[test]
    fn reads_above_frames_and_wrong_slot_counts_fail() {
        let mut v = valid_5v5();
        v.slots[0].reads = 3;
        v.slots[0].frames = 2;
        assert_eq!(
            validate_board_heroes(&v),
            Err(BoardHeroesReject::ReadsFrames)
        );
        let mut empty = valid_5v5();
        empty.slots.clear();
        assert_eq!(
            validate_board_heroes(&empty),
            Err(BoardHeroesReject::SlotCount)
        );
        let mut three = valid_5v5();
        three.slots.pop();
        assert_eq!(
            validate_board_heroes(&three),
            Err(BoardHeroesReject::SlotCount)
        );
        let mut six = valid_6v6();
        six.slots.push(slot(Some("ana"), 0.8, 1, 1));
        assert_eq!(
            validate_board_heroes(&six),
            Err(BoardHeroesReject::SlotCount)
        );
    }

    #[test]
    fn json_key_allowlist_rejects_extra_keys() {
        let mut top = serde_json::to_value(valid_5v5()).unwrap();
        top.as_object_mut()
            .unwrap()
            .insert("best_class".into(), json!("ana"));
        assert_eq!(
            validate_board_heroes_json(&top),
            Err(BoardHeroesReject::ExtraKey)
        );
        let mut named = serde_json::to_value(valid_5v5()).unwrap();
        named["slots"][0]
            .as_object_mut()
            .unwrap()
            .insert("name".into(), json!("Player"));
        assert_eq!(
            validate_board_heroes_json(&named),
            Err(BoardHeroesReject::ExtraKey)
        );
        let mut tag = serde_json::to_value(valid_5v5()).unwrap();
        tag.as_object_mut()
            .unwrap()
            .insert("battletag".into(), json!("Name#1234"));
        assert_eq!(
            validate_board_heroes_json(&tag),
            Err(BoardHeroesReject::ExtraKey)
        );
        let mut member = serde_json::to_value(valid_5v5()).unwrap();
        member["slots"][0]
            .as_object_mut()
            .unwrap()
            .insert("member_id".into(), json!("abc"));
        assert_eq!(
            validate_board_heroes_json(&member),
            Err(BoardHeroesReject::ExtraKey)
        );
    }

    #[test]
    fn unknown_reader_fails() {
        let mut v = valid_5v5();
        v.reader = "ocr-v1".into();
        assert_eq!(validate_board_heroes(&v), Err(BoardHeroesReject::Reader));
    }

    #[test]
    fn incoming_none_keeps_the_stored_list() {
        let stored = valid_5v5();
        assert_eq!(
            fresher_teammate_heroes(None, Some(stored.clone())),
            Some(stored)
        );
    }

    #[test]
    fn keep_valid_drops_a_bad_payload() {
        assert!(keep_valid_teammate_heroes(Some(valid_5v5())).is_some());
        let mut bad = valid_5v5();
        bad.slots[0].hero = Some("Name#1234".into());
        assert!(keep_valid_teammate_heroes(Some(bad)).is_none());
        assert!(keep_valid_teammate_heroes(None).is_none());
    }

    #[test]
    fn cassidy_key_in_the_6v6_fixture_is_canonical() {
        assert!(is_canonical_hero_key("cassidy"));
        assert_eq!(valid_6v6().slots[2].hero.as_deref(), Some("cassidy"));
    }
}
