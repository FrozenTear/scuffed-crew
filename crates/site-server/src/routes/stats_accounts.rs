//! Owner and crew Overwatch account routes (#1333).

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;

use scuffed_auth::server::session::ErrorResponse;
use scuffed_db::StatsAccountScope;
use scuffed_types::{OwAccountCrewList, OwAccountOwner, OwAccountOwnerList};

use crate::extractors::OrgMember;
use crate::routes::stats::ensure_member_stats_visible;
use crate::state::AppState;

fn internal_error() -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse {
            error: "Internal error".into(),
        }),
    )
}

fn not_found() -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::NOT_FOUND,
        Json(ErrorResponse {
            error: "Account not found".into(),
        }),
    )
}

fn bad_request(error: &str) -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::BAD_REQUEST,
        Json(ErrorResponse {
            error: error.into(),
        }),
    )
}

/// Optional `account` on stats reads. Omitted or blank means main.
#[derive(Debug, Default, Deserialize)]
pub struct AccountQuery {
    pub account: Option<String>,
}

pub(crate) async fn owner_scope(
    state: &AppState,
    member_id: &str,
    raw: Option<&str>,
) -> Result<StatsAccountScope, (StatusCode, Json<ErrorResponse>)> {
    match state
        .db
        .owner_account_scope(member_id, raw)
        .await
        .map_err(|_| internal_error())?
    {
        Ok(scope) => Ok(scope),
        Err(()) => Err(not_found()),
    }
}

pub(crate) async fn crew_scope(
    state: &AppState,
    member_id: &str,
    raw: Option<&str>,
) -> Result<StatsAccountScope, (StatusCode, Json<ErrorResponse>)> {
    match state
        .db
        .crew_account_scope(member_id, raw)
        .await
        .map_err(|_| internal_error())?
    {
        Ok(scope) => Ok(scope),
        Err(()) => Err(not_found()),
    }
}

/// GET /api/stats/me/accounts
pub async fn my_accounts(
    State(state): State<AppState>,
    member: OrgMember,
) -> Result<Json<OwAccountOwnerList>, (StatusCode, Json<ErrorResponse>)> {
    let accounts = state
        .db
        .owner_account_views(&member.member.id)
        .await
        .map_err(|_| internal_error())?;
    Ok(Json(OwAccountOwnerList { accounts }))
}

/// GET /api/stats/member/{id}/accounts
pub async fn member_accounts(
    State(state): State<AppState>,
    member: OrgMember,
    Path(member_id): Path<String>,
) -> Result<Json<OwAccountCrewList>, (StatusCode, Json<ErrorResponse>)> {
    ensure_member_stats_visible(&state, &member, &member_id).await?;
    let accounts = state
        .db
        .crew_account_views(&member_id)
        .await
        .map_err(|_| internal_error())?;
    Ok(Json(OwAccountCrewList { accounts }))
}

type PatchReject = (StatusCode, Json<ErrorResponse>);

fn parse_patch(body: serde_json::Value) -> Result<(Option<bool>, Option<bool>), PatchReject> {
    let Some(obj) = body.as_object() else {
        return Err(bad_request("invalid account update"));
    };
    if obj.is_empty() {
        return Err(bad_request("invalid account update"));
    }
    for key in obj.keys() {
        if key != "is_main" && key != "hidden" {
            return Err(bad_request("invalid account update"));
        }
    }
    let is_main = match obj.get("is_main") {
        None => None,
        Some(serde_json::Value::Bool(v)) => Some(*v),
        Some(_) => return Err(bad_request("invalid account update")),
    };
    let hidden = match obj.get("hidden") {
        None => None,
        Some(serde_json::Value::Bool(v)) => Some(*v),
        Some(_) => return Err(bad_request("invalid account update")),
    };
    if is_main == Some(false) {
        return Err(bad_request(
            "is_main can only be set to true; make another account main instead",
        ));
    }
    Ok((is_main, hidden))
}

/// PATCH /api/stats/me/accounts/{id}
pub async fn patch_my_account(
    State(state): State<AppState>,
    member: OrgMember,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<OwAccountOwner>, (StatusCode, Json<ErrorResponse>)> {
    let (is_main, hidden) = parse_patch(body)?;
    let Some(current) = state
        .db
        .get_ow_account(&member.member.id, &id)
        .await
        .map_err(|_| internal_error())?
    else {
        return Err(not_found());
    };
    if current.merged_into.is_some() {
        return Err(not_found());
    }
    if is_main == Some(true) {
        state
            .db
            .set_ow_account_main(&member.member.id, &id)
            .await
            .map_err(|_| internal_error())?
            .ok_or_else(not_found)?;
    }
    if let Some(hidden) = hidden {
        state
            .db
            .set_ow_account_hidden(&member.member.id, &id, hidden)
            .await
            .map_err(|_| internal_error())?
            .ok_or_else(not_found)?;
    }
    let updated = state
        .db
        .get_ow_account(&member.member.id, &id)
        .await
        .map_err(|_| internal_error())?
        .ok_or_else(not_found)?;
    state.leaderboard_cache.invalidate();
    let view = state
        .db
        .owner_account_view(&member.member.id, &updated)
        .await
        .map_err(|_| internal_error())?;
    Ok(Json(view))
}

/// POST /api/stats/me/accounts/{id}/merge
pub async fn merge_my_account(
    State(state): State<AppState>,
    member: OrgMember,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<OwAccountOwner>, (StatusCode, Json<ErrorResponse>)> {
    let Some(into) = body.get("into").and_then(|v| v.as_str()) else {
        return Err(bad_request("into is required"));
    };
    if into == id {
        return Err(bad_request("into is required"));
    }
    let merged = state
        .db
        .merge_ow_accounts(&member.member.id, &id, into)
        .await
        .map_err(|e| match e {
            scuffed_db::DbError::Invalid(_) => bad_request("into is required"),
            _ => internal_error(),
        })?;
    let Some(target) = merged else {
        return Err(not_found());
    };
    state.leaderboard_cache.invalidate();
    let view = state
        .db
        .owner_account_view(&member.member.id, &target)
        .await
        .map_err(|_| internal_error())?;
    Ok(Json(view))
}
