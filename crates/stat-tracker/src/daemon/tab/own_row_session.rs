//! Last confident own row of the open game, kept on the seed store so a
//! later suspect-row fallback can reuse it, and what a split drops when its
//! row was sure only by that.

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

/// The own-row verdict after a split may lower trust. A sure row whose
/// stats were stored as suspect is suspect here too. Trust is never raised.
pub(crate) fn own_row_for_storage(
    own_row: Option<detect::own_row::OwnRow>,
    stats_suspect: bool,
) -> Option<detect::own_row::OwnRow> {
    own_row.map(|mut own| {
        if stats_suspect && own.trust == detect::own_row::Trust::Sure {
            own.trust = detect::own_row::Trust::Suspect;
        }
        own
    })
}

/// A split whose row was sure only by the previous game's last sure row: the
/// row may be a teammate's, so its icon and portrait name no hero for the new
/// game. A hero the career panel names stays. Otherwise the hero is the one
/// held `before` this Tab, with no authority.
pub(crate) fn drop_row_hero_on_split(
    panel: Option<&shadow::heroes::PanelRead>,
    before: &HeroAuthState,
    pack_hero: &mut Option<String>,
    parsed: &mut storage::PersonalMatch,
    source: &mut HeroSource,
    hero_auth: &mut HeroAuthState,
) {
    if pack_hero.is_some() && panel.and_then(|read| read.accepted()) == pack_hero.as_deref() {
        return;
    }
    *pack_hero = None;
    (parsed.hero, *source, *hero_auth) =
        hero_auth::resolve_hero_new_reader(None, None, before, parse::canonical_hero);
    parsed.role = parse::guess_role_public(&parsed.hero);
    tracing::info!(
        target: "scuffed_stat_tracker",
        hero = %parsed.hero,
        "split on an unsure own row: its hero is not taken for the new game"
    );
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
