//! Pure row rules, testable without a store: manual edits
//! ([`MatchEdit`]), hero segments, majorities, and [`latest_per_game`].

use serde::{Deserialize, Serialize};
use surrealdb_types::Datetime as SurrealDatetime;

use super::{HeroSegment, PersonalMatch, SEGMENT_CONFIRM, SEGMENT_DISMISS, SegmentResolution};

/// A stored outcome label that names a result (`victory`, `defeat`, `draw`).
pub(super) fn outcome_is_decided(label: &str) -> bool {
    label
        .parse::<crate::model::MatchOutcome>()
        .is_ok_and(crate::model::MatchOutcome::is_decided)
}

/// A manual correction to a game's stats. Only `Some(_)` fields are applied;
/// each corresponds to an OCR-captured field that stays untouched underneath.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchEdit {
    pub hero: Option<String>,
    pub role: Option<String>,
    pub map_name: Option<String>,
    pub outcome: Option<String>,
    pub elims: Option<u32>,
    pub deaths: Option<u32>,
    pub assists: Option<u32>,
    pub damage: Option<u32>,
    pub healing: Option<u32>,
    pub mitigation: Option<u32>,
}

impl MatchEdit {
    /// True when no field is set — an empty edit is a no-op.
    pub fn is_empty(&self) -> bool {
        *self == MatchEdit::default()
    }
}

fn mark_edited(fields: &mut Vec<String>, name: &str) {
    if !fields.iter().any(|f| f == name) {
        fields.push(name.to_string());
    }
}

/// Put the member's edits of a game on `row`, a new row of that game.
/// `stored` are the game's rows, oldest first. An edit is a fix for that
/// moment, not a lock: a stat or hero that a board captured after the edit
/// read for sure wins. The edit stays when the read is suspect or missing, or
/// is the read the member corrected. (With ocr-v1 only a cell the capture
/// gate held is marked suspect.) The gate compares reads with the edit
/// (`capture_gate/member_fix.rs`), so a lower read is held and does not win:
/// an edit that is too high stays until the member corrects it. The map and
/// the result do not change during a game, so they stay, and so does a role
/// edited without a hero.
/// Returns whether `row` got an edit.
pub(super) fn carry_member_edits(stored: &[PersonalMatch], row: &mut PersonalMatch) -> bool {
    let Some(edited) = stored.iter().rev().find(|m| m.is_edited()) else {
        return false;
    };
    let edited_at = edited.edited_at.unwrap_or(edited.played_at);
    let time = chrono::DateTime::<chrono::Utc>::from;
    let after_edit = time(row.played_at) > time(edited_at);
    // A newest row without an edit has won every field already.
    if row.is_edited() || (after_edit && stored.last().is_some_and(|m| !m.is_edited())) {
        return false;
    }
    let wins = |field: &str, same_read: bool| {
        let names = crate::suspect::suspect_names_for_edit(field);
        let suspect = row
            .suspect_fields
            .iter()
            .filter_map(|f| crate::suspect::flat_suspect_name(f))
            .any(|f| names.contains(&f));
        after_edit && !same_read && !suspect
    };
    let stat = |field: &str, edit: Option<u32>, was: u32, read: u32| {
        edit.filter(|&v| v == read || !wins(field, read == was))
    };
    let hero = edited.corrected_hero.clone().filter(|h| {
        *h == row.hero
            || crate::parse::hero_is_unknown_label(&row.hero)
            || !wins("hero", row.hero == edited.hero)
    });
    let swapped = edited.corrected_hero.is_some() && hero.is_none();
    let edit = MatchEdit {
        role: edited.corrected_role.clone().filter(|_| !swapped),
        hero,
        map_name: edited.corrected_map_name.clone(),
        outcome: edited.corrected_outcome.clone(),
        elims: stat("elims", edited.corrected_elims, edited.elims, row.elims),
        deaths: stat("deaths", edited.corrected_deaths, edited.deaths, row.deaths),
        assists: stat(
            "assists",
            edited.corrected_assists,
            edited.assists,
            row.assists,
        ),
        damage: stat("damage", edited.corrected_damage, edited.damage, row.damage),
        healing: stat(
            "healing",
            edited.corrected_healing,
            edited.healing,
            row.healing,
        ),
        mitigation: stat(
            "mitigation",
            edited.corrected_mitigation,
            edited.mitigation,
            row.mitigation,
        ),
    };
    apply_match_edit(row, &edit, edited_at)
}

/// Overlay a [`MatchEdit`] onto a row: for every `Some(_)` field, set the
/// matching `corrected_*` value (OCR fields untouched) and record the field
/// name. Re-editing accumulates the union of edited fields and overwrites
/// earlier corrections for the same field. Returns whether anything changed;
/// stamps `edited_at` only then.
pub(crate) fn apply_match_edit(
    m: &mut PersonalMatch,
    edit: &MatchEdit,
    now: SurrealDatetime,
) -> bool {
    let mut changed = false;
    if let Some(v) = &edit.hero {
        m.corrected_hero = Some(v.clone());
        mark_edited(&mut m.edited_fields, "hero");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "hero");
        changed = true;
        let guessed = crate::parse::guess_role_public(v);
        if edit.role.is_none()
            && !crate::parse::hero_is_unknown_label(v)
            && guessed != m.display_role()
        {
            m.corrected_role = Some(guessed);
            mark_edited(&mut m.edited_fields, "role");
        }
    }
    if let Some(v) = &edit.role {
        m.corrected_role = Some(v.clone());
        mark_edited(&mut m.edited_fields, "role");
        changed = true;
    }
    if let Some(v) = &edit.map_name {
        m.corrected_map_name = Some(v.clone());
        mark_edited(&mut m.edited_fields, "map_name");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "map_name");
        changed = true;
        let derived = crate::parse::stored_game_mode(v);
        if !derived.is_empty() {
            m.game_mode = derived;
        }
    }
    if let Some(v) = &edit.outcome {
        m.corrected_outcome = Some(v.clone());
        mark_edited(&mut m.edited_fields, "outcome");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "outcome");
        changed = true;
    }
    if let Some(v) = edit.elims {
        m.corrected_elims = Some(v);
        mark_edited(&mut m.edited_fields, "elims");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "elims");
        changed = true;
    }
    if let Some(v) = edit.deaths {
        m.corrected_deaths = Some(v);
        mark_edited(&mut m.edited_fields, "deaths");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "deaths");
        changed = true;
    }
    if let Some(v) = edit.assists {
        m.corrected_assists = Some(v);
        mark_edited(&mut m.edited_fields, "assists");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "assists");
        changed = true;
    }
    if let Some(v) = edit.damage {
        m.corrected_damage = Some(v);
        mark_edited(&mut m.edited_fields, "damage");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "damage");
        changed = true;
    }
    if let Some(v) = edit.healing {
        m.corrected_healing = Some(v);
        mark_edited(&mut m.edited_fields, "healing");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "healing");
        changed = true;
    }
    if let Some(v) = edit.mitigation {
        m.corrected_mitigation = Some(v);
        mark_edited(&mut m.edited_fields, "mitigation");
        crate::suspect::clear_edited_suspects(&mut m.suspect_fields, "mitigation");
        changed = true;
    }
    if changed {
        m.edited_at = Some(now);
    }
    changed
}

/// Apply one Confirm, Dismiss or Undo (any other action, [`SEGMENT_CLEAR`]
/// by name) of segment `segment` to `resolutions`, kept sorted by segment.
/// A Dismiss over a hand confirm remembers it, and Undo of that Dismiss puts
/// the confirm back; Undo of anything else clears the segment's decision.
///
/// [`SEGMENT_CLEAR`]: super::SEGMENT_CLEAR
pub fn apply_segment_action(resolutions: &mut Vec<SegmentResolution>, segment: u32, action: &str) {
    let prior = resolutions
        .iter()
        .position(|r| r.segment == segment)
        .map(|i| resolutions.remove(i));
    let hand_confirmed = prior.as_ref().is_some_and(|r| {
        r.action == SEGMENT_CONFIRM || (r.action == SEGMENT_DISMISS && r.after_confirm)
    });
    let next = match action {
        SEGMENT_CONFIRM => Some((SEGMENT_CONFIRM, false)),
        SEGMENT_DISMISS => Some((SEGMENT_DISMISS, hand_confirmed)),
        _ => prior
            .filter(|r| r.action == SEGMENT_DISMISS && r.after_confirm)
            .map(|_| (SEGMENT_CONFIRM, false)),
    };
    if let Some((action, after_confirm)) = next {
        resolutions.push(SegmentResolution {
            segment,
            action: action.to_string(),
            after_confirm,
        });
    }
    resolutions.sort_by_key(|r| r.segment);
}

/// Gather the union of `segment_resolutions` across a session's snapshots,
/// deduped by segment index (last row wins) and sorted. The daemon stamps
/// resolutions uniformly onto every row, so in practice all rows agree — this
/// merge just tolerates a row that missed a write.
pub fn collect_segment_resolutions(snapshots: &[PersonalMatch]) -> Vec<SegmentResolution> {
    let mut by_index: std::collections::BTreeMap<u32, SegmentResolution> =
        std::collections::BTreeMap::new();
    for m in snapshots {
        for r in &m.segment_resolutions {
            by_index.insert(r.segment, r.clone());
        }
    }
    by_index.into_values().collect()
}

/// Aggregate a session's snapshots into consecutive same-hero runs (sorted by
/// capture time here, so any input order works). "Unknown"/empty hero reads
/// neither open nor split a run. A run of ≥2 snapshots is confirmed; a
/// 1-snapshot run is recorded but unconfirmed. Manual `resolutions` (by
/// segment index) are then applied: confirm forces `confirmed`, dismiss marks
/// the segment a misread.
///
/// When the newest row has no hero pick but older ones do, the member picked
/// a hero and swapped later: the picked rows count as the picked hero, and so
/// does a later read of the misread the pick fixed. Runs still split on the
/// read hero, so a stored decision keeps its segment index.
pub fn derive_hero_segments(
    snapshots: &[PersonalMatch],
    resolutions: &[SegmentResolution],
) -> Vec<HeroSegment> {
    let mut ordered: Vec<&PersonalMatch> = snapshots.iter().collect();
    ordered.sort_by_key(|m| {
        let dt: chrono::DateTime<chrono::Utc> = m.played_at.into();
        dt
    });
    let swapped = ordered.last().is_some_and(|m| m.corrected_hero.is_none());
    let picked = ordered.iter().rev().find(|m| m.corrected_hero.is_some());
    // The newest pick, its role, and the read it fixed.
    let pick = picked.filter(|_| swapped).and_then(|p| {
        let hero = p.corrected_hero.as_deref()?;
        let guess = || crate::parse::guess_role_public(hero);
        let role = p.corrected_role.clone().unwrap_or_else(guess);
        Some((hero, role, p.hero.as_str()))
    });
    let mut segments: Vec<HeroSegment> = Vec::new();
    // The hero read in the last segment. None: picked rows with no read yet.
    let mut run: Option<&str> = None;
    for m in ordered {
        let read = Some(m.hero.as_str()).filter(|h| !h.is_empty() && *h != "Unknown");
        let as_pick = pick.as_ref().filter(|(_, _, misread)| {
            m.corrected_hero.is_some() || read.is_some_and(|h| h == *misread)
        });
        if read.is_none() && as_pick.is_none() {
            continue;
        }
        let same_run = read.is_none() || read == run || (run.is_none() && as_pick.is_some());
        run = read.or(run);
        match segments.last_mut() {
            Some(seg) if same_run => {
                seg.last_seen = m.played_at;
                seg.snapshots += 1;
            }
            _ => {
                let (hero, role) = match as_pick {
                    Some((hero, role, _)) => (hero.to_string(), role.clone()),
                    None => (m.hero.clone(), m.role.clone()),
                };
                segments.push(HeroSegment {
                    hero,
                    role,
                    first_seen: m.played_at,
                    last_seen: m.played_at,
                    snapshots: 1,
                    confirmed: false,
                    resolution: None,
                });
            }
        }
    }
    // The pick can be split over runs of several reads: count them together.
    let is_pick = |s: &HeroSegment| pick.as_ref().is_some_and(|(hero, ..)| s.hero == *hero);
    let picks = segments.iter().filter(|s| is_pick(s));
    let picks: u32 = picks.map(|s| s.snapshots).sum();
    for seg in &mut segments {
        seg.confirmed = seg.snapshots >= 2 || (is_pick(seg) && picks >= 2);
    }
    for r in resolutions {
        if let Some(seg) = segments.get_mut(r.segment as usize) {
            seg.resolution = Some(r.action.clone());
            match r.action.as_str() {
                SEGMENT_CONFIRM => seg.confirmed = true,
                SEGMENT_DISMISS => seg.confirmed = false,
                _ => {}
            }
        }
    }
    segments
}

/// The majority hero across a session's snapshots. Individual captures can
/// mislabel — the career panel shows the SPECTATED hero while the player is
/// dead, and portrait matching can misfire — but across 20+ captures the
/// player's real hero dominates. "Unknown" rows don't vote; ties break
/// alphabetically for determinism.
pub fn majority_hero(snapshots: &[PersonalMatch]) -> Option<String> {
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for m in snapshots {
        if m.hero != "Unknown" && !m.hero.is_empty() {
            *counts.entry(m.hero.as_str()).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
        .map(|(hero, _)| hero.to_string())
}

/// Majority map across a session's snapshots (empty reads don't vote).
/// Repair helper for sessions whose map was missed at creation or polluted
/// by misreads.
pub fn majority_map(snapshots: &[PersonalMatch]) -> Option<String> {
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for m in snapshots {
        if !m.map_name.is_empty() {
            *counts.entry(m.map_name.as_str()).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
        .map(|(map, _)| map.to_string())
}

/// `true` when this row has no name recognizer to send. An empty string is
/// the same as absent: the upload omits the field.
pub(super) fn name_recognizer_absent(id: &Option<String>) -> bool {
    id.as_deref().is_none_or(str::is_empty)
}

/// Collapse capture snapshots (multiple Tab presses during one match) to one
/// row per game. Snapshots of the same game share a `session_id`, and the
/// newest snapshot carries the final scoreboard — so with newest-first input
/// (the order of `get_all_matches`, the live snapshot, and `read_match_log`)
/// the first row seen per session wins. Rows without a session_id (legacy
/// data) pass through individually. Games whose rows predate the hero
/// timeline (empty `heroes_played`) get their segments derived on the fly
/// from the session snapshots present in the input, so legacy data shows the
/// same swap history and majority primary as fresh captures.
pub fn latest_per_game(matches: Vec<PersonalMatch>) -> Vec<PersonalMatch> {
    // Where each game is in `games`.
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut legacy: std::collections::HashMap<String, Vec<PersonalMatch>> =
        std::collections::HashMap::new();
    let mut accounts: std::collections::HashMap<String, Vec<Option<String>>> =
        std::collections::HashMap::new();
    let mut games: Vec<PersonalMatch> = Vec::new();
    for m in matches {
        if m.session_id.is_empty() {
            games.push(m);
            continue;
        }
        accounts
            .entry(m.session_id.clone())
            .or_default()
            .push(m.account.clone());
        let Some(&at) = seen.get(&m.session_id) else {
            seen.insert(m.session_id.clone(), games.len());
            if m.heroes_played.is_empty() {
                legacy.insert(m.session_id.clone(), vec![m.clone()]);
            }
            games.push(m);
            continue;
        };
        // The newest snapshot is the uploaded row. If it did not read a
        // name, keep the recognizer from an earlier snapshot of the same
        // match so a resend does not clear it on the server.
        let game = &mut games[at];
        if name_recognizer_absent(&game.name_recognizer)
            && !name_recognizer_absent(&m.name_recognizer)
        {
            game.name_recognizer = m.name_recognizer.clone();
        }
        if let Some(snaps) = legacy.get_mut(&m.session_id) {
            snaps.push(m);
        }
    }
    for g in &mut games {
        if let Some(snaps) = legacy.remove(&g.session_id) {
            g.heroes_played = derive_hero_segments(&snaps, &g.segment_resolutions);
        }
        if let Some(tags) = accounts.remove(&g.session_id) {
            g.account = crate::account::resolve_game_account(tags.iter().map(|t| t.as_deref()));
        }
    }
    games
}

/// Account to upload for one session: every stored snapshot, including
/// ones already synced. Resolving only the unsynced subset can miss an
/// earlier read or a disagreement.
pub fn resolve_upload_account(session: &[PersonalMatch]) -> Option<String> {
    crate::account::resolve_game_account(session.iter().map(|row| row.account.as_deref()))
}
