//! Per-game aggregation of Tab board hero reads into `enemy_heroes`.
//!
//! One [`BoardHeroRead`] in, enemy slots out. Takes the Enemy slots and
//! uses the hero only when the slot state is Hero. Names and BattleTags
//! are never read. `best_class` is never copied: on `Unknown` it holds a
//! pre-gate guess. Aggregation matches the teammate rules: last seen hero
//! wins, a non-Hero frame keeps the prior passing hero, and `reads` /
//! `frames` are stored for audit. Section 13.5 is decided: one passing
//! read is enough to save an enemy hero.

use crate::shadow::board_heroes::{BoardHeroRead, BoardSlotRead, BoardTeam};
use crate::teammate_heroes::{BOARD_V1, BoardHeroSlot, BoardHeroes, round_confidence};

/// Running enemy read for one game.
#[derive(Debug, Clone, Default)]
pub struct GameEnemyHeroes {
    pub(crate) team_size: u8,
    pub(crate) slots: Vec<SlotAgg>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SlotAgg {
    pub(crate) hero: Option<String>,
    pub(crate) confidence: f32,
    pub(crate) reads: u16,
    pub(crate) frames: u16,
}

fn fold_slot(agg: &mut SlotAgg, slot: &BoardSlotRead) {
    agg.frames = agg.frames.saturating_add(1);
    if slot.state == crate::shadow::board_heroes::BoardSlotState::Hero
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

impl GameEnemyHeroes {
    /// Fold one board frame into this game. Returns the stored value after
    /// the fold, or `None` when no enemy list can be stored yet.
    ///
    /// The member's own row is not needed: enemy slots are the rows the
    /// board read already marked [`BoardTeam::Enemy`]. A missing own row
    /// skips the teammate list and still stores these slots.
    pub fn push(&mut self, read: &BoardHeroRead) -> Option<BoardHeroes> {
        let team = read.team_size;
        if team != 5 && team != 6 {
            return self.finish();
        }
        if self.slots.is_empty() {
            self.team_size = team;
            self.slots = vec![SlotAgg::default(); usize::from(team)];
        } else if self.team_size != team {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                prev = self.team_size,
                now = team,
                "board hero reader: team size changed, keeping the prior enemy read"
            );
            return self.finish();
        }
        let mut enemies: Vec<&BoardSlotRead> = read
            .slots
            .iter()
            .filter(|s| s.team == BoardTeam::Enemy)
            .collect();
        enemies.sort_by_key(|s| s.row);
        if enemies.len() != self.slots.len() {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                "board hero reader: enemy slot count mismatch, keeping the prior read"
            );
            return self.finish();
        }
        for (agg, slot) in self.slots.iter_mut().zip(enemies) {
            fold_slot(agg, slot);
        }
        self.finish()
    }

    /// Stored field for this game. `None` when no board frame produced an
    /// enemy list.
    pub fn finish(&self) -> Option<BoardHeroes> {
        if self.slots.is_empty() {
            return None;
        }
        let n = self.slots.len();
        if n != crate::enemy_heroes::ENEMY_SLOTS_5V5 && n != crate::enemy_heroes::ENEMY_SLOTS_6V6 {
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
        crate::enemy_heroes::keep_valid_enemy_heroes(Some(BoardHeroes {
            reader: BOARD_V1.to_string(),
            slots,
        }))
    }

    /// A finished aggregation with these stored slots. Used when a test
    /// needs a known `enemy_heroes` value without reading a board.
    pub fn from_stored(heroes: &BoardHeroes) -> Self {
        Self {
            team_size: heroes.slots.len() as u8,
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shadow::board_heroes::{BOARD_HERO_RECOGNIZER_ID, BoardSlotRead, BoardSlotState};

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

    fn own_fill(team_size: u8) -> Vec<BoardSlotRead> {
        (1..=team_size)
            .map(|row| {
                slot(
                    BoardTeam::Own,
                    row,
                    BoardSlotState::Hero,
                    Some("lucio"),
                    0.91,
                    "lucio",
                )
            })
            .collect()
    }

    fn board(team_size: u8, enemy: &[BoardSlotRead]) -> BoardHeroRead {
        let mut slots = own_fill(team_size);
        slots.extend(enemy.iter().cloned());
        BoardHeroRead {
            reader: BOARD_HERO_RECOGNIZER_ID,
            team_size,
            pack: "heroes-v2".into(),
            fit_score: 0.95,
            slots,
        }
    }

    fn enemy_heroes(keys: &[&str]) -> Vec<BoardSlotRead> {
        keys.iter()
            .enumerate()
            .map(|(i, k)| {
                slot(
                    BoardTeam::Enemy,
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
    fn five_v_five_keeps_five_enemy_slots() {
        let read = board(
            5,
            &enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]),
        );
        let mut game = GameEnemyHeroes::default();
        let out = game.push(&read).expect("stored");
        assert_eq!(out.reader, BOARD_V1);
        assert_eq!(out.slots.len(), 5);
        let keys: Vec<_> = out.slot_heroes().map(|h| h.map(str::to_string)).collect();
        assert_eq!(
            keys,
            [
                Some("reinhardt".into()),
                Some("ana".into()),
                Some("kiriko".into()),
                Some("cassidy".into()),
                Some("mercy".into())
            ]
        );
        assert!(out.slots.iter().all(|s| s.frames == 1 && s.reads == 1));
        crate::enemy_heroes::validate_enemy_heroes(&out).unwrap();
    }

    #[test]
    fn six_v_six_keeps_six_enemy_slots() {
        let read = board(
            6,
            &enemy_heroes(&["dva", "soldier-76", "cassidy", "lucio", "mercy", "ana"]),
        );
        let mut game = GameEnemyHeroes::default();
        let out = game.push(&read).expect("stored");
        assert_eq!(out.slots.len(), 6);
        assert_eq!(out.slots[5].hero.as_deref(), Some("ana"));
        crate::enemy_heroes::validate_enemy_heroes(&out).unwrap();
    }

    #[test]
    fn non_hero_states_are_ignored_and_keep_a_prior_passing_hero() {
        let first = board(
            5,
            &enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]),
        );
        let later_enemy = vec![
            slot(
                BoardTeam::Enemy,
                1,
                BoardSlotState::Skull,
                None,
                0.7,
                "skull",
            ),
            slot(
                BoardTeam::Enemy,
                2,
                BoardSlotState::Unknown,
                None,
                0.4,
                "pharah",
            ),
            slot(
                BoardTeam::Enemy,
                3,
                BoardSlotState::Placeholder,
                None,
                0.8,
                "placeholder",
            ),
            slot(
                BoardTeam::Enemy,
                4,
                BoardSlotState::Empty,
                None,
                0.5,
                "empty",
            ),
            slot(
                BoardTeam::Enemy,
                5,
                BoardSlotState::Hero,
                Some("mercy"),
                0.91,
                "mercy",
            ),
        ];
        let later = board(5, &later_enemy);
        let mut game = GameEnemyHeroes::default();
        game.push(&first);
        let out = game.push(&later).unwrap();
        assert_eq!(out.slots[0].hero.as_deref(), Some("reinhardt"));
        assert_eq!(out.slots[1].hero.as_deref(), Some("ana"));
        assert_eq!(out.slots[2].hero.as_deref(), Some("kiriko"));
        assert_eq!(out.slots[3].hero.as_deref(), Some("cassidy"));
        assert_eq!(out.slots[4].hero.as_deref(), Some("mercy"));
        assert_eq!(out.slots[0].frames, 2);
        assert_eq!(out.slots[0].reads, 1);
        assert_eq!(out.slots[4].reads, 2);
    }

    #[test]
    fn a_hero_on_a_non_hero_state_is_not_stored() {
        let enemy = vec![
            slot(
                BoardTeam::Enemy,
                1,
                BoardSlotState::Unknown,
                Some("ana"),
                0.9,
                "ana",
            ),
            slot(
                BoardTeam::Enemy,
                2,
                BoardSlotState::Skull,
                Some("kiriko"),
                0.9,
                "kiriko",
            ),
            slot(
                BoardTeam::Enemy,
                3,
                BoardSlotState::Hero,
                Some("cassidy"),
                0.91,
                "cassidy",
            ),
            slot(
                BoardTeam::Enemy,
                4,
                BoardSlotState::Hero,
                Some("mercy"),
                0.91,
                "mercy",
            ),
            slot(
                BoardTeam::Enemy,
                5,
                BoardSlotState::Hero,
                Some("lucio"),
                0.91,
                "lucio",
            ),
        ];
        let read = board(5, &enemy);
        let mut game = GameEnemyHeroes::default();
        let out = game.push(&read).unwrap();
        assert!(out.slots[0].hero.is_none());
        assert!(out.slots[1].hero.is_none());
        assert_eq!(out.slots[2].hero.as_deref(), Some("cassidy"));
    }

    #[test]
    fn unread_slot_stays_none_when_no_frame_passed() {
        let mut enemy = enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]);
        enemy[1] = slot(
            BoardTeam::Enemy,
            2,
            BoardSlotState::Empty,
            None,
            0.5,
            "empty",
        );
        let read = board(5, &enemy);
        let mut game = GameEnemyHeroes::default();
        let out = game.push(&read).unwrap();
        assert!(out.slots[1].hero.is_none());
        assert_eq!(out.slots[1].confidence, 0.0);
        assert_eq!(out.slots[1].reads, 0);
        assert_eq!(out.slots[1].frames, 1);
    }

    #[test]
    fn mid_game_swap_last_seen_hero_wins() {
        let first = board(
            5,
            &enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]),
        );
        let swapped = board(
            5,
            &enemy_heroes(&["reinhardt", "winston", "kiriko", "cassidy", "mercy"]),
        );
        let mut game = GameEnemyHeroes::default();
        game.push(&first);
        let out = game.push(&swapped).unwrap();
        assert_eq!(out.slots[1].hero.as_deref(), Some("winston"));
        assert_eq!(out.slots[1].reads, 1);
        assert_eq!(out.slots[1].frames, 2);
        assert_eq!(out.slots[0].reads, 2);
    }

    #[test]
    fn one_passing_frame_is_enough() {
        let read = board(
            5,
            &enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]),
        );
        let mut game = GameEnemyHeroes::default();
        let out = game.push(&read).expect("stored");
        assert!(out.slots.iter().all(|s| s.reads == 1 && s.hero.is_some()));
    }

    #[test]
    fn best_class_is_never_copied_into_the_stored_field() {
        let mut enemy = enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]);
        enemy[1] = slot(
            BoardTeam::Enemy,
            2,
            BoardSlotState::Unknown,
            None,
            0.5,
            "Name#1234",
        );
        let read = board(5, &enemy);
        let mut game = GameEnemyHeroes::default();
        let out = game.push(&read).unwrap();
        let json = serde_json::to_value(&out).unwrap();
        let text = json.to_string();
        assert!(!text.contains("best_class"), "{text}");
        assert!(!text.contains("Name#1234"), "{text}");
        crate::enemy_heroes::validate_enemy_heroes_json(&json).unwrap();
    }

    #[test]
    fn own_team_slots_are_not_stored_as_enemy_heroes() {
        let read = board(
            5,
            &enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]),
        );
        let mut game = GameEnemyHeroes::default();
        let out = game.push(&read).unwrap();
        assert!(out.slots.iter().all(|s| s.hero.as_deref() != Some("lucio")));
    }

    #[test]
    fn missing_own_row_still_stores_enemy_slots() {
        // Teammate aggregation skips a frame whose own row cannot be found.
        // Enemy slots stay labelled Enemy on that same board read, so they
        // are still stored.
        let read = board(
            5,
            &enemy_heroes(&["reinhardt", "ana", "kiriko", "cassidy", "mercy"]),
        );
        let mut teammates = crate::board_heroes_game::GameBoardHeroes::default();
        assert!(teammates.push(&read, None, None).is_none());
        assert!(teammates.own_row_missed());

        let mut enemies = GameEnemyHeroes::default();
        let out = enemies.push(&read).expect("enemy slots stored");
        assert_eq!(out.slots.len(), 5);
        assert_eq!(out.slots[0].hero.as_deref(), Some("reinhardt"));
        assert_eq!(out.slots[4].hero.as_deref(), Some("mercy"));
        crate::enemy_heroes::validate_enemy_heroes(&out).unwrap();
        assert!(
            read.slots
                .iter()
                .filter(|s| s.team == BoardTeam::Enemy)
                .count()
                == 5
        );
    }
}
