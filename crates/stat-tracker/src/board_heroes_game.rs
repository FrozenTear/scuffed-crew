//! Per-game aggregation of Tab board hero reads into `teammate_heroes`.
//!
//! One [`BoardHeroRead`] in, teammate slots out. The member's own row is
//! left out by matching the own hero or by the own-row index. Names and
//! BattleTags are never read. `best_class` is never copied: on `Unknown` it
//! holds a pre-gate guess.

use crate::shadow::board_heroes::{BoardHeroRead, BoardSlotRead, BoardSlotState, BoardTeam};
use crate::teammate_heroes::{
    BOARD_V1, BoardHeroSlot, BoardHeroes, TEAMMATE_SLOTS_5V5, TEAMMATE_SLOTS_6V6, round_confidence,
};

/// Running teammate read for one game.
#[derive(Debug, Clone, Default)]
pub struct GameBoardHeroes {
    pub(crate) team_size: u8,
    pub(crate) slots: Vec<SlotAgg>,
    pub(crate) own_row_missed: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SlotAgg {
    pub(crate) hero: Option<String>,
    pub(crate) confidence: f32,
    pub(crate) reads: u16,
    pub(crate) frames: u16,
}

/// Own-row index in the own-team block (0-based), without reading names.
///
/// Prefer a unique match of `own_hero` against own-team slots that passed
/// as a hero. Else use `own_row_idx` when it names an own-team row. `None`
/// when the own row cannot be identified cleanly.
pub fn own_row_index(
    read: &BoardHeroRead,
    own_hero: Option<&str>,
    own_row_idx: Option<usize>,
) -> Option<usize> {
    let team = usize::from(read.team_size);
    if team != 5 && team != 6 {
        return None;
    }
    if let Some(hero) = own_hero.and_then(scuffed_types::hero_key) {
        let hits: Vec<usize> = read
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.team == BoardTeam::Own)
            .filter(|(_, s)| s.state == BoardSlotState::Hero)
            .filter(|(_, s)| {
                s.hero
                    .as_deref()
                    .and_then(scuffed_types::hero_key)
                    .is_some_and(|k| k == hero)
            })
            .map(|(i, _)| i)
            .collect();
        if hits.len() == 1 {
            return Some(hits[0]);
        }
        if hits.len() > 1 {
            return own_row_idx.filter(|&i| i < team);
        }
    }
    own_row_idx.filter(|&i| i < team)
}

impl GameBoardHeroes {
    /// Fold one board frame into this game. Returns the stored value after
    /// the fold, or `None` when no teammate list can be stored yet.
    ///
    /// A frame whose own row cannot be identified is skipped: a prior valid
    /// read is kept, and nothing is fabricated.
    pub fn push(
        &mut self,
        read: &BoardHeroRead,
        own_hero: Option<&str>,
        own_row_idx: Option<usize>,
    ) -> Option<BoardHeroes> {
        let Some(own) = own_row_index(read, own_hero, own_row_idx) else {
            self.own_row_missed = true;
            tracing::warn!(
                target: "scuffed_stat_tracker",
                "board hero reader: own row not identified, teammate list not updated"
            );
            return self.finish();
        };
        let team = read.team_size;
        if team != 5 && team != 6 {
            return self.finish();
        }
        if self.slots.is_empty() {
            self.team_size = team;
            self.slots = vec![SlotAgg::default(); usize::from(team) - 1];
        } else if self.team_size != team {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                prev = self.team_size,
                now = team,
                "board hero reader: team size changed, keeping the prior teammate read"
            );
            return self.finish();
        }
        let teammates: Vec<&BoardSlotRead> = read
            .slots
            .iter()
            .filter(|s| s.team == BoardTeam::Own)
            .enumerate()
            .filter(|(i, _)| *i != own)
            .map(|(_, s)| s)
            .collect();
        if teammates.len() != self.slots.len() {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                "board hero reader: teammate slot count mismatch, keeping the prior read"
            );
            return self.finish();
        }
        for (agg, slot) in self.slots.iter_mut().zip(teammates) {
            agg.frames = agg.frames.saturating_add(1);
            if slot.state == BoardSlotState::Hero
                && let Some(key) = slot.hero.as_deref().and_then(scuffed_types::hero_key)
            {
                if agg.hero.as_deref() == Some(key) {
                    agg.reads = agg.reads.saturating_add(1);
                } else {
                    agg.hero = Some(key.to_string());
                    agg.reads = 1;
                }
                agg.confidence = round_confidence(slot.confidence);
            }
        }
        self.finish()
    }

    /// Stored field for this game. `None` when no board frame produced a
    /// teammate list.
    pub fn finish(&self) -> Option<BoardHeroes> {
        if self.slots.is_empty() {
            return None;
        }
        let n = self.slots.len();
        if n != TEAMMATE_SLOTS_5V5 && n != TEAMMATE_SLOTS_6V6 {
            return None;
        }
        let slots = self
            .slots
            .iter()
            .map(|s| BoardHeroSlot {
                hero: s.hero.clone(),
                confidence: if s.hero.is_some() { s.confidence } else { 0.0 },
                reads: if s.hero.is_some() { s.reads } else { 0 },
                frames: s.frames,
            })
            .collect();
        crate::teammate_heroes::keep_valid_teammate_heroes(Some(BoardHeroes {
            reader: BOARD_V1.to_string(),
            slots,
        }))
    }

    /// True when a frame was skipped because the own row was missing.
    pub fn own_row_missed(&self) -> bool {
        self.own_row_missed
    }

    /// A finished aggregation with these stored slots. Used when a test
    /// needs a known `teammate_heroes` value without reading a board.
    pub fn from_stored(heroes: &BoardHeroes) -> Self {
        Self {
            team_size: (heroes.slots.len() as u8) + 1,
            slots: heroes
                .slots
                .iter()
                .map(|s| SlotAgg {
                    hero: s.hero.clone(),
                    confidence: s.confidence,
                    reads: s.reads,
                    frames: s.frames,
                })
                .collect(),
            own_row_missed: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shadow::board_heroes::{BOARD_HERO_RECOGNIZER_ID, BoardSlotRead};

    fn slot(
        team: BoardTeam,
        row: u8,
        state: BoardSlotState,
        hero: Option<&str>,
        confidence: f32,
        best_class: &str,
    ) -> BoardSlotRead {
        BoardSlotRead {
            team,
            row,
            hero: hero.map(str::to_string),
            state,
            confidence,
            lead: 0.2,
            best_class: best_class.into(),
        }
    }

    fn board(team_size: u8, own: &[BoardSlotRead], enemy_n: u8) -> BoardHeroRead {
        let mut slots = own.to_vec();
        for row in 1..=enemy_n {
            slots.push(slot(
                BoardTeam::Enemy,
                row,
                BoardSlotState::Hero,
                Some("ana"),
                0.9,
                "ana",
            ));
        }
        BoardHeroRead {
            reader: BOARD_HERO_RECOGNIZER_ID,
            team_size,
            pack: "heroes-v2".into(),
            fit_score: 0.95,
            slots,
        }
    }

    fn own_heroes(keys: &[&str]) -> Vec<BoardSlotRead> {
        keys.iter()
            .enumerate()
            .map(|(i, k)| {
                slot(
                    BoardTeam::Own,
                    (i + 1) as u8,
                    BoardSlotState::Hero,
                    Some(*k),
                    0.91,
                    k,
                )
            })
            .collect()
    }

    #[test]
    fn five_v_five_excludes_own_row_and_keeps_four_slots() {
        let read = board(
            5,
            &own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]),
            5,
        );
        let mut game = GameBoardHeroes::default();
        let out = game.push(&read, Some("cassidy"), None).expect("stored");
        assert_eq!(out.reader, BOARD_V1);
        assert_eq!(out.slots.len(), 4);
        let keys: Vec<_> = out.slot_heroes().map(|h| h.map(str::to_string)).collect();
        assert_eq!(
            keys,
            [
                Some("lucio".into()),
                Some("reinhardt".into()),
                Some("ana".into()),
                Some("kiriko".into())
            ]
        );
        assert!(out.slots.iter().all(|s| s.frames == 1 && s.reads == 1));
        crate::teammate_heroes::validate_board_heroes(&out).unwrap();
    }

    #[test]
    fn ambiguous_own_hero_falls_back_to_own_row_idx() {
        let read = board(
            5,
            &own_heroes(&["ana", "ana", "kiriko", "lucio", "mercy"]),
            5,
        );
        assert_eq!(own_row_index(&read, Some("ana"), Some(1)), Some(1));
        assert_eq!(own_row_index(&read, Some("ana"), None), None);
    }

    #[test]
    fn six_v_six_has_five_teammate_slots() {
        let read = board(
            6,
            &own_heroes(&["dva", "soldier-76", "cassidy", "lucio", "mercy", "ana"]),
            6,
        );
        let mut game = GameBoardHeroes::default();
        let out = game.push(&read, Some("D.Va"), Some(0)).expect("stored");
        assert_eq!(out.slots.len(), 5);
        assert_eq!(out.slots[0].hero.as_deref(), Some("soldier-76"));
        crate::teammate_heroes::validate_board_heroes(&out).unwrap();
    }

    #[test]
    fn mid_game_swap_last_seen_hero_wins() {
        let first = board(
            5,
            &own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]),
            5,
        );
        let swapped = board(
            5,
            &own_heroes(&["lucio", "winston", "ana", "kiriko", "cassidy"]),
            5,
        );
        let mut game = GameBoardHeroes::default();
        game.push(&first, Some("cassidy"), None);
        let out = game.push(&swapped, Some("cassidy"), None).unwrap();
        assert_eq!(out.slots[1].hero.as_deref(), Some("winston"));
        assert_eq!(out.slots[1].reads, 1);
        assert_eq!(out.slots[1].frames, 2);
        assert_eq!(out.slots[0].hero.as_deref(), Some("lucio"));
        assert_eq!(out.slots[0].reads, 2);
    }

    #[test]
    fn skull_unknown_placeholder_empty_keep_prior_passing_hero() {
        let first = board(
            5,
            &own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]),
            5,
        );
        let mut later_own = own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]);
        later_own[1] = slot(BoardTeam::Own, 2, BoardSlotState::Skull, None, 0.7, "skull");
        later_own[2] = slot(
            BoardTeam::Own,
            3,
            BoardSlotState::Unknown,
            None,
            0.4,
            "pharah",
        );
        later_own[3] = slot(
            BoardTeam::Own,
            4,
            BoardSlotState::Placeholder,
            None,
            0.8,
            "placeholder",
        );
        let later = board(5, &later_own, 5);
        let mut game = GameBoardHeroes::default();
        game.push(&first, Some("cassidy"), None);
        let out = game.push(&later, Some("cassidy"), None).unwrap();
        assert_eq!(out.slots[1].hero.as_deref(), Some("reinhardt"));
        assert_eq!(out.slots[2].hero.as_deref(), Some("ana"));
        assert_eq!(out.slots[3].hero.as_deref(), Some("kiriko"));
        assert_eq!(out.slots[1].frames, 2);
        assert_eq!(out.slots[1].reads, 1);
    }

    #[test]
    fn unread_slot_stays_none_when_no_frame_passed() {
        let mut own = own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]);
        own[1] = slot(BoardTeam::Own, 2, BoardSlotState::Empty, None, 0.5, "empty");
        let read = board(5, &own, 5);
        let mut game = GameBoardHeroes::default();
        let out = game.push(&read, Some("cassidy"), None).unwrap();
        assert!(out.slots[1].hero.is_none());
        assert_eq!(out.slots[1].confidence, 0.0);
        assert_eq!(out.slots[1].reads, 0);
        assert_eq!(out.slots[1].frames, 1);
    }

    #[test]
    fn missing_own_row_does_not_fabricate_a_list() {
        let read = board(
            5,
            &own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]),
            5,
        );
        let mut game = GameBoardHeroes::default();
        assert!(game.push(&read, None, None).is_none());
        assert!(game.own_row_missed());
        // A later clean frame can still store.
        let out = game.push(&read, Some("cassidy"), None).unwrap();
        assert_eq!(out.slots.len(), 4);
    }

    #[test]
    fn missing_own_row_keeps_a_prior_valid_read() {
        let read = board(
            5,
            &own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]),
            5,
        );
        let mut game = GameBoardHeroes::default();
        let first = game.push(&read, Some("cassidy"), None).unwrap();
        let kept = game.push(&read, None, None).unwrap();
        assert_eq!(first, kept);
    }

    #[test]
    fn own_row_index_is_used_when_hero_match_is_absent() {
        let mut own = own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]);
        own[4] = slot(BoardTeam::Own, 5, BoardSlotState::Skull, None, 0.7, "skull");
        let read = board(5, &own, 5);
        assert_eq!(own_row_index(&read, Some("cassidy"), Some(4)), Some(4));
        let mut game = GameBoardHeroes::default();
        let out = game.push(&read, Some("cassidy"), Some(4)).unwrap();
        assert_eq!(out.slots.len(), 4);
        assert_eq!(out.slots[0].hero.as_deref(), Some("lucio"));
    }

    #[test]
    fn best_class_is_never_copied_into_the_stored_field() {
        let mut own = own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]);
        own[1] = slot(
            BoardTeam::Own,
            2,
            BoardSlotState::Unknown,
            None,
            0.5,
            "Name#1234",
        );
        let read = board(5, &own, 5);
        let mut game = GameBoardHeroes::default();
        let out = game.push(&read, Some("cassidy"), None).unwrap();
        let json = serde_json::to_value(&out).unwrap();
        let text = json.to_string();
        assert!(!text.contains("best_class"), "{text}");
        assert!(!text.contains("Name#1234"), "{text}");
        assert!(!text.contains("skull"), "{text}");
        crate::teammate_heroes::validate_board_heroes_json(&json).unwrap();
    }

    #[test]
    fn confidence_is_rounded_to_two_decimals() {
        let mut own = own_heroes(&["lucio", "reinhardt", "ana", "kiriko", "cassidy"]);
        own[0].confidence = 0.916;
        let read = board(5, &own, 5);
        let mut game = GameBoardHeroes::default();
        let out = game.push(&read, Some("cassidy"), None).unwrap();
        assert_eq!(out.slots[0].confidence, 0.92);
    }
}
