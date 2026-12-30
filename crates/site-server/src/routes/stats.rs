use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use scuffed_auth::server::session::ErrorResponse;
use scuffed_db::{
    AuditAction, AuditTargetType, DaemonToken, HeroStats, MapStats, OrgRole, PersonalMatch,
    PersonalStats, RoleStats, StatsQueueScope,
};
use scuffed_types::api::{
    BreakdownGroupBy, BreakdownStats, CreateDaemonTokenRequest, CreateDaemonTokenResponse,
    CursorResponse, DaemonConfigResponse, MemberSettingsResponse, NAME_RECOGNIZER_ID_ERROR,
    PaginationParams, QUEUE_QUERY_ERROR, RECOGNIZER_ID_ERROR, SUSPECT_FIELDS_ERROR, SeasonQuery,
    StatsHiddenError, StatsQueueQuery, StatsUploadBody, StatsVisibility, TokenCheckResponse,
    UPLOAD_HERO_UNKNOWN, UploadAccountParse, is_upload_hero_unknown, parse_filled_role_query,
    parse_upload_account_json, resolve_bans_picks, resolve_name_recognizer, resolve_rank,
    resolve_recognizer, resolve_suspect_fields, validate_deleted_session, validate_upload_entry,
};
use scuffed_types::{
    STATS_UPLOAD_MAX_DELETED_SESSIONS, STATS_UPLOAD_MAX_MATCHES, hero_key_to_name,
    role_for_hero_name,
};

use crate::extractors::{
    DaemonUser, LimitedUploadDaemon, OfficerUser, OpaqueDaemonUser, OrgMember,
};
use crate::routes::audit_log::audit;
use crate::routes::leaderboards::resolve_season_window;
use crate::routes::stats_accounts::{AccountQuery, crew_scope, owner_scope};
use crate::state::AppState;

/// Store a known hero under its display name, with the role from the hero
/// table.
///
/// 0.5.0-alpha.1 and alpha.2 trackers on the new reader send the pack key
/// (`wrecking-ball`, `ana`) as the hero and guess the role from it, which
/// gives Damage for hyphenated tanks and supports. Leaderboards and hero
/// stats group on the exact string, so `ana` and `Ana` split. `Unknown` in
/// any case is stored as `Unknown`, matching the rows already in live data.
fn normalize_hero(hero: String, role: String) -> (String, String) {
    if is_upload_hero_unknown(&hero) {
        return (UPLOAD_HERO_UNKNOWN.to_string(), role);
    }
    let Some(display) = hero_key_to_name(&hero) else {
        return (hero, role);
    };
    let role = role_for_hero_name(display).map_or(role, |r| r.to_string());
    (display.to_string(), role)
}

/// Rejection from [`upload_stats`]. Existing `{error}` bodies and the batch
/// cap's `{code}` body both become responses.
pub(crate) struct UploadReject(Box<Response>);

impl From<(StatusCode, Json<ErrorResponse>)> for UploadReject {
    fn from(err: (StatusCode, Json<ErrorResponse>)) -> Self {
        Self(Box::new(err.into_response()))
    }
}

impl IntoResponse for UploadReject {
    fn into_response(self) -> Response {
        *self.0
    }
}

fn bad_request(error: String) -> UploadReject {
    (StatusCode::BAD_REQUEST, Json(ErrorResponse { error })).into()
}

/// 422 for a `bans_picks` value that cannot be stored. Same `{error}` body as
/// the other upload checks.
fn unprocessable(error: String) -> UploadReject {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(ErrorResponse { error }),
    )
        .into()
}

fn batch_over_cap(body: &StatsUploadBody) -> bool {
    body.matches.len() > STATS_UPLOAD_MAX_MATCHES
        || body.deleted_sessions.len() > STATS_UPLOAD_MAX_DELETED_SESSIONS
}

fn batch_too_large() -> UploadReject {
    let body = format!(
        r#"{{"code":"batch_too_large","max_matches":{STATS_UPLOAD_MAX_MATCHES},"max_deleted_sessions":{STATS_UPLOAD_MAX_DELETED_SESSIONS}}}"#
    );
    UploadReject(Box::new(
        Response::builder()
            .status(StatusCode::PAYLOAD_TOO_LARGE)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CACHE_CONTROL, "no-store")
            .body(axum::body::Body::from(body))
            .expect("batch_too_large response"),
    ))
}

/// First tracker release whose legacy (no session id) uploads may reuse the
/// stored row at the same `played_at` (alpha.3 item 22, PR 649 blocker 1).
const LEGACY_REUSE_MIN_TRACKER: &str = "0.6.0-alpha.3";

/// Tracker version from a `scuffed-stat-tracker/<semver>` User-Agent. `None`
/// for a missing, foreign or unparseable User-Agent.
pub(crate) fn tracker_version(headers: &HeaderMap) -> Option<semver::Version> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .and_then(|ua| ua.strip_prefix("scuffed-stat-tracker/"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|v| semver::Version::parse(v).ok())
}

/// Legacy id rule for this upload, from its `User-Agent`.
///
/// Only `scuffed-stat-tracker/<version>` at `0.6.0-alpha.3` or newer (semver
/// order, so `0.6.0-alpha.2.3` is older and `0.6.0` is newer) reuses the
/// stored row. A missing, foreign or unparseable User-Agent keeps the
/// pre-alpha.3 behaviour: an edited game is a new row and the original is
/// never overwritten.
fn legacy_id_reuse(headers: &HeaderMap) -> scuffed_db::LegacyIdReuse {
    let min = semver::Version::parse(LEGACY_REUSE_MIN_TRACKER).expect("valid min tracker version");
    match tracker_version(headers) {
        Some(v) if v >= min => scuffed_db::LegacyIdReuse::ByPlayedAt,
        _ => scuffed_db::LegacyIdReuse::Off,
    }
}

/// Upload response. Same keys as [`StatsUploadResponse`], plus
/// `account_ignored` when a present `account` was invalid. The shared
/// tracker type stays unchanged so older clients keep compiling.
#[derive(serde::Serialize)]
pub(crate) struct StatsUploadHttpResponse {
    inserted: u32,
    skipped: u32,
    deleted: u32,
    #[serde(skip_serializing_if = "account_ignored_is_zero")]
    account_ignored: u32,
}

fn account_ignored_is_zero(n: &u32) -> bool {
    *n == 0
}

/// POST /api/stats/upload — bulk upload personal matches (daemon token auth)
pub(crate) async fn upload_stats(
    State(state): State<AppState>,
    daemon: LimitedUploadDaemon,
    headers: HeaderMap,
    Json(body): Json<StatsUploadBody>,
) -> Result<Json<StatsUploadHttpResponse>, UploadReject> {
    if crate::stats_upload_limits::stats_upload_batch_cap_enabled() && batch_over_cap(&body) {
        return Err(batch_too_large());
    }

    if body.matches.is_empty() && body.deleted_sessions.is_empty() {
        return Ok(Json(StatsUploadHttpResponse {
            inserted: 0,
            skipped: 0,
            deleted: 0,
            account_ignored: 0,
        }));
    }

    // Reject the whole batch before any write. A bad recognizer id, a bad
    // name_recognizer id, or a bad suspect_fields list must not be stored,
    // and a later entry must not leave the earlier ones committed.
    // deleted_sessions is not applied either.
    // `recognizer` is checked first. A match that fails both reports that error.
    //
    // After those, each match must pass `validate_upload_entry` (API-3,
    // DB19): 64-character strings, a known hero or `Unknown`, a played_at
    // window, and
    // numeric ceilings. The message keeps the `matches[n]: ` prefix so the
    // tracker can isolate the one bad row. A long deleted_sessions entry is
    // a 400 for the whole request.
    //
    // `bans_picks` is checked after `suspect_fields` and before
    // `validate_upload_entry`. An unknown hero key is stored as null. A
    // wrong shape, more than 4 bans, more than 6 picks, a bad team, or a
    // bad recognizer is a 422 for the whole batch, with the same
    // `matches[n]: ` prefix.
    //
    // `rank` is never checked here: `resolve_rank` turns bad or unknown parts
    // into null when the row is built, so rank data cannot reject a game.
    for (i, session_id) in body.deleted_sessions.iter().enumerate() {
        if let Err(message) = validate_deleted_session(session_id) {
            return Err(bad_request(format!("deleted_sessions[{i}]: {message}")));
        }
    }
    let now = chrono::Utc::now();
    let mut recognizers = Vec::with_capacity(body.matches.len());
    let mut name_recognizers = Vec::with_capacity(body.matches.len());
    let mut suspect_lists = Vec::with_capacity(body.matches.len());
    let mut bans_picks_list = Vec::with_capacity(body.matches.len());
    for (i, entry) in body.matches.iter().enumerate() {
        match resolve_recognizer(&entry.recognizer) {
            Ok(id) => recognizers.push(id),
            Err(_) => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(ErrorResponse {
                        error: format!("matches[{i}]: {RECOGNIZER_ID_ERROR}"),
                    }),
                )
                    .into());
            }
        }
        match resolve_name_recognizer(&entry.name_recognizer) {
            Ok(id) => name_recognizers.push(id),
            Err(_) => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(ErrorResponse {
                        error: format!("matches[{i}]: {NAME_RECOGNIZER_ID_ERROR}"),
                    }),
                )
                    .into());
            }
        }
        match resolve_suspect_fields(&entry.suspect_fields) {
            Ok(names) => suspect_lists.push(names),
            Err(_) => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(ErrorResponse {
                        error: format!("matches[{i}]: {SUSPECT_FIELDS_ERROR}"),
                    }),
                )
                    .into());
            }
        }
        match resolve_bans_picks(entry.bans_picks.as_ref()) {
            Ok(bans_picks) => bans_picks_list.push(bans_picks),
            Err(message) => return Err(unprocessable(format!("matches[{i}]: {message}"))),
        }
        if let Err(message) = validate_upload_entry(&entry.entry, now) {
            return Err(bad_request(format!("matches[{i}]: {message}")));
        }
    }

    let total = body.matches.len() as u32;

    let parsed_accounts: Vec<UploadAccountParse> = body
        .matches
        .iter()
        .map(|m| parse_upload_account_json(m.account.as_ref()))
        .collect();
    let mut account_ignored = parsed_accounts
        .iter()
        .filter(|p| matches!(p, UploadAccountParse::Invalid))
        .count() as u32;
    let main_account = match parse_upload_account_json(body.main_account.as_ref()) {
        UploadAccountParse::Valid(name) => Some(name),
        UploadAccountParse::Absent | UploadAccountParse::Invalid => None,
    };
    let stored_account_inputs: Vec<Option<Result<String, ()>>> = body
        .matches
        .iter()
        .zip(parsed_accounts.iter())
        .filter(|(e, _)| matches!(e.entry.outcome.as_str(), "victory" | "defeat" | "draw"))
        .map(|(_, parsed)| match parsed {
            UploadAccountParse::Valid(name) => Some(Ok(name.clone())),
            UploadAccountParse::Absent | UploadAccountParse::Invalid => None,
        })
        .collect();
    let valid_in_batch = parsed_accounts
        .iter()
        .any(|p| matches!(p, UploadAccountParse::Valid(_)));
    let (account_ids, cap_ignored) = state
        .db
        .ingest_upload_accounts(
            &daemon.member.id,
            if valid_in_batch {
                main_account.as_deref()
            } else {
                None
            },
            &stored_account_inputs,
        )
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;
    account_ignored += cap_ignored;

    // Entries whose outcome the schema would reject ('unknown', garbage) are
    // skipped, not 500'd: a single bad entry used to fail the whole batch,
    // and the client retried it forever — wedging sync for everything behind
    // it. Well-behaved clients hold 'unknown' back until the outcome is known.
    let stub_matches: Vec<PersonalMatch> = body
        .matches
        .into_iter()
        .zip(recognizers)
        .zip(name_recognizers)
        .zip(suspect_lists)
        .zip(bans_picks_list)
        .map(
            |((((entry, recognizer), name_recognizer), suspect_fields), bans_picks)| {
                (
                    entry,
                    recognizer,
                    name_recognizer,
                    suspect_fields,
                    bans_picks,
                )
            },
        )
        .filter(|(e, _, _, _, _)| matches!(e.entry.outcome.as_str(), "victory" | "defeat" | "draw"))
        .zip(account_ids)
        .map(
            |((e, recognizer, name_recognizer, suspect_fields, bans_picks), account_id)| {
                // Rank data is best effort: bad parts become null, never a reject.
                let rank = resolve_rank(e.rank.as_ref());
                let e = e.entry;
                let (hero, role) = normalize_hero(e.hero, e.role);
                PersonalMatch {
                    id: String::new(),
                    member_id: daemon.member.id.clone(),
                    session_id: e.session_id,
                    hero,
                    map_name: e.map_name,
                    game_mode: e.game_mode,
                    role,
                    outcome: e.outcome,
                    elims: e.elims,
                    deaths: e.deaths,
                    assists: e.assists,
                    damage: e.damage,
                    healing: e.healing,
                    mitigation: e.mitigation,
                    played_at: e.played_at,
                    uploaded_at: chrono::Utc::now(),
                    edited: e.edited,
                    recognizer,
                    name_recognizer,
                    suspect_fields,
                    bans_picks,
                    rank,
                    account_id,
                    account: None,
                }
            },
        )
        .collect();
    let dropped = total - stub_matches.len() as u32;
    if dropped > 0 {
        tracing::warn!(
            member_id = %daemon.member.id,
            dropped,
            "stats upload contained entries with unstorable outcomes — skipped"
        );
    }

    let reuse = legacy_id_reuse(&headers);
    let left_crew_view = if stub_matches.is_empty() {
        false
    } else {
        state
            .db
            .upload_left_crew_view(&daemon.member.id, &stub_matches, reuse)
            .await
            .map_err(|_e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse {
                        error: "Internal error".into(),
                    }),
                )
            })?
    };

    let inserted = if stub_matches.is_empty() {
        0
    } else {
        state
            .db
            .upsert_personal_matches_with(&daemon.member.id, &stub_matches, reuse)
            .await
            .map_err(|_e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse {
                        error: "Internal error".into(),
                    }),
                )
            })?
    };
    if left_crew_view {
        state.leaderboard_cache.invalidate();
    }

    // Tombstones: sessions the user deleted locally. Scoped to this member's
    // rows by the query itself.
    let deleted = state
        .db
        .delete_personal_matches_by_sessions(&daemon.member.id, &body.deleted_sessions)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;

    audit(
        &state.db,
        &daemon.member.id,
        AuditAction::UploadedPersonalStats,
        AuditTargetType::PersonalStats,
        &daemon.member.id,
        Some(&format!("{inserted} matches uploaded, {deleted} deleted")),
    )
    .await;

    Ok(Json(StatsUploadHttpResponse {
        inserted,
        skipped: total - inserted,
        deleted,
        account_ignored,
    }))
}

/// Optional `queue` on stats reads. Omitted means the route default.
#[derive(Debug, Default, Deserialize)]
pub struct QueueQuery {
    /// Queue bucket or the Competitive group. Omitted means every queue, or
    /// main averages without Stadium.
    pub queue: Option<String>,
}

fn parse_queue_filter(
    raw: Option<&str>,
) -> Result<Option<StatsQueueQuery>, (StatusCode, Json<ErrorResponse>)> {
    match raw {
        None => Ok(None),
        Some(raw) => StatsQueueQuery::parse(raw)
            .map(Some)
            .ok_or_else(|| invalid_query(QUEUE_QUERY_ERROR)),
    }
}

fn query_scope(queue: StatsQueueQuery) -> StatsQueueScope {
    match queue {
        StatsQueueQuery::Competitive => StatsQueueScope::Competitive,
        StatsQueueQuery::Bucket(queue) => StatsQueueScope::Only(queue),
    }
}

/// Main averages: omitted `?queue=` drops Stadium. An explicit bucket or the
/// Competitive group is kept.
fn aggregate_scope(queue: Option<StatsQueueQuery>) -> StatsQueueScope {
    match queue {
        None => StatsQueueScope::Main,
        Some(queue) => query_scope(queue),
    }
}

/// Match lists and breakdown: omitted `?queue=` keeps every queue, Stadium included.
fn list_scope(queue: Option<StatsQueueQuery>) -> StatsQueueScope {
    match queue {
        None => StatsQueueScope::All,
        Some(queue) => query_scope(queue),
    }
}

/// GET /api/stats/me — personal stats overview (session auth)
///
/// Query: `?season=<id>` and optional `?queue=`. Omitted `queue` is main
/// averages and leaves Stadium out. `queue=competitive` keeps the four
/// Competitive queues. An unknown `queue` is 400.
pub async fn my_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<PersonalStats>, (StatusCode, Json<ErrorResponse>)> {
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = owner_scope(&state, &member.member.id, aq.account.as_deref()).await?;
    state
        .db
        .get_personal_stats_scoped(&member.member.id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// Optional `queue` and `role` on `GET /api/stats/me/matches`.
#[derive(Debug, Default, Deserialize)]
pub struct MatchListQuery {
    /// Queue bucket or the Competitive group. Omitted means every queue.
    pub queue: Option<String>,
    /// Filled role label (`Tank`, `Damage`, or `Support`). Omitted means every role.
    pub role: Option<String>,
}

/// `group_by` on `GET /api/stats/me/breakdown`.
#[derive(Debug, Default, Deserialize)]
pub struct BreakdownQuery {
    /// `queue,role`, `queue`, or `role`. Omitted means `queue,role`.
    pub group_by: Option<String>,
}

fn invalid_query(error: &str) -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::BAD_REQUEST,
        Json(ErrorResponse {
            error: error.to_string(),
        }),
    )
}

/// GET /api/stats/me/matches — personal match history (session auth, paginated)
///
/// Each item's `role` is filled at read time with
/// [`scuffed_types::filled_role_label`]: a recognized stored role is kept, an
/// empty or unrecognized one takes the hero's current role, and a hero not on
/// the list keeps `""`. The stored row is not changed.
///
/// Optional `queue` and `role` filter the list in SQL before paging. Omitting
/// both is the unfiltered list. `queue=competitive` keeps the four Competitive
/// queues. A value that is not a queue filter or a filled role label is 400.
pub async fn my_matches(
    State(state): State<AppState>,
    member: OrgMember,
    Query(pagination): Query<PaginationParams>,
    Query(sq): Query<SeasonQuery>,
    Query(filters): Query<MatchListQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<CursorResponse<PersonalMatch>>, (StatusCode, Json<ErrorResponse>)> {
    let (limit, offset) = pagination.resolve();
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let queue = parse_queue_filter(filters.queue.as_deref())?;
    let accounts = owner_scope(&state, &member.member.id, aq.account.as_deref()).await?;
    let role = match filters.role.as_deref() {
        None => None,
        Some(raw) => Some(
            parse_filled_role_query(raw)
                .ok_or_else(|| invalid_query("role must be Tank, Damage, or Support"))?,
        ),
    };
    let mut items = state
        .db
        .list_personal_matches_account_scoped(
            &member.member.id,
            limit,
            offset,
            season,
            list_scope(queue),
            role,
            &accounts,
        )
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;
    // Read-time role fill only: the stored row keeps its role.
    for m in &mut items {
        m.role = scuffed_types::filled_role_label(&m.role, &m.hero);
    }
    state
        .db
        .attach_match_accounts(&member.member.id, &mut items)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;
    Ok(Json(CursorResponse::from_oversized(items, limit, offset)))
}

/// GET /api/stats/me/matches/{id}: one of the caller's own games (session auth).
///
/// `id` is the `id` of a row on [`my_matches`]. The body is that same row
/// (same fields, including `edited`, `recognizer` and `suspect_fields`), with
/// `role` filled at read time the same way. A key that does not exist, a
/// malformed key and another member's game are all the same 404, so the
/// route does not reveal whether someone else's game exists. Auth matches
/// [`my_matches`]: 401 without a session, 403 for inactive members.
pub async fn my_match(
    State(state): State<AppState>,
    member: OrgMember,
    Path(id): Path<String>,
) -> Result<Json<PersonalMatch>, (StatusCode, Json<ErrorResponse>)> {
    let found = state
        .db
        .get_personal_match_for_member(&member.member.id, &id)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;
    let mut m = found.ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "Match not found".into(),
            }),
        )
    })?;
    // Read-time role fill only, as on the list: the stored row keeps its role.
    m.role = scuffed_types::filled_role_label(&m.role, &m.hero);
    let mut rows = [m];
    state
        .db
        .attach_match_accounts(&member.member.id, &mut rows)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;
    let [m] = rows;
    Ok(Json(m))
}

/// GET /api/stats/me/heroes — per-hero stats (session auth)
pub async fn my_hero_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<Vec<HeroStats>>, (StatusCode, Json<ErrorResponse>)> {
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = owner_scope(&state, &member.member.id, aq.account.as_deref()).await?;
    state
        .db
        .get_hero_stats_in_scoped(&member.member.id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// GET /api/stats/me/roles: per-role stats from the stored match role, filled at read time (session auth).
///
/// Query: `?season=<id>`, the same window as [`my_hero_stats`] (omitted or blank
/// is all time; an unknown id is 404), and optional `?queue=`. Omitted `queue`
/// is main averages and leaves Stadium out.
///
/// Response: a JSON array of [`RoleStats`] (`role`, `matches`, `wins`, `losses`,
/// `draws`, `avg_elims`, `avg_deaths`, `avg_damage`, `avg_healing`). Grouped by
/// the `personal_match.role` column, filled at read time: a recognized stored
/// role is kept, an empty or unrecognized one takes the hero's current role
/// (`scuffed_types::filled_role_label`). Only games with a hero not on the list
/// stay in the `""` row. Stored roles are never rewritten. Ordered by `matches`
/// descending, then `role` ascending.
///
/// Auth matches [`my_hero_stats`]: a session is required (401 when anonymous or
/// the bearer is not a session). Inactive or suspended members are 403.
pub async fn my_role_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<Vec<RoleStats>>, (StatusCode, Json<ErrorResponse>)> {
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = owner_scope(&state, &member.member.id, aq.account.as_deref()).await?;
    state
        .db
        .get_filled_role_stats_scoped(&member.member.id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// GET /api/stats/me/breakdown: stats grouped by queue and filled role (session auth).
///
/// Query: `?season=<id>`, the same window as [`my_role_stats`],
/// `?group_by=queue,role` (the default when omitted), `queue`, or `role`,
/// and optional `?queue=`. Omitted `queue` keeps every bucket, Stadium
/// included, so Site can show Stadium counts. `queue=competitive` keeps the
/// four Competitive buckets. Any other `group_by` or `queue` is 400.
///
/// Response: a JSON array of [`BreakdownStats`]. `queue` is present when the
/// group includes queue, and `role` when it includes role. The role is the
/// filled role from [`my_role_stats`], including `""` for an unknown hero.
/// Queue buckets are the [`BreakdownQueue`] wire strings. Counts and averages
/// follow [`RoleStats`]. Ordering is matches descending, then queue, then role.
///
/// Auth matches [`my_role_stats`].
pub async fn my_breakdown(
    State(state): State<AppState>,
    member: OrgMember,
    Query(sq): Query<SeasonQuery>,
    Query(gq): Query<BreakdownQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<Vec<BreakdownStats>>, (StatusCode, Json<ErrorResponse>)> {
    let group_by = BreakdownGroupBy::from_query(gq.group_by.as_deref())
        .map_err(|_| invalid_query("group_by must be queue,role, queue, or role"))?;
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = owner_scope(&state, &member.member.id, aq.account.as_deref()).await?;
    state
        .db
        .get_stats_breakdown_scoped(
            &member.member.id,
            season,
            group_by,
            list_scope(queue),
            &accounts,
        )
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// GET /api/stats/me/maps — per-map stats (session auth)
pub async fn my_map_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<Vec<MapStats>>, (StatusCode, Json<ErrorResponse>)> {
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = owner_scope(&state, &member.member.id, aq.account.as_deref()).await?;
    state
        .db
        .get_map_stats_scoped(&member.member.id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

fn stats_forbidden(error: &str) -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::FORBIDDEN,
        Json(ErrorResponse {
            error: error.to_string(),
        }),
    )
}

fn internal_error() -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse {
            error: "Internal error".into(),
        }),
    )
}

pub(crate) async fn ensure_member_stats_visible(
    state: &AppState,
    viewer: &OrgMember,
    target_id: &str,
) -> Result<(), (StatusCode, Json<ErrorResponse>)> {
    let visibility = state
        .db
        .get_stats_visibility(target_id)
        .await
        .map_err(|_e| internal_error())?;
    if let Some(error) = visibility.denial(
        true,
        viewer.member.id == target_id,
        viewer.member.org_role.is_at_least(OrgRole::Officer),
    ) {
        return Err(stats_forbidden(error));
    }
    Ok(())
}

/// GET /api/stats/member/:id — view another member's stats (session auth).
///
/// `public` and `members` are visible to any active member. `private` is the
/// owner or an officer. Anyone else gets 403 `stats_private`.
pub async fn member_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Path(member_id): Path<String>,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<PersonalStats>, (StatusCode, Json<ErrorResponse>)> {
    ensure_member_stats_visible(&state, &member, &member_id).await?;
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = crew_scope(&state, &member_id, aq.account.as_deref()).await?;
    state
        .db
        .get_personal_stats_scoped(&member_id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// GET /api/stats/member/:id/heroes — view another member's hero stats
pub async fn member_hero_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Path(member_id): Path<String>,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<Vec<HeroStats>>, (StatusCode, Json<ErrorResponse>)> {
    ensure_member_stats_visible(&state, &member, &member_id).await?;
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = crew_scope(&state, &member_id, aq.account.as_deref()).await?;
    state
        .db
        .get_hero_stats_in_scoped(&member_id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// GET /api/stats/member/:id/roles — another member's per-role stats (session auth).
///
/// Same query, [`RoleStats`] shape, and ordering as [`my_role_stats`].
/// Visibility matches [`member_stats`]: `public` and `members` for any active
/// member, `private` for the owner or an officer. A missing id with public
/// visibility returns `[]`. Anonymous requests are 401; inactive or suspended
/// callers are 403 `Membership inactive` before this check.
pub async fn member_role_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Path(member_id): Path<String>,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<Vec<RoleStats>>, (StatusCode, Json<ErrorResponse>)> {
    ensure_member_stats_visible(&state, &member, &member_id).await?;
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = crew_scope(&state, &member_id, aq.account.as_deref()).await?;
    state
        .db
        .get_filled_role_stats_scoped(&member_id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// GET /api/stats/member/:id/maps — view another member's map stats
pub async fn member_map_stats(
    State(state): State<AppState>,
    member: OrgMember,
    Path(member_id): Path<String>,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<Vec<MapStats>>, (StatusCode, Json<ErrorResponse>)> {
    ensure_member_stats_visible(&state, &member, &member_id).await?;
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = crew_scope(&state, &member_id, aq.account.as_deref()).await?;
    state
        .db
        .get_map_stats_scoped(&member_id, season, aggregate_scope(queue), &accounts)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// Rejection from the officer match routes. Most are the usual `{error}`
/// body. A member whose setting hides their matches gets [`StatsHiddenError`].
pub(crate) struct OfficerMatchReject(Box<Response>);

impl From<(StatusCode, Json<ErrorResponse>)> for OfficerMatchReject {
    fn from(err: (StatusCode, Json<ErrorResponse>)) -> Self {
        Self(Box::new(err.into_response()))
    }
}

impl OfficerMatchReject {
    /// 403 [`StatsHiddenError`]: exactly `{"error":"hidden_by_member","message":"..."}`.
    fn hidden_by_member() -> Self {
        let body = Json(StatsHiddenError::hidden_by_member());
        Self(Box::new((StatusCode::FORBIDDEN, body).into_response()))
    }
}

impl IntoResponse for OfficerMatchReject {
    fn into_response(self) -> Response {
        *self.0
    }
}

/// Gate for the officer match routes. Runs before any match query, so a
/// blocked read touches no match data and reveals no counts or dates.
///
/// The officer's own id is always allowed. Another member must exist (404
/// `Member not found`), and their `stats_visibility` must allow officers per
/// [`StatsVisibility::officer_match_denial`]. Otherwise 403 with
/// [`StatsHiddenError`].
async fn ensure_officer_match_access(
    state: &AppState,
    officer: &OfficerUser,
    target_id: &str,
) -> Result<(), OfficerMatchReject> {
    let owner = officer.member.id == target_id;
    if !owner {
        let target = state.db.get_member_safe(target_id).await.map_err(|e| {
            tracing::error!(
                error = %e,
                member_id = ?target_id,
                "officer match view: member lookup failed"
            );
            internal_error()
        })?;
        if target.is_none() {
            let body = Json(ErrorResponse {
                error: "Member not found".into(),
            });
            return Err((StatusCode::NOT_FOUND, body).into());
        }
    }
    let visibility = state
        .db
        .get_stats_visibility(target_id)
        .await
        .map_err(|e| {
            tracing::error!(
                error = %e,
                member_id = ?target_id,
                "officer match view: stats visibility lookup failed"
            );
            internal_error()
        })?;
    if visibility.officer_match_denial(owner).is_some() {
        return Err(OfficerMatchReject::hidden_by_member());
    }
    Ok(())
}

/// GET /api/stats/member/{id}/matches: a member's match history, for officers
/// (session auth, paginated).
///
/// Same query, pagination and row shape as [`my_matches`], including
/// `suspect_fields` and the read-time role fill. 401 without a session, 403
/// `Officer access required` for non-officers, 403 `Membership inactive` for
/// inactive callers, 404 `Member not found` for an unknown member, and 403
/// [`StatsHiddenError`] when the member's `stats_visibility` hides their
/// matches from officers. Members read their own games on [`my_matches`].
///
/// A 200 read of another member's games writes one `viewed_member_matches`
/// audit row (target `member`, the member id, details = the page and season
/// as `offset=<n> limit=<n> season=<id or all>`) per page. Reads of the
/// officer's own games and refused reads write none.
pub(crate) async fn member_matches(
    State(state): State<AppState>,
    officer: OfficerUser,
    Path(member_id): Path<String>,
    Query(pagination): Query<PaginationParams>,
    Query(sq): Query<SeasonQuery>,
    Query(qq): Query<QueueQuery>,
    Query(aq): Query<AccountQuery>,
) -> Result<Json<CursorResponse<PersonalMatch>>, OfficerMatchReject> {
    ensure_officer_match_access(&state, &officer, &member_id).await?;
    let queue = parse_queue_filter(qq.queue.as_deref())?;
    let (limit, offset) = pagination.resolve();
    let season = resolve_season_window(&state, sq.season.as_deref()).await?;
    let accounts = crew_scope(&state, &member_id, aq.account.as_deref())
        .await
        .map_err(OfficerMatchReject::from)?;
    let mut items = state
        .db
        .list_personal_matches_account_scoped(
            &member_id,
            limit,
            offset,
            season,
            list_scope(queue),
            None,
            &accounts,
        )
        .await
        .map_err(|e| {
            tracing::error!(
                error = %e,
                member_id = ?member_id,
                "officer match view: match list query failed"
            );
            internal_error()
        })?;
    // Read-time role fill only: the stored row keeps its role.
    for m in &mut items {
        m.role = scuffed_types::filled_role_label(&m.role, &m.hero);
    }
    state
        .db
        .attach_match_accounts(&member_id, &mut items)
        .await
        .map_err(|e| {
            tracing::error!(
                error = %e,
                member_id = ?member_id,
                "officer match view: account attach failed"
            );
            internal_error()
        })?;
    if officer.member.id != member_id {
        // Built only from parsed values: the season id is one that resolved.
        let season_label = if season.is_some() {
            sq.season.as_deref().map(str::trim).unwrap_or("all")
        } else {
            "all"
        };
        let details = format!("offset={offset} limit={limit} season={season_label}");
        audit(
            &state.db,
            &officer.member.id,
            AuditAction::ViewedMemberMatches,
            AuditTargetType::Member,
            &member_id,
            Some(details.as_str()),
        )
        .await;
    }
    Ok(Json(CursorResponse::from_oversized(items, limit, offset)))
}

/// GET /api/stats/member/{id}/matches/{match_id}: one of a member's games,
/// for officers (session auth).
///
/// Same body as [`my_match`], including `suspect_fields`. Auth and the
/// visibility gate match [`member_matches`], and the gate runs first. A key
/// that does not exist, a malformed key and another member's game are all
/// 404 `Match not found`.
///
/// A 200 read of another member's game writes one `viewed_member_match` audit
/// row (target `member`, the member id, details = the match id). Reads of the
/// officer's own games and refused reads write none.
pub(crate) async fn member_match(
    State(state): State<AppState>,
    officer: OfficerUser,
    Path((member_id, match_id)): Path<(String, String)>,
) -> Result<Json<PersonalMatch>, OfficerMatchReject> {
    ensure_officer_match_access(&state, &officer, &member_id).await?;
    let found = state
        .db
        .get_personal_match_for_member(&member_id, &match_id)
        .await
        .map_err(|e| {
            tracing::error!(
                error = %e,
                member_id = ?member_id,
                "officer match view: match lookup failed"
            );
            internal_error()
        })?;
    let mut m = found.ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "Match not found".into(),
            }),
        )
    })?;
    let visible = state
        .db
        .crew_may_see_match(&member_id, m.account_id.as_deref())
        .await
        .map_err(|e| {
            tracing::error!(
                error = %e,
                member_id = ?member_id,
                "officer match view: account visibility lookup failed"
            );
            internal_error()
        })?;
    if !visible {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "Match not found".into(),
            }),
        )
            .into());
    }
    // Read-time role fill only, as on the list: the stored row keeps its role.
    m.role = scuffed_types::filled_role_label(&m.role, &m.hero);
    let mut rows = [m];
    state
        .db
        .attach_match_accounts(&member_id, &mut rows)
        .await
        .map_err(|e| {
            tracing::error!(
                error = %e,
                member_id = ?member_id,
                "officer match view: account attach failed"
            );
            internal_error()
        })?;
    let [m] = rows;
    if officer.member.id != member_id {
        audit(
            &state.db,
            &officer.member.id,
            AuditAction::ViewedMemberMatch,
            AuditTargetType::Member,
            &member_id,
            Some(match_id.as_str()),
        )
        .await;
    }
    Ok(Json(m))
}

/// POST /api/stats/tokens — create a daemon token (session auth, for self)
pub async fn create_daemon_token(
    State(state): State<AppState>,
    member: OrgMember,
    Json(body): Json<CreateDaemonTokenRequest>,
) -> Result<(StatusCode, Json<CreateDaemonTokenResponse>), (StatusCode, Json<ErrorResponse>)> {
    let raw_token = generate_token();

    let token = state
        .db
        .create_daemon_token(&member.member.id, &raw_token, &body.label)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;

    audit(
        &state.db,
        &member.member.id,
        AuditAction::CreatedDaemonToken,
        AuditTargetType::DaemonToken,
        &token.id,
        Some(&format!("label: {}", body.label)),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(CreateDaemonTokenResponse {
            id: token.id,
            token: raw_token,
            label: token.label,
        }),
    ))
}

/// GET /api/stats/tokens — list own daemon tokens (session auth)
pub async fn list_daemon_tokens(
    State(state): State<AppState>,
    member: OrgMember,
) -> Result<Json<Vec<DaemonToken>>, (StatusCode, Json<ErrorResponse>)> {
    state
        .db
        .list_daemon_tokens(&member.member.id)
        .await
        .map(Json)
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })
}

/// DELETE /api/stats/tokens/:id — revoke a daemon token (session auth)
pub async fn revoke_daemon_token(
    State(state): State<AppState>,
    member: OrgMember,
    Path(token_id): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ErrorResponse>)> {
    state
        .db
        .revoke_daemon_token(&token_id, &member.member.id)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;

    audit(
        &state.db,
        &member.member.id,
        AuditAction::RevokedDaemonToken,
        AuditTargetType::DaemonToken,
        &token_id,
        None,
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/stats/settings — load player's daemon settings (session auth)
pub async fn get_member_settings(
    State(state): State<AppState>,
    member: OrgMember,
) -> Result<Json<MemberSettingsResponse>, (StatusCode, Json<ErrorResponse>)> {
    let settings = state
        .db
        .get_member_settings(&member.member.id)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;
    let (player_name, stats_visibility) = match settings {
        Some(s) => (s.player_name, s.stats_visibility),
        None => (None, StatsVisibility::Public),
    };
    Ok(Json(MemberSettingsResponse {
        player_name,
        stats_visibility,
    }))
}

enum SettingsPutReject {
    Malformed,
    BadVisibility,
}

/// Same JSON shape as [`scuffed_types::UpdateMemberSettingsRequest`].
///
/// Parsed by hand so an unknown `stats_visibility` is 400. A missing
/// `player_name` is still `None`, which clears the stored name.
fn parse_settings_put(
    value: serde_json::Value,
) -> Result<(Option<String>, Option<StatsVisibility>), SettingsPutReject> {
    let Some(obj) = value.as_object() else {
        return Err(SettingsPutReject::Malformed);
    };
    let player_name = match obj.get("player_name") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        Some(_) => return Err(SettingsPutReject::Malformed),
    };
    let stats_visibility = match obj.get("stats_visibility") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) => match s.as_str() {
            "public" => Some(StatsVisibility::Public),
            "members" => Some(StatsVisibility::Members),
            "private" => Some(StatsVisibility::Private),
            _ => return Err(SettingsPutReject::BadVisibility),
        },
        Some(_) => return Err(SettingsPutReject::BadVisibility),
    };
    Ok((player_name, stats_visibility))
}

/// PUT /api/stats/settings. Save the caller's daemon settings (session auth).
///
/// Omitting `player_name` still clears the stored name. Omitting
/// `stats_visibility` keeps the stored value. A visibility change drops the
/// leaderboard cache so the next board is scanned under the new rule.
pub async fn update_member_settings(
    State(state): State<AppState>,
    member: OrgMember,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<MemberSettingsResponse>, (StatusCode, Json<ErrorResponse>)> {
    let (player_name_raw, stats_visibility) =
        parse_settings_put(body).map_err(|reject| match reject {
            SettingsPutReject::Malformed => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(ErrorResponse {
                    error: "invalid_settings".into(),
                }),
            ),
            SettingsPutReject::BadVisibility => (
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse {
                    error: "invalid_stats_visibility".into(),
                }),
            ),
        })?;
    // Trim and treat empty string as None
    let player_name = player_name_raw
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let before = state
        .db
        .get_stats_visibility(&member.member.id)
        .await
        .map_err(|_e| internal_error())?;
    let settings = state
        .db
        .upsert_member_settings(&member.member.id, player_name, stats_visibility)
        .await
        .map_err(|_e| internal_error())?;
    if settings.stats_visibility != before {
        state.leaderboard_cache.invalidate();
    }
    Ok(Json(MemberSettingsResponse {
        player_name: settings.player_name,
        stats_visibility: settings.stats_visibility,
    }))
}

/// GET /api/stats/token-check
///
/// Same daemon token auth as `POST /api/stats/upload`. Returns the member
/// display name only. Missing, bad, revoked, and expired tokens share one
/// 401 body.
///
/// `validate_daemon_token` already sets `last_used_at` on success (the upload
/// path does this). This handler does not write. The 200 is `no-store`, same
/// as the daemon-token 401, so a shared cache cannot keep the display name.
pub async fn token_check(
    daemon: OpaqueDaemonUser,
) -> (
    [(header::HeaderName, &'static str); 1],
    Json<TokenCheckResponse>,
) {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(TokenCheckResponse {
            display_name: daemon.member.display_name,
        }),
    )
}

/// GET /api/stats/daemon-config. Daemon-token auth, read only.
///
/// `stats_visibility` comes from the same `member_settings` row as
/// `player_name`. No row uses public, which is what GET /api/stats/settings
/// reports for a member with no row. This route does not write settings, and
/// the daemon token is not accepted on /api/stats/settings.
pub async fn daemon_config(
    State(state): State<AppState>,
    daemon: DaemonUser,
) -> Result<Json<DaemonConfigResponse>, (StatusCode, Json<ErrorResponse>)> {
    let settings = state
        .db
        .get_member_settings(&daemon.member.id)
        .await
        .map_err(|_e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Internal error".into(),
                }),
            )
        })?;
    // Same default as `get_member_settings`: a missing row is public.
    let (player_name, stats_visibility) = match settings {
        Some(s) => (s.player_name, s.stats_visibility),
        None => (None, StatsVisibility::Public),
    };
    Ok(Json(DaemonConfigResponse {
        player_name,
        stats_visibility: Some(stats_visibility),
    }))
}

fn generate_token() -> String {
    use rand::RngCore;
    use std::fmt::Write;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut s = String::with_capacity(64);
    for b in bytes {
        write!(s, "{b:02x}").unwrap();
    }
    s
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{Request, StatusCode, header};
    use chrono::{TimeZone, Utc};
    use http_body_util::BodyExt;
    use scuffed_db::OrgRole;
    use scuffed_types::api::{StatsUploadEntry, StatsUploadRequest, StatsUploadResponse};
    use tower::ServiceExt;

    use crate::create_router;
    use crate::test_support::test_state;

    fn upload_body(session_id: &str, elims: u32, outcome: &str) -> StatsUploadRequest {
        StatsUploadRequest {
            matches: vec![StatsUploadEntry {
                session_id: session_id.to_string(),
                hero: "Ana".into(),
                map_name: "Oasis".into(),
                game_mode: "control".into(),
                role: "Support".into(),
                outcome: outcome.to_string(),
                elims,
                deaths: 1,
                assists: 2,
                damage: 1000,
                healing: 4000,
                mitigation: 0,
                played_at: Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap(),
                edited: false,
                recognizer: Some(scuffed_types::RECOGNIZER_OCR_V1.into()),
                suspect_fields: Vec::new(),
                name_recognizer: None,
                account: None,
            }],
            deleted_sessions: vec![],
            main_account: None,
        }
    }

    fn upload_request(token: &str, body: Vec<u8>, peer: Ipv4Addr) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri("/api/stats/upload")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .extension(ConnectInfo(SocketAddr::new(IpAddr::V4(peer), 9)))
            .body(Body::from(body))
            .unwrap()
    }

    async fn post_upload(
        app: axum::Router,
        token: &str,
        body: &StatsUploadRequest,
    ) -> (StatusCode, StatsUploadResponse) {
        let req = upload_request(
            token,
            serde_json::to_vec(body).unwrap(),
            Ipv4Addr::LOCALHOST,
        );
        let resp = app.oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        if !status.is_success() {
            panic!(
                "upload failed ({status}): {}",
                String::from_utf8_lossy(&bytes)
            );
        }
        let parsed = serde_json::from_slice(&bytes)
            .unwrap_or_else(|e| panic!("upload body was not StatsUploadResponse ({e}): {bytes:?}"));
        (status, parsed)
    }

    #[tokio::test]
    async fn retried_and_concurrent_upload_returns_success_and_one_row() {
        let state = test_state().await;
        let member = state
            .db
            .create_member("u-m11", "m11player", OrgRole::Member)
            .await
            .unwrap();
        let token = "m11-daemon-token";
        state
            .db
            .create_daemon_token(&member.id, token, "tracker")
            .await
            .unwrap();

        let app = create_router(state.clone());
        let (status, body) =
            post_upload(app.clone(), token, &upload_body("sess-m11", 4, "victory")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (body.inserted, body.skipped, body.deleted),
            (1, 0, 0),
            "daemon contract is inserted/skipped/deleted"
        );

        let (status, body) =
            post_upload(app.clone(), token, &upload_body("sess-m11", 11, "defeat")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!((body.inserted, body.skipped, body.deleted), (1, 0, 0));

        let mut handles = Vec::new();
        for i in 0..6u32 {
            let app = app.clone();
            let token = token.to_string();
            handles.push(tokio::spawn(async move {
                post_upload(app, &token, &upload_body("sess-m11", 20 + i, "victory")).await
            }));
        }
        for handle in handles {
            let (status, body) = handle.await.unwrap();
            assert_eq!(status, StatusCode::OK);
            assert_eq!((body.inserted, body.skipped, body.deleted), (1, 0, 0));
        }

        let rows = state
            .db
            .list_personal_matches(&member.id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "retried uploads of one session stay one row");
        assert_eq!(rows[0].session_id, "sess-m11");
        assert_eq!(
            rows[0].recognizer, "ocr-v1",
            "a body that omits recognizer is stored as ocr-v1"
        );
    }

    fn match_object(session_id: &str, elims: u32) -> serde_json::Value {
        serde_json::json!({
            "session_id": session_id,
            "hero": "Ana",
            "map_name": "Oasis",
            "game_mode": "control",
            "role": "Support",
            "outcome": "victory",
            "elims": elims,
            "deaths": 1,
            "assists": 2,
            "damage": 1000,
            "healing": 4000,
            "mitigation": 0,
            "played_at": "2026-07-01T20:00:00Z",
            "edited": false
        })
    }

    async fn post_raw(
        app: axum::Router,
        token: &str,
        body: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        post_raw_ua(app, token, body, None).await
    }

    /// The first tracker that reuses legacy rows (PR 649 blocker 1 gate).
    const GATED_UA: &str = "scuffed-stat-tracker/0.6.0-alpha.3";

    async fn post_raw_ua(
        app: axum::Router,
        token: &str,
        body: serde_json::Value,
        user_agent: Option<&str>,
    ) -> (StatusCode, serde_json::Value) {
        let mut req = upload_request(
            token,
            serde_json::to_vec(&body).unwrap(),
            Ipv4Addr::LOCALHOST,
        );
        if let Some(ua) = user_agent {
            req.headers_mut()
                .insert(header::USER_AGENT, ua.parse().unwrap());
        }
        let resp = app.oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let parsed = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, parsed)
    }

    async fn daemon() -> (crate::state::AppState, String, String) {
        let state = test_state().await;
        let member = state
            .db
            .create_member("u-rec", "recplayer", OrgRole::Member)
            .await
            .unwrap();
        let token = "rec-daemon-token".to_string();
        state
            .db
            .create_daemon_token(&member.id, &token, "tracker")
            .await
            .unwrap();
        (state, member.id, token)
    }

    #[test]
    fn normalize_hero_maps_pack_keys_to_display_name_and_table_role() {
        use super::normalize_hero;
        let n = |hero: &str, role: &str| normalize_hero(hero.into(), role.into());
        assert_eq!(
            n("wrecking-ball", "Damage"),
            ("Wrecking Ball".into(), "Tank".into())
        );
        assert_eq!(
            n("junker-queen", "Damage"),
            ("Junker Queen".into(), "Tank".into())
        );
        assert_eq!(n("ana", "Support"), ("Ana".into(), "Support".into()));
        assert_eq!(
            n("soldier-76", "Damage"),
            ("Soldier: 76".into(), "Damage".into())
        );
        assert_eq!(n("Ana", "Support"), ("Ana".into(), "Support".into()));
    }

    #[test]
    fn normalize_hero_keeps_unknown_heroes_as_sent() {
        use super::normalize_hero;
        let n = |hero: &str, role: &str| normalize_hero(hero.into(), role.into());
        assert_eq!(n("Unknown", "Damage"), ("Unknown".into(), "Damage".into()));
        assert_eq!(
            n("not-a-hero", "Support"),
            ("not-a-hero".into(), "Support".into())
        );
        assert_eq!(n("", "Tank"), ("".into(), "Tank".into()));
    }

    #[tokio::test]
    async fn upload_stores_pack_key_hero_as_display_name_and_table_role() {
        let (state, member_id, token) = daemon().await;
        let app = create_router(state.clone());
        let mut entry = match_object("sess-pack-key", 5);
        entry["hero"] = "wrecking-ball".into();
        entry["role"] = "Damage".into();
        let (status, _) = post_raw(app, &token, serde_json::json!({ "matches": [entry] })).await;
        assert_eq!(status, StatusCode::OK);

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hero, "Wrecking Ball");
        assert_eq!(rows[0].role, "Tank");
    }

    /// alpha.3 item 22: an old game (no session id) posted again with a
    /// corrected hero updates the stored match instead of adding one.
    #[tokio::test]
    async fn legacy_game_reposted_with_new_hero_stays_one_match() {
        let (state, member_id, token) = daemon().await;
        let app = create_router(state.clone());
        let first = match_object("", 5);
        let (status, _) = post_raw(
            app.clone(),
            &token,
            serde_json::json!({ "matches": [first] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let before = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(before.len(), 1);

        let mut edited = match_object("", 5);
        edited["hero"] = "Kiriko".into();
        edited["edited"] = true.into();
        let (status, body) = post_raw_ua(
            app,
            &token,
            serde_json::json!({ "matches": [edited] }),
            Some(GATED_UA),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["inserted"], 1, "{body}");
        assert_eq!(body["skipped"], 0, "{body}");

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "same old game must stay one match");
        assert_eq!(rows[0].hero, "Kiriko");
        assert!(rows[0].edited);
        assert_eq!(rows[0].session_id, before[0].session_id, "id is unchanged");
        assert!(rows[0].session_id.starts_with("legacy-"));
    }

    /// PR 649 blocker 1: trackers older than 0.6.0-alpha.3, or with no
    /// readable version, keep the pre-alpha.3 behaviour. The edit is a new
    /// row and the original row is not overwritten.
    #[tokio::test]
    async fn legacy_edit_from_old_or_unknown_tracker_keeps_original() {
        for ua in [
            None,
            Some("scuffed-stat-tracker/0.6.0-alpha.2.3"),
            Some("scuffed-stat-tracker/0.5.9"),
            Some("scuffed-stat-tracker/not-a-version"),
            Some("curl/8.0"),
        ] {
            let (state, member_id, token) = daemon().await;
            let app = create_router(state.clone());
            let (status, _) = post_raw_ua(
                app.clone(),
                &token,
                serde_json::json!({ "matches": [match_object("", 5)] }),
                ua,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{ua:?}");
            let before = state
                .db
                .list_personal_matches(&member_id, 10, 0)
                .await
                .unwrap();

            let mut edited = match_object("", 5);
            edited["hero"] = "Kiriko".into();
            edited["edited"] = true.into();
            let (status, body) =
                post_raw_ua(app, &token, serde_json::json!({ "matches": [edited] }), ua).await;
            assert_eq!(status, StatusCode::OK, "{ua:?}");
            assert_eq!(body["inserted"], 1, "{ua:?} {body}");

            let rows = state
                .db
                .list_personal_matches(&member_id, 10, 0)
                .await
                .unwrap();
            assert_eq!(rows.len(), 2, "{ua:?}: old tracker edit adds a row");
            let original = rows
                .iter()
                .find(|r| r.id == before[0].id)
                .expect("original row kept");
            assert_eq!(original.hero, "Ana", "{ua:?}: original not overwritten");
            assert!(!original.edited, "{ua:?}");
        }
    }

    #[test]
    fn legacy_id_reuse_gate_follows_semver_order() {
        use scuffed_db::LegacyIdReuse::{ByPlayedAt, Off};
        let gate = |ua: Option<&str>| {
            let mut h = axum::http::HeaderMap::new();
            if let Some(ua) = ua {
                h.insert(header::USER_AGENT, ua.parse().unwrap());
            }
            super::legacy_id_reuse(&h)
        };
        assert_eq!(gate(None), Off);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.6.0-alpha.2")), Off);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.6.0-alpha.2.3")), Off);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.6.0-alpha.2.10")), Off);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.5.12")), Off);
        assert_eq!(gate(Some("scuffed-stat-tracker/garbage")), Off);
        assert_eq!(gate(Some("other-client/0.7.0")), Off);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.6.0-alpha.3")), ByPlayedAt);
        assert_eq!(
            gate(Some("scuffed-stat-tracker/0.6.0-alpha.3.1")),
            ByPlayedAt
        );
        assert_eq!(gate(Some("scuffed-stat-tracker/0.6.0-alpha.4")), ByPlayedAt);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.6.0-beta.1")), ByPlayedAt);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.6.0")), ByPlayedAt);
        assert_eq!(gate(Some("scuffed-stat-tracker/0.7.2 (linux)")), ByPlayedAt);
    }

    /// The tracker uploads played_at at nanosecond precision. An edit at the
    /// same instant is one game; 1 µs later is another game.
    #[tokio::test]
    async fn legacy_game_matches_played_at_to_the_nanosecond() {
        let (state, member_id, token) = daemon().await;
        let app = create_router(state.clone());
        let mut game = match_object("", 5);
        game["played_at"] = "2026-07-01T20:00:00.123456789Z".into();
        let mut edit = game.clone();
        edit["hero"] = "Kiriko".into();
        edit["edited"] = true.into();
        for g in [game, edit] {
            let (status, body) = post_raw_ua(
                app.clone(),
                &token,
                serde_json::json!({ "matches": [g] }),
                Some(GATED_UA),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(
            rows.len(),
            1,
            "an edit at the same nanosecond instant is one game"
        );
        assert_eq!(rows[0].hero, "Kiriko");

        let mut later = match_object("", 5);
        later["played_at"] = "2026-07-01T20:00:00.123457789Z".into();
        let (status, _) = post_raw_ua(
            app,
            &token,
            serde_json::json!({ "matches": [later] }),
            Some(GATED_UA),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2, "1 µs later is a separate game");
    }

    #[tokio::test]
    async fn upload_without_recognizer_stores_ocr_v1_and_keeps_response_shape() {
        let (state, member_id, token) = daemon().await;
        let app = create_router(state.clone());
        let body = serde_json::json!({
            "matches": [match_object("sess-omit", 4)]
        });
        let (status, parsed) = post_raw(app, &token, body).await;
        assert_eq!(status, StatusCode::OK);
        let mut keys: Vec<&str> = parsed
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["deleted", "inserted", "skipped"],
            "upload response stays inserted/skipped/deleted"
        );
        assert_eq!(parsed["inserted"], 1);
        assert_eq!(parsed["skipped"], 0);
        assert_eq!(parsed["deleted"], 0);

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].recognizer, "ocr-v1");
        assert!(rows[0].suspect_fields.is_empty());
        assert_eq!(rows[0].elims, 4);
        let stats = state.db.get_personal_stats(&member_id).await.unwrap();
        assert_eq!(stats.wins, 1);
    }

    #[tokio::test]
    async fn upload_cv_v1_stores_cv_v1() {
        let (state, member_id, token) = daemon().await;
        let mut entry = match_object("sess-cv", 8);
        entry["recognizer"] = serde_json::json!("cv-v1");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [entry] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(parsed["inserted"], 1);

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows[0].recognizer, "cv-v1");
        assert_eq!(rows[0].elims, 8);
        let stats = state.db.get_personal_stats(&member_id).await.unwrap();
        assert_eq!((stats.total_matches, stats.wins), (1, 1));
    }

    #[tokio::test]
    async fn upload_null_recognizer_stores_ocr_v1() {
        let (state, member_id, token) = daemon().await;
        let mut entry = match_object("sess-null", 3);
        entry["recognizer"] = serde_json::Value::Null;
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [entry] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows[0].recognizer, "ocr-v1");
    }

    #[tokio::test]
    async fn upload_invalid_recognizer_is_400_and_stores_nothing() {
        let (state, member_id, token) = daemon().await;
        // A good row is stored first. A later batch that mixes a valid id
        // with garbage must not update that row or insert the sibling.
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-keep", 4)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let mut bad = match_object("sess-keep", 99);
        bad["recognizer"] = serde_json::json!("NOPE");
        let mut sibling = match_object("sess-new", 1);
        sibling["recognizer"] = serde_json::json!("cv-v1");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [sibling, bad] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            parsed["error"],
            "matches[1]: recognizer must be a string of 1-32 characters in [a-z0-9.-] including a letter or digit"
        );

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "rejected batch must not insert or update");
        assert_eq!(rows[0].session_id, "sess-keep");
        assert_eq!(rows[0].elims, 4);
        assert_eq!(rows[0].recognizer, "ocr-v1");

        let mut empty = match_object("sess-empty", 1);
        empty["recognizer"] = serde_json::json!("");
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [empty] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let mut number = match_object("sess-num", 1);
        number["recognizer"] = serde_json::json!(1);
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [number] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
    }

    /// Post `bad` after a valid sibling and assert a 400 naming `matches[1]`
    /// with `message`, and that neither row was stored.
    async fn assert_entry_rejected(bad: serde_json::Value, message: &str) {
        let (state, member_id, token) = daemon().await;
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-ok", 3), bad] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{parsed}");
        assert_eq!(parsed["error"], format!("matches[1]: {message}"));
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert!(rows.is_empty(), "rejected batch must store nothing");
    }

    const PLAYED_AT_ERROR: &str = "played_at must be on or after 2022-10-04T00:00:00Z and no more than 24 hours after server time";

    #[tokio::test]
    async fn upload_future_played_at_is_400_and_stores_nothing() {
        let mut bad = match_object("sess-future", 1);
        bad["played_at"] = serde_json::json!("2099-01-01T00:00:00Z");
        assert_entry_rejected(bad, PLAYED_AT_ERROR).await;

        let mut tomorrow_plus = match_object("sess-future2", 1);
        tomorrow_plus["played_at"] =
            serde_json::json!((Utc::now() + chrono::Duration::hours(25)).to_rfc3339());
        assert_entry_rejected(tomorrow_plus, PLAYED_AT_ERROR).await;
    }

    #[tokio::test]
    async fn upload_played_at_before_overwatch_2_is_400() {
        let mut bad = match_object("sess-old", 1);
        bad["played_at"] = serde_json::json!("2022-10-03T23:59:59Z");
        assert_entry_rejected(bad, PLAYED_AT_ERROR).await;
    }

    #[tokio::test]
    async fn upload_non_hero_is_400() {
        for hero in ["Totally Real Hero", "Unknown Hero", ""] {
            let mut bad = match_object("sess-hero", 1);
            bad["hero"] = serde_json::json!(hero);
            assert_entry_rejected(bad, "hero must be a known hero or Unknown").await;
        }
    }

    /// Regression: 0.4.x and 0.5.0 trackers send `Unknown` when no hero was
    /// read. Those rows are stored (as `Unknown`, whatever the case), not
    /// rejected.
    #[tokio::test]
    async fn upload_with_hero_unknown_is_stored() {
        let (state, member_id, token) = daemon().await;
        let mut upper = match_object("sess-unknown", 2);
        upper["hero"] = serde_json::json!("Unknown");
        let mut lower = match_object("sess-unknown-lower", 2);
        lower["hero"] = serde_json::json!("unknown");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [upper, lower] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 2, "{parsed}");
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.hero == "Unknown"), "{rows:?}");
    }

    #[tokio::test]
    async fn upload_with_hero_doctrine_is_stored() {
        let (state, member_id, token) = daemon().await;
        let mut row = match_object("sess-doctrine", 2);
        row["hero"] = serde_json::json!("doctrine");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [row] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 1, "{parsed}");
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hero, "Doctrine");
    }

    #[tokio::test]
    async fn upload_huge_damage_and_healing_are_400() {
        for (field, max) in [
            ("damage", 200_000u32),
            ("healing", 200_000),
            ("mitigation", 200_000),
            ("elims", 999),
            ("assists", 999),
            ("deaths", 50),
        ] {
            let mut bad = match_object("sess-num", 1);
            bad[field] = serde_json::json!(u32::MAX);
            assert_entry_rejected(bad, &format!("{field} must be at most {max}")).await;
            let mut over = match_object("sess-num", 1);
            over[field] = serde_json::json!(max + 1);
            assert_entry_rejected(over, &format!("{field} must be at most {max}")).await;
        }
    }

    #[tokio::test]
    async fn upload_strings_over_64_characters_are_400() {
        let long = "x".repeat(65);
        for field in ["session_id", "map_name", "game_mode", "role", "outcome"] {
            let mut bad = match_object("sess-long", 1);
            bad[field] = serde_json::json!(long);
            assert_entry_rejected(bad, &format!("{field} must be at most 64 characters")).await;
        }
    }

    #[tokio::test]
    async fn upload_long_deleted_session_is_400_and_keeps_rows() {
        let (state, member_id, token) = daemon().await;
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-keep", 4)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({
                "matches": [match_object("sess-new", 1)],
                "deleted_sessions": ["sess-keep", "y".repeat(65)],
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            parsed["error"],
            "deleted_sessions[1]: session id must be at most 64 characters"
        );
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "nothing deleted or inserted");
        assert_eq!(rows[0].session_id, "sess-keep");
    }

    #[tokio::test]
    async fn upload_values_at_the_limits_are_stored() {
        let (state, member_id, token) = daemon().await;
        let mut edge = match_object(&"s".repeat(64), 999);
        edge["map_name"] = serde_json::json!("\u{e9}".repeat(64));
        edge["hero"] = serde_json::json!("wrecking-ball");
        edge["assists"] = serde_json::json!(999);
        edge["deaths"] = serde_json::json!(50);
        edge["damage"] = serde_json::json!(200_000);
        edge["healing"] = serde_json::json!(200_000);
        edge["mitigation"] = serde_json::json!(200_000);
        edge["played_at"] =
            serde_json::json!((Utc::now() + chrono::Duration::hours(1)).to_rfc3339());
        let mut floor = match_object("sess-floor", 1);
        floor["played_at"] = serde_json::json!("2022-10-04T00:00:00Z");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({
                "matches": [edge, floor],
                "deleted_sessions": ["d".repeat(64)],
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 2);
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        let edge_row = rows
            .iter()
            .find(|r| r.session_id == "s".repeat(64))
            .unwrap();
        assert_eq!(edge_row.damage, 200_000);
        assert_eq!(edge_row.hero, "Wrecking Ball");
    }

    #[tokio::test]
    async fn historical_upload_body_without_optional_fields_stores_ocr_v1() {
        let (state, member_id, token) = daemon().await;
        let body = serde_json::json!({
            "matches": [{
                "hero": "Ana",
                "map_name": "Oasis",
                "game_mode": "control",
                "role": "Support",
                "outcome": "victory",
                "played_at": "2026-07-01T20:00:00Z"
            }]
        });
        let (status, parsed) = post_raw(create_router(state.clone()), &token, body).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(parsed["inserted"], 1);
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].recognizer, "ocr-v1");
        assert_eq!(rows[0].name_recognizer, None);
        assert!(rows[0].suspect_fields.is_empty());
        assert_eq!(rows[0].elims, 0);
        assert!(!rows[0].edited);
    }

    #[tokio::test]
    async fn upload_non_ascii_recognizer_returns_400() {
        let (state, member_id, token) = daemon().await;
        // `é` and U+2011 (a Unicode hyphen, not ASCII `-`) are outside [a-z0-9.-].
        for id in ["cv-v1\u{00e9}", "ocr\u{2011}v1"] {
            let mut entry = match_object("sess-non-ascii", 2);
            entry["recognizer"] = serde_json::json!(id);
            let (status, parsed) = post_raw(
                create_router(state.clone()),
                &token,
                serde_json::json!({ "matches": [entry] }),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{id}");
            assert!(
                parsed["error"]
                    .as_str()
                    .unwrap_or("")
                    .contains("recognizer"),
                "{id}: {parsed}"
            );
        }
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert!(rows.is_empty(), "non-ascii ids must not be stored");
    }

    #[tokio::test]
    async fn upload_recognizer_rejects_33_bytes_and_accepts_32() {
        let (state, member_id, token) = daemon().await;
        let too_long = "a".repeat(33);
        assert_eq!(too_long.len(), 33);
        let mut entry = match_object("sess-len", 2);
        entry["recognizer"] = serde_json::json!(too_long);
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [entry] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            parsed["error"]
                .as_str()
                .unwrap_or("")
                .contains("recognizer"),
            "{parsed}"
        );
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert!(rows.is_empty(), "a 33-byte id must not be stored");

        let accepted = "a".repeat(32);
        assert_eq!(accepted.len(), 32);
        let mut entry = match_object("sess-len", 6);
        entry["recognizer"] = serde_json::json!(accepted);
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [entry] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(parsed["inserted"], 1);
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].recognizer, accepted);
        assert_eq!(rows[0].elims, 6);
    }

    #[tokio::test]
    async fn upload_bad_recognizer_with_deleted_sessions_returns_400_and_keeps_rows() {
        let (state, member_id, token) = daemon().await;
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-tomb", 4)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-edit", 5)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Tombstone an existing row and try to overwrite another. The bad id
        // must fail the batch before either write.
        let mut bad = match_object("sess-edit", 99);
        bad["recognizer"] = serde_json::json!("NOPE");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({
                "matches": [bad],
                "deleted_sessions": ["sess-tomb"]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            parsed["error"]
                .as_str()
                .unwrap_or("")
                .contains("recognizer"),
            "{parsed}"
        );

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2, "rejected batch must not insert a row");
        let tomb = rows
            .iter()
            .find(|r| r.session_id == "sess-tomb")
            .expect("tombstoned row still exists");
        assert_eq!(tomb.elims, 4);
        assert_eq!(tomb.recognizer, "ocr-v1");
        let edited = rows
            .iter()
            .find(|r| r.session_id == "sess-edit")
            .expect("match from the batch was not removed");
        assert_eq!(edited.elims, 5, "match from the batch was not updated");
        assert_eq!(edited.recognizer, "ocr-v1");
    }

    async fn member_reader() -> (crate::state::AppState, String, String, String) {
        let state = test_state().await;
        crate::test_support::seed_user(&state, "susplayer", "susplayer").await;
        let member = state
            .db
            .create_member("susplayer", "susplayer", OrgRole::Member)
            .await
            .unwrap();
        let daemon_token = "sus-daemon-token".to_string();
        state
            .db
            .create_daemon_token(&member.id, &daemon_token, "tracker")
            .await
            .unwrap();
        let session_token = "sus-session-token".to_string();
        state
            .db
            .create_session("susplayer", &session_token, 24)
            .await
            .unwrap();
        (state, member.id, daemon_token, session_token)
    }

    async fn json_call(
        app: axum::Router,
        method: &str,
        uri: &str,
        bearer: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = bearer {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let req = if let Some(body) = body {
            builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let resp = app.oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let parsed = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, parsed)
    }

    /// Daemon-config returns the same visibility GET /api/stats/settings does.
    /// A missing settings row is public. The daemon token cannot write settings.
    #[tokio::test]
    async fn daemon_config_returns_stats_visibility() {
        let (state, _member_id, daemon_token, session_token) = member_reader().await;
        let app = create_router(state);

        let (status, cfg) = json_call(
            app.clone(),
            "GET",
            "/api/stats/daemon-config",
            Some(&daemon_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{cfg}");
        assert!(cfg["player_name"].is_null(), "{cfg}");
        assert_eq!(cfg["stats_visibility"], "public");

        let (status, settings) = json_call(
            app.clone(),
            "GET",
            "/api/stats/settings",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{settings}");
        assert_eq!(settings["stats_visibility"], cfg["stats_visibility"]);

        for vis in ["public", "members", "private"] {
            let (status, put) = json_call(
                app.clone(),
                "PUT",
                "/api/stats/settings",
                Some(&session_token),
                Some(serde_json::json!({
                    "player_name": "Ana",
                    "stats_visibility": vis
                })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{put}");
            assert_eq!(put["stats_visibility"], vis);
            assert_eq!(put["player_name"], "Ana");

            let (status, cfg) = json_call(
                app.clone(),
                "GET",
                "/api/stats/daemon-config",
                Some(&daemon_token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{cfg}");
            assert_eq!(cfg["stats_visibility"], vis, "{cfg}");
            assert_eq!(cfg["player_name"], "Ana");

            let (status, settings) = json_call(
                app.clone(),
                "GET",
                "/api/stats/settings",
                Some(&session_token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{settings}");
            assert_eq!(settings["stats_visibility"], cfg["stats_visibility"]);
        }

        let (missing_status, missing_body) =
            json_call(app.clone(), "GET", "/api/stats/daemon-config", None, None).await;
        assert_eq!(missing_status, StatusCode::UNAUTHORIZED, "{missing_body}");
        assert_eq!(missing_body["error"], "Missing Bearer token");

        let (bad_status, bad_body) = json_call(
            app.clone(),
            "GET",
            "/api/stats/daemon-config",
            Some("not-a-daemon-token"),
            None,
        )
        .await;
        assert_eq!(bad_status, StatusCode::UNAUTHORIZED, "{bad_body}");
        assert_eq!(bad_body["error"], "Invalid or revoked daemon token");

        // The daemon token stays off the session settings routes.
        let (status, body) = json_call(
            app.clone(),
            "GET",
            "/api/stats/settings",
            Some(&daemon_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        let (status, body) = json_call(
            app.clone(),
            "PUT",
            "/api/stats/settings",
            Some(&daemon_token),
            Some(serde_json::json!({
                "player_name": "Ana",
                "stats_visibility": "public"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    }

    async fn get_my_matches(app: axum::Router, token: &str) -> serde_json::Value {
        let req = Request::builder()
            .method("GET")
            .uri("/api/stats/me/matches?limit=20")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes).unwrap()
    }

    fn row_by_session<'a>(page: &'a serde_json::Value, session_id: &str) -> &'a serde_json::Value {
        page["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["session_id"] == session_id)
            .unwrap_or_else(|| panic!("missing session {session_id} in {page}"))
    }

    #[tokio::test]
    async fn upload_suspect_fields_valid_lists_are_returned_on_me_matches() {
        let (state, member_id, daemon_token, session_token) = member_reader().await;
        let all = [
            "map", "mode", "result", "hero", "e", "a", "d", "dmg", "h", "mit",
        ];
        let mut full = match_object("sess-all", 4);
        full["suspect_fields"] = serde_json::json!(all);
        full["recognizer"] = serde_json::json!("cv-v1");
        let mut ordered = match_object("sess-order", 5);
        ordered["suspect_fields"] = serde_json::json!(["mit", "map"]);
        let mut empty = match_object("sess-empty-list", 6);
        empty["suspect_fields"] = serde_json::json!([]);

        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [full, ordered, empty] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(parsed["inserted"], 3);
        assert_eq!(parsed["deleted"], 0);

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        let full_row = row_by_session(&page, "sess-all");
        assert_eq!(full_row["recognizer"], "cv-v1");
        assert_eq!(full_row["suspect_fields"], serde_json::json!(all));
        let ordered_row = row_by_session(&page, "sess-order");
        assert_eq!(ordered_row["recognizer"], "ocr-v1");
        assert_eq!(
            ordered_row["suspect_fields"],
            serde_json::json!(["mit", "map"])
        );
        let empty_row = row_by_session(&page, "sess-empty-list");
        assert_eq!(empty_row["suspect_fields"], serde_json::json!([]));

        let stats = state.db.get_personal_stats(&member_id).await.unwrap();
        assert_eq!(stats.wins, 3);
    }

    /// `/me/matches` fills an empty or unrecognized role from the hero at read
    /// time, keeps a recognized one, and never changes the stored row.
    #[tokio::test]
    async fn me_matches_fill_role_at_read_time_only() {
        let (state, member_id, _daemon_token, session_token) = member_reader().await;
        let game = |sid: &str, hero: &str, role: &str| scuffed_db::PersonalMatch {
            id: String::new(),
            member_id: member_id.clone(),
            session_id: sid.into(),
            hero: hero.into(),
            map_name: "Oasis".into(),
            game_mode: "control".into(),
            role: role.into(),
            outcome: "victory".into(),
            elims: 1,
            deaths: 1,
            assists: 0,
            damage: 0,
            healing: 0,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank: None,
            account_id: None,
            account: None,
        };
        let seeded = [
            ("kept", "Ana", "Damage", "Damage"),
            ("empty", "Reaper", "", "Damage"),
            ("garbage", "Reinhardt", "dps", "Tank"),
            ("unknown", "Unknown", "", ""),
            ("sombra", "Sombra", "Support", "Support"),
        ];
        let rows: Vec<_> = seeded
            .iter()
            .map(|(sid, hero, role, _)| game(sid, hero, role))
            .collect();
        state
            .db
            .upsert_personal_matches(&member_id, &rows)
            .await
            .unwrap();

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        for (sid, _, _, filled) in seeded {
            assert_eq!(row_by_session(&page, sid)["role"], filled, "{sid}");
        }
        let stored = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        for (sid, _, role, _) in seeded {
            let row = stored.iter().find(|m| m.session_id == sid).unwrap();
            assert_eq!(row.role, role, "stored role for {sid} must not change");
        }
    }

    async fn get_my_match(
        app: axum::Router,
        token: Option<&str>,
        id: &str,
    ) -> (StatusCode, String) {
        let mut req = Request::builder()
            .method("GET")
            .uri(format!("/api/stats/me/matches/{id}"));
        if let Some(token) = token {
            req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let resp = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    fn single_game(member_id: &str, sid: &str) -> scuffed_db::PersonalMatch {
        scuffed_db::PersonalMatch {
            id: String::new(),
            member_id: member_id.into(),
            session_id: sid.into(),
            hero: "Reaper".into(),
            map_name: "Oasis".into(),
            game_mode: "control".into(),
            role: String::new(),
            outcome: "victory".into(),
            elims: 12,
            deaths: 3,
            assists: 4,
            damage: 9000,
            healing: 500,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, 2, 20, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: true,
            recognizer: "cv-v1".into(),
            name_recognizer: Some("names-v1".into()),
            suspect_fields: vec!["dmg".into(), "map".into()],
            bans_picks: None,
            rank: None,
            account_id: None,
            account: None,
        }
    }

    /// Two members, each with one game. Returns the state, the first
    /// member's session, and both games' ids as listed on `/me/matches`.
    async fn two_members_one_game_each() -> (crate::state::AppState, String, String, String) {
        let (state, member_id, _daemon_token, session_token) = member_reader().await;
        crate::test_support::seed_user(&state, "otherplayer", "otherplayer").await;
        let other = state
            .db
            .create_member("otherplayer", "otherplayer", OrgRole::Member)
            .await
            .unwrap();
        state
            .db
            .upsert_personal_matches(&member_id, &[single_game(&member_id, "mine-1")])
            .await
            .unwrap();
        state
            .db
            .upsert_personal_matches(&other.id, &[single_game(&other.id, "theirs-1")])
            .await
            .unwrap();
        let mine = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        let theirs = state
            .db
            .list_personal_matches(&other.id, 10, 0)
            .await
            .unwrap();
        assert_eq!(mine.len(), 1);
        assert_eq!(theirs.len(), 1);
        (
            state,
            session_token,
            mine[0].id.clone(),
            theirs[0].id.clone(),
        )
    }

    #[tokio::test]
    async fn me_match_returns_own_game_same_shape_as_list_row() {
        let (state, session_token, mine, _theirs) = two_members_one_game_each().await;
        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        let listed = row_by_session(&page, "mine-1").clone();
        assert_eq!(listed["id"], mine.as_str());

        let (status, text) = get_my_match(create_router(state), Some(&session_token), &mine).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let single: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(single, listed, "single game must match its list row");
        assert_eq!(single["edited"], true);
        assert_eq!(single["recognizer"], "cv-v1");
        assert_eq!(single["suspect_fields"], serde_json::json!(["dmg", "map"]));
        assert_eq!(single["role"], "Damage", "role is filled at read time");
    }

    #[tokio::test]
    async fn me_match_other_members_game_is_the_same_404_as_missing() {
        let (state, session_token, _mine, theirs) = two_members_one_game_each().await;
        let (other_status, other_text) =
            get_my_match(create_router(state.clone()), Some(&session_token), &theirs).await;
        assert_eq!(other_status, StatusCode::NOT_FOUND, "{other_text}");

        let (missing_status, missing_text) = get_my_match(
            create_router(state),
            Some(&session_token),
            "pm00000000deadbeef",
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND, "{missing_text}");
        assert_eq!(
            other_text, missing_text,
            "another member's game must not be told apart from a missing one"
        );
    }

    #[tokio::test]
    async fn me_match_missing_and_malformed_ids_are_404() {
        let (state, session_token, _mine, _theirs) = two_members_one_game_each().await;
        let (missing_status, missing_text) = get_my_match(
            create_router(state.clone()),
            Some(&session_token),
            "pm00000000deadbeef",
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND, "{missing_text}");
        for id in ["not-a-key", "12345", "a%3Ab"] {
            let (status, text) =
                get_my_match(create_router(state.clone()), Some(&session_token), id).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{id}: {text}");
            assert_eq!(
                text, missing_text,
                "{id}: a malformed id must get the same 404 body as a missing one"
            );
        }
    }

    #[tokio::test]
    async fn me_match_without_a_session_is_401() {
        let (state, _session_token, mine, _theirs) = two_members_one_game_each().await;
        let (status, text) = get_my_match(create_router(state.clone()), None, &mine).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");
        let (status, text) = get_my_match(create_router(state), Some("not-a-session"), &mine).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");
    }

    #[tokio::test]
    async fn me_match_inactive_member_is_403() {
        let (state, member_id, _daemon_token, session_token) = member_reader().await;
        state
            .db
            .upsert_personal_matches(&member_id, &[single_game(&member_id, "mine-1")])
            .await
            .unwrap();
        let mine = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(mine.len(), 1);
        let id = mine[0].id.clone();
        let (status, text) =
            get_my_match(create_router(state.clone()), Some(&session_token), &id).await;
        assert_eq!(status, StatusCode::OK, "{text}");

        state
            .db
            .update_member(
                &member_id,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(false),
                None,
                None,
                None,
            )
            .await
            .expect("deactivate member");
        let (status, text) = get_my_match(create_router(state), Some(&session_token), &id).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{text}");
        let body: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(body["error"], "Membership inactive");
    }

    #[tokio::test]
    async fn upload_missing_and_null_suspect_fields_store_empty() {
        let (state, member_id, token) = daemon().await;
        let missing = match_object("sess-miss", 2);
        let mut null_fields = match_object("sess-null-fields", 3);
        null_fields["suspect_fields"] = serde_json::Value::Null;
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [missing, null_fields] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(parsed["inserted"], 2);
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert!(
                row.suspect_fields.is_empty(),
                "{} stored {:?}",
                row.session_id,
                row.suspect_fields
            );
            assert_eq!(row.recognizer, "ocr-v1");
        }
    }

    #[tokio::test]
    async fn reupload_without_suspect_fields_resets_to_empty_like_recognizer() {
        let (state, member_id, token) = daemon().await;
        let mut first = match_object("sess-reset", 4);
        first["recognizer"] = serde_json::json!("cv-v1");
        first["suspect_fields"] = serde_json::json!(["hero", "dmg"]);
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [first] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(parsed["inserted"], 1);

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].recognizer, "cv-v1");
        assert_eq!(
            rows[0].suspect_fields,
            vec!["hero".to_string(), "dmg".to_string()]
        );

        // Same session, neither optional field present. Both fall back.
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-reset", 9)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(parsed["inserted"], 1);

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "re-upload updates the same session");
        assert_eq!(rows[0].elims, 9);
        assert_eq!(rows[0].recognizer, "ocr-v1");
        assert!(
            rows[0].suspect_fields.is_empty(),
            "omitting suspect_fields clears the stored list, got {:?}",
            rows[0].suspect_fields
        );
    }

    fn full_bans_picks() -> serde_json::Value {
        serde_json::json!({
            "bans": [
                { "hero": "mauga", "team": "own" },
                { "hero": "wrecking-ball", "team": "enemy" },
                { "hero": null, "team": null }
            ],
            "lobby_ban": "ana",
            "picks": ["wrecking-ball", "no_preference", null, "dva"],
            "ban_vote": ["no_preference", "ana", null, "wrecking-ball", "no_preference", null],
            "recognizer": "cv-v1"
        })
    }

    #[tokio::test]
    async fn upload_bans_picks_round_trips_on_me_matches_and_absent_is_null() {
        let (state, _member_id, daemon_token, session_token) = member_reader().await;
        let mut full = match_object("sess-bp-full", 4);
        full["bans_picks"] = full_bans_picks();
        let omitted = match_object("sess-bp-omitted", 5);
        let mut null_field = match_object("sess-bp-null", 6);
        null_field["bans_picks"] = serde_json::Value::Null;

        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [full, omitted, null_field] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 3);

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        assert_eq!(
            row_by_session(&page, "sess-bp-full")["bans_picks"],
            full_bans_picks()
        );
        for sid in ["sess-bp-omitted", "sess-bp-null"] {
            let row = row_by_session(&page, sid);
            assert!(
                row.get("bans_picks")
                    .is_some_and(serde_json::Value::is_null),
                "{sid}: {row}"
            );
        }
    }

    #[tokio::test]
    async fn upload_bans_picks_unknown_hero_key_is_stored_as_null() {
        let (state, member_id, token) = daemon().await;
        let mut game = match_object("sess-bp-unknown", 3);
        game["bans_picks"] = serde_json::json!({
            "bans": [{ "hero": "not-a-hero", "team": "enemy" }],
            "lobby_ban": "zzz",
            "picks": ["Wrecking Ball", "nobody", "no_preference"],
            "ban_vote": ["nobody", "no_preference", "ana", "Not_A_Hero"]
        });
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [game] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(
            parsed["inserted"], 1,
            "an unknown hero does not reject the game"
        );
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        let stored = rows[0].bans_picks.clone().expect("bans_picks stored");
        assert_eq!(stored.bans[0].hero, None);
        assert_eq!(stored.bans[0].team, Some(scuffed_types::BanTeam::Enemy));
        assert_eq!(stored.lobby_ban, None);
        assert_eq!(
            stored.picks,
            vec![
                Some("wrecking-ball".to_string()),
                None,
                Some("no_preference".to_string())
            ]
        );
        assert_eq!(
            stored.ban_vote,
            vec![
                None,
                Some("no_preference".to_string()),
                Some("ana".to_string()),
                None
            ]
        );
        assert_eq!(stored.recognizer, None);
    }

    #[tokio::test]
    async fn upload_bad_bans_picks_is_422_and_stores_nothing() {
        let (state, member_id, token) = daemon().await;
        let cases = [
            (
                serde_json::json!({ "bans": [
                    { "hero": "ana" }, { "hero": "ana" }, { "hero": "ana" },
                    { "hero": "ana" }, { "hero": "ana" }
                ]}),
                "bans_picks.bans must have at most 4 entries, got 5".to_string(),
            ),
            (
                serde_json::json!({ "picks": ["ana", "ana", "ana", "ana", "ana", "ana", "ana"] }),
                "bans_picks.picks must have at most 6 entries, got 7".to_string(),
            ),
            (
                serde_json::json!({ "ban_vote": ["ana", "ana", "ana", "ana", "ana", "ana", "ana"] }),
                "bans_picks.ban_vote must have at most 6 entries, got 7".to_string(),
            ),
            (
                serde_json::json!({ "ban_vote": ["no_preference", 3] }),
                "bans_picks.ban_vote[1] must be a hero key string or null".to_string(),
            ),
            (
                serde_json::json!({ "recognizer": "CV V1" }),
                scuffed_types::BANS_PICKS_RECOGNIZER_ERROR.to_string(),
            ),
        ];
        for (bans_picks, message) in cases {
            let mut bad = match_object("sess-bp-bad", 2);
            bad["bans_picks"] = bans_picks.clone();
            let sibling = match_object("sess-bp-sibling", 1);
            let (status, parsed) = post_raw(
                create_router(state.clone()),
                &token,
                serde_json::json!({ "matches": [sibling, bad], "deleted_sessions": [] }),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{bans_picks}: {parsed}"
            );
            assert_eq!(
                parsed["error"],
                format!("matches[1]: {message}"),
                "{parsed}"
            );
        }
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert!(rows.is_empty(), "a rejected batch writes nothing: {rows:?}");
    }

    async fn stored_bans_picks(
        state: &crate::state::AppState,
        member_id: &str,
    ) -> Option<scuffed_types::BansPicks> {
        let rows = state
            .db
            .list_personal_matches(member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "re-upload updates the same session");
        rows[0].bans_picks.clone()
    }

    #[tokio::test]
    async fn reupload_replaces_bans_picks_and_omitting_it_clears_like_suspect_fields() {
        let (state, member_id, token) = daemon().await;

        let mut first = match_object("sess-bp-reup", 4);
        first["bans_picks"] = full_bans_picks();
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [first] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(
            stored_bans_picks(&state, &member_id)
                .await
                .unwrap()
                .lobby_ban
                .as_deref(),
            Some("ana")
        );

        let mut second = match_object("sess-bp-reup", 5);
        second["bans_picks"] = serde_json::json!({ "lobby_ban": "mercy" });
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [second] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        let replaced = stored_bans_picks(&state, &member_id).await.unwrap();
        assert_eq!(replaced.lobby_ban.as_deref(), Some("mercy"));
        assert!(
            replaced.bans.is_empty(),
            "the whole object is replaced: {replaced:?}"
        );
        assert!(replaced.picks.is_empty());

        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-bp-reup", 6)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(
            stored_bans_picks(&state, &member_id).await,
            None,
            "omitting bans_picks clears the stored object"
        );
    }

    /// A tracker rank-v1 read as sent: every field has a bbox, and there are
    /// keys the server does not know.
    fn full_rank_upload() -> serde_json::Value {
        let bbox = serde_json::json!([10, 20, 110, 40]);
        serde_json::json!({
            "role": { "value": "Support", "confidence": 0.9, "bbox": bbox },
            "role_rank": { "value": "Diamond", "confidence": 0.95, "bbox": bbox },
            "division": { "value": 2, "confidence": 0.875, "bbox": bbox },
            "progress_pct": { "value": -15, "confidence": 0.5, "bbox": null },
            "progress_change": { "value": 23, "confidence": 0.75, "bbox": bbox },
            "change_tags": { "value": ["WIN", "UPHILL BATTLE"], "confidence": 0.6, "bbox": bbox },
            "higher_than_pct": { "value": 47, "confidence": 1.0, "bbox": bbox },
            "hero_sr": { "value": 3125, "confidence": 0.25, "bbox": bbox },
            "hero_sr_change": { "value": -17, "confidence": 0.0, "bbox": bbox },
            "next_mode_hint": { "value": null, "confidence": 0.0, "bbox": null },
            "queue_title": { "value": "COMPETITIVE: ROLE QUEUE", "confidence": 0.8 },
            "rank_recognizer": "rank-v1",
            "future_field": { "value": 1, "confidence": 0.5 }
        })
    }

    /// What the server stores and returns for [`full_rank_upload`].
    fn full_rank_read() -> serde_json::Value {
        serde_json::json!({
            "role": { "value": "Support", "confidence": 0.9 },
            "role_rank": { "value": "Diamond", "confidence": 0.95 },
            "division": { "value": 2, "confidence": 0.875 },
            "progress_pct": { "value": -15, "confidence": 0.5 },
            "progress_change": { "value": 23, "confidence": 0.75 },
            "change_tags": { "value": ["WIN", "UPHILL BATTLE"], "confidence": 0.6 },
            "higher_than_pct": { "value": 47, "confidence": 1.0 },
            "hero_sr": { "value": 3125, "confidence": 0.25 },
            "hero_sr_change": { "value": -17, "confidence": 0.0 },
            "next_mode_hint": { "value": null, "confidence": 0.0 },
            "queue_title": { "value": "COMPETITIVE: ROLE QUEUE", "confidence": 0.8 },
            "queue": { "value": null, "confidence": null },
            "rank_recognizer": "rank-v1"
        })
    }

    /// The raw `rank` objects on the member's stored rows.
    async fn stored_rank_objects(state: &crate::state::AppState) -> Vec<serde_json::Value> {
        let mut res = state
            .db
            .client
            .query("SELECT VALUE rank FROM personal_match WHERE rank != NONE")
            .await
            .unwrap()
            .check()
            .unwrap();
        res.take(0).unwrap()
    }

    #[tokio::test]
    async fn upload_full_rank_round_trips_on_me_reads_and_drops_bbox() {
        let (state, _member_id, daemon_token, session_token) = member_reader().await;
        let mut game = match_object("sess-rank-full", 4);
        game["rank"] = full_rank_upload();
        game["some_new_top_level_key"] = serde_json::json!({ "x": 1 });
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [game] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 1);

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        let row = row_by_session(&page, "sess-rank-full");
        assert_eq!(row["rank"], full_rank_read());
        let id = row["id"].as_str().unwrap().to_string();
        let (status, body) =
            get_my_match(create_router(state.clone()), Some(&session_token), &id).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let one: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(one["rank"], full_rank_read());

        let stored = stored_rank_objects(&state).await;
        assert_eq!(stored.len(), 1);
        assert!(
            !stored[0].to_string().contains("bbox"),
            "bbox is not stored: {}",
            stored[0]
        );
        assert!(
            stored[0].get("future_field").is_none(),
            "unknown rank keys are not stored: {}",
            stored[0]
        );
    }

    #[tokio::test]
    async fn upload_without_rank_is_unchanged_and_reads_null() {
        let (state, member_id, daemon_token, session_token) = member_reader().await;
        let omitted = match_object("sess-rank-omitted", 5);
        let mut null_rank = match_object("sess-rank-null", 6);
        null_rank["rank"] = serde_json::Value::Null;
        let mut not_object = match_object("sess-rank-string", 7);
        not_object["rank"] = serde_json::json!("Diamond 2");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [omitted, null_rank, not_object] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 3);
        assert_eq!(parsed["skipped"], 0);

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        for (sid, elims) in [
            ("sess-rank-omitted", 5),
            ("sess-rank-null", 6),
            ("sess-rank-string", 7),
        ] {
            let row = row_by_session(&page, sid);
            assert!(
                row.get("rank").is_some_and(serde_json::Value::is_null),
                "{sid}: {row}"
            );
            assert_eq!(row["elims"], elims, "{sid}");
            assert_eq!(row["hero"], "Ana", "{sid}");
            assert_eq!(row["recognizer"], "ocr-v1", "{sid}");
            assert!(row["bans_picks"].is_null(), "{sid}");
        }
        assert!(stored_rank_objects(&state).await.is_empty());
        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert!(rows.iter().all(|r| r.rank.is_none()), "{rows:?}");
    }

    #[tokio::test]
    async fn upload_out_of_range_rank_parts_are_null_and_the_game_is_stored() {
        let (state, _member_id, daemon_token, session_token) = member_reader().await;
        let long = "a".repeat(scuffed_types::RANK_STRING_MAX_CHARS + 1);
        let tags: Vec<String> = (0..=scuffed_types::RANK_MAX_CHANGE_TAGS)
            .map(|i| format!("T{i}"))
            .collect();
        let mut bad = match_object("sess-rank-bad", 3);
        bad["rank"] = serde_json::json!({
            "role": { "value": "Healer", "confidence": 1.5 },
            "role_rank": { "value": long, "confidence": -0.1 },
            "division": { "value": 6, "confidence": 0.5 },
            "progress_pct": { "value": 4_294_967_296_i64, "confidence": "high" },
            "progress_change": { "value": 1.5, "confidence": 0.5 },
            "change_tags": { "value": tags, "confidence": 0.5 },
            "higher_than_pct": { "value": 101, "confidence": 0.5 },
            "hero_sr": { "value": -1, "confidence": 0.5 },
            "hero_sr_change": "not an object",
            "next_mode_hint": { "value": ["x"], "confidence": null },
            "queue_title": { "value": 7, "confidence": 0.5 },
            "queue": { "value": 2, "confidence": 0.5 },
            "rank_recognizer": "Rank V1"
        });
        let mut zero = match_object("sess-rank-zero", 3);
        zero["rank"] = serde_json::json!({
            "division": { "value": 0, "confidence": 0.5 },
            "change_tags": { "value": ["ok", 3], "confidence": 0.5 },
            "rank_recognizer": 5
        });
        let edge_tags: Vec<String> = (0..scuffed_types::RANK_MAX_CHANGE_TAGS)
            .map(|i| format!("T{i}"))
            .collect();
        let edge_string = "b".repeat(scuffed_types::RANK_STRING_MAX_CHARS);
        let mut edges = match_object("sess-rank-edges", 3);
        edges["rank"] = serde_json::json!({
            "role": { "value": "Open", "confidence": 0.0 },
            "role_rank": { "value": edge_string, "confidence": 1.0 },
            "division": { "value": 5, "confidence": 0.5 },
            "change_tags": { "value": edge_tags, "confidence": 0.5 },
            "higher_than_pct": { "value": 100, "confidence": 0.5 },
            "hero_sr": { "value": 4_294_967_295_u64, "confidence": 0.5 }
        });
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [bad, zero, edges] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 3, "rank never rejects the game");

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        let null_field = serde_json::json!({ "value": null, "confidence": null });
        let half = |v: serde_json::Value| serde_json::json!({ "value": v, "confidence": 0.5 });
        let bad_row = row_by_session(&page, "sess-rank-bad");
        assert_eq!(bad_row["elims"], 3);
        assert_eq!(
            bad_row["rank"],
            serde_json::json!({
                "role": null_field,
                "role_rank": null_field,
                "division": half(serde_json::Value::Null),
                "progress_pct": null_field,
                "progress_change": half(serde_json::Value::Null),
                "change_tags": half(serde_json::Value::Null),
                "higher_than_pct": half(serde_json::Value::Null),
                "hero_sr": half(serde_json::Value::Null),
                "hero_sr_change": null_field,
                "next_mode_hint": null_field,
                "queue_title": half(serde_json::Value::Null),
                "queue": half(serde_json::Value::Null),
                "rank_recognizer": null
            })
        );
        let zero_row = &row_by_session(&page, "sess-rank-zero")["rank"];
        assert_eq!(zero_row["division"], half(serde_json::Value::Null));
        assert_eq!(zero_row["change_tags"], half(serde_json::Value::Null));
        assert_eq!(zero_row["rank_recognizer"], serde_json::Value::Null);
        assert_eq!(
            zero_row["role"], null_field,
            "an omitted field reads as null"
        );

        let edge_row = &row_by_session(&page, "sess-rank-edges")["rank"];
        assert_eq!(
            edge_row["role"],
            serde_json::json!({ "value": "Open", "confidence": 0.0 })
        );
        assert_eq!(edge_row["role_rank"]["confidence"], 1.0);
        assert_eq!(
            edge_row["role_rank"]["value"]
                .as_str()
                .map(|s| s.chars().count()),
            Some(scuffed_types::RANK_STRING_MAX_CHARS)
        );
        assert_eq!(edge_row["division"], half(serde_json::json!(5)));
        assert_eq!(
            edge_row["change_tags"]["value"].as_array().map(Vec::len),
            Some(scuffed_types::RANK_MAX_CHANGE_TAGS)
        );
        assert_eq!(edge_row["higher_than_pct"], half(serde_json::json!(100)));
        assert_eq!(edge_row["hero_sr"], half(serde_json::json!(u32::MAX)));
    }

    /// `rank.queue` (#654): each known value is stored and read back, a value
    /// this server does not know reads as `unknown`, and an upload without it
    /// (a tracker before 0.7) stores a null queue, not a guess.
    #[tokio::test]
    async fn upload_rank_queue_known_unknown_and_missing() {
        let (state, member_id, daemon_token, session_token) = member_reader().await;
        let with_queue = |sid: &str, elims: u32, queue: &str| {
            let mut game = match_object(sid, elims);
            game["rank"] = serde_json::json!({
                "role": { "value": "Tank", "confidence": 0.9 },
                "queue_title": { "value": "6V6 ROLE QUEUE", "confidence": 0.7 },
                "queue": { "value": queue, "confidence": 0.75 },
                "rank_recognizer": "rank-v1"
            });
            game
        };
        let queues = ["role_5v5", "open_5v5", "role_6v6", "open_6v6", "unknown"];
        let mut games: Vec<serde_json::Value> = queues
            .iter()
            .enumerate()
            .map(|(i, q)| with_queue(&format!("sess-q-{q}"), i as u32 + 1, q))
            .collect();
        games.push(with_queue("sess-q-newer", 8, "role_7v7"));
        let mut old = match_object("sess-q-old", 9);
        old["rank"] = serde_json::json!({
            "role": { "value": "Tank", "confidence": 0.9 },
            "rank_recognizer": "rank-v1"
        });
        games.push(old);
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": games }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 7, "{parsed}");

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        let sure = |v: &str| serde_json::json!({ "value": v, "confidence": 0.75 });
        for q in queues {
            let row = row_by_session(&page, &format!("sess-q-{q}"));
            assert_eq!(row["rank"]["queue"], sure(q), "{q}");
            assert_eq!(row["rank"]["queue_title"]["value"], "6V6 ROLE QUEUE");
        }
        let newer = row_by_session(&page, "sess-q-newer");
        assert_eq!(newer["rank"]["queue"], sure("unknown"));
        assert_eq!(newer["rank"]["role"]["value"], "Tank");
        let old = row_by_session(&page, "sess-q-old");
        assert_eq!(
            old["rank"]["queue"],
            serde_json::json!({ "value": null, "confidence": null }),
            "no queue sent stores a null queue, not a guess"
        );

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        let queue_of = |sid: &str| {
            rows.iter()
                .find(|r| r.session_id == sid)
                .and_then(|r| r.rank.as_ref())
                .map(|r| r.queue.value)
        };
        assert_eq!(
            queue_of("sess-q-role_6v6"),
            Some(Some(scuffed_types::RankQueue::Role6v6))
        );
        assert_eq!(
            queue_of("sess-q-newer"),
            Some(Some(scuffed_types::RankQueue::Unknown))
        );
        assert_eq!(queue_of("sess-q-old"), Some(None));
    }

    #[tokio::test]
    async fn upload_empty_rank_object_reads_back_all_null_not_null() {
        let (state, _member_id, daemon_token, session_token) = member_reader().await;
        let mut empty = match_object("sess-rank-empty", 2);
        empty["rank"] = serde_json::json!({});
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [empty] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 1);

        let null_field = serde_json::json!({ "value": null, "confidence": null });
        let all_null = serde_json::json!({
            "role": null_field,
            "role_rank": null_field,
            "division": null_field,
            "progress_pct": null_field,
            "progress_change": null_field,
            "change_tags": null_field,
            "higher_than_pct": null_field,
            "hero_sr": null_field,
            "hero_sr_change": null_field,
            "next_mode_hint": null_field,
            "queue_title": null_field,
            "queue": null_field,
            "rank_recognizer": null
        });
        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        let row = row_by_session(&page, "sess-rank-empty");
        assert_eq!(row["elims"], 2);
        assert_eq!(
            row["rank"], all_null,
            "rank: {{}} is an all-null object, not null"
        );
        let id = row["id"].as_str().unwrap().to_string();
        let (status, body) =
            get_my_match(create_router(state.clone()), Some(&session_token), &id).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let one: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(one["rank"], all_null);
        assert_eq!(stored_rank_objects(&state).await.len(), 1);
    }

    async fn assert_suspect_fields_rejected(
        state: &crate::state::AppState,
        token: &str,
        matches: serde_json::Value,
        index: usize,
    ) {
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            token,
            serde_json::json!({ "matches": matches }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{parsed}");
        assert_eq!(
            parsed["error"],
            format!(
                "matches[{index}]: {}",
                scuffed_types::api::SUSPECT_FIELDS_ERROR
            ),
            "{parsed}"
        );
    }

    #[tokio::test]
    async fn upload_invalid_suspect_fields_is_400_and_stores_nothing() {
        let (state, member_id, token) = daemon().await;
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-keep", 4)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let cases: Vec<serde_json::Value> = vec![
            serde_json::json!(["nope"]),
            serde_json::json!(["r3.dmg"]),
            serde_json::json!(["r01.e"]),
            serde_json::json!(["r12.mit"]),
            serde_json::json!(["e", "e"]),
            // The allowlist has 10 names, so an 11-entry list can only reach
            // the length cap by repeating one of them.
            serde_json::json!([
                "map", "mode", "result", "hero", "e", "a", "d", "dmg", "h", "mit", "map"
            ]),
            serde_json::json!(["Map"]),
            serde_json::json!([" map"]),
            serde_json::json!([""]),
            serde_json::json!(["map", 1]),
            serde_json::json!([null]),
            serde_json::json!("map"),
            serde_json::json!(5),
            serde_json::json!({ "hero": true }),
        ];
        for fields in cases {
            let mut bad = match_object("sess-keep", 99);
            bad["suspect_fields"] = fields.clone();
            let mut sibling = match_object("sess-new", 1);
            sibling["suspect_fields"] = serde_json::json!(["hero"]);
            assert_suspect_fields_rejected(&state, &token, serde_json::json!([sibling, bad]), 1)
                .await;

            let rows = state
                .db
                .list_personal_matches(&member_id, 10, 0)
                .await
                .unwrap();
            assert_eq!(
                rows.len(),
                1,
                "rejected batch must not insert or update: {fields}"
            );
            assert_eq!(rows[0].session_id, "sess-keep");
            assert_eq!(rows[0].elims, 4);
            assert!(rows[0].suspect_fields.is_empty());
            assert_eq!(rows[0].recognizer, "ocr-v1");
        }
    }

    #[tokio::test]
    async fn upload_bad_suspect_fields_with_deleted_sessions_returns_400_and_keeps_rows() {
        let (state, member_id, token) = daemon().await;
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-tomb", 4)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-edit", 5)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let mut bad = match_object("sess-edit", 99);
        bad["suspect_fields"] = serde_json::json!(["r3.dmg"]);
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({
                "matches": [bad],
                "deleted_sessions": ["sess-tomb"]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            parsed["error"],
            format!("matches[0]: {}", scuffed_types::api::SUSPECT_FIELDS_ERROR),
            "{parsed}"
        );

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2, "rejected batch must not delete or update");
        let tomb = rows
            .iter()
            .find(|r| r.session_id == "sess-tomb")
            .expect("tombstoned row still exists");
        assert_eq!(tomb.elims, 4);
        assert!(tomb.suspect_fields.is_empty());
        let edited = rows
            .iter()
            .find(|r| r.session_id == "sess-edit")
            .expect("match from the batch was not removed");
        assert_eq!(edited.elims, 5, "match from the batch was not updated");
        assert!(edited.suspect_fields.is_empty());
    }

    #[tokio::test]
    async fn old_personal_match_reads_recognizer_ocr_v1_and_empty_suspect_fields() {
        let (state, member_id, _daemon_token, session_token) = member_reader().await;
        state
            .db
            .client
            .query(
                r#"REMOVE FIELD IF EXISTS recognizer ON personal_match;
                   REMOVE FIELD IF EXISTS suspect_fields ON personal_match;
                   CREATE personal_match SET
                       member_id = $mid,
                       session_id = 'legacy-row',
                       hero = 'Ana',
                       map_name = 'Oasis',
                       game_mode = 'control',
                       role = 'Support',
                       outcome = 'victory',
                       elims = 7,
                       deaths = 1,
                       assists = 1,
                       damage = 1,
                       healing = 1,
                       mitigation = 0,
                       edited = false,
                       played_at = d'2026-07-01T20:00:00Z',
                       uploaded_at = d'2026-07-01T21:00:00Z';
                   DEFINE FIELD OVERWRITE recognizer ON personal_match TYPE string DEFAULT 'ocr-v1';
                   DEFINE FIELD OVERWRITE suspect_fields ON personal_match TYPE array<string> DEFAULT [];"#,
            )
            .bind(("mid", member_id))
            .await
            .unwrap()
            .check()
            .unwrap();

        let page = get_my_matches(create_router(state), &session_token).await;
        let row = row_by_session(&page, "legacy-row");
        assert_eq!(row["recognizer"], "ocr-v1");
        assert!(
            row["name_recognizer"].is_null(),
            "a row written before name_recognizer existed is unknown: {row}"
        );
        assert_eq!(row["suspect_fields"], serde_json::json!([]));
        assert_eq!(row["elims"], 7);
    }

    #[tokio::test]
    async fn upload_absent_name_recognizer_is_null_on_my_matches() {
        let (state, _member_id, daemon_token, session_token) = member_reader().await;
        let omitted = match_object("sess-omit-name", 4);
        let mut null_field = match_object("sess-null-name", 5);
        null_field["name_recognizer"] = serde_json::Value::Null;
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [omitted, null_field] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 2);

        let page = get_my_matches(create_router(state), &session_token).await;
        for session_id in ["sess-omit-name", "sess-null-name"] {
            let row = row_by_session(&page, session_id);
            assert!(
                row.get("name_recognizer").is_some(),
                "own match reads include the field: {row}"
            );
            assert!(row["name_recognizer"].is_null(), "{row}");
            assert_eq!(row["recognizer"], "ocr-v1");
        }
    }

    #[tokio::test]
    async fn upload_valid_name_recognizer_round_trips_on_my_matches() {
        let (state, member_id, daemon_token, session_token) = member_reader().await;
        let mut names = match_object("sess-names", 4);
        names["recognizer"] = serde_json::json!("cv-v1");
        names["name_recognizer"] = serde_json::json!("names-v1");
        let mut ocr = match_object("sess-ocr-name", 5);
        ocr["name_recognizer"] = serde_json::json!("ocr-v1");
        let mut later = match_object("sess-later-name", 6);
        later["name_recognizer"] = serde_json::json!("reader-v2");
        let max_id = "n".repeat(scuffed_types::RECOGNIZER_ID_MAX_LEN);
        let mut maxed = match_object("sess-max-name", 7);
        maxed["name_recognizer"] = serde_json::json!(max_id);

        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [names, ocr, later, maxed] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        assert_eq!(parsed["inserted"], 4);

        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        assert_eq!(
            row_by_session(&page, "sess-names")["name_recognizer"],
            "names-v1"
        );
        assert_eq!(row_by_session(&page, "sess-names")["recognizer"], "cv-v1");
        assert_eq!(
            row_by_session(&page, "sess-ocr-name")["name_recognizer"],
            "ocr-v1"
        );
        assert_eq!(
            row_by_session(&page, "sess-later-name")["name_recognizer"],
            "reader-v2"
        );
        assert_eq!(
            row_by_session(&page, "sess-max-name")["name_recognizer"],
            max_id
        );

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        let stored = |sid: &str| {
            rows.iter()
                .find(|row| row.session_id == sid)
                .unwrap()
                .name_recognizer
                .clone()
        };
        assert_eq!(stored("sess-names").as_deref(), Some("names-v1"));
        assert_eq!(stored("sess-ocr-name").as_deref(), Some("ocr-v1"));
        assert_eq!(stored("sess-later-name").as_deref(), Some("reader-v2"));
        assert_eq!(stored("sess-max-name").as_deref(), Some(max_id.as_str()));

        // A later upload of the same session that leaves the field out stores
        // NONE. Old clients do not send it, and that upload still succeeds.
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &daemon_token,
            serde_json::json!({ "matches": [match_object("sess-names", 8)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{parsed}");
        let page = get_my_matches(create_router(state.clone()), &session_token).await;
        let cleared = row_by_session(&page, "sess-names");
        assert_eq!(cleared["elims"], 8);
        assert!(cleared["name_recognizer"].is_null(), "{cleared}");
        assert_eq!(
            row_by_session(&page, "sess-ocr-name")["name_recognizer"],
            "ocr-v1"
        );

        let overview = Request::builder()
            .method("GET")
            .uri(format!("/api/stats/member/{member_id}"))
            .header(header::AUTHORIZATION, format!("Bearer {session_token}"))
            .body(Body::empty())
            .unwrap();
        let resp = create_router(state).oneshot(overview).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(
            !text.contains("name_recognizer"),
            "member aggregate reads do not include the reader id: {text}"
        );
    }

    #[tokio::test]
    async fn upload_invalid_name_recognizer_is_400_and_stores_nothing() {
        let (state, member_id, token) = daemon().await;
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-keep", 4)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let too_long = "a".repeat(scuffed_types::RECOGNIZER_ID_MAX_LEN + 1);
        let cases = [
            serde_json::json!("NOPE"),
            serde_json::json!(""),
            serde_json::json!(too_long),
            serde_json::json!(1),
            serde_json::json!("has space"),
            serde_json::json!("Names-V1"),
        ];
        for value in cases {
            let mut bad = match_object("sess-keep", 99);
            bad["name_recognizer"] = value.clone();
            let mut sibling = match_object("sess-new", 1);
            sibling["name_recognizer"] = serde_json::json!("names-v1");
            let (status, parsed) = post_raw(
                create_router(state.clone()),
                &token,
                serde_json::json!({ "matches": [sibling, bad] }),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{value}: {parsed}");
            assert_eq!(
                parsed["error"],
                format!(
                    "matches[1]: {}",
                    scuffed_types::api::NAME_RECOGNIZER_ID_ERROR
                ),
                "{value}: {parsed}"
            );

            let rows = state
                .db
                .list_personal_matches(&member_id, 10, 0)
                .await
                .unwrap();
            assert_eq!(
                rows.len(),
                1,
                "rejected batch must not insert or update: {value}"
            );
            assert_eq!(rows[0].session_id, "sess-keep");
            assert_eq!(rows[0].elims, 4);
            assert_eq!(rows[0].name_recognizer, None);
            assert_eq!(rows[0].recognizer, "ocr-v1");
        }
    }

    /// Both ids are unusable. The response names `recognizer`, which is
    /// checked before `name_recognizer`.
    #[tokio::test]
    async fn upload_bad_recognizer_and_name_recognizer_reports_recognizer_first() {
        let (state, member_id, token) = daemon().await;
        let (status, _) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [match_object("sess-keep", 4)] }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let mut bad = match_object("sess-keep", 99);
        bad["recognizer"] = serde_json::json!("NOPE");
        bad["name_recognizer"] = serde_json::json!("ALSO-BAD");
        let (status, parsed) = post_raw(
            create_router(state.clone()),
            &token,
            serde_json::json!({ "matches": [bad] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{parsed}");
        assert_eq!(
            parsed["error"],
            format!("matches[0]: {}", scuffed_types::api::RECOGNIZER_ID_ERROR),
            "{parsed}"
        );

        let rows = state
            .db
            .list_personal_matches(&member_id, 10, 0)
            .await
            .unwrap();
        assert_eq!(
            rows.len(),
            1,
            "rejected batch must not update the stored row"
        );
        assert_eq!(rows[0].session_id, "sess-keep");
        assert_eq!(rows[0].elims, 4);
        assert_eq!(rows[0].recognizer, "ocr-v1");
        assert_eq!(rows[0].name_recognizer, None);
    }

    const BATCH_TOO_LARGE: &str =
        r#"{"code":"batch_too_large","max_matches":200,"max_deleted_sessions":500}"#;

    fn block_on<F: std::future::Future>(fut: F) -> F::Output {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(fut)
    }

    fn match_entry(session_id: &str) -> serde_json::Value {
        serde_json::json!({
            "session_id": session_id,
            "hero": "Ana",
            "map_name": "Oasis",
            "game_mode": "control",
            "role": "Support",
            "outcome": "victory",
            "elims": 1,
            "deaths": 1,
            "assists": 1,
            "damage": 1,
            "healing": 1,
            "mitigation": 0,
            "played_at": "2026-07-01T20:00:00Z",
            "edited": false
        })
    }

    fn matches_body(prefix: &str, count: usize) -> serde_json::Value {
        let matches: Vec<_> = (0..count)
            .map(|i| match_entry(&format!("{prefix}-{i}")))
            .collect();
        serde_json::json!({ "matches": matches, "deleted_sessions": [] })
    }

    async fn post_text(
        app: axum::Router,
        token: &str,
        body: serde_json::Value,
    ) -> (StatusCode, axum::http::HeaderMap, String) {
        post_text_from(app, token, body, Ipv4Addr::LOCALHOST).await
    }

    async fn post_text_from(
        app: axum::Router,
        token: &str,
        body: serde_json::Value,
        peer: Ipv4Addr,
    ) -> (StatusCode, axum::http::HeaderMap, String) {
        let req = upload_request(token, serde_json::to_vec(&body).unwrap(), peer);
        let resp = app.oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        (status, headers, text)
    }

    async fn capped_member(name: &str) -> (crate::state::AppState, String, String) {
        let state = test_state().await;
        let member = state
            .db
            .create_member(&format!("u-{name}"), name, OrgRole::Member)
            .await
            .unwrap();
        let token = format!("tok-{name}");
        state
            .db
            .create_daemon_token(&member.id, &token, name)
            .await
            .unwrap();
        (state, member.id, token)
    }

    async fn insert_expiry_token(
        state: &crate::state::AppState,
        member_id: &str,
        raw: &str,
        label: &str,
        expires_sql: &str,
    ) {
        let token_hash = scuffed_auth::crypto::hash_session_token(raw);
        state
            .db
            .client
            .query(format!(
                "CREATE daemon_token SET \
                    member_id = $mid, \
                    token_hash = $tok, \
                    label = $label, \
                    is_active = true, \
                    created_at = time::now(), \
                    expires_at = {expires_sql}"
            ))
            .bind(("mid", member_id.to_string()))
            .bind(("tok", token_hash))
            .bind(("label", label.to_string()))
            .await
            .unwrap()
            .check()
            .unwrap();
    }

    #[test]
    fn batch_cap_off_accepts_201_matches() {
        let _force = crate::stats_upload_limits::force_batch_cap(false);
        block_on(async {
            let (state, _member_id, token) = capped_member("capoff").await;
            let app = create_router(state.clone());
            let (status, _, text) = post_text(app, &token, matches_body("off", 201)).await;
            assert_eq!(status, StatusCode::OK, "{text}");
            let parsed: StatsUploadResponse = serde_json::from_str(&text).unwrap();
            assert_eq!(parsed.inserted, 201);
            assert_eq!(state.db.count_table("personal_match").await.unwrap(), 201);
        });
    }

    #[test]
    fn batch_cap_on_rejects_201_matches_and_501_deletes_before_any_write() {
        let _force = crate::stats_upload_limits::force_batch_cap(true);
        block_on(async {
            let (state, member_id, token) = capped_member("capon").await;
            let app = create_router(state.clone());

            let (status, _, text) = post_text(app.clone(), &token, matches_body("keep", 1)).await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(state.db.count_table("personal_match").await.unwrap(), 1);

            let (status, headers, text) =
                post_text(app.clone(), &token, matches_body("over", 201)).await;
            assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{text}");
            assert_eq!(text, BATCH_TOO_LARGE);
            assert_eq!(
                headers
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-store")
            );
            assert_eq!(
                state.db.count_table("personal_match").await.unwrap(),
                1,
                "oversized matches must not be written"
            );

            let mut deleted: Vec<String> = (0..500).map(|i| format!("gone-{i}")).collect();
            deleted.push("keep-0".into());
            assert_eq!(deleted.len(), 501);
            let (status, headers, text) = post_text(
                app,
                &token,
                serde_json::json!({ "matches": [], "deleted_sessions": deleted }),
            )
            .await;
            assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{text}");
            assert_eq!(text, BATCH_TOO_LARGE);
            assert_eq!(
                headers
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-store")
            );
            let rows = state
                .db
                .list_personal_matches(&member_id, 10, 0)
                .await
                .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].session_id, "keep-0");
        });
    }

    #[tokio::test]
    async fn upload_rate_limit_is_per_token_hash() {
        let state = test_state().await;
        let member = state
            .db
            .create_member("u-burst", "burst", OrgRole::Member)
            .await
            .unwrap();
        let token = "burst-token";
        let other = "burst-other";
        state
            .db
            .create_daemon_token(&member.id, token, "burst")
            .await
            .unwrap();
        state
            .db
            .create_daemon_token(&member.id, other, "other")
            .await
            .unwrap();
        let app = create_router(state.clone());

        for i in 0..10 {
            let (status, _, text) = post_text_from(
                app.clone(),
                token,
                matches_body(&format!("b{i}"), 1),
                Ipv4Addr::new(10, 2, 0, i + 1),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "request {i}: {text}");
        }

        let (status, headers, text) = post_text_from(
            app.clone(),
            token,
            matches_body("blocked", 1),
            Ipv4Addr::new(10, 2, 0, 11),
        )
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{text}");
        assert_eq!(text, r#"{"code":"rate_limited"}"#);
        assert_eq!(
            headers
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let retry = headers
            .get(header::RETRY_AFTER)
            .expect("Retry-After")
            .to_str()
            .unwrap();
        let secs: u64 = retry.parse().expect("Retry-After seconds");
        assert!(secs >= 1, "Retry-After={secs}");
        assert_eq!(
            state.db.count_table("personal_match").await.unwrap(),
            10,
            "the limited request must not write"
        );

        let (status, _, text) = post_text_from(
            app,
            other,
            matches_body("other", 1),
            Ipv4Addr::new(10, 2, 0, 12),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "other token: {text}");
        assert_eq!(state.db.count_table("personal_match").await.unwrap(), 11);
    }

    #[tokio::test]
    async fn over_limit_token_malformed_json_is_429_not_400() {
        let (state, _member_id, token) = daemon().await;
        let app = create_router(state);
        let peer = Ipv4Addr::new(203, 0, 113, 60);
        for i in 0..scuffed_types::STATS_UPLOAD_TOKEN_BURST {
            let (status, _, text) = post_text_from(
                app.clone(),
                &token,
                matches_body(&format!("ok{i}"), 1),
                peer,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
        }

        let resp = app
            .oneshot(upload_request(&token, b"{".to_vec(), peer))
            .await
            .unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{text}");
        assert_eq!(text, r#"{"code":"rate_limited"}"#);
    }

    #[tokio::test]
    async fn fake_bearers_leave_the_token_limiter_empty() {
        let (state, _member_id, live, _session) = member_reader().await;
        let governor = crate::stats_upload_limits::StatsUploadGovernor::new();
        crate::stats_upload_limits::override_stats_upload_governor(governor.clone());
        let app = create_router(state);

        for i in 1..=30u8 {
            let (status, _, text) = post_text_from(
                app.clone(),
                &format!("made-up-{i}"),
                matches_body("nope", 1),
                Ipv4Addr::new(198, 51, 100, i),
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");
        }
        assert_eq!(
            governor.len(),
            0,
            "unknown bearers must not create limiter entries"
        );

        let (status, _, text) = post_text_from(
            app,
            &live,
            matches_body("live", 1),
            Ipv4Addr::new(203, 0, 113, 20),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(governor.len(), 1, "one validated token id is one entry");
    }

    #[tokio::test]
    async fn two_tokens_on_one_ip_send_twenty_uploads_without_ip_limit() {
        let (state, member_id, token_a) = daemon().await;
        let token_b = "rec-daemon-token-b";
        state
            .db
            .create_daemon_token(&member_id, token_b, "second")
            .await
            .unwrap();
        let app = create_router(state);
        let peer = Ipv4Addr::new(203, 0, 113, 41);

        for (token, prefix) in [(token_a.as_str(), "a"), (token_b, "b")] {
            for i in 0..scuffed_types::STATS_UPLOAD_TOKEN_BURST {
                let (status, _, text) = post_text_from(
                    app.clone(),
                    token,
                    matches_body(&format!("{prefix}{i}"), 1),
                    peer,
                )
                .await;
                assert_eq!(status, StatusCode::OK, "{prefix}{i}: {text}");
            }
        }

        let (status, _, text) =
            post_text_from(app, &token_a, matches_body("a-over", 1), peer).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{text}");
        assert_eq!(text, r#"{"code":"rate_limited"}"#);
    }

    #[tokio::test]
    async fn upload_ip_limit_returns_governor_429() {
        let state = test_state().await;
        let member = state
            .db
            .create_member("u-ip", "ipplayer", OrgRole::Member)
            .await
            .unwrap();
        let tokens = ["ip-a", "ip-b", "ip-c", "ip-d", "ip-e"];
        for token in tokens {
            state
                .db
                .create_daemon_token(&member.id, token, token)
                .await
                .unwrap();
        }
        let governor = crate::stats_upload_limits::StatsUploadGovernor::new();
        crate::stats_upload_limits::override_stats_upload_governor(governor.clone());
        let app = create_router(state);
        let peer = Ipv4Addr::new(203, 0, 113, 40);
        let burst = scuffed_types::STATS_UPLOAD_IP_BURST;
        assert!(
            burst / (tokens.len() as u32) < scuffed_types::STATS_UPLOAD_TOKEN_BURST,
            "each token must stay under its own burst while the IP bucket fills"
        );

        for i in 0..burst {
            let token = tokens[(i as usize) % tokens.len()];
            let (status, _, text) =
                post_text_from(app.clone(), token, matches_body(&format!("ip{i}"), 1), peer).await;
            assert_eq!(status, StatusCode::OK, "request {i}: {text}");
        }

        let (status, headers, text) =
            post_text_from(app, tokens[0], matches_body("ip-blocked", 1), peer).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{text}");
        let body: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(body["code"], "rate_limited");
        assert_eq!(body["error"], "rate_limited");
        let retry = body["retry_after"].as_u64().expect("retry_after");
        assert!(retry >= 1, "retry_after={retry}");
        assert_eq!(
            headers
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
            Some(retry.to_string().as_str())
        );
        assert_eq!(
            headers
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(governor.len(), tokens.len());
    }

    #[tokio::test]
    async fn none_expiry_token_uploads_and_expired_token_is_401() {
        let state = test_state().await;
        let member = state
            .db
            .create_member("u-exp", "expiry", OrgRole::Member)
            .await
            .unwrap();
        insert_expiry_token(&state, &member.id, "none-token", "none", "NONE").await;
        insert_expiry_token(
            &state,
            &member.id,
            "expired-token",
            "expired",
            "time::now() - 1d",
        )
        .await;
        let app = create_router(state.clone());

        let (status, _, text) = post_text(app.clone(), "none-token", matches_body("none", 1)).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(state.db.count_table("personal_match").await.unwrap(), 1);

        let before = state.db.count_table("personal_match").await.unwrap();
        let (status, _, text) = post_text(app, "expired-token", matches_body("expired", 1)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");
        assert_eq!(text, r#"{"code":"token_expired"}"#);
        assert_eq!(
            state.db.count_table("personal_match").await.unwrap(),
            before
        );
    }

    /// Fields the current site page deserializes. Extra keys must stay ignorable.
    #[derive(Debug, serde::Deserialize)]
    struct CurrentSiteToken {
        id: String,
        member_id: String,
        label: String,
        is_active: bool,
        created_at: chrono::DateTime<Utc>,
        last_used_at: Option<chrono::DateTime<Utc>>,
    }

    #[tokio::test]
    async fn token_list_reports_live_and_expired() {
        let (state, member_id, _daemon, session) = member_reader().await;
        insert_expiry_token(
            &state,
            &member_id,
            "expired-list-token",
            "expired",
            "time::now() - 1d",
        )
        .await;
        insert_expiry_token(&state, &member_id, "none-list-token", "legacy", "NONE").await;

        let req = Request::builder()
            .method("GET")
            .uri("/api/stats/tokens")
            .header(header::AUTHORIZATION, format!("Bearer {session}"))
            .body(Body::empty())
            .unwrap();
        let resp = create_router(state).oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&bytes)
        );

        let site: Vec<CurrentSiteToken> =
            serde_json::from_slice(&bytes).expect("current site fields still parse");
        assert_eq!(site.len(), 3);

        let listed: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        let by_label = |label: &str| {
            listed
                .iter()
                .find(|row| row["label"] == label)
                .unwrap_or_else(|| panic!("missing {label}"))
                .clone()
        };
        let live = by_label("tracker");
        let expired = by_label("expired");
        let legacy = by_label("legacy");

        let live_at = live["expires_at"]
            .as_str()
            .expect("live expires_at is an RFC 3339 string");
        let live_exp = chrono::DateTime::parse_from_rfc3339(live_at).expect("RFC 3339");
        assert!(live_exp > Utc::now());
        assert_eq!(live["expired"], false);
        assert_eq!(live["is_active"], true);

        let expired_at = expired["expires_at"]
            .as_str()
            .expect("expired expires_at is an RFC 3339 string");
        let expired_exp = chrono::DateTime::parse_from_rfc3339(expired_at).expect("RFC 3339");
        assert!(expired_exp <= Utc::now());
        assert_eq!(expired["expired"], true);
        assert_eq!(expired["is_active"], true);

        assert!(legacy["expires_at"].is_null());
        assert_eq!(legacy["expired"], false);

        let tracker = site
            .iter()
            .find(|row| row.label == "tracker")
            .expect("live token");
        assert!(tracker.is_active);
        assert_eq!(tracker.id, live["id"]);
        assert_eq!(tracker.member_id, member_id);
        assert!(tracker.created_at <= Utc::now());
        assert!(tracker.last_used_at.is_none());
    }

    fn ranked_game(
        member_id: &str,
        sid: &str,
        hero: &str,
        role: &str,
        hour: u32,
        queue: Option<scuffed_types::RankQueue>,
    ) -> scuffed_db::PersonalMatch {
        scuffed_db::PersonalMatch {
            id: String::new(),
            member_id: member_id.into(),
            session_id: sid.into(),
            hero: hero.into(),
            map_name: "Oasis".into(),
            game_mode: "control".into(),
            role: role.into(),
            outcome: "victory".into(),
            elims: 4,
            deaths: 2,
            assists: 1,
            damage: 1000,
            healing: 500,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, 2, hour, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank: queue.map(|queue| scuffed_types::MatchRank {
                queue: scuffed_types::RankField {
                    value: Some(queue),
                    confidence: Some(1.0),
                },
                ..scuffed_types::MatchRank::default()
            }),
            account_id: None,
            account: None,
        }
    }

    /// Bad `group_by`, `queue`, and `role` are 400. A good breakdown row has
    /// the role-stats fields plus the grouped dimensions.
    #[tokio::test]
    async fn breakdown_rejects_bad_group_by_and_returns_row_shape() {
        let (state, member_id, _daemon, session_token) = member_reader().await;
        state
            .db
            .upsert_personal_matches(
                &member_id,
                &[
                    ranked_game(
                        &member_id,
                        "shape-6",
                        "Reaper",
                        "",
                        20,
                        Some(scuffed_types::RankQueue::Role6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "shape-5",
                        "Ana",
                        "Support",
                        19,
                        Some(scuffed_types::RankQueue::Role5v5),
                    ),
                ],
            )
            .await
            .unwrap();
        let app = create_router(state);

        for group_by in ["nope", "role,queue", "queue,%20role", ""] {
            let (status, body) = json_call(
                app.clone(),
                "GET",
                &format!("/api/stats/me/breakdown?group_by={group_by}"),
                Some(&session_token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{group_by}: {body}");
            assert_eq!(
                body["error"], "group_by must be queue,role, queue, or role",
                "{body}"
            );
        }
        for (uri, error) in [
            (
                "/api/stats/me/matches?queue=arcade",
                scuffed_types::QUEUE_QUERY_ERROR,
            ),
            (
                "/api/stats/me/matches?role=Open",
                "role must be Tank, Damage, or Support",
            ),
            (
                "/api/stats/me/matches?role=tank",
                "role must be Tank, Damage, or Support",
            ),
            (
                "/api/stats/me/matches?queue=role_6v6&role=Flex",
                "role must be Tank, Damage, or Support",
            ),
        ] {
            let (status, body) =
                json_call(app.clone(), "GET", uri, Some(&session_token), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
            assert_eq!(body["error"], error, "{body}");
        }

        let (status, rows) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/breakdown",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{rows}");
        let rows = rows.as_array().expect("breakdown is an array");
        assert!(rows.len() >= 2, "{rows:?}");
        let damage = rows
            .iter()
            .find(|row| row["queue"] == "role_6v6" && row["role"] == "Damage")
            .expect("filled Reaper is Damage in role_6v6");
        for field in [
            "matches",
            "wins",
            "losses",
            "draws",
            "avg_elims",
            "avg_deaths",
            "avg_damage",
            "avg_healing",
        ] {
            assert!(damage[field].is_number(), "{field} in {damage}");
        }
        assert_eq!(damage["matches"], 1);

        let (status, by_queue) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/breakdown?group_by=queue",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{by_queue}");
        let by_queue = by_queue.as_array().unwrap();
        assert!(by_queue.iter().all(|row| row.get("role").is_none()));
        assert!(by_queue.iter().any(|row| row["queue"] == "role_5v5"));
        assert!(by_queue.iter().any(|row| row["queue"] == "role_6v6"));

        let (status, by_role) = json_call(
            app,
            "GET",
            "/api/stats/me/breakdown?group_by=role",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{by_role}");
        let by_role = by_role.as_array().unwrap();
        assert!(by_role.iter().all(|row| row.get("queue").is_none()));
        assert!(by_role.iter().any(|row| row["role"] == "Damage"));
        assert!(by_role.iter().any(|row| row["role"] == "Support"));
    }

    /// `queue` and `role` filter `/me/matches` in SQL, including a game whose
    /// role is filled from the hero, and the cursor walks that filtered set.
    #[tokio::test]
    async fn me_matches_queue_and_role_filters_page_the_filtered_set() {
        let (state, member_id, _daemon, session_token) = member_reader().await;
        let mut no_rank = ranked_game(&member_id, "no-rank", "Ana", "Damage", 12, None);
        no_rank.rank = None;
        state
            .db
            .upsert_personal_matches(
                &member_id,
                &[
                    ranked_game(
                        &member_id,
                        "filled",
                        "Reaper",
                        "",
                        20,
                        Some(scuffed_types::RankQueue::Role6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "kept",
                        "Ana",
                        "Damage",
                        19,
                        Some(scuffed_types::RankQueue::Role6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "older",
                        "Cassidy",
                        "Damage",
                        16,
                        Some(scuffed_types::RankQueue::Role6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "stored-support",
                        "Reaper",
                        "Support",
                        17,
                        Some(scuffed_types::RankQueue::Role6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "other-queue",
                        "Reaper",
                        "Damage",
                        21,
                        Some(scuffed_types::RankQueue::Role5v5),
                    ),
                    no_rank,
                ],
            )
            .await
            .unwrap();
        let app = create_router(state.clone());

        let (status, unfiltered) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/matches?limit=20",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{unfiltered}");
        assert_eq!(unfiltered["data"].as_array().unwrap().len(), 6);
        assert_eq!(unfiltered["data"][0]["session_id"], "other-queue");

        let (status, page) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/matches?limit=2&queue=role_6v6&role=Damage",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let ids: Vec<&str> = page["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["session_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["filled", "kept"]);
        assert_eq!(
            page["data"][0]["role"], "Damage",
            "empty role filled from Reaper"
        );
        let cursor = page["next_cursor"]
            .as_str()
            .expect("filtered set has another page");

        let (status, next) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/me/matches?limit=2&queue=role_6v6&role=Damage&cursor={cursor}"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{next}");
        let ids: Vec<&str> = next["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["session_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["older"]);
        assert!(next.get("next_cursor").is_none());

        let (status, support) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/matches?queue=role_6v6&role=Support",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{support}");
        assert_eq!(support["data"].as_array().unwrap().len(), 1);
        assert_eq!(support["data"][0]["session_id"], "stored-support");

        let (status, none) = json_call(
            app,
            "GET",
            "/api/stats/me/matches?queue=none",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{none}");
        assert_eq!(none["data"].as_array().unwrap().len(), 1);
        assert_eq!(none["data"][0]["session_id"], "no-rank");
    }

    /// `?queue=` on the stats reads: omitted keeps the route default, a known
    /// bucket filters, and an unknown value is 400 with the valid wires.
    #[tokio::test]
    async fn stats_queue_query_filters_and_rejects_unknown_values() {
        let (state, member_id, _daemon, session_token) = member_reader().await;
        state
            .db
            .upsert_personal_matches(
                &member_id,
                &[
                    ranked_game(
                        &member_id,
                        "comp",
                        "Ana",
                        "Support",
                        20,
                        Some(scuffed_types::RankQueue::Role5v5),
                    ),
                    ranked_game(
                        &member_id,
                        "qp",
                        "Reaper",
                        "Damage",
                        19,
                        Some(scuffed_types::RankQueue::QuickPlay),
                    ),
                    ranked_game(
                        &member_id,
                        "stadium",
                        "Winston",
                        "Tank",
                        18,
                        Some(scuffed_types::RankQueue::Stadium),
                    ),
                    ranked_game(&member_id, "none", "Mercy", "Support", 17, None),
                ],
            )
            .await
            .unwrap();
        let app = create_router(state);

        let (status, overview) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{overview}");
        assert_eq!(overview["total_matches"], 3, "omitted queue drops Stadium");

        let (status, stadium) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me?queue=stadium",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{stadium}");
        assert_eq!(stadium["total_matches"], 1);

        let (status, qp) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me?queue=quick_play",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{qp}");
        assert_eq!(qp["total_matches"], 1);

        let (status, competitive) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me?queue=competitive",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{competitive}");
        assert_eq!(
            competitive["total_matches"], 1,
            "competitive keeps Role5v5 and drops Quick Play, Stadium, and none"
        );

        let (status, heroes_competitive) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/heroes?queue=competitive",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{heroes_competitive}");
        assert_eq!(heroes_competitive.as_array().unwrap().len(), 1);
        assert_eq!(heroes_competitive[0]["hero"], "Ana");

        let (status, matches_competitive) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/matches?limit=20&queue=competitive",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{matches_competitive}");
        assert_eq!(matches_competitive["data"].as_array().unwrap().len(), 1);
        assert_eq!(matches_competitive["data"][0]["session_id"], "comp");

        let (status, heroes) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/heroes",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{heroes}");
        let heroes = heroes.as_array().unwrap();
        assert!(heroes.iter().all(|row| row["hero"] != "Winston"));
        assert!(heroes.iter().any(|row| row["hero"] == "Ana"));

        let (status, heroes_stadium) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/heroes?queue=stadium",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{heroes_stadium}");
        assert_eq!(heroes_stadium.as_array().unwrap().len(), 1);
        assert_eq!(heroes_stadium[0]["hero"], "Winston");

        let (status, roles) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/roles?queue=role_5v5",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{roles}");
        assert_eq!(roles.as_array().unwrap().len(), 1);
        assert_eq!(roles[0]["role"], "Support");

        let (status, maps) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/maps",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{maps}");
        assert_eq!(maps[0]["matches"], 3);

        let (status, breakdown) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/breakdown?group_by=queue",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{breakdown}");
        let breakdown = breakdown.as_array().unwrap();
        assert!(breakdown.iter().any(|row| row["queue"] == "stadium"));
        assert_eq!(
            breakdown
                .iter()
                .map(|row| row["matches"].as_u64().unwrap())
                .sum::<u64>(),
            4,
            "omitted queue on breakdown keeps Stadium"
        );

        let (status, breakdown_qp) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/breakdown?group_by=queue&queue=quick_play",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{breakdown_qp}");
        assert_eq!(breakdown_qp.as_array().unwrap().len(), 1);
        assert_eq!(breakdown_qp[0]["queue"], "quick_play");

        let (status, breakdown_competitive) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/breakdown?group_by=queue&queue=competitive",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{breakdown_competitive}");
        assert_eq!(breakdown_competitive.as_array().unwrap().len(), 1);
        assert_eq!(breakdown_competitive[0]["queue"], "role_5v5");

        let (status, member_overview) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/member/{member_id}"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{member_overview}");
        assert_eq!(member_overview["total_matches"], 3);

        let (status, member_heroes) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/member/{member_id}/heroes?queue=stadium"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{member_heroes}");
        assert_eq!(member_heroes[0]["hero"], "Winston");

        let (status, matches) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/matches?limit=20",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{matches}");
        assert_eq!(
            matches["data"].as_array().unwrap().len(),
            4,
            "omitted queue on the match list keeps Stadium"
        );

        for uri in [
            "/api/stats/me?queue=arcade",
            "/api/stats/me/heroes?queue=arcade",
            "/api/stats/me/roles?queue=arcade",
            "/api/stats/me/maps?queue=arcade",
            "/api/stats/me/breakdown?queue=arcade",
            "/api/stats/me/matches?queue=arcade",
            "/api/stats/me?queue=Competitive",
            "/api/stats/me?queue=",
        ] {
            let (status, body) =
                json_call(app.clone(), "GET", uri, Some(&session_token), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
            assert_eq!(body["error"], scuffed_types::QUEUE_QUERY_ERROR, "{body}");
        }

        let (status, body) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/member/{member_id}?queue=arcade"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"], scuffed_types::QUEUE_QUERY_ERROR);

        let (status, body) = json_call(
            app,
            "GET",
            &format!("/api/stats/member/{member_id}/maps?queue=arcade"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"], scuffed_types::QUEUE_QUERY_ERROR);
    }

    /// `?queue=competitive` keeps every Competitive wire and drops Stadium
    /// Competitive and Quick Play. Covers roles, maps, member reads, and the
    /// officer match list.
    #[tokio::test]
    async fn stats_competitive_queue_covers_roles_maps_member_and_officer_matches() {
        let (state, member_id, _daemon, session_token) = member_reader().await;
        crate::test_support::seed_user(&state, "queueofficer", "queueofficer").await;
        state
            .db
            .create_member("queueofficer", "queueofficer", OrgRole::Officer)
            .await
            .unwrap();
        let officer_token = "queue-officer-session".to_string();
        state
            .db
            .create_session("queueofficer", &officer_token, 24)
            .await
            .unwrap();
        state
            .db
            .upsert_personal_matches(
                &member_id,
                &[
                    ranked_game(
                        &member_id,
                        "role-5",
                        "Ana",
                        "Support",
                        20,
                        Some(scuffed_types::RankQueue::Role5v5),
                    ),
                    ranked_game(
                        &member_id,
                        "open-5",
                        "Mercy",
                        "Support",
                        19,
                        Some(scuffed_types::RankQueue::Open5v5),
                    ),
                    ranked_game(
                        &member_id,
                        "role-6",
                        "Reaper",
                        "Damage",
                        18,
                        Some(scuffed_types::RankQueue::Role6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "open-6",
                        "Cassidy",
                        "Damage",
                        17,
                        Some(scuffed_types::RankQueue::Open6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "stadium-comp",
                        "Winston",
                        "Tank",
                        16,
                        Some(scuffed_types::RankQueue::StadiumComp),
                    ),
                    ranked_game(
                        &member_id,
                        "qp",
                        "Tracer",
                        "Damage",
                        15,
                        Some(scuffed_types::RankQueue::QuickPlay),
                    ),
                ],
            )
            .await
            .unwrap();
        let app = create_router(state);

        let (status, overview) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me?queue=competitive",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{overview}");
        assert_eq!(overview["total_matches"], 4);

        let (status, roles) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/roles?queue=competitive",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{roles}");
        let roles = roles.as_array().unwrap();
        assert_eq!(roles.len(), 2);
        assert!(
            roles
                .iter()
                .any(|row| row["role"] == "Support" && row["matches"] == 2)
        );
        assert!(
            roles
                .iter()
                .any(|row| row["role"] == "Damage" && row["matches"] == 2)
        );
        assert!(roles.iter().all(|row| row["role"] != "Tank"));

        let (status, maps) = json_call(
            app.clone(),
            "GET",
            "/api/stats/me/maps?queue=competitive",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{maps}");
        assert_eq!(maps.as_array().unwrap().len(), 1);
        assert_eq!(maps[0]["map_name"], "Oasis");
        assert_eq!(maps[0]["matches"], 4);

        let (status, member_overview) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/member/{member_id}?queue=competitive"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{member_overview}");
        assert_eq!(member_overview["total_matches"], 4);

        let (status, member_heroes) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/member/{member_id}/heroes?queue=competitive"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{member_heroes}");
        let heroes: Vec<&str> = member_heroes
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["hero"].as_str().unwrap())
            .collect();
        assert_eq!(heroes.len(), 4);
        assert!(heroes.contains(&"Ana"));
        assert!(heroes.contains(&"Mercy"));
        assert!(heroes.contains(&"Reaper"));
        assert!(heroes.contains(&"Cassidy"));
        assert!(!heroes.contains(&"Winston"));
        assert!(!heroes.contains(&"Tracer"));

        let (status, officer_matches) = json_call(
            app,
            "GET",
            &format!("/api/stats/member/{member_id}/matches?limit=20&queue=competitive"),
            Some(&officer_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{officer_matches}");
        let mut sids: Vec<&str> = officer_matches["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["session_id"].as_str().unwrap())
            .collect();
        sids.sort_unstable();
        assert_eq!(sids, vec!["open-5", "open-6", "role-5", "role-6"]);
    }

    /// `?queue=` combines with `?season=`, and `stadium_qp` is a real bucket.
    #[tokio::test]
    async fn stats_queue_and_season_filters_include_stadium_qp() {
        let (state, member_id, _daemon, session_token) = member_reader().await;
        let season = state
            .db
            .create_season(
                "July window",
                Utc.with_ymd_and_hms(2026, 7, 1, 0, 0, 0).unwrap(),
                Utc.with_ymd_and_hms(2026, 8, 1, 0, 0, 0).unwrap(),
                false,
            )
            .await
            .unwrap();

        let mut in_season_comp = ranked_game(
            &member_id,
            "season-comp",
            "Ana",
            "Support",
            20,
            Some(scuffed_types::RankQueue::Role5v5),
        );
        in_season_comp.played_at = Utc.with_ymd_and_hms(2026, 7, 10, 12, 0, 0).unwrap();

        let mut in_season_stadium_qp = ranked_game(
            &member_id,
            "season-stadium-qp",
            "Tracer",
            "Damage",
            18,
            Some(scuffed_types::RankQueue::StadiumQp),
        );
        in_season_stadium_qp.played_at = Utc.with_ymd_and_hms(2026, 7, 11, 12, 0, 0).unwrap();

        let mut out_of_season_stadium_qp = ranked_game(
            &member_id,
            "old-stadium-qp",
            "Genji",
            "Damage",
            16,
            Some(scuffed_types::RankQueue::StadiumQp),
        );
        out_of_season_stadium_qp.played_at = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();

        state
            .db
            .upsert_personal_matches(
                &member_id,
                &[
                    in_season_comp,
                    in_season_stadium_qp,
                    out_of_season_stadium_qp,
                ],
            )
            .await
            .unwrap();
        let app = create_router(state);
        let season_q = format!("season={}", season.id);

        let (status, overview) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/me?{season_q}&queue=stadium_qp"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{overview}");
        assert_eq!(
            overview["total_matches"], 1,
            "season window drops the June stadium_qp game"
        );

        let (status, heroes) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/me/heroes?{season_q}&queue=stadium_qp"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{heroes}");
        assert_eq!(heroes.as_array().unwrap().len(), 1);
        assert_eq!(heroes[0]["hero"], "Tracer");

        let (status, matches) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/me/matches?limit=20&{season_q}&queue=stadium_qp"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{matches}");
        assert_eq!(matches["data"].as_array().unwrap().len(), 1);
        assert_eq!(matches["data"][0]["session_id"], "season-stadium-qp");

        let (status, omitted) = json_call(
            app.clone(),
            "GET",
            &format!("/api/stats/me?{season_q}"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{omitted}");
        assert_eq!(
            omitted["total_matches"], 1,
            "omitted queue still drops Stadium inside the season"
        );

        let (status, omitted_heroes) = json_call(
            app,
            "GET",
            &format!("/api/stats/me/heroes?{season_q}"),
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{omitted_heroes}");
        assert_eq!(omitted_heroes.as_array().unwrap().len(), 1);
        assert_eq!(
            omitted_heroes[0]["hero"], "Ana",
            "omitted queue keeps the Competitive hero Ana"
        );
    }

    /// `group_by=queue,role` with the comma is the default grouping.
    #[tokio::test]
    async fn breakdown_group_by_queue_role_with_comma() {
        let (state, member_id, _daemon, session_token) = member_reader().await;
        state
            .db
            .upsert_personal_matches(
                &member_id,
                &[
                    ranked_game(
                        &member_id,
                        "comma-6",
                        "Reaper",
                        "Damage",
                        20,
                        Some(scuffed_types::RankQueue::Role6v6),
                    ),
                    ranked_game(
                        &member_id,
                        "comma-5",
                        "Ana",
                        "Support",
                        19,
                        Some(scuffed_types::RankQueue::Role5v5),
                    ),
                ],
            )
            .await
            .unwrap();
        let app = create_router(state);

        let (status, rows) = json_call(
            app,
            "GET",
            "/api/stats/me/breakdown?group_by=queue,role",
            Some(&session_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{rows}");
        let rows = rows.as_array().expect("breakdown is an array");
        assert!(
            rows.iter()
                .any(|row| row["queue"] == "role_6v6" && row["role"] == "Damage"),
            "{rows:?}"
        );
        assert!(
            rows.iter()
                .any(|row| row["queue"] == "role_5v5" && row["role"] == "Support"),
            "{rows:?}"
        );
    }
}
