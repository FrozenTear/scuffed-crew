//! The upload wire mapping: a stored [`PersonalMatch`] to the site's
//! `StatsUploadEntry`.

use std::ops::{Deref, DerefMut};

use crate::storage::PersonalMatch;

use scuffed_types::api::{RankQueue, RankRole, StatsUploadEntry};
use serde::Serialize;

use super::bans_picks::{UploadBansPicks, upload_bans_picks};

/// One uploaded match: the site's [`StatsUploadEntry`] and the bans and
/// picks the tracker read for the game. The key is left out when nothing
/// was read, so an older server, which ignores a field it does not know,
/// and a game with no read see the same body as before.
#[derive(Debug, Clone, Serialize)]
pub struct UploadEntry {
    #[serde(flatten)]
    entry: StatsUploadEntry,
    #[serde(skip_serializing_if = "Option::is_none")]
    bans_picks: Option<UploadBansPicks>,
    /// What the `rank-v1` readers read for the game ([`upload_rank`]),
    /// including the decided queue. Left out when they read nothing and
    /// the game has no queue to send, so an older server, a game with the
    /// readers off and an Arcade or Custom game see the same body as
    /// before. Quick Play, Unranked and Stadium send `rank.queue` (#901).
    #[serde(skip_serializing_if = "Option::is_none")]
    rank: Option<UploadRank>,
}

/// One `rank-v1` field of the upload: the value and how sure the reader
/// was (0..1). The site reads it as `RankField`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UploadRankField<T> {
    pub value: T,
    pub confidence: f32,
}

/// The `rank` object of one uploaded match, the one the site reads with
/// `scuffed_types::api::resolve_rank`. The site replaces its stored `rank`
/// with this object on every upload of the game, so every `rank-v1` field
/// goes in this one struct, built by the one function [`upload_rank`]: the
/// rank update screen reader's fields (role, role_rank, division,
/// progress_pct, progress_change, change_tags, higher_than_pct, hero_sr,
/// hero_sr_change, next_mode_hint) are added to this struct and that
/// function, never to a second object or builder, which would wipe this
/// one's fields on the site. Each field is left out when it was not read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UploadRank {
    /// The rank update screen's fields ([`crate::model::RankUpdate`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<UploadRankField<RankRole>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_rank: Option<UploadRankField<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub division: Option<UploadRankField<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_pct: Option<UploadRankField<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_change: Option<UploadRankField<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_tags: Option<UploadRankField<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub higher_than_pct: Option<UploadRankField<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero_sr: Option<UploadRankField<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero_sr_change: Option<UploadRankField<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_mode_hint: Option<UploadRankField<String>>,
    /// The queue read on the pre-game screens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_title: Option<UploadRankField<String>>,
    /// The queue the game was played in ([`upload_queue`]). Sent for
    /// Competitive games next to the other rank fields, and for Quick
    /// Play, Unranked and Stadium with only `queue`, `queue_title` and
    /// `rank_recognizer` (#901). A Competitive game with no rank screen
    /// read still sends this (and the queue title) when the title names
    /// role or open queue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue: Option<UploadQueueField>,
    /// The reader id ([`RANK_RECOGNIZER_ID`]), sent with any field.
    pub rank_recognizer: &'static str,
}

/// `rank.queue` on the upload: the decided value and how sure the input
/// that decided it was. `confidence` is null when the queue is unknown.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UploadQueueField {
    pub value: RankQueue,
    pub confidence: Option<f32>,
}

/// The reader id sent as `rank.rank_recognizer`, for the queue title and
/// the rank update alike (`model::RANK_RECOGNIZER_ID`, which both readers
/// re-export as their `RECOGNIZER_ID`).
pub const RANK_RECOGNIZER_ID: &str = crate::model::RANK_RECOGNIZER_ID;

/// The game's `rank` object as the upload sends it: each field only when
/// the reader read it, plus `queue` on a Competitive game, and `None` (no
/// key, the old body) when no field is set. A title-only Competitive
/// object is sent only when the title names ROLE or OPEN. A confident
/// Quick Play, Unranked or Stadium title, or a Stadium map, sends only
/// `queue`, `queue_title` and `rank_recognizer` (#901). Arcade and Custom
/// send no object at all, rank screen fields or not. A Stadium map with a
/// confident Arcade or Custom title is left off the upload entirely
/// ([`row_held_off_upload`]), so it never lands with `rank` missing.
///
/// The local `QueueTitle::mode_hint` is not sent as `rank.next_mode_hint`:
/// that site field belongs to the game whose rank screen was read (the
/// banner names the game after it), while the hint is stored on the game
/// after, once its read confirmed it. `rank.next_mode_hint` is the banner
/// word read on this game's own rank screen
/// (`PersonalMatch::rank_update`).
pub(super) fn upload_rank(m: &PersonalMatch) -> Option<UploadRank> {
    let confident_title = m.queue_title.as_ref().and_then(|t| t.confident_value());
    if confident_title.is_some_and(crate::rank_queue::title_is_arcade_or_custom) {
        return None;
    }
    if queue_only_rank(m, confident_title) {
        return Some(upload_queue_only_rank(m));
    }
    let queue_title = m.queue_title.as_ref().and_then(|t| {
        Some(UploadRankField {
            value: t.confident_value()?.to_string(),
            confidence: t.confidence,
        })
    });
    let open_queue = confident_title.is_some_and(crate::rank_queue::title_is_open);
    let r = m.rank_update.clone().unwrap_or_default();
    let mut rank = UploadRank {
        role: field(&r.role, |v| rank_role(v, open_queue)),
        role_rank: field(&r.role_rank, |v| text(v)),
        division: field(&r.division, |v| {
            u8::try_from(*v).ok().filter(|d| (1..=5).contains(d))
        }),
        progress_pct: field(&r.progress_pct, |v| i32::try_from(*v).ok()),
        progress_change: field(&r.progress_change, |v| i32::try_from(*v).ok()),
        change_tags: r.change_tags.as_ref().and_then(|t| {
            // each tag as the site keeps it (trimmed), checked as sent
            let value: Vec<String> = t.value.iter().map(|s| text(s)).collect::<Option<_>>()?;
            let ok = value.len() <= crate::model::RANK_MAX_CHANGE_TAGS;
            sure(t.confidence)
                .filter(|_| ok)
                .map(|confidence| UploadRankField { value, confidence })
        }),
        higher_than_pct: field(&r.higher_than_pct, |v| {
            u8::try_from(*v).ok().filter(|p| *p <= 100)
        }),
        hero_sr: field(&r.hero_sr, |v| u32::try_from(*v).ok()),
        hero_sr_change: field(&r.hero_sr_change, |v| i32::try_from(*v).ok()),
        next_mode_hint: field(&r.next_mode_hint, |v| text(v)),
        queue_title,
        queue: None,
        rank_recognizer: RANK_RECOGNIZER_ID,
    };
    let title_names_queue = rank
        .queue_title
        .as_ref()
        .is_some_and(|t| crate::rank_queue::title_names_role_or_open(&t.value));
    if rank.has_rank_screen_field() || title_names_queue {
        rank.queue = Some(upload_queue(m));
        Some(rank)
    } else {
        // A confident title that does not name ROLE or OPEN, and no rank
        // screen field, is not Competitive evidence: omit the object.
        None
    }
}

/// Quick Play, Unranked or Stadium: the upload sends a queue-only `rank`
/// object and never Competitive rank-screen fields.
fn queue_only_rank(m: &PersonalMatch, confident_title: Option<&str>) -> bool {
    if confident_title.is_some_and(|t| {
        crate::rank_queue::title_is_quick_play(t) || crate::rank_queue::title_is_stadium(t)
    }) {
        return true;
    }
    crate::rank_queue::mode_names_stadium(&m.game_mode)
        || crate::parse::map_mode(m.display_map_name()) == Some("Stadium")
}

/// `rank` with only the decided queue, the confident title when there is
/// one, and the recognizer. Rank-screen fields stay off (#901).
fn upload_queue_only_rank(m: &PersonalMatch) -> UploadRank {
    let queue_title = m.queue_title.as_ref().and_then(|t| {
        Some(UploadRankField {
            value: t.confident_value()?.to_string(),
            confidence: t.confidence,
        })
    });
    UploadRank {
        role: None,
        role_rank: None,
        division: None,
        progress_pct: None,
        progress_change: None,
        change_tags: None,
        higher_than_pct: None,
        hero_sr: None,
        hero_sr_change: None,
        next_mode_hint: None,
        queue_title,
        queue: Some(upload_queue(m)),
        rank_recognizer: RANK_RECOGNIZER_ID,
    }
}

/// The decided `rank.queue` for a game that already has a `rank` object.
/// A Competitive title or board size that does not map is `unknown` with
/// no confidence; a Quick Play title that does not map is `quick_play`.
/// The game is still uploaded.
fn upload_queue(m: &PersonalMatch) -> UploadQueueField {
    // The stored title and role line, each only when sure. The decision
    // takes the role line only to fall back on a role icon (Tank, Damage,
    // Support) with no title and 6 per team: an Open line decides nothing,
    // as it is not sent as the role without an open queue title either.
    let title = m.queue_title.as_ref().and_then(|t| t.confident_value());
    let title_confidence = title.and_then(|_| sure(m.queue_title.as_ref()?.confidence));
    let role = m
        .rank_update
        .as_ref()
        .and_then(|r| r.role.as_ref())
        .and_then(|t| sure(t.confidence).map(|_| t.value.as_str()));
    let role_confidence = m
        .rank_update
        .as_ref()
        .and_then(|r| r.role.as_ref())
        .and_then(|t| sure(t.confidence));
    let decided = crate::rank_queue::decide_rank_queue(
        title,
        title_confidence,
        m.team_size,
        role,
        role_confidence,
        Some(m.game_mode.as_str()),
    );
    UploadQueueField {
        value: decided.value,
        confidence: decided.confidence,
    }
}

/// Where this game's rank belongs locally: the queue and role of the `rank`
/// object the upload sends for this row once the game is sent (`rank.queue`,
/// `rank.role`), so the local value can never say another queue than the
/// site gets. A game the upload holds back for review still has its slot
/// here; it is the same once the game is sent from the same newest row.
/// `None` when that `rank` object is not sent: not Competitive evidence, a
/// title naming Arcade or Custom, or the readers off. Quick Play and
/// Stadium games have a slot whose queue is never a Competitive value.
pub fn rank_slot(m: &PersonalMatch) -> Option<crate::rank_queue::RankSlot> {
    let rank = upload_rank(m)?;
    let rank_read = rank.has_rank_screen_field();
    let tier_read = rank.role_rank.is_some() || rank.division.is_some();
    // `upload_rank` sets the queue on every object it returns; an object
    // without one would be a bug there, and is read as unknown here.
    let queue = rank.queue.unwrap_or(UploadQueueField {
        value: RankQueue::Unknown,
        confidence: None,
    });
    Some(crate::rank_queue::RankSlot {
        rank_read,
        tier_read,
        queue: queue.value,
        queue_confidence: queue.confidence,
        role: rank.role.map(|r| r.value),
    })
}

/// Whether storing `title` on `m` changes the `rank` object the upload
/// sends for it. A warning changes no uploaded byte, and neither does a
/// confident Arcade or Custom title, or a Competitive title naming neither
/// ROLE nor OPEN, on a game with no rank screen read: the store leaves that
/// game's upload state as it is. A Quick Play or Stadium title adds a
/// queue-only `rank` object, so it re-queues. On a game with a rank screen
/// read those titles do change the body (Arcade or Custom drops the whole
/// `rank` object; Quick Play or Stadium replaces it with queue-only
/// fields), so they re-queue it. Decided on the whole `rank` object, never
/// on [`rank_slot`]: a title can change the body and leave the slot as it
/// was.
pub(crate) fn queue_title_changes_upload(
    m: &PersonalMatch,
    title: &crate::model::QueueTitle,
) -> bool {
    let mut with = m.clone();
    with.queue_title = Some(title.clone());
    upload_rank(&with) != upload_rank(m)
}

/// Whether storing `rank` on `m` changes the `rank` object the upload
/// sends for it. A rank whose fields the upload drops (an Open role with no
/// open queue title, values the site would null) changes no uploaded byte,
/// so the store leaves the game's upload state as it is.
pub(crate) fn rank_update_changes_upload(
    m: &PersonalMatch,
    rank: &crate::model::RankUpdate,
) -> bool {
    let mut with = m.clone();
    with.rank_update = Some(rank.clone());
    upload_rank(&with) != upload_rank(m)
}

impl UploadRank {
    /// A field read on the rank screen itself, not the pre-game title.
    fn has_rank_screen_field(&self) -> bool {
        // No `..`. A field read on the rank screen goes in the `||` chain
        // below and gets a row in
        // `each_rank_screen_field_alone_sends_a_rank_object`. Only fields
        // not read on the rank screen (`queue_title`, `queue`,
        // `rank_recognizer`) are ignored with `_`.
        let Self {
            role,
            role_rank,
            division,
            progress_pct,
            progress_change,
            change_tags,
            higher_than_pct,
            hero_sr,
            hero_sr_change,
            next_mode_hint,
            queue_title: _,
            queue: _,
            rank_recognizer: _,
        } = self;
        role.is_some()
            || role_rank.is_some()
            || division.is_some()
            || progress_pct.is_some()
            || progress_change.is_some()
            || change_tags.is_some()
            || higher_than_pct.is_some()
            || hero_sr.is_some()
            || hero_sr_change.is_some()
            || next_mode_hint.is_some()
    }

    /// No field read: what [`upload_rank`] never sends. Kept for tests
    /// that build a partial object with `..UploadRank::none()`.
    #[cfg(test)]
    pub(super) fn none() -> Self {
        Self {
            role: None,
            role_rank: None,
            division: None,
            progress_pct: None,
            progress_change: None,
            change_tags: None,
            higher_than_pct: None,
            hero_sr: None,
            hero_sr_change: None,
            next_mode_hint: None,
            queue_title: None,
            queue: None,
            rank_recognizer: RANK_RECOGNIZER_ID,
        }
    }
}

/// A stored rank value with a confidence the site keeps (finite, above 0,
/// at most 1), mapped by `map`; `None` drops the field.
fn field<V: RankValue, T>(
    stored: &Option<V>,
    map: impl Fn(&V::Value) -> Option<T>,
) -> Option<UploadRankField<T>> {
    let s = stored.as_ref()?;
    Some(UploadRankField {
        confidence: sure(s.confidence())?,
        value: map(s.value())?,
    })
}

fn sure(confidence: f32) -> Option<f32> {
    (confidence.is_finite() && confidence > 0.0 && confidence <= 1.0).then_some(confidence)
}

/// Text the site keeps: trimmed, not empty, at most
/// `scuffed_types::api::RANK_STRING_MAX_CHARS` characters.
fn text(v: &str) -> Option<String> {
    let v = v.trim();
    (!v.is_empty() && v.chars().count() <= scuffed_types::api::RANK_STRING_MAX_CHARS)
        .then(|| v.to_string())
}

/// The stored role as the site's [`RankRole`], parsed with its own serde
/// spelling (a spelling it does not know is not sent). `Open` only when the
/// game's queue title names open queue: the reader reads it from a missing
/// role line, which another screen state can show too. An icon role (Tank,
/// Damage, Support) never with an open queue title: open queue screens have
/// no role line, so an icon read there is a misread.
fn rank_role(v: &str, open_queue: bool) -> Option<RankRole> {
    let role = crate::rank_queue::parse_rank_role(v)?;
    let sent = match role {
        RankRole::Tank | RankRole::Damage | RankRole::Support => !open_queue,
        RankRole::Open => open_queue,
    };
    sent.then_some(role)
}

/// A stored rank field: its value and confidence.
trait RankValue {
    type Value: ?Sized;
    fn value(&self) -> &Self::Value;
    fn confidence(&self) -> f32;
}

impl RankValue for crate::model::RankText {
    type Value = String;
    fn value(&self) -> &String {
        &self.value
    }
    fn confidence(&self) -> f32 {
        self.confidence
    }
}

impl RankValue for crate::model::RankNumber {
    type Value = i64;
    fn value(&self) -> &i64 {
        &self.value
    }
    fn confidence(&self) -> f32 {
        self.confidence
    }
}

impl Deref for UploadEntry {
    type Target = StatsUploadEntry;

    fn deref(&self) -> &StatsUploadEntry {
        &self.entry
    }
}

impl DerefMut for UploadEntry {
    fn deref_mut(&mut self) -> &mut StatsUploadEntry {
        &mut self.entry
    }
}

/// The body `upload_matches` posts: the site's `StatsUploadRequest` with
/// [`UploadEntry`] matches.
#[derive(Debug, Clone, Serialize)]
pub struct UploadRequest {
    pub matches: Vec<UploadEntry>,
    pub deleted_sessions: Vec<String>,
    /// Local main account, omitted when unknown or invalid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_account: Option<String>,
}

/// True when this row must stay on the machine until the member picks
/// a map or hero. See [`crate::parse::review_suspect_fields`].
pub fn row_needs_review(row: &PersonalMatch) -> bool {
    !crate::parse::review_suspect_fields(row.display_map_name(), &row.game_mode, row.display_hero())
        .is_empty()
}

/// A Stadium map whose confident title names Arcade or Custom. Stadium
/// maps upload, and Arcade or Custom send no `rank` object, so uploading
/// the row would omit `rank.queue` and leak into omitted-`?queue=` main
/// averages. Arcade or Custom on a Stadium map stays on the machine.
pub fn row_is_arcade_or_custom_on_stadium(row: &PersonalMatch) -> bool {
    let stadium = crate::rank_queue::mode_names_stadium(&row.game_mode)
        || crate::parse::map_mode(row.display_map_name()) == Some("Stadium");
    stadium
        && row
            .queue_title
            .as_ref()
            .and_then(|t| t.confident_value())
            .is_some_and(crate::rank_queue::title_is_arcade_or_custom)
}

/// True when [`upload_request`] leaves this row out: it needs review, or
/// it is Arcade or Custom on a Stadium map.
pub fn row_held_off_upload(row: &PersonalMatch) -> bool {
    row_needs_review(row) || row_is_arcade_or_custom_on_stadium(row)
}

/// The JSON body `upload_matches` posts. A pure function so tests can pin
/// the exact bytes (for example, that shadow mode leaves them unchanged).
///
/// A row whose map is empty or unrecognised, whose sent mode would be
/// empty, or whose hero is `Unknown` is left out. The server stores a
/// required string for `map_name` and `hero`, so an empty map and the
/// literal `Unknown` are what showed up in stats. Null and omitted `hero`
/// both fail decode, so the match is omitted instead of either of those.
pub fn upload_request(matches: &[PersonalMatch], deleted_sessions: &[String]) -> UploadRequest {
    let entries: Vec<UploadEntry> = matches
        .iter()
        .filter(|m| !row_held_off_upload(m))
        // Upload the effective (corrected-if-present, else OCR) values so
        // server aggregates and the leaderboard reflect manual fixes, and
        // flag edited rows for the site badge. The immutable OCR reads stay
        // local; the transparency detail lives in the tracker GUI.
        .filter_map(|m| {
            if let Some(heroes) = m.teammate_heroes.as_ref()
                && crate::teammate_heroes::validate_board_heroes(heroes).is_err()
            {
                tracing::warn!(
                    target: "scuffed_stat_tracker",
                    session_id = %m.session_id,
                    "teammate_heroes failed the privacy check at upload; the field is not on the upload body"
                );
            }
            let hero = m.display_hero().to_string();
            let map_name = m.display_map_name().to_string();
            let game_mode = crate::parse::uploaded_game_mode(&map_name, &m.game_mode);
            if crate::parse::upload_identity_blank(&map_name, &game_mode, &hero) {
                return None;
            }
            let entry = StatsUploadEntry {
                session_id: m.session_id.clone(),
                hero,
                map_name,
                game_mode,
                role: m.display_role().to_string(),
                outcome: m.display_outcome().to_string(),
                elims: m.display_elims(),
                deaths: m.display_deaths(),
                assists: m.display_assists(),
                damage: m.display_damage(),
                healing: m.display_healing(),
                mitigation: m.display_mitigation(),
                played_at: chrono::DateTime::<chrono::Utc>::from(m.played_at),
                edited: m.is_edited(),
                // A string on every row, including a full fallback's ocr-v1.
                // None is what an older client omits; this client does not.
                recognizer: Some(m.stored_recognizer().to_string()),
                suspect_fields: crate::suspect::upload_suspect_fields(&m.suspect_fields),
                // None omits the key. An older server that ignores
                // name_recognizer still accepts the rest of the row.
                name_recognizer: m
                    .name_recognizer
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .map(str::to_string),
                account: m
                    .account
                    .as_deref()
                    .and_then(scuffed_types::api::normalize_upload_account),
            };
            Some(UploadEntry {
                entry,
                // Plain values only, None (no key) when nothing was read.
                bans_picks: upload_bans_picks(m.bans_picks.as_deref()),
                // Every rank-v1 field, or no key.
                rank: upload_rank(m),
            })
        })
        .collect();
    UploadRequest {
        matches: entries,
        deleted_sessions: deleted_sessions.to_vec(),
        main_account: None,
    }
}

/// [`upload_request`] with the tracker's local main account on the body.
pub fn upload_request_with_main(
    matches: &[PersonalMatch],
    deleted_sessions: &[String],
    main_account: Option<&str>,
) -> UploadRequest {
    let mut request = upload_request(matches, deleted_sessions);
    request.main_account = main_account.and_then(scuffed_types::api::normalize_upload_account);
    request
}
