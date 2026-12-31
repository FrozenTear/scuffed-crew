//! Tests of `carry_member_edits`: what a member's edit made during a game
//! does to the rows stored after it, in what the game shows and uploads.

use chrono::{Duration, Utc};
use scuffed_types::api::StatsUploadEntry;

use super::tests::snap;
use super::*;

/// A board of game "s1", captured `secs` from now. An edit is made now.
fn board(secs: i64, hero: &str, damage: u32) -> PersonalMatch {
    let mut m = snap("s1", 10);
    m.hero = hero.into();
    m.role = crate::parse::guess_role_public(hero);
    m.map_name = "Ilios".into();
    m.game_mode = "Control".into();
    m.damage = damage;
    m.deaths = 3;
    m.outcome_source = Some(crate::model::OUTCOME_SOURCE_END_TITLE.into());
    m.played_at = SurrealDatetime::from(Utc::now() + Duration::seconds(secs));
    m
}

fn unsure(mut m: PersonalMatch, names: &[&str]) -> PersonalMatch {
    m.suspect_fields = names.iter().map(|s| s.to_string()).collect();
    m
}

async fn open() -> (tempfile::TempDir, LocalStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalStore::open(dir.path()).await.unwrap();
    (dir, store)
}

/// Store a row the way a capture does, hero timeline included.
async fn add(store: &LocalStore, row: PersonalMatch) {
    append_match_log(&store.data_dir, &row);
    store.insert_match(row).await.unwrap();
    store.refresh_session_hero_timeline("s1").await.unwrap();
}

fn damage(v: u32) -> MatchEdit {
    MatchEdit {
        damage: Some(v),
        ..MatchEdit::default()
    }
}

fn hero(name: &str) -> MatchEdit {
    MatchEdit {
        hero: Some(name.into()),
        ..MatchEdit::default()
    }
}

async fn newest(store: &LocalStore) -> PersonalMatch {
    let mut rows = store.get_session_snapshots("s1").await.unwrap();
    rows.pop().unwrap()
}

/// The one entry the next upload sends for "s1".
async fn uploaded(store: &LocalStore) -> StatsUploadEntry {
    let mut queued = store.get_unsynced().await.unwrap();
    queued.reverse();
    let body = crate::sync::upload_request(&latest_per_game(queued), &[]);
    assert_eq!(body.matches.len(), 1);
    (*body.matches[0]).clone()
}

#[tokio::test]
async fn a_later_sure_read_replaces_an_edited_stat() {
    let (_dir, store) = open().await;
    add(&store, board(-60, "Ana", 9000)).await;
    let edit = MatchEdit {
        deaths: Some(2),
        ..damage(5000)
    };
    store.edit_match("s1", &edit).await.unwrap();

    // Damage is sure, deaths is not: each stat is on its own.
    add(&store, unsure(board(60, "Ana", 5600), &["d"])).await;
    let row = newest(&store).await;
    assert_eq!(row.corrected_damage, None);
    assert_eq!(row.edited_fields, ["deaths"]);
    assert!(row.edited_at.is_some() && row.suspect_fields.is_empty());
    let sent = uploaded(&store).await;
    assert_eq!((sent.damage, sent.deaths, sent.edited), (5600, 2, true));

    // Every read is sure and new: the game is not an edited one any more.
    let mut all_sure = board(120, "Ana", 6000);
    all_sure.deaths = 4;
    add(&store, all_sure).await;
    let sent = uploaded(&store).await;
    assert_eq!((sent.damage, sent.deaths, sent.edited), (6000, 4, false));

    // An unsure read later does not bring the old edit back.
    add(&store, unsure(board(180, "Ana", 6000), &["dmg", "d"])).await;
    let sent = uploaded(&store).await;
    assert_eq!((sent.damage, sent.deaths, sent.edited), (6000, 3, false));
}

#[tokio::test]
async fn an_unsure_read_or_the_same_misread_keeps_an_edited_stat() {
    let (dir, store) = open().await;
    add(&store, board(-60, "Ana", 9000)).await;
    store.edit_match("s1", &damage(5000)).await.unwrap();
    for row in [
        board(60, "Ana", 9000),
        board(120, "Ana", 9000),
        unsure(board(180, "Ana", 9100), &["dmg", "h"]),
        unsure(board(240, "Ana", 9100), &["r0.dmg"]),
    ] {
        let read = row.damage;
        add(&store, row).await;
        let row = newest(&store).await;
        assert_eq!(row.damage, read, "the read stays as read");
        assert_eq!(row.edited_fields, ["damage"]);
        assert!(!row.suspect_fields.iter().any(|f| f.contains("dmg")));
        let sent = uploaded(&store).await;
        assert_eq!((sent.damage, sent.edited), (5000, true));
        let logged = read_match_log(dir.path());
        assert_eq!(logged.last().unwrap().corrected_damage, Some(5000));
    }
}

#[tokio::test]
async fn a_hero_swap_after_a_pick_shows_both_heroes() {
    // The pick fixes a misread, or a hero that was not read at all.
    for read in ["Zarya", "Unknown"] {
        let (_dir, store) = open().await;
        add(&store, board(-60, read, 100)).await;
        store.edit_match("s1", &hero("Junker Queen")).await.unwrap();
        add(&store, board(60, read, 200)).await;
        add(&store, board(120, "Wrecking Ball", 300)).await;

        let row = newest(&store).await;
        assert!(row.corrected_hero.is_none() && !row.is_edited());
        let played: Vec<_> = row
            .heroes_played
            .iter()
            .map(|s| (s.hero.as_str(), s.role.as_str(), s.snapshots))
            .collect();
        assert_eq!(
            played,
            [("Junker Queen", "Tank", 2), ("Wrecking Ball", "Tank", 1)]
        );
        // One board is not a confirmed swap yet; three outvote the pick.
        assert_eq!(uploaded(&store).await.hero, "Junker Queen");
        add(&store, board(180, "Wrecking Ball", 400)).await;
        add(&store, board(240, "Wrecking Ball", 500)).await;
        let sent = uploaded(&store).await;
        assert_eq!((sent.hero.as_str(), sent.edited), ("Wrecking Ball", false));

        let dismiss = SEGMENT_DISMISS;
        store.resolve_hero_segment("s1", 1, dismiss).await.unwrap();
        add(&store, board(300, "Wrecking Ball", 600)).await;
        assert_eq!(uploaded(&store).await.hero, "Junker Queen");
    }
}

/// "Hero xN" of each run on the newest row, with "!" on a dismissed one.
async fn runs(store: &LocalStore) -> Vec<String> {
    let row = newest(store).await;
    let runs = row.heroes_played.iter().map(|s| {
        let mark = if s.is_dismissed() { "!" } else { "" };
        format!("{} x{}{mark}", s.hero, s.snapshots)
    });
    runs.collect()
}

/// A stored decision is by run number. A pick and a swap after it do not
/// move the runs, so a misread dismissed earlier never dismisses the swap.
#[tokio::test]
async fn a_run_dismissed_before_a_pick_does_not_dismiss_the_swap() {
    let (_dir, store) = open().await;
    for (secs, read) in [(-90, "Zarya"), (-80, "Zarya"), (-70, "Sigma")] {
        add(&store, board(secs, read, 100)).await;
    }
    let dismiss = SEGMENT_DISMISS;
    store.resolve_hero_segment("s1", 1, dismiss).await.unwrap();
    store.edit_match("s1", &hero("Junker Queen")).await.unwrap();
    for secs in [60, 120, 180] {
        add(&store, board(secs, "Wrecking Ball", 200)).await;
    }
    assert_eq!(
        runs(&store).await,
        ["Junker Queen x2", "Junker Queen x1!", "Wrecking Ball x3"]
    );
    assert_eq!(uploaded(&store).await.hero, "Wrecking Ball");
}

/// Two misreads picked over are the same hero, so they count as one.
#[tokio::test]
async fn a_pick_over_two_misreads_is_not_an_unconfirmed_hero() {
    let (_dir, store) = open().await;
    add(&store, board(-60, "Zarya", 100)).await;
    add(&store, board(-50, "Sigma", 100)).await;
    store.edit_match("s1", &hero("Junker Queen")).await.unwrap();
    add(&store, board(60, "Wrecking Ball", 200)).await;
    let row = newest(&store).await;
    let confirmed: Vec<_> = row.heroes_played.iter().map(|s| s.confirmed).collect();
    assert_eq!(confirmed, [true, true, false]);
    assert_eq!(uploaded(&store).await.hero, "Junker Queen");
}

/// One sure read of another hero (the spectated one, or a real swap and
/// back) does not bring back the misread the member fixed.
#[tokio::test]
async fn the_corrected_misread_after_a_swap_counts_as_the_pick() {
    let (_dir, store) = open().await;
    add(&store, board(-60, "Ana", 100)).await;
    store.edit_match("s1", &hero("Reinhardt")).await.unwrap();
    add(&store, board(60, "Mercy", 200)).await;
    for secs in [120, 180, 240] {
        add(&store, board(secs, "Ana", 300)).await;
    }
    assert_eq!(
        runs(&store).await,
        ["Reinhardt x1", "Mercy x1", "Reinhardt x3"]
    );
    let sent = uploaded(&store).await;
    assert_eq!((&*sent.hero, &*sent.role), ("Reinhardt", "Tank"));
}

#[tokio::test]
async fn a_hero_pick_stays_until_another_hero_is_read_for_sure() {
    let (_dir, store) = open().await;
    add(&store, board(-60, "Ana", 100)).await;
    store.edit_match("s1", &hero("Reinhardt")).await.unwrap();
    for row in [
        board(60, "Ana", 200),
        unsure(board(120, "Mercy", 300), &["hero"]),
        board(180, "Unknown", 400),
    ] {
        add(&store, row).await;
        let row = newest(&store).await;
        assert_eq!(row.edited_fields, ["hero", "role"]);
        assert!(row.suspect_fields.is_empty());
        let sent = uploaded(&store).await;
        assert_eq!((&*sent.hero, &*sent.role), ("Reinhardt", "Tank"));
        assert!(sent.edited);
    }
    // The picked hero's role goes with the pick.
    add(&store, board(240, "Genji", 500)).await;
    let row = newest(&store).await;
    assert_eq!((row.corrected_hero, row.corrected_role), (None, None));
    assert_eq!(row.heroes_played.last().unwrap().role, "Damage");
}

#[tokio::test]
async fn a_role_edited_alone_the_map_and_the_result_stay() {
    let (_dir, store) = open().await;
    add(&store, board(-60, "Ana", 100)).await;
    let edit = MatchEdit {
        role: Some("Damage".into()),
        map_name: Some("King's Row".into()),
        outcome: Some("defeat".into()),
        ..MatchEdit::default()
    };
    store.edit_match("s1", &edit).await.unwrap();
    add(&store, board(60, "Mercy", 200)).await;
    let mut next = board(120, "Mercy", 300);
    next.map_name = "Busan".into();
    add(&store, next).await;
    // The map read under the edit changes; its mode is the member's.
    store.set_session_map("s1", "Nepal").await.unwrap();

    let row = newest(&store).await;
    assert_eq!((&*row.map_name, &*row.outcome), ("Nepal", "victory"));
    assert!(row.has_member_map_edit());
    let sent = uploaded(&store).await;
    assert_eq!(
        (&*sent.map_name, &*sent.game_mode),
        ("King's Row", "Hybrid")
    );
    assert_eq!((&*sent.role, &*sent.outcome), ("Damage", "defeat"));
    assert!(sent.edited);
}

/// The result set in the app is on the session and its rows. A later board
/// with no result, and one with another, keep it.
#[tokio::test]
async fn a_result_the_member_set_stays() {
    let (_dir, store) = open().await;
    let session = super::tests::session_row("s1", "unknown");
    store.create_session(&session).await.unwrap();
    add(&store, board(-60, "Ana", 100)).await;
    store.set_member_outcome("s1", "defeat").await.unwrap();
    let mut unread = board(60, "Ana", 200);
    (unread.outcome, unread.outcome_source) = ("unknown".into(), None);
    for row in [unread, board(120, "Ana", 300)] {
        add(&store, row).await;
        let sent = uploaded(&store).await;
        assert_eq!((&*sent.outcome, sent.edited), ("defeat", true));
    }
}

/// The common case: the edit is made after the last board was captured.
#[tokio::test]
async fn a_board_captured_before_the_edit_never_replaces_it() {
    let edit = MatchEdit {
        damage: Some(5000),
        ..hero("Reinhardt")
    };
    // A held board older than the last row, and one newer than it that was
    // still being stored. Both read other values, for sure.
    for secs in [-90, -30] {
        let (_dir, store) = open().await;
        add(&store, board(-60, "Ana", 9000)).await;
        store.edit_match("s1", &edit).await.unwrap();
        add(&store, board(secs, "Mercy", 4000)).await;
        for row in store.get_session_snapshots("s1").await.unwrap() {
            assert_eq!(row.edited_fields, ["hero", "role", "damage"]);
        }
        let sent = uploaded(&store).await;
        assert_eq!((&*sent.hero, sent.damage), ("Reinhardt", 5000));
        assert!(sent.edited);
    }
}

/// A new row and an edit wait for each other, so an edit cannot land between
/// a new row's read of the game's rows and its own write.
#[tokio::test]
async fn a_new_row_and_an_edit_do_not_overlap() {
    let (_dir, store) = open().await;
    add(&store, board(-60, "Ana", 9000)).await;
    let busy = store.edit_lock.lock().await;
    let wait = std::time::Duration::from_millis(300);
    let row = store.insert_match(board(-1, "Ana", 9100));
    assert!(tokio::time::timeout(wait, row).await.is_err());
    let change = damage(5000);
    let edit = store.edit_match("s1", &change);
    assert!(tokio::time::timeout(wait, edit).await.is_err());
    let result = store.set_member_outcome("s1", "defeat");
    assert!(tokio::time::timeout(wait, result).await.is_err());
    drop(busy);
    let rows = store.get_session_snapshots("s1").await.unwrap();
    assert!(rows.len() == 1 && !rows[0].is_edited());
}

#[tokio::test]
async fn a_row_of_a_game_without_an_edit_is_stored_as_it_came() {
    let (_dir, store) = open().await;
    let mut other = board(-60, "Ana", 9000);
    other.session_id = "other".into();
    store.insert_match(other).await.unwrap();
    store.edit_match("other", &damage(5000)).await.unwrap();
    store.insert_match(board(-50, "Ana", 100)).await.unwrap();
    let row = unsure(board(60, "Mercy", 200), &["dmg", "hero"]);
    store.insert_match(row.clone()).await.unwrap();
    let mut stored = newest(&store).await;
    stored.id = None;
    assert_eq!(stored, row);
}
