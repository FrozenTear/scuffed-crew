//! Last confident own row of the open game, kept on the seed store so a
//! later suspect-row fallback can reuse it.

use crate::*;

/// Last sure row for this capture. A new game, a first board, or a board
/// after an end screen does not inherit the previous game's row.
pub(crate) fn last_sure_row_for_capture(
    store: Option<&Arc<std::sync::Mutex<detect::own_row::SeedStore>>>,
    session_id: &str,
    new_game: bool,
) -> Option<usize> {
    if new_game {
        if let Some(store) = store {
            store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear_confident_row();
        }
        return None;
    }
    store.map(|store| {
        let mut store = store.lock().unwrap_or_else(|e| e.into_inner());
        let session = detect::own_row::game_key(session_id);
        store.open_confident_session(&session);
        store.last_confident_row(&session)
    })?
}

/// Re-read the own row of a split capture without the previous game's last
/// sure row. `None` when the board cannot be measured, so an injected test
/// capture keeps the row it was given.
pub(crate) fn reread_own_row_after_split(
    frame: &image::DynamicImage,
    team_size: usize,
    seeds: &[detect::own_row::Seed],
) -> Option<detect::own_row::OwnRow> {
    let scoreboard = ocr::preprocess::crop_scoreboard(frame);
    detect::hero_portrait::preflight_scoreboard(&scoreboard)
        .0
        .eq(&detect::hero_portrait::ScoreboardPreflight::Ready(
            team_size,
        ))
        .then_some(())?;
    let highlight =
        detect::hero_portrait::resolve_player_row(None, &scoreboard, team_size).map(|row| {
            detect::own_row::Highlight {
                row,
                lead: detect::hero_portrait::player_row_highlight(&scoreboard, team_size)
                    .filter(|(lit, _)| *lit == row)
                    .map_or(0.0, |(_, lead)| lead),
            }
        });
    let portrait_board = if team_size == 5 {
        ocr::preprocess::crop_scoreboard_for(frame, team_size)
    } else {
        scoreboard.clone()
    };
    let heroes = shadow::read_heroes(frame, &portrait_board, team_size);
    let read = detect::own_row::read_own_row_for(
        Some(frame),
        &scoreboard,
        team_size,
        highlight,
        Some(&heroes),
        seeds,
        None,
    );
    Some(read.own)
}

/// Apply a split re-read to the row the stats were already read from.
///
/// The last sure row only changes trust, not which row the seeds named.
/// When the re-read names that same row, its trust replaces the first
/// read. When it names another row, or the board cannot be measured, the
/// stats row stays. A sure row the re-read does not confirm is marked
/// suspect, so the previous game's last sure row cannot keep it sure.
pub(crate) fn apply_split_reread(
    player_row_idx: Option<usize>,
    own_row: Option<detect::own_row::OwnRow>,
    reread: Option<detect::own_row::OwnRow>,
) -> (Option<usize>, Option<detect::own_row::OwnRow>) {
    let Some(reread) = reread else {
        return (player_row_idx, own_row);
    };
    if reread.row == player_row_idx {
        return (reread.row, Some(reread));
    }
    let kept = own_row.map(|mut current| {
        if current.trust == detect::own_row::Trust::Sure {
            current.trust = detect::own_row::Trust::Suspect;
        }
        current
    });
    (player_row_idx, kept)
}

/// Record a [`detect::own_row::Trust::Sure`] row, or clear on a split.
pub(crate) fn remember_confident_own_row(
    store: Option<&Arc<std::sync::Mutex<detect::own_row::SeedStore>>>,
    own_row: Option<detect::own_row::OwnRow>,
    session_id: &str,
    split: bool,
) {
    let Some(store) = store else {
        return;
    };
    let mut store = store.lock().unwrap_or_else(|e| e.into_inner());
    if split {
        store.clear_confident_row();
        return;
    }
    let Some(own) = own_row else {
        return;
    };
    if own.trust == detect::own_row::Trust::Sure
        && let Some(row) = own.row
    {
        store.note_confident_row(&detect::own_row::game_key(session_id), row);
    }
}
