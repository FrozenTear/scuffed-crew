//! The game list the pages show, from a `live_snapshot.json` (or the same
//! rows read from the store): one row per game. Moved from the GUI crate
//! unchanged.

use std::path::Path;

use super::model::Game;
use crate::model::PersonalMatch;
use crate::storage::{MatchEdit, SEGMENT_CONFIRM, SEGMENT_DISMISS, Snapshot};

pub fn games_from_snapshot(snap: &Snapshot) -> Vec<Game> {
    // Snapshot is already newest-first / latest-per-game; keep first row per session.
    // Deathmatch stays in the local store and is never part of the totals or
    // the history list. The mode or the map (Château Guillard) is enough.
    let mut accounts: std::collections::HashMap<String, Vec<crate::account::AccountTag>> =
        std::collections::HashMap::new();
    for m in &snap.matches {
        if !m.session_id.is_empty() {
            accounts
                .entry(m.session_id.clone())
                .or_default()
                .push(m.account_tag());
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for m in &snap.matches {
        let map = m.display_map_name();
        let mode = crate::parse::uploaded_game_mode(map, &m.game_mode);
        if !crate::parse::stats_row_is_tracked(map, &m.game_mode)
            || !crate::parse::stats_row_is_tracked(map, &mode)
        {
            continue;
        }
        if m.session_id.is_empty() {
            out.push(Game::from_match(m));
            continue;
        }
        if seen.insert(m.session_id.clone()) {
            let mut game = Game::from_match(m);
            if let Some(tags) = accounts.get(&m.session_id) {
                game.account = crate::account::resolve_account_tags(tags);
            }
            out.push(game);
        }
    }
    out
}

/// The commands waiting in `commands/`, oldest first. A read-only look:
/// unlike [`crate::storage::read_commands`] it never removes a file it
/// can't parse, which is the tracker's call.
pub fn queued_commands(data_dir: &Path) -> Vec<crate::storage::StoreCommand> {
    let Ok(entries) = std::fs::read_dir(data_dir.join("commands")) else {
        return Vec::new();
    };
    let mut files: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|p| std::fs::read(p).ok())
        .filter_map(|b| serde_json::from_slice::<crate::storage::StoreCommand>(&b).ok())
        .collect()
}

/// Session ids with a `DeleteSession` waiting in `commands/`.
pub fn queued_deletes(data_dir: &Path) -> Vec<String> {
    queued_commands(data_dir)
        .into_iter()
        .filter_map(|c| match c {
            crate::storage::StoreCommand::DeleteSession { session_id } => Some(session_id),
            _ => None,
        })
        .collect()
}

/// Show the queued results, hero swap decisions, edits, account changes and
/// upload retries on `snap`'s rows as the tracker will apply them, so a
/// reload before it does (or with it stopped) does not bring back the old
/// result, Needs a look or Upload rejected while the command still waits.
/// Edits go through [`crate::storage::apply_match_edit`] and clear `synced`
/// and `upload_reject` as `edit_match` does. `cmds` is oldest first, so a
/// later pick wins.
pub fn overlay_queued(snap: &mut Snapshot, cmds: &[crate::storage::StoreCommand]) {
    use crate::storage::StoreCommand;
    let now = surrealdb_types::Datetime::from(chrono::Utc::now());
    for cmd in cmds {
        match cmd {
            StoreCommand::EditMatch { session_id, edit } if !session_id.is_empty() => {
                for m in snap
                    .matches
                    .iter_mut()
                    .filter(|m| &m.session_id == session_id)
                {
                    if crate::storage::apply_match_edit(m, edit, now) {
                        m.synced = false;
                        m.upload_reject = None;
                    }
                }
            }
            StoreCommand::SetOutcome {
                session_id,
                outcome,
            } if !session_id.is_empty() => {
                for m in snap
                    .matches
                    .iter_mut()
                    .filter(|m| &m.session_id == session_id)
                {
                    show_outcome(m, outcome, now);
                }
            }
            StoreCommand::ResolveSegment {
                session_id,
                segment,
                action,
            } if !session_id.is_empty() => {
                for m in snap
                    .matches
                    .iter_mut()
                    .filter(|m| &m.session_id == session_id)
                {
                    show_segment_action(m, *segment, action);
                }
            }
            StoreCommand::RetryUpload { session_id } if !session_id.is_empty() => {
                for m in snap
                    .matches
                    .iter_mut()
                    .filter(|m| &m.session_id == session_id)
                {
                    m.upload_reject = None;
                }
            }
            StoreCommand::RetryRejectedUploads => {
                for m in &mut snap.matches {
                    m.upload_reject = None;
                }
            }
            StoreCommand::SetGameAccount {
                session_id,
                account,
            } if !session_id.is_empty() => {
                for m in snap
                    .matches
                    .iter_mut()
                    .filter(|m| &m.session_id == session_id)
                {
                    crate::storage::set_row_account(m, account.as_deref());
                    m.synced = false;
                }
            }
            StoreCommand::MoveAccountGames { from, to } => {
                let rows = snap
                    .matches
                    .iter()
                    .map(|m| (m.session_id.as_str(), m.account_tag()));
                let games = crate::storage::games_under(rows, from);
                for m in snap
                    .matches
                    .iter_mut()
                    .filter(|m| games.contains(&m.session_id))
                {
                    m.account = Some(to.clone());
                    m.synced = false;
                    m.upload_reject = None;
                }
            }
            _ => {}
        }
    }
}

/// The member's result on a row, as `LocalStore::set_member_outcome` stores it.
fn show_outcome(m: &mut PersonalMatch, outcome: &str, now: surrealdb_types::Datetime) {
    let manual = Some(crate::model::OUTCOME_SOURCE_MANUAL);
    let stored = crate::model::stored_outcome(outcome, manual);
    m.outcome = stored.outcome;
    m.outcome_source = stored.source;
    let edit = MatchEdit {
        outcome: Some(outcome.to_string()),
        ..MatchEdit::default()
    };
    crate::storage::apply_match_edit(m, &edit, now);
    m.synced = false;
    m.upload_reject = None;
}

/// Confirm, Dismiss or Undo of one hero run on a row, as
/// `LocalStore::resolve_hero_segment` stores it. The row uploads again only
/// when its hero or role changes.
fn show_segment_action(m: &mut PersonalMatch, segment: u32, action: &str) {
    let before = (m.display_hero().to_string(), m.display_role().to_string());
    crate::storage::apply_segment_action(&mut m.segment_resolutions, segment, action);
    let resolution = m
        .segment_resolutions
        .iter()
        .find(|r| r.segment == segment)
        .map(|r| r.action.clone());
    if let Some(seg) = m.heroes_played.get_mut(segment as usize) {
        seg.confirmed = match resolution.as_deref() {
            Some(SEGMENT_CONFIRM) => true,
            Some(SEGMENT_DISMISS) => false,
            // No decision: a run of two reads or more stands by itself.
            _ => seg.snapshots >= 2,
        };
        seg.resolution = resolution;
    }
    if (m.display_hero(), m.display_role()) != (before.0.as_str(), before.1.as_str()) {
        m.synced = false;
        m.upload_reject = None;
    }
}

/// Drop the match and session rows of these games.
pub fn drop_sessions(snap: &mut Snapshot, gone: &[String]) {
    if gone.is_empty() {
        return;
    }
    snap.matches
        .retain(|m| m.session_id.is_empty() || !gone.contains(&m.session_id));
    snap.sessions.retain(|s| !gone.contains(&s.session_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::StoreCommand;

    fn pm(session_id: &str) -> PersonalMatch {
        PersonalMatch {
            id: None,
            hero: "Mercy".into(),
            map_name: "Ilios".into(),
            game_mode: "Competitive".into(),
            role: "Support".into(),
            outcome: "win".into(),
            elims: 1,
            deaths: 1,
            assists: 1,
            damage: 1,
            healing: 1,
            mitigation: 0,
            played_at: surrealdb_types::Datetime::from(
                chrono::DateTime::parse_from_rfc3339("2026-10-18T20:00:00Z")
                    .unwrap()
                    .with_timezone(&chrono::Utc),
            ),
            synced: true,
            sync_rev: 0,
            upload_reject: Some("server said no".into()),
            session_id: session_id.into(),
            corrected_hero: None,
            corrected_role: None,
            corrected_map_name: None,
            corrected_outcome: None,
            corrected_elims: None,
            corrected_deaths: None,
            corrected_assists: None,
            corrected_damage: None,
            corrected_healing: None,
            corrected_mitigation: None,
            edited_fields: Vec::new(),
            edited_at: None,
            heroes_played: Vec::new(),
            segment_resolutions: Vec::new(),
            recognizer: String::new(),
            suspect_fields: Vec::new(),
            name_recognizer: None,
            bans_picks: None,
            bans_picks_status: None,
            queue_title: None,
            rank_update: None,
            match_times: None,
            team_size: None,
            outcome_source: None,
            teammate_heroes: None,
            account: None,
            enemy_heroes: None,
        }
    }

    /// A queued hero plus role edit shows the role from the edit, not the
    /// guessed one, and drops synced and a refused upload as the store does.
    #[test]
    fn overlay_queued_applies_the_edit_role_and_clears_sync() {
        let mut snap = Snapshot {
            matches: vec![pm("s1")],
            ..Snapshot::default()
        };
        overlay_queued(
            &mut snap,
            &[StoreCommand::EditMatch {
                session_id: "s1".into(),
                edit: MatchEdit {
                    hero: Some("Ana".into()),
                    role: Some("Tank".into()),
                    ..MatchEdit::default()
                },
            }],
        );
        let m = &snap.matches[0];
        assert_eq!(m.display_hero(), "Ana");
        assert_eq!(m.display_role(), "Tank");
        assert!(!m.synced);
        assert_eq!(m.upload_reject, None);
    }

    /// A stored game read as Mercy twice and Ana once, and as a loss.
    async fn stored_game(dir: &Path) -> crate::storage::LocalStore {
        let store = crate::storage::LocalStore::open(dir).await.expect("open");
        for (i, hero) in ["Mercy", "Mercy", "Ana"].into_iter().enumerate() {
            let mut m = pm("s1");
            m.hero = hero.into();
            m.outcome = "defeat".into();
            m.suspect_fields = vec!["result".into()];
            let at: chrono::DateTime<chrono::Utc> = m.played_at.into();
            m.played_at = (at + chrono::Duration::seconds(i as i64)).into();
            store.insert_match(m).await.expect("insert");
        }
        store
            .refresh_session_hero_timeline("s1")
            .await
            .expect("timeline");
        store
    }

    async fn stored_snapshot(store: &crate::storage::LocalStore, dir: &Path) -> Snapshot {
        store.export_snapshot(dir).await.expect("export");
        crate::storage::read_snapshot(dir).expect("read")
    }

    /// A queued result or hero swap decision shows the game exactly as the
    /// list does once the tracker has applied it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn queued_results_and_hero_swaps_show_as_the_store_applies_them() {
        let outcome = |o: &str| StoreCommand::SetOutcome {
            session_id: "s1".into(),
            outcome: o.into(),
        };
        let swap = |segment: u32, action: &str| StoreCommand::ResolveSegment {
            session_id: "s1".into(),
            segment,
            action: action.into(),
        };
        let clear = crate::storage::SEGMENT_CLEAR;
        let cases: Vec<Vec<StoreCommand>> = vec![
            vec![outcome("victory")],
            vec![outcome("victory"), outcome("draw")],
            vec![outcome("unknown")],
            vec![swap(1, SEGMENT_CONFIRM)],
            vec![swap(1, SEGMENT_DISMISS)],
            // The main run dismissed: the game's hero is the other one.
            vec![swap(0, SEGMENT_DISMISS)],
            vec![swap(0, SEGMENT_DISMISS), swap(0, clear)],
            vec![swap(1, SEGMENT_DISMISS), swap(1, clear)],
            vec![
                swap(1, SEGMENT_CONFIRM),
                swap(1, SEGMENT_DISMISS),
                swap(1, clear),
            ],
        ];
        for cmds in cases {
            let dir = tempfile::tempdir().expect("tempdir");
            let store = stored_game(dir.path()).await;
            let mut shown = stored_snapshot(&store, dir.path()).await;
            let before = games_from_snapshot(&shown);
            overlay_queued(&mut shown, &cmds);
            for cmd in &cmds {
                store.apply_command(cmd).await.expect("apply");
            }
            let applied = stored_snapshot(&store, dir.path()).await;
            let shown = games_from_snapshot(&shown);
            assert_eq!(shown, games_from_snapshot(&applied), "{cmds:?}");
            let undone = matches!(cmds.last(), Some(StoreCommand::ResolveSegment { action, .. })
                if action == clear);
            if !undone {
                assert_ne!(shown, before, "{cmds:?}");
            }
        }
    }

    /// A waiting account move shows the games as the store will have them,
    /// and leaves the other games alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_queued_account_move_shows_as_the_store_applies_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = crate::storage::LocalStore::open(dir.path())
            .await
            .expect("open");
        for (sid, account) in [
            ("old", Some("PlayerOld")),
            ("old", None),
            ("mixed", Some("PlayerOld")),
            ("mixed", Some("PlayerOne")),
            ("main", Some("PlayerOne")),
            ("untagged", None),
        ] {
            let mut m = pm(sid);
            m.account = account.map(str::to_string);
            store.insert_match(m).await.expect("insert");
        }
        let cmd = StoreCommand::MoveAccountGames {
            from: "playerold".into(),
            to: "PlayerNew".into(),
        };
        let mut shown = stored_snapshot(&store, dir.path()).await;
        overlay_queued(&mut shown, std::slice::from_ref(&cmd));
        store.apply_command(&cmd).await.expect("apply");
        let applied = stored_snapshot(&store, dir.path()).await;
        let shown = games_from_snapshot(&shown);
        assert_eq!(shown, games_from_snapshot(&applied));
        let moved: Vec<&str> = shown
            .iter()
            .filter(|g| g.account.as_deref() == Some("PlayerNew"))
            .map(|g| g.session_id.as_str())
            .collect();
        assert_eq!(moved, ["old"]);
    }

    /// The member's choice shows as the store applies it, on a game whose
    /// captures disagree, and "no account" on one that had a name.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_queued_account_choice_shows_as_the_store_applies_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = crate::storage::LocalStore::open(dir.path())
            .await
            .expect("open");
        for (sid, account) in [
            ("mixed", Some("PlayerOne")),
            ("mixed", Some("PlayerTwo")),
            ("named", Some("PlayerOne")),
            ("other", Some("PlayerOne")),
        ] {
            let mut m = pm(sid);
            m.account = account.map(str::to_string);
            store.insert_match(m).await.expect("insert");
        }
        let cmds = [("mixed", Some("PlayerTwo")), ("named", None)].map(|(sid, account)| {
            StoreCommand::SetGameAccount {
                session_id: sid.into(),
                account: account.map(str::to_string),
            }
        });
        let mut shown = stored_snapshot(&store, dir.path()).await;
        overlay_queued(&mut shown, &cmds);
        for cmd in &cmds {
            store.apply_command(cmd).await.expect("apply");
        }
        let applied = stored_snapshot(&store, dir.path()).await;
        let shown = games_from_snapshot(&shown);
        assert_eq!(shown, games_from_snapshot(&applied));
        for (sid, account) in [
            ("mixed", Some("PlayerTwo")),
            ("named", None),
            ("other", Some("PlayerOne")),
        ] {
            let game = shown.iter().find(|g| g.session_id == sid).expect(sid);
            assert_eq!(game.account.as_deref(), account, "{sid}");
            assert!(!game.edited, "{sid}");
        }
    }

    /// Only the named game changes, and a command without a session id
    /// (every imported game has none) changes nothing.
    #[test]
    fn a_queued_result_changes_only_its_own_game() {
        let mut snap = Snapshot {
            matches: vec![pm("s1"), pm("s2"), pm("")],
            ..Snapshot::default()
        };
        let set = |sid: &str| StoreCommand::SetOutcome {
            session_id: sid.into(),
            outcome: "defeat".into(),
        };
        overlay_queued(&mut snap, &[set("s2"), set("")]);
        let shown: Vec<&str> = snap.matches.iter().map(|m| m.display_outcome()).collect();
        assert_eq!(shown, ["win", "defeat", "win"]);
        assert!(snap.matches[0].synced && !snap.matches[1].synced);
    }
}
