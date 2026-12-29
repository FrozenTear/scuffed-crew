//! Enemy hero slots stored on a game (`PersonalMatch::enemy_heroes`).
//!
//! Same shape as [`crate::teammate_heroes::BoardHeroes`]: a reader tag and
//! one slot per enemy board row. 5 slots in 5v5, 6 in 6v6. Heroes only.
//! [`validate_enemy_heroes`] is the privacy gate at the write boundary.
//! The field stays on this computer: it is not uploaded.

use crate::teammate_heroes::{
    ALLOWED_READERS, BoardHeroes, BoardHeroesReject, is_canonical_hero_key, round_confidence,
};

/// Slot counts for 5v5 and 6v6. Every enemy row is kept.
pub const ENEMY_SLOTS_5V5: usize = 5;
pub const ENEMY_SLOTS_6V6: usize = 6;

const TOP_KEYS: &[&str] = &["reader", "slots"];
const SLOT_KEYS: &[&str] = &["hero", "confidence", "reads", "frames"];

/// Keep `stored` when it is a later aggregation than `incoming`.
pub fn fresher_enemy_heroes(
    incoming: Option<BoardHeroes>,
    stored: Option<BoardHeroes>,
) -> Option<BoardHeroes> {
    crate::teammate_heroes::fresher_teammate_heroes(incoming, stored)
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

fn slot_count_ok(n: usize) -> bool {
    n == ENEMY_SLOTS_5V5 || n == ENEMY_SLOTS_6V6
}

fn check_fields(value: &BoardHeroes) -> Result<(), BoardHeroesReject> {
    if !ALLOWED_READERS.contains(&value.reader.as_str()) {
        return Err(BoardHeroesReject::Reader);
    }
    if !slot_count_ok(value.slots.len()) {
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
    Ok(())
}

/// Check a stored enemy [`BoardHeroes`] value.
pub fn validate_enemy_heroes(value: &BoardHeroes) -> Result<(), BoardHeroesReject> {
    check_fields(value)?;
    let json = serde_json::to_value(value).map_err(|_| BoardHeroesReject::Shape)?;
    validate_enemy_heroes_json(&json)
}

/// Check a JSON payload: allowed keys only, then the same field rules as
/// [`validate_enemy_heroes`]. Slot count is 5 or 6.
pub fn validate_enemy_heroes_json(json: &serde_json::Value) -> Result<(), BoardHeroesReject> {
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
    check_fields(&parsed)
}

/// Keep `value` when it passes [`validate_enemy_heroes`]. On failure log a
/// warning and return `None` so the game is still recorded.
pub fn keep_valid_enemy_heroes(value: Option<BoardHeroes>) -> Option<BoardHeroes> {
    let value = value?;
    match validate_enemy_heroes(&value) {
        Ok(()) => Some(value),
        Err(reason) => {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                reason = %reason,
                "enemy_heroes failed the privacy check and was dropped"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::teammate_heroes::{BOARD_V1, BoardHeroSlot};
    use serde_json::json;

    fn slot(hero: Option<&str>, confidence: f32, reads: u16, frames: u16) -> BoardHeroSlot {
        BoardHeroSlot {
            hero: hero.map(str::to_string),
            confidence,
            reads,
            frames,
        }
    }

    fn valid_5v5() -> BoardHeroes {
        BoardHeroes {
            reader: BOARD_V1.into(),
            slots: vec![
                slot(Some("reinhardt"), 0.91, 2, 2),
                slot(Some("ana"), 0.88, 1, 2),
                slot(None, 0.0, 0, 2),
                slot(Some("kiriko"), 0.77, 2, 2),
                slot(Some("cassidy"), 0.80, 1, 2),
            ],
        }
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
                slot(Some("ana"), 0.81, 1, 1),
            ],
        }
    }

    #[test]
    fn valid_5_and_6_slots_pass() {
        validate_enemy_heroes(&valid_5v5()).unwrap();
        validate_enemy_heroes(&valid_6v6()).unwrap();
        validate_enemy_heroes_json(&serde_json::to_value(valid_5v5()).unwrap()).unwrap();
        validate_enemy_heroes_json(&serde_json::to_value(valid_6v6()).unwrap()).unwrap();
    }

    #[test]
    fn teammate_slot_counts_fail_the_enemy_check() {
        let mut four = valid_5v5();
        four.slots.pop();
        assert_eq!(
            validate_enemy_heroes(&four),
            Err(BoardHeroesReject::SlotCount)
        );
        let mut seven = valid_6v6();
        seven.slots.push(slot(Some("ana"), 0.8, 1, 1));
        assert_eq!(
            validate_enemy_heroes(&seven),
            Err(BoardHeroesReject::SlotCount)
        );
    }

    #[test]
    fn names_battletags_and_extra_keys_fail() {
        let mut named = valid_5v5();
        named.slots[0].hero = Some("Name#1234".into());
        assert_eq!(
            validate_enemy_heroes(&named),
            Err(BoardHeroesReject::HeroKey)
        );
        let mut top = serde_json::to_value(valid_5v5()).unwrap();
        top.as_object_mut()
            .unwrap()
            .insert("name".into(), json!("Player"));
        assert_eq!(
            validate_enemy_heroes_json(&top),
            Err(BoardHeroesReject::ExtraKey)
        );
        let mut slot_name = serde_json::to_value(valid_5v5()).unwrap();
        slot_name["slots"][0]
            .as_object_mut()
            .unwrap()
            .insert("battletag".into(), json!("Name#1234"));
        assert_eq!(
            validate_enemy_heroes_json(&slot_name),
            Err(BoardHeroesReject::ExtraKey)
        );
    }

    #[test]
    fn keep_valid_drops_a_bad_payload() {
        assert!(keep_valid_enemy_heroes(Some(valid_5v5())).is_some());
        let mut bad = valid_5v5();
        bad.slots[0].hero = Some("Name#1234".into());
        assert!(keep_valid_enemy_heroes(Some(bad)).is_none());
        assert!(keep_valid_enemy_heroes(None).is_none());
    }

    #[test]
    fn teammate_privacy_check_is_unchanged() {
        crate::teammate_heroes::validate_board_heroes(&crate::teammate_heroes::BoardHeroes {
            reader: BOARD_V1.into(),
            slots: vec![
                slot(Some("reinhardt"), 0.91, 2, 2),
                slot(Some("ana"), 0.88, 1, 2),
                slot(None, 0.0, 0, 2),
                slot(Some("kiriko"), 0.77, 2, 2),
            ],
        })
        .unwrap();
        assert_eq!(
            crate::teammate_heroes::validate_board_heroes(&valid_6v6()),
            Err(BoardHeroesReject::SlotCount)
        );
    }
}
