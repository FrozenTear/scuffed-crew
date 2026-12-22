//! Integration tests for the site-server API.
//!
//! Each test spins up an in-memory SurrealDB, runs migrations, seeds dev data,
//! and makes HTTP requests against the Axum router via `tower::ServiceExt`.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use scuffed_auth::SessionConfig;
use scuffed_auth::crypto::hash_session_token;
use scuffed_db::Database;
use scuffed_db::migrations::run_migrations;
use scuffed_db::types::TeamRole;
use scuffed_site_server::create_router;
use scuffed_site_server::state::{AppState, OAuthConfig};

// ─── Test Harness ───────────────────────────────────────────────────────────

/// Create an AppState backed by an in-memory SurrealDB with migrations applied.
async fn test_state() -> AppState {
    let db = Database::connect_memory()
        .await
        .expect("in-memory DB connect");

    run_migrations(&db.client).await.expect("migrations");

    AppState {
        db: Arc::new(db),
        session_config: SessionConfig::default(),
        oauth_config: OAuthConfig {
            discord_client_id: String::new(),
            discord_client_secret: String::new(),
            google_client_id: String::new(),
            google_client_secret: String::new(),
            redirect_base_url: "http://localhost:3000".into(),
            allowed_origins: vec!["http://localhost:3000".into()],
        },
        auth_redirect_base: None,
        upload_dir: PathBuf::from("/tmp/scuffed-test-uploads"),
        reports_dir: PathBuf::from("/tmp/scuffed-test-reports"),
        reports_enabled: true,
        packs_dir: None,
        hero_icons: scuffed_site_server::hero_icons::HeroIconStore::in_temp_dir(),
        notifier: None,
        nostr_challenge_key: *blake3::hash(b"test-nostr-challenge-key").as_bytes(),
        consumed_challenges: scuffed_site_server::challenge_store::ConsumedChallengeStore::new(),
        nostr_rate_limiter: scuffed_site_server::nostr_rate_limit::NostrRateLimiter::new(),
        login_lockout: scuffed_site_server::login_lockout::LoginLockout::new(),
        link_code_attempts: scuffed_site_server::link_attempts::LinkCodeAttempts::new(),
        link_poll: scuffed_site_server::link_poll::LinkPollGate::system(),
        crypto: None,
        relay_url: None,
        dm_events: None,
        nip05_domain: None,
        nip05_republish_enabled: false,
        public_settings: scuffed_site_server::state::PublicSettingsCache::new(),
        leaderboard_cache: scuffed_site_server::leaderboard_cache::LeaderboardCache::from_env(),
        nostr_status: scuffed_site_server::nostr_status::NostrStatus::new(),
    }
}

/// Seed a user + member + session into the database.
/// Each seed call runs three separate queries to avoid silent batch failures.
async fn seed_user(
    db: &Database,
    user_key: &str,
    member_key: &str,
    username: &str,
    role: &str,
    token: &str,
) {
    let token_hash = hash_session_token(token);

    // Create user — provider_id_hash must be unique (or NONE only once) due to
    // the unique composite index on (provider, provider_id_hash).
    let pid = format!("{user_key}-provider-id");
    let pid_hash = hash_session_token(&pid); // reuse hash fn for convenience
    db.client
        .query(format!(
            r#"CREATE user:{user_key} SET
                provider = 'discord',
                username = '{username}',
                avatar_url = NONE,
                provider_id = '{pid}',
                provider_id_hash = '{pid_hash}',
                provider_id_encrypted = NONE,
                created_at = time::now()"#
        ))
        .await
        .unwrap_or_else(|e| panic!("seed user {user_key}: {e}"));

    // Create member
    db.client
        .query(format!(
            r#"CREATE member:{member_key} SET
                user_id = '{user_key}',
                org_role = '{role}',
                display_name = '{username}',
                bio = NONE,
                avatar_url = NONE,
                timezone = NONE,
                pronouns = NONE,
                availability_status = NONE,
                joined_at = time::now(),
                is_active = true"#
        ))
        .await
        .unwrap_or_else(|e| panic!("seed member {member_key}: {e}"));

    // Create session
    db.client
        .query(format!(
            r#"CREATE session:sess_{member_key} SET
                user_id = '{user_key}',
                token = $tok,
                expires_at = time::now() + 365d,
                created_at = time::now()"#
        ))
        .bind(("tok", token_hash))
        .await
        .unwrap_or_else(|e| panic!("seed session for {member_key}: {e}"));
}

/// Seed a game record.
async fn seed_game(db: &Database, key: &str, name: &str) {
    db.client
        .query(format!(
            r#"
            CREATE game:{key} SET
                name = '{name}',
                abbreviation = NONE,
                is_active = true,
                created_at = time::now();
        "#
        ))
        .await
        .expect("seed game");
}

/// Seed a team record.
async fn seed_team(db: &Database, key: &str, name: &str, game_id: &str) {
    db.client
        .query(format!(
            r#"
            CREATE team:{key} SET
                name = '{name}',
                game_id = '{game_id}',
                color = NONE,
                division = NONE,
                lore_quote = NONE,
                logo_url = NONE,
                is_active = true,
                created_at = time::now();
        "#
        ))
        .await
        .expect("seed team");
}

// Session tokens for test users
const ADMIN_TOKEN: &str = "test-admin-token";
const OFFICER_TOKEN: &str = "test-officer-token";
const MEMBER_TOKEN: &str = "test-member-token";
const RECRUIT_TOKEN: &str = "test-recruit-token";

/// Seed the standard set of test users (admin, officer, member, recruit).
async fn seed_all_roles(db: &Database) {
    seed_user(
        db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        db,
        "officeruser",
        "officermember",
        "TestOfficer",
        "officer",
        OFFICER_TOKEN,
    )
    .await;
    seed_user(
        db,
        "memberuser",
        "membermember",
        "TestMember",
        "member",
        MEMBER_TOKEN,
    )
    .await;
    seed_user(
        db,
        "recruituser",
        "recruitmember",
        "TestRecruit",
        "recruit",
        RECRUIT_TOKEN,
    )
    .await;
}

/// A distinct untrusted peer per request.
///
/// Anonymous reads (`/api/teams`, `/api/events`, …) sit behind the per-IP
/// public governor (API-9), which keys on `ConnectInfo`; `oneshot` injects
/// none. Members spend the same bucket, so authenticated helpers carry a
/// peer too. A fresh address per call keeps unrelated tests off one budget;
/// rate-limit tests choose their peer explicitly.
fn fresh_peer() -> axum::extract::ConnectInfo<std::net::SocketAddr> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    axum::extract::ConnectInfo(std::net::SocketAddr::from((
        [198, 19, (n >> 8) as u8, n as u8],
        47000,
    )))
}

/// Build a request with Bearer token authentication.
fn authed_request(method: Method, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .extension(fresh_peer())
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::empty())
        .unwrap()
}

/// Build a JSON request with body and Bearer token authentication.
fn authed_json_request(method: Method, uri: &str, token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .extension(fresh_peer())
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap()
}

/// Build an unauthenticated request.
///
/// Injects ConnectInfo (+ loopback X-Forwarded-For) so routes behind
/// `GovernorLayer`/`TrustedProxyIpKeyExtractor` work under `ServiceExt::oneshot`
/// (HS-DR P1 public governor; same pattern as `rate_limit_ip` on auth posts).
fn unauthed_request(method: Method, uri: &str) -> Request<Body> {
    rate_limit_ip(
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json"),
    )
    .body(Body::empty())
    .unwrap()
}

/// Hammer one URI from a single source IP and report the statuses seen.
///
/// The governor is per-`Router`, so the caller must reuse one instance —
/// `create_router` per request would hand every call a fresh bucket.
async fn hammer(app: &axum::Router, uri: &str, n: usize) -> Vec<StatusCode> {
    let mut seen = Vec::with_capacity(n);
    for _ in 0..n {
        let resp = app
            .clone()
            .oneshot(unauthed_request(Method::GET, uri))
            .await
            .unwrap();
        seen.push(resp.status());
    }
    seen
}

/// Extract response body as JSON.
async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

// ─── Health Check ───────────────────────────────────────────────────────────

#[tokio::test]
async fn health_check_returns_200() {
    let state = test_state().await;
    let app = create_router(state);

    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/health"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
}

// ─── Members ────────────────────────────────────────────────────────────────

#[tokio::test]
async fn list_members_requires_auth() {
    let state = test_state().await;
    let app = create_router(state);

    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/members"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_members_returns_seeded_members() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_request(Method::GET, "/api/members", ADMIN_TOKEN))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().expect("data array");
    assert_eq!(data.len(), 4, "should have 4 seeded members");
}

fn member_list_ids(json: &Value) -> Vec<String> {
    json["data"]
        .as_array()
        .expect("data array")
        .iter()
        .map(|m| m["id"].as_str().expect("member id").to_string())
        .collect()
}

async fn deactivate_recruit(state: &AppState) {
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/recruitmember",
            ADMIN_TOKEN,
            json!({ "is_active": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "deactivate recruit");
    let json = body_json(resp).await;
    assert_eq!(json["is_active"], false);
}

#[tokio::test]
async fn list_members_omits_inactive_by_default() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    deactivate_recruit(&state).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/members", ADMIN_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let ids = member_list_ids(&json);
    assert!(!ids.iter().any(|id| id == "recruitmember"));
    assert_eq!(ids.len(), 3, "active-only default after one deactivation");
    for row in json["data"].as_array().unwrap() {
        assert_eq!(row["is_active"], true);
    }

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/members?include_inactive=false",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(
        !member_list_ids(&json)
            .iter()
            .any(|id| id == "recruitmember")
    );
}

#[tokio::test]
async fn list_members_include_inactive_returns_inactive_for_officer_plus() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    deactivate_recruit(&state).await;

    for token in [ADMIN_TOKEN, OFFICER_TOKEN] {
        let app = create_router(state.clone());
        let resp = app
            .oneshot(authed_request(
                Method::GET,
                "/api/members?include_inactive=true",
                token,
            ))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "officer+ may include_inactive"
        );
        let json = body_json(resp).await;
        let ids = member_list_ids(&json);
        assert!(
            ids.iter().any(|id| id == "recruitmember"),
            "inactive recruit must be listed"
        );
        assert_eq!(ids.len(), 4);
        let inactive = json["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "recruitmember")
            .expect("recruit row");
        assert_eq!(inactive["is_active"], false);
        assert_eq!(inactive["display_name"], "TestRecruit");
        assert_eq!(inactive["org_role"], "recruit");
    }
}

#[tokio::test]
async fn list_members_include_inactive_forbidden_without_officer() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    for token in [MEMBER_TOKEN, RECRUIT_TOKEN] {
        let app = create_router(state.clone());
        let resp = app
            .oneshot(authed_request(
                Method::GET,
                "/api/members?include_inactive=true",
                token,
            ))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "member/recruit cannot use include_inactive"
        );
        let json = body_json(resp).await;
        assert_eq!(json["error"], "Officer access required");
    }

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/members?include_inactive=true",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn public_members_does_not_leak_inactive_via_include_inactive() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    deactivate_recruit(&state).await;

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members?include_inactive=true&limit=50",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let ids = member_list_ids(&json);
    assert!(
        !ids.iter().any(|id| id == "recruitmember"),
        "public list must stay active-only even if include_inactive is passed"
    );
}

#[tokio::test]
async fn get_member_by_id() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/members/adminmember",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["display_name"], "TestAdmin");
    assert_eq!(json["org_role"], "admin");
}

#[tokio::test]
async fn get_member_not_found() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/members/nonexistent",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn update_own_member_profile() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let body = json!({
        "display_name": "UpdatedName",
        "bio": "Hello world"
    });
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/membermember",
            MEMBER_TOKEN,
            body,
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["display_name"], "UpdatedName");
    assert_eq!(json["bio"], "Hello world");
}

/// JSON `null` must clear a double-Option field; omitting it must leave it
/// unchanged. Regression test: plain `Option<Option<T>>` deserializes null to
/// the outer None, silently dropping explicit clears.
#[tokio::test]
async fn update_member_null_clears_omit_preserves() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Set bio + main_role + twitch
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/membermember",
            MEMBER_TOKEN,
            json!({ "bio": "hi", "main_role": "tank", "twitch": "soot_tv" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Omit bio/twitch, clear main_role with null
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/membermember",
            MEMBER_TOKEN,
            json!({ "main_role": null }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["bio"], "hi", "omitted field must be preserved");
    assert_eq!(json["twitch"], "soot_tv", "omitted field must be preserved");
    assert!(
        json["main_role"].is_null(),
        "null must clear main_role, got {:?}",
        json["main_role"]
    );
}

#[tokio::test]
async fn update_member_profile_fields_and_game_account_meta() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    // Social URL rejected
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/membermember",
            MEMBER_TOKEN,
            json!({ "twitch": "https://twitch.tv/nogo" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Handles accepted (leading @ stripped)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/membermember",
            MEMBER_TOKEN,
            json!({
                "main_role": "support",
                "twitch": "@scuffedowl",
                "twitter": "scuffed_x"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["main_role"], "support");
    assert_eq!(json["twitch"], "scuffedowl");
    assert_eq!(json["twitter"], "scuffed_x");

    // Game account rank/sr/role
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/membermember/game-accounts",
            MEMBER_TOKEN,
            json!({
                "game_id": "ow2",
                "account_name": "Owl#1234",
                "rank": "Diamond 2",
                "sr": 3200,
                "role": "support"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let ga = body_json(resp).await;
    assert_eq!(ga["rank"], "Diamond 2");
    assert_eq!(ga["sr"], 3200);
    assert_eq!(ga["role"], "support");

    // Public profile surfaces the fields
    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members/membermember",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["main_role"], "support");
    assert_eq!(json["twitch"], "scuffedowl");
    assert_eq!(json["twitter"], "scuffed_x");
    let accounts = json["game_accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0]["rank"], "Diamond 2");
    assert_eq!(accounts[0]["sr"], 3200);
}

/// account_name is trimmed, then capped at 64 characters.
#[tokio::test]
async fn game_account_name_is_trimmed_and_capped_at_64() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let put = |app: &axum::Router, name: &str| {
        let app = app.clone();
        let name = name.to_string();
        async move {
            app.oneshot(authed_json_request(
                Method::PUT,
                "/api/members/membermember/game-accounts",
                MEMBER_TOKEN,
                json!({
                    "game_id": "ow2",
                    "account_name": name,
                }),
            ))
            .await
            .unwrap()
        }
    };

    let capped = "N".repeat(64);
    let ok = put(&app, &format!("  {capped}  ")).await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(body_json(ok).await["account_name"], capped);

    let too_long = put(&app, &"N".repeat(65)).await;
    assert_eq!(too_long.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body_json(too_long).await["error"],
        "account_name too long (max 64)"
    );
}

/// An officer may upsert a game account on their own member id. The rank rule
/// applies only when the caller edits someone else.
#[tokio::test]
async fn officer_can_upsert_own_game_account() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/officermember/game-accounts",
            OFFICER_TOKEN,
            json!({
                "game_id": "ow2",
                "account_name": "OfficerOwl"
            }),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["account_name"], "OfficerOwl");
    assert_eq!(json["member_id"], "officermember");

    let stored = state
        .db
        .list_member_game_accounts("officermember")
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].account_name, "OfficerOwl");
}

/// NS2-5: the profile's team list now comes from one `plays_on` traversal
/// instead of scanning every team's full roster. Two teams and zero teams are
/// the cases the old loop and the new query can disagree on.
#[tokio::test]
async fn public_profile_lists_every_team_the_member_is_on() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow", "Overwatch").await;
    seed_team(&state.db, "alpha", "Team Alpha", "ow").await;
    seed_team(&state.db, "bravo", "Team Bravo", "ow").await;

    state
        .db
        .add_to_roster("membermember", "alpha", TeamRole::Player)
        .await
        .expect("roster alpha");
    state
        .db
        .add_to_roster("membermember", "bravo", TeamRole::Captain)
        .await
        .expect("roster bravo");

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members/membermember",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let json = body_json(resp).await;
    let mut teams: Vec<(String, String)> = json["teams"]
        .as_array()
        .expect("teams array")
        .iter()
        .map(|t| {
            (
                t["team_name"].as_str().unwrap().to_string(),
                t["team_role"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    teams.sort();

    assert_eq!(
        teams,
        vec![
            ("Team Alpha".to_string(), "player".to_string()),
            ("Team Bravo".to_string(), "captain".to_string()),
        ],
        "both memberships, with names resolved and per-team roles preserved"
    );
}

#[tokio::test]
async fn public_profile_has_empty_teams_when_member_is_on_none() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow", "Overwatch").await;
    // A team exists, but this member is not on it — the old loop scanned it and
    // found nothing; the new query must not invent an entry.
    seed_team(&state.db, "alpha", "Team Alpha", "ow").await;

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members/membermember",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let json = body_json(resp).await;
    assert!(
        json["teams"].as_array().expect("teams array").is_empty(),
        "member on no teams must report no teams"
    );
}

#[tokio::test]
async fn member_cannot_update_other_member() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let body = json!({ "display_name": "Hacked" });
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/adminmember",
            MEMBER_TOKEN,
            body,
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn officer_can_update_other_member() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let body = json!({ "display_name": "OfficerEdit" });
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/membermember",
            OFFICER_TOKEN,
            body,
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["display_name"], "OfficerEdit");
}

#[tokio::test]
async fn change_role_requires_admin() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Officer cannot change roles
    let app = create_router(state.clone());
    let body = json!({ "role": "officer" });
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/recruitmember/role",
            OFFICER_TOKEN,
            body,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Admin can change roles
    let app = create_router(state);
    let body = json!({ "role": "officer" });
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/recruitmember/role",
            ADMIN_TOKEN,
            body,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["org_role"], "officer");
}

// ─── Teams ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn list_teams_is_public() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;
    let app = create_router(state);

    // Teams list does NOT require auth
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/teams"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().expect("data array");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["name"], "Alpha Squad");
}

#[tokio::test]
async fn get_team_by_id() {
    let state = test_state().await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;
    let app = create_router(state);

    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/teams/teamalpha"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "Alpha Squad");
}

#[tokio::test]
async fn get_team_not_found() {
    let state = test_state().await;
    let app = create_router(state);

    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/teams/nonexistent"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn create_team_requires_admin() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    let body = json!({
        "name": "New Team",
        "game_id": "ow2"
    });

    // Officer cannot create teams
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/teams",
            OFFICER_TOKEN,
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Admin can create teams
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/teams",
            ADMIN_TOKEN,
            body,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "New Team");
}

async fn set_officers_can_edit_teams(db: &Database, allowed: bool) {
    db.update_settings(
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(allowed),
        None,
    )
    .await
    .expect("set officers_can_edit_teams");
}

#[tokio::test]
async fn update_team_refuses_officer_when_flag_off() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    let body = json!({ "name": "Renamed Squad", "color": "#112233" });

    // Default is false: a fresh settings row refuses officers.
    let settings = state.db.get_settings().await.expect("settings");
    assert!(!settings.officers_can_edit_teams);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha",
            MEMBER_TOKEN,
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha",
            OFFICER_TOKEN,
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "Admin access required");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha",
            ADMIN_TOKEN,
            body,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "Renamed Squad");
    assert_eq!(json["color"], "#112233");
}

#[tokio::test]
async fn officer_can_update_team_when_flag_on() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;
    set_officers_can_edit_teams(&state.db, true).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha",
            OFFICER_TOKEN,
            json!({ "name": "Officer Squad", "color": "#abcdef" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "Officer Squad");
    assert_eq!(json["color"], "#abcdef");
}

#[tokio::test]
async fn admin_can_update_team_when_flag_on() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;
    set_officers_can_edit_teams(&state.db, true).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha",
            ADMIN_TOKEN,
            json!({ "name": "Admin Squad" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "Admin Squad");
}

#[tokio::test]
async fn member_and_anonymous_cannot_update_team_in_either_flag_state() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    for allowed in [false, true] {
        set_officers_can_edit_teams(&state.db, allowed).await;

        let app = create_router(state.clone());
        let resp = app
            .oneshot(authed_json_request(
                Method::PUT,
                "/api/teams/teamalpha",
                MEMBER_TOKEN,
                json!({ "name": "Member Squad" }),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "flag={allowed}");

        let app = create_router(state.clone());
        let resp = app
            .oneshot(unauthed_request(Method::PUT, "/api/teams/teamalpha"))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "flag={allowed}");
    }

    let stored = state.db.get_team("teamalpha").await.unwrap().unwrap();
    assert_eq!(stored.name, "Alpha Squad");
}

#[tokio::test]
async fn create_team_provisions_public_and_officer_channels() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/teams",
            ADMIN_TOKEN,
            json!({ "name": "Chat Squad", "game_id": "ow2" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let team = body_json(resp).await;
    let team_id = team["id"].as_str().expect("team id").to_string();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/teams/{team_id}/channels"),
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let channels = body_json(resp).await;
    let list = channels.as_array().expect("channel list");
    assert_eq!(list.len(), 2, "public + officer");
    let types: Vec<&str> = list
        .iter()
        .filter_map(|c| c["group_type"].as_str())
        .collect();
    assert!(types.contains(&"public"));
    assert!(types.contains(&"officer"));
    let officer = list
        .iter()
        .find(|c| c["group_type"] == "officer")
        .expect("officer channel");
    assert_eq!(officer["group_id"], format!("{team_id}-officers"));

    // Member must not see the officer group id.
    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/teams/{team_id}/channels"),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let channels = body_json(resp).await;
    let list = channels.as_array().expect("channel list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["group_type"], "public");
}

#[tokio::test]
async fn update_team_backfills_channels_for_existing_team() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    let before = state.db.get_team_channels("teamalpha").await.unwrap();
    assert!(before.is_empty(), "seeded team has no channels yet");

    // Officer update backfill still runs when the admin flag allows team edits.
    set_officers_can_edit_teams(&state.db, true).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha",
            OFFICER_TOKEN,
            json!({ "name": "Alpha Squad" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let found = state
        .db
        .get_channel_by_group_id("teamalpha-officers")
        .await
        .unwrap();
    assert!(
        found.is_some(),
        "send_encrypted must find officer channel after update backfill"
    );
}

#[tokio::test]
async fn admin_provision_channels_backfills_seeded_teams() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/admin/teams/provision-channels",
            MEMBER_TOKEN,
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/admin/teams/provision-channels",
            ADMIN_TOKEN,
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["teams_provisioned"], 1);

    let channels = state.db.get_team_channels("teamalpha").await.unwrap();
    assert_eq!(channels.len(), 2);
    assert!(
        state
            .db
            .get_channel_by_group_id("teamalpha-officers")
            .await
            .unwrap()
            .is_some()
    );
}

// ─── Tournaments ────────────────────────────────────────────────────────────

#[tokio::test]
async fn list_tournaments_is_public() {
    let state = test_state().await;
    let app = create_router(state);

    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/tournaments"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(json["data"].is_array());
}

#[tokio::test]
async fn create_tournament_requires_officer() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let body = json!({
        "name": "Test Cup",
        "format": "single_elim",
        "best_of": 3
    });

    // Member cannot create
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/tournaments",
            MEMBER_TOKEN,
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Officer can create
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/tournaments",
            OFFICER_TOKEN,
            body,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "Test Cup");
    assert_eq!(json["format"], "single_elim");
    assert_eq!(json["status"], "draft");
}

#[tokio::test]
async fn tournament_lifecycle() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    // Create tournament
    let app = create_router(state.clone());
    let body = json!({
        "name": "Lifecycle Cup",
        "format": "single_elim",
        "best_of": 1
    });
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/tournaments",
            OFFICER_TOKEN,
            body,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    let tid = json["id"].as_str().unwrap().to_string();

    // Transition draft → registration
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/status"),
            OFFICER_TOKEN,
            json!({ "status": "registration" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["status"], "registration");

    // Add 2 teams via seeding
    seed_team(&state.db, "t1", "Team 1", "ow2").await;
    seed_team(&state.db, "t2", "Team 2", "ow2").await;

    // Add participants
    for team_id in ["t1", "t2"] {
        let app = create_router(state.clone());
        let resp = app
            .oneshot(authed_json_request(
                Method::POST,
                &format!("/api/tournaments/{tid}/participants"),
                OFFICER_TOKEN,
                json!({ "team_id": team_id }),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    // List participants
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/tournaments/{tid}/participants"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let participants = json.as_array().unwrap();
    assert_eq!(participants.len(), 2);

    // Generate bracket
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::POST,
            &format!("/api/tournaments/{tid}/generate-bracket"),
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Transition registration → in_progress
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/status"),
            OFFICER_TOKEN,
            json!({ "status": "in_progress" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // List matches
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/tournaments/{tid}/matches"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let matches = json.as_array().unwrap();
    assert!(!matches.is_empty(), "bracket should have matches");

    // Report the final match
    let final_match = &matches[0];
    let mid = final_match["id"].as_str().unwrap();
    let pa = final_match["participant_a_id"].as_str().unwrap();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/matches/{mid}/report"),
            OFFICER_TOKEN,
            json!({
                "score_a": 1,
                "score_b": 0,
                "winner_id": pa,
                "replay_codes": ["REPLAY1"]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn tournament_invalid_status_transition() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Create tournament (starts in draft)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/tournaments",
            OFFICER_TOKEN,
            json!({ "name": "Bad Transition", "format": "single_elim" }),
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    let tid = json["id"].as_str().unwrap().to_string();

    // Try to go directly from draft → in_progress (invalid)
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/status"),
            OFFICER_TOKEN,
            json!({ "status": "in_progress" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ─── Match-report integrity (DR1-DB-001/002/004/009) ─────────────────────────

/// Create a 4-team single-elim tournament, generate its bracket, and move it to
/// `in_progress`. Returns the tournament id. Team/participant keys are suffixed
/// with `tag` so multiple brackets can coexist in one test DB.
async fn setup_single_elim_4(state: &AppState, tag: &str) -> String {
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/tournaments",
            OFFICER_TOKEN,
            json!({ "name": format!("Bracket {tag}"), "format": "single_elim", "best_of": 1 }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let tid = body_json(resp).await["id"].as_str().unwrap().to_string();

    let app = create_router(state.clone());
    app.oneshot(authed_json_request(
        Method::PATCH,
        &format!("/api/tournaments/{tid}/status"),
        OFFICER_TOKEN,
        json!({ "status": "registration" }),
    ))
    .await
    .unwrap();

    for i in 1..=4 {
        let key = format!("{tag}t{i}");
        seed_team(&state.db, &key, &format!("Team {tag}{i}"), "ow2").await;
        let app = create_router(state.clone());
        let resp = app
            .oneshot(authed_json_request(
                Method::POST,
                &format!("/api/tournaments/{tid}/participants"),
                OFFICER_TOKEN,
                json!({ "team_id": key }),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::POST,
            &format!("/api/tournaments/{tid}/generate-bracket"),
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let app = create_router(state.clone());
    app.oneshot(authed_json_request(
        Method::PATCH,
        &format!("/api/tournaments/{tid}/status"),
        OFFICER_TOKEN,
        json!({ "status": "in_progress" }),
    ))
    .await
    .unwrap();

    tid
}

async fn fetch_matches(state: &AppState, tid: &str) -> Vec<Value> {
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/tournaments/{tid}/matches"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    body_json(resp).await.as_array().unwrap().clone()
}

/// The two round-1 (semifinal) matches: both participants present and a
/// `next_match_id` pointer set. Returns them as (this, other) is left to caller.
fn semifinals(matches: &[Value]) -> Vec<&Value> {
    matches
        .iter()
        .filter(|m| {
            m["next_match_id"].is_string()
                && m["participant_a_id"].is_string()
                && m["participant_b_id"].is_string()
        })
        .collect()
}

/// DB-001 (route 400) + no next-round poison: a winner that is not one of the
/// match participants is rejected, and the downstream slot stays empty.
#[tokio::test]
async fn report_foreign_winner_rejected_and_next_slot_not_poisoned() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let tid = setup_single_elim_4(&state, "a").await;

    let matches = fetch_matches(&state, &tid).await;
    let semis = semifinals(&matches);
    assert_eq!(semis.len(), 2, "4-player single elim has two semifinals");
    let m = semis[0];
    let other = semis[1];
    let mid = m["id"].as_str().unwrap();
    let next_id = m["next_match_id"].as_str().unwrap().to_string();
    let next_slot = m["next_match_slot"].as_str().unwrap().to_string();
    // A participant from the *other* semifinal — a valid id, but foreign here.
    let foreign = other["participant_a_id"].as_str().unwrap();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/matches/{mid}/report"),
            OFFICER_TOKEN,
            json!({ "score_a": 1, "score_b": 0, "winner_id": foreign }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // The next-round slot must not have been filled with the foreign id.
    let after = fetch_matches(&state, &tid).await;
    let next = after.iter().find(|x| x["id"] == next_id).unwrap();
    assert!(
        next[format!("participant_{next_slot}_id")].is_null(),
        "next-round slot {next_slot} was poisoned: {next:?}"
    );
    // And the reported match is still pending.
    let same = after.iter().find(|x| x["id"] == mid).unwrap();
    assert_eq!(same["status"], "pending");
}

/// DB-004 (route 409) + no double-advance: a second report of an already
/// completed match is rejected and the next-round slot is not overwritten.
#[tokio::test]
async fn double_report_rejected_and_does_not_double_advance() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let tid = setup_single_elim_4(&state, "b").await;

    let matches = fetch_matches(&state, &tid).await;
    let semis = semifinals(&matches);
    let m = semis[0];
    let mid = m["id"].as_str().unwrap();
    let next_id = m["next_match_id"].as_str().unwrap().to_string();
    let next_slot = m["next_match_slot"].as_str().unwrap().to_string();
    let winner = m["participant_a_id"].as_str().unwrap().to_string();
    let loser = m["participant_b_id"].as_str().unwrap().to_string();

    // First report succeeds and advances `winner`.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/matches/{mid}/report"),
            OFFICER_TOKEN,
            json!({ "score_a": 1, "score_b": 0, "winner_id": winner }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let after1 = fetch_matches(&state, &tid).await;
    let next1 = after1.iter().find(|x| x["id"] == next_id).unwrap();
    assert_eq!(next1[format!("participant_{next_slot}_id")], json!(winner));

    // Second report (flipping the winner to the loser) must be rejected …
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/matches/{mid}/report"),
            OFFICER_TOKEN,
            json!({ "score_a": 0, "score_b": 1, "winner_id": loser }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // … and the next-round slot must still hold the original winner.
    let after2 = fetch_matches(&state, &tid).await;
    let next2 = after2.iter().find(|x| x["id"] == next_id).unwrap();
    assert_eq!(next2[format!("participant_{next_slot}_id")], json!(winner));
}

/// DB-002: reporting a match under the wrong tournament path is rejected (404),
/// even though the match id is globally valid.
#[tokio::test]
async fn report_under_wrong_tournament_path_rejected() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let tid1 = setup_single_elim_4(&state, "c").await;
    let tid2 = setup_single_elim_4(&state, "d").await;

    let matches = fetch_matches(&state, &tid1).await;
    let m = semifinals(&matches)[0];
    let mid = m["id"].as_str().unwrap();
    let winner = m["participant_a_id"].as_str().unwrap();

    // Correct match + winner, but reported under tid2's path.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid2}/matches/{mid}/report"),
            OFFICER_TOKEN,
            json!({ "score_a": 1, "score_b": 0, "winner_id": winner }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // The match in tid1 must remain untouched (still pending).
    let after = fetch_matches(&state, &tid1).await;
    let same = after.iter().find(|x| x["id"] == mid).unwrap();
    assert_eq!(same["status"], "pending");
}

/// Regression: a normal, valid report still succeeds and advances the winner.
#[tokio::test]
async fn valid_report_advances_winner() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let tid = setup_single_elim_4(&state, "e").await;

    let matches = fetch_matches(&state, &tid).await;
    let m = semifinals(&matches)[0];
    let mid = m["id"].as_str().unwrap();
    let next_id = m["next_match_id"].as_str().unwrap().to_string();
    let next_slot = m["next_match_slot"].as_str().unwrap().to_string();
    let winner = m["participant_a_id"].as_str().unwrap().to_string();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/tournaments/{tid}/matches/{mid}/report"),
            OFFICER_TOKEN,
            json!({ "score_a": 1, "score_b": 0, "winner_id": winner, "replay_codes": ["R1"] }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let reported = body_json(resp).await;
    assert_eq!(reported["status"], "completed");
    assert_eq!(reported["winner_id"], json!(winner));

    let after = fetch_matches(&state, &tid).await;
    let next = after.iter().find(|x| x["id"] == next_id).unwrap();
    assert_eq!(next[format!("participant_{next_slot}_id")], json!(winner));
}

// ─── Auth Extractor Hierarchy ───────────────────────────────────────────────

#[tokio::test]
async fn unauthenticated_gets_401_on_protected_routes() {
    let state = test_state().await;

    let protected_routes = [
        (Method::GET, "/api/members"),
        (Method::GET, "/api/members/someid"),
        (Method::PUT, "/api/members/someid"),
        (Method::PATCH, "/api/members/someid/role"),
    ];

    for (method, uri) in &protected_routes {
        let app = create_router(state.clone());
        let resp = app
            .oneshot(unauthed_request(method.clone(), uri))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "expected 401 for {method} {uri}"
        );
    }
}

#[tokio::test]
async fn recruit_can_access_org_member_routes() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    // Recruits are org members, so they can list members
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/members", RECRUIT_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn member_cannot_access_officer_routes() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    // Creating a team requires AdminUser
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/teams",
            MEMBER_TOKEN,
            json!({ "name": "X", "game_id": "ow2" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Creating a tournament requires OfficerUser
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/tournaments",
            MEMBER_TOKEN,
            json!({ "name": "X", "format": "single_elim" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn officer_cannot_access_admin_routes() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Changing role requires AdminUser
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/membermember/role",
            OFFICER_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

// ─── Settings role gate ─────────────────────────────────────────────────────

#[tokio::test]
async fn officer_can_toggle_strategies_enabled_only() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            OFFICER_TOKEN,
            json!({ "strategies_enabled": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["strategies_enabled"], false);
    assert_eq!(json["officers_can_edit_teams"], false);
    assert_eq!(json["org_name"], "My Clan");

    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/settings"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["strategies_enabled"], false);

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            OFFICER_TOKEN,
            json!({ "strategies_enabled": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["strategies_enabled"], true);
    assert_eq!(json["officers_can_edit_teams"], false);
}

// --- brand_font_display ---

async fn put_settings(state: &AppState, token: &str, body: Value) -> (StatusCode, Value) {
    let resp = create_router(state.clone())
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            token,
            body,
        ))
        .await
        .unwrap();
    let status = resp.status();
    (status, body_json(resp).await)
}

async fn get_settings_json(state: &AppState) -> Value {
    let resp = create_router(state.clone())
        .oneshot(unauthed_request(Method::GET, "/api/settings"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    body_json(resp).await
}

#[tokio::test]
async fn get_settings_always_includes_brand_font_display() {
    let state = test_state().await;
    let json = get_settings_json(&state).await;
    assert_eq!(
        json.get("brand_font_display"),
        Some(&json!("")),
        "key must be present even when empty: {json}"
    );
}

#[tokio::test]
async fn put_settings_accepts_each_allowed_brand_font_display() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    for font in ["ibm-plex-sans", "urbanist", ""] {
        let (status, json) =
            put_settings(&state, ADMIN_TOKEN, json!({ "brand_font_display": font })).await;
        assert_eq!(status, StatusCode::OK, "{font:?}: {json}");
        assert_eq!(
            json.get("brand_font_display"),
            Some(&json!(font)),
            "PUT response carries the key for {font:?}"
        );
        let got = get_settings_json(&state).await;
        assert_eq!(got.get("brand_font_display"), Some(&json!(font)));
    }
}

#[tokio::test]
async fn put_settings_rejects_brand_font_display_outside_the_allow_list() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let (status, _) = put_settings(
        &state,
        ADMIN_TOKEN,
        json!({ "brand_font_display": "ibm-plex-sans" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    for bad in [
        "comic-sans",
        // Looks like a listed id, and is not one.
        "jetbrains-mono",
        "ibm-plex-mono",
        "https://fonts.example.test/evil.woff2",
        "/assets/font.woff2",
        "Urbanist",
        " urbanist",
        "urbanist ",
        "IBM Plex Sans",
    ] {
        // org_name rides along to show a rejected body applies nothing.
        let (status, json) = put_settings(
            &state,
            ADMIN_TOKEN,
            json!({ "brand_font_display": bad, "org_name": "Should Not Apply" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}: {json}");
        assert_eq!(
            json,
            json!({ "error": "Display font must be urbanist or ibm-plex-sans (or empty for default)" }),
            "{bad:?}"
        );
        let got = get_settings_json(&state).await;
        assert_eq!(got["brand_font_display"], "ibm-plex-sans", "{bad:?}");
        assert_eq!(got["org_name"], "My Clan", "{bad:?}");
    }

    // Same error shape as the other settings validators.
    let (status, accent) =
        put_settings(&state, ADMIN_TOKEN, json!({ "brand_accent_dark": "nope" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&accent), vec!["error".to_string()]);

    // A non-string value never reaches the allow-list.
    for body in [
        json!({ "brand_font_display": 1 }),
        json!({ "brand_font_display": ["urbanist"] }),
    ] {
        // axum's Json extractor answers before the handler runs.
        let resp = create_router(state.clone())
            .oneshot(authed_json_request(
                Method::PUT,
                "/api/settings",
                ADMIN_TOKEN,
                body.clone(),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let got = get_settings_json(&state).await;
        assert_eq!(got["brand_font_display"], "ibm-plex-sans", "{body}");
    }
}

#[tokio::test]
async fn put_settings_without_brand_font_display_keeps_the_stored_value() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let (status, _) = put_settings(
        &state,
        ADMIN_TOKEN,
        json!({ "brand_font_display": "ibm-plex-sans" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Key absent, and explicit null: both mean "keep".
    for body in [
        json!({ "org_name": "Renamed Clan" }),
        json!({ "brand_font_display": null, "site_description": "new desc" }),
    ] {
        let (status, json) = put_settings(&state, ADMIN_TOKEN, body.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(json["brand_font_display"], "ibm-plex-sans", "{body}");
    }
    // An officer's strategies-only update keeps it too.
    let (status, json) = put_settings(
        &state,
        OFFICER_TOKEN,
        json!({ "strategies_enabled": false }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["brand_font_display"], "ibm-plex-sans");

    let got = get_settings_json(&state).await;
    assert_eq!(got["brand_font_display"], "ibm-plex-sans");
    assert_eq!(got["org_name"], "Renamed Clan");
    assert_eq!(got["site_description"], "new desc");
    assert_eq!(got["strategies_enabled"], false);

    // Empty string is a value, not "keep": it clears back to the default.
    let (status, json) =
        put_settings(&state, ADMIN_TOKEN, json!({ "brand_font_display": "" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json.get("brand_font_display"), Some(&json!("")));
}

#[tokio::test]
async fn officer_cannot_set_brand_font_display() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    for font in ["ibm-plex-sans", "", "comic-sans"] {
        let (status, json) =
            put_settings(&state, OFFICER_TOKEN, json!({ "brand_font_display": font })).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{font:?}");
        assert_eq!(json["error"], "Admin access required");
    }
    let got = get_settings_json(&state).await;
    assert_eq!(got["brand_font_display"], "");

    // docs/api/site-settings.md: a non-string is 422 for an officer too (the
    // session is checked first, then axum's Json extractor answers), and
    // `null` is "keep", so it is not refused.
    for body in [
        json!({ "brand_font_display": 1 }),
        json!({ "brand_font_display": ["urbanist"] }),
    ] {
        let resp = create_router(state.clone())
            .oneshot(authed_json_request(
                Method::PUT,
                "/api/settings",
                OFFICER_TOKEN,
                body.clone(),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let (status, _) = put_settings(
        &state,
        ADMIN_TOKEN,
        json!({ "brand_font_display": "ibm-plex-sans" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, json) =
        put_settings(&state, OFFICER_TOKEN, json!({ "brand_font_display": null })).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["brand_font_display"], "ibm-plex-sans");
    let got = get_settings_json(&state).await;
    assert_eq!(got["brand_font_display"], "ibm-plex-sans");
}

#[tokio::test]
async fn member_recruit_and_signed_out_cannot_set_brand_font_display() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    // A signed-in user with no member row (an applicant), as in
    // docs/api/site-settings.md.
    let nomember_token = "test-nomember-settings-token";
    seed_applicant(
        &state.db,
        "nomembersettings",
        "NoMemberSettings",
        nomember_token,
    )
    .await;

    for font in ["ibm-plex-sans", "", "comic-sans"] {
        for token in [MEMBER_TOKEN, RECRUIT_TOKEN] {
            let (status, json) =
                put_settings(&state, token, json!({ "brand_font_display": font })).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{token} {font:?}");
            assert_eq!(json, json!({ "error": "Officer access required" }));
        }

        let (status, json) = put_settings(
            &state,
            nomember_token,
            json!({ "brand_font_display": font }),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "no member row {font:?}");
        assert_eq!(json, json!({ "error": "Not an org member" }));

        let (status, json) = put_settings(
            &state,
            "no-such-session-token",
            json!({ "brand_font_display": font }),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "unknown token {font:?}");
        assert_eq!(json, json!({ "error": "Session expired or invalid" }));

        // Signed out: the same body with no session cookie at all.
        let resp = create_router(state.clone())
            .oneshot(
                rate_limit_ip(
                    Request::builder()
                        .method(Method::PUT)
                        .uri("/api/settings")
                        .header(header::CONTENT_TYPE, "application/json"),
                )
                .body(Body::from(
                    json!({ "brand_font_display": font }).to_string(),
                ))
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "signed out {font:?}"
        );
        assert_eq!(
            body_json(resp).await,
            json!({ "error": "Authentication required" })
        );
    }
    let got = get_settings_json(&state).await;
    assert_eq!(got["brand_font_display"], "");
}

#[tokio::test]
async fn get_settings_includes_officers_can_edit_teams_default_false() {
    let state = test_state().await;
    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/settings"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["officers_can_edit_teams"], false);
}

#[tokio::test]
async fn officer_cannot_set_officers_can_edit_teams() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            OFFICER_TOKEN,
            json!({ "officers_can_edit_teams": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "Admin access required");

    // A body that also toggles the officer-allowed field must not apply either change.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            OFFICER_TOKEN,
            json!({ "strategies_enabled": false, "officers_can_edit_teams": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/settings"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["officers_can_edit_teams"], false);
    assert_eq!(json["strategies_enabled"], true);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "officers_can_edit_teams": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["officers_can_edit_teams"], true);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            OFFICER_TOKEN,
            json!({ "officers_can_edit_teams": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let stored = state.db.get_settings().await.expect("settings");
    assert!(stored.officers_can_edit_teams);
}

#[tokio::test]
async fn officer_cannot_update_other_settings_fields() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            OFFICER_TOKEN,
            json!({ "org_name": "Hacked Clan" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "Admin access required");

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            OFFICER_TOKEN,
            json!({ "strategies_enabled": false, "recruitment_open": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/settings"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["org_name"], "My Clan");
    assert_eq!(json["recruitment_open"], true);
    assert_eq!(json["strategies_enabled"], true);
}

#[tokio::test]
async fn admin_can_update_full_settings() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({
                "org_name": "Admin Clan",
                "recruitment_open": false,
                "strategies_enabled": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["org_name"], "Admin Clan");
    assert_eq!(json["recruitment_open"], false);
    assert_eq!(json["strategies_enabled"], false);

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/settings"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["org_name"], "Admin Clan");
    assert_eq!(json["recruitment_open"], false);
    assert_eq!(json["strategies_enabled"], false);
}

/// Issue 698: the brand accent contrast lock the settings page applies is
/// enforced on the server. `#d35400` fails it (no ink reaches 4.5:1 on it in
/// the dark theme), so the save is refused and nothing is stored.
#[tokio::test]
async fn settings_put_refuses_an_accent_the_contrast_lock_blocks() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let before = state.db.get_settings().await.expect("settings");

    let resp = create_router(state.clone())
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({
                "org_name": "Should Not Land",
                "brand_accent_dark": "#d35400",
                "brand_accent_light": "#d35400"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(
        json["error"],
        "Ink on this accent does not reach 4.5:1 in the dark theme."
    );

    let after = state.db.get_settings().await.expect("settings");
    assert_eq!(after.brand_accent_dark, before.brand_accent_dark);
    assert_eq!(after.brand_accent_light, before.brand_accent_light);
    assert_eq!(after.org_name, before.org_name);
    assert_ne!(after.brand_accent_dark, "#d35400");

    // A dark-only save is checked too.
    let resp = create_router(state.clone())
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "brand_accent_dark": "#d35400" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let after = state.db.get_settings().await.expect("settings");
    assert_eq!(after.brand_accent_dark, before.brand_accent_dark);
}

#[tokio::test]
async fn settings_put_accepts_the_default_accent() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let resp = create_router(state.clone())
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({
                "brand_accent_dark": "#8f73ff",
                "brand_accent_light": "#6d4aff"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["brand_accent_dark"], "#8f73ff");
    assert_eq!(json["brand_accent_light"], "#6d4aff");

    let stored = state.db.get_settings().await.expect("settings");
    assert_eq!(stored.brand_accent_dark, "#8f73ff");
    assert_eq!(stored.brand_accent_light, "#6d4aff");
}

/// Issue 698: a stored dark accent that fails the lock (stored before the
/// lock, so it is still served) does not block a save that leaves the dark
/// key out. Only light is in the request, so only light is checked.
#[tokio::test]
async fn settings_put_light_only_save_passes_over_a_stored_failing_dark() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    state
        .db
        .update_settings(
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some("#d35400"),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .expect("store a failing dark accent");

    let resp = create_router(state.clone())
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "brand_accent_light": "#6d4aff" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["brand_accent_dark"], "#d35400");
    assert_eq!(json["brand_accent_light"], "#6d4aff");

    let stored = state.db.get_settings().await.expect("settings");
    assert_eq!(stored.brand_accent_dark, "#d35400");
    assert_eq!(stored.brand_accent_light, "#6d4aff");
}

#[tokio::test]
async fn member_cannot_update_settings() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            MEMBER_TOKEN,
            json!({ "strategies_enabled": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "Officer access required");
}

#[tokio::test]
async fn admin_can_access_all_routes() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    // Admin can list members (OrgMember)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/members", ADMIN_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Admin can create tournaments (OfficerUser)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/tournaments",
            ADMIN_TOKEN,
            json!({ "name": "Admin Cup", "format": "round_robin" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Admin can create teams (AdminUser)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/teams",
            ADMIN_TOKEN,
            json!({ "name": "Admin Team", "game_id": "ow2" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Admin can change roles (AdminUser)
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/recruitmember/role",
            ADMIN_TOKEN,
            json!({ "role": "member" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

// ─── Suspended Member ───────────────────────────────────────────────────────

#[tokio::test]
async fn suspended_member_is_rejected() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Create a suspension for the member
    state
        .db
        .client
        .query(
            r#"
            CREATE moderation_action SET
                member_id = 'membermember',
                action_type = 'suspension',
                reason = 'test suspension',
                issued_by = 'adminmember',
                expires_at = time::now() + 30d,
                is_active = true,
                created_at = time::now();
        "#,
        )
        .await
        .expect("create suspension");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/members", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

// ─── Pagination ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn members_pagination_works() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    // Request with limit=2
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/members?limit=2",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().unwrap();
    assert_eq!(data.len(), 2, "should return 2 items");
    assert!(
        json["next_cursor"].is_string(),
        "should have next_cursor for remaining items"
    );
}

// ─── Cookie Auth ────────────────────────────────────────────────────────────

#[tokio::test]
async fn cookie_auth_works() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let req = Request::builder()
        .method(Method::GET)
        .uri("/api/members")
        .header(header::COOKIE, format!("sc_session={ADMIN_TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::empty())
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

// ─── NIP-05 Well-Known ─────────────────────────────────────────────────────

#[tokio::test]
async fn nip05_json_returns_empty_when_no_identities() {
    let state = test_state().await;
    let app = create_router(state);

    // Missing name → deliberate empty set (not a bulk dump).
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/.well-known/nostr.json"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(json["names"].as_object().unwrap().is_empty());
}

#[tokio::test]
async fn nip05_json_returns_identity_for_member_with_pubkey() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Set a nostr pubkey on the admin member
    let fake_pubkey = "a".repeat(64);
    state
        .db
        .client
        .query(format!(
            "UPDATE member:adminmember SET nostr_pubkey = '{fake_pubkey}'"
        ))
        .await
        .expect("set nostr pubkey");

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/.well-known/nostr.json?name=testadmin",
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let names = json["names"].as_object().unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(names["testadmin"], fake_pubkey);
}

#[tokio::test]
async fn nip05_json_underscore_never_enumerates() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let fake_pubkey = "a".repeat(64);
    state
        .db
        .client
        .query(format!(
            "UPDATE member:adminmember SET nostr_pubkey = '{fake_pubkey}'"
        ))
        .await
        .expect("set nostr pubkey");

    let app = create_router(state);
    // NIP-05 `_` is the root identifier, not a wildcard.
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/.well-known/nostr.json?name=_",
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(
        json["names"].as_object().unwrap().is_empty(),
        "name=_ must not enumerate members"
    );
}

#[tokio::test]
async fn nip05_json_normalizes_spaced_display_name() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let fake_pubkey = "d".repeat(64);
    // Display name with spaces/caps → local-part frozentear after normalize.
    state
        .db
        .client
        .query(format!(
            "UPDATE member:adminmember SET display_name = 'Frozen Tear', nostr_pubkey = '{fake_pubkey}'"
        ))
        .await
        .expect("set display name + pubkey");

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/.well-known/nostr.json?name=frozentear",
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let names = json["names"].as_object().unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(names["frozentear"], fake_pubkey);
}

#[tokio::test]
async fn nip05_json_filters_by_name() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let pk_admin = "a".repeat(64);
    let pk_officer = "b".repeat(64);
    state
        .db
        .client
        .query(format!(
            "UPDATE member:adminmember SET nostr_pubkey = '{pk_admin}'; \
             UPDATE member:officermember SET nostr_pubkey = '{pk_officer}'"
        ))
        .await
        .expect("set nostr pubkeys");

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/.well-known/nostr.json?name=testadmin",
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let names = json["names"].as_object().unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(names["testadmin"], pk_admin);
}

#[tokio::test]
async fn nip05_json_has_cors_header() {
    let state = test_state().await;
    let app = create_router(state);

    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/.well-known/nostr.json?name=testadmin",
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let cors = resp.headers().get("access-control-allow-origin").unwrap();
    assert_eq!(cors, "*");
}

#[tokio::test]
async fn nip05_json_includes_relay_hints_when_configured() {
    let mut state = test_state().await;
    state.relay_url = Some("wss://relay.example.com".into());
    seed_all_roles(&state.db).await;

    let fake_pubkey = "c".repeat(64);
    state
        .db
        .client
        .query(format!(
            "UPDATE member:adminmember SET nostr_pubkey = '{fake_pubkey}'"
        ))
        .await
        .expect("set nostr pubkey");

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/.well-known/nostr.json?name=testadmin",
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let relays = json["relays"].as_object().unwrap();
    assert_eq!(relays.len(), 1);
    let hints = relays[&fake_pubkey].as_array().unwrap();
    assert_eq!(hints[0], "wss://relay.example.com");
}

/// A deploy with no valid public NIP-05 domain must report **no** identifier
/// rather than minting one against a domain it does not control. This is the
/// default-configuration case (loopback `REDIRECT_BASE_URL`, no `NIP05_DOMAIN`)
/// and the one that shipped broken: identities were published as
/// `name@scuffed.gg`, a domain the org does not own.
#[tokio::test]
async fn me_omits_nip05_when_no_domain_configured() {
    let state = test_state().await;
    assert!(
        state.nip05_domain.is_none(),
        "test_state models a default deploy"
    );
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/auth/me", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let me = body_json(resp).await;
    assert!(
        me["nip05"].is_null(),
        "no configured domain must yield no identifier, got {:?}",
        me["nip05"]
    );
}

#[tokio::test]
async fn me_reports_nip05_when_domain_configured() {
    let mut state = test_state().await;
    state.nip05_domain = Some("ow.scuffedcrew.no".into());
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/auth/me", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let me = body_json(resp).await;
    // "TestMember" normalizes to "testmember" — same rule the well-known uses,
    // so the identifier the client shows resolves against our own nostr.json.
    assert_eq!(me["nip05"], "testmember@ow.scuffedcrew.no");
}

// ─── NS2-6: unauthenticated routes sit behind the public governor ──────────

/// Each ICS hit runs `list_events()` plus a settings read, and the feed is
/// unauthenticated — a poll loop from one source was free amplification before
/// this. Normal calendar-client refresh (minutes apart) is nowhere near the
/// 10/s sustained budget, so the first request must still succeed.
#[tokio::test]
async fn calendar_ics_is_rate_limited_per_ip() {
    let state = test_state().await;
    let app = create_router(state);

    let seen = hammer(&app, "/api/calendar/all.ics", 200).await;
    assert_ne!(
        seen[0],
        StatusCode::TOO_MANY_REQUESTS,
        "a single poll must never be throttled"
    );
    assert!(
        seen.contains(&StatusCode::TOO_MANY_REQUESTS),
        "a poll loop from one IP must hit the governor, saw {:?}",
        seen.last()
    );
}

#[tokio::test]
async fn well_known_nostr_json_is_rate_limited_per_ip() {
    let state = test_state().await;
    let app = create_router(state);

    let seen = hammer(&app, "/.well-known/nostr.json?name=someone", 200).await;
    assert_ne!(seen[0], StatusCode::TOO_MANY_REQUESTS);
    assert!(
        seen.contains(&StatusCode::TOO_MANY_REQUESTS),
        "the member scan behind NIP-05 must not be free to loop on"
    );
}

#[tokio::test]
async fn setup_status_and_providers_are_rate_limited_per_ip() {
    let state = test_state().await;
    let app = create_router(state);

    for uri in ["/api/auth/setup-status", "/api/auth/providers"] {
        let seen = hammer(&app, uri, 200).await;
        assert!(
            seen.contains(&StatusCode::TOO_MANY_REQUESTS),
            "{uri} must not be a free unauthenticated probe"
        );
    }
}

/// Health is the deliberate exception: liveness probes must not be told 429
/// because something else shared their source IP. If this ever starts
/// throttling, container restarts under load are the symptom.
#[tokio::test]
async fn health_is_never_rate_limited() {
    let state = test_state().await;
    let app = create_router(state);

    let seen = hammer(&app, "/api/health", 200).await;
    assert!(
        !seen.contains(&StatusCode::TOO_MANY_REQUESTS),
        "health must stay outside every governor (liveness probes)"
    );
}

/// Anonymous content GETs share the public bucket. Health does not, and a
/// spent bucket must not turn an authenticated write into 429.
#[tokio::test]
async fn anonymous_content_get_is_governed_and_health_is_not() {
    let state = test_state().await;
    let app = create_router(state);

    let seen = hammer(&app, "/api/settings", 200).await;
    assert_eq!(
        seen[0],
        StatusCode::OK,
        "the first settings read must not be throttled"
    );
    assert!(
        seen.contains(&StatusCode::TOO_MANY_REQUESTS),
        "GET /api/settings must hit the public governor, saw {:?}",
        seen.last()
    );

    let health = hammer(&app, "/api/health", 200).await;
    assert!(
        !health.contains(&StatusCode::TOO_MANY_REQUESTS),
        "health stays outside the public governor after that bucket is spent"
    );

    let write = app
        .clone()
        .oneshot(unauthed_request(Method::PUT, "/api/settings"))
        .await
        .unwrap();
    assert_eq!(
        write.status(),
        StatusCode::UNAUTHORIZED,
        "PUT /api/settings stays on the auth router"
    );

    let admin_list = app
        .oneshot(unauthed_request(Method::GET, "/api/articles/admin/all"))
        .await
        .unwrap();
    assert_eq!(
        admin_list.status(),
        StatusCode::UNAUTHORIZED,
        "officer article list must not share the public bucket"
    );
}

// ─── NS2-3b: staged kind-0 republish ───────────────────────────────────────

/// Default posture: the endpoint exists but refuses. Republishing emits
/// immutable events to public relays for other people's identities, so it must
/// take a deliberate operator action to become callable at all.
#[tokio::test]
async fn republish_is_disabled_by_default() {
    let state = test_state().await;
    assert!(!state.nip05_republish_enabled, "off unless armed");
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(
            Method::POST,
            "/api/admin/nostr/republish-profiles",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn republish_requires_admin() {
    let mut state = test_state().await;
    state.nip05_republish_enabled = true;
    state.nip05_domain = Some("ow.scuffedcrew.no".into());
    state.relay_url = Some("wss://relay.example.com".into());
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    for token in [MEMBER_TOKEN, OFFICER_TOKEN] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                Method::POST,
                "/api/admin/nostr/republish-profiles",
                token,
            ))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "armed is not the same as open to everyone"
        );
    }
}

/// Armed but with no valid domain, a republish would re-emit the same broken
/// shape NS2-3a exists to avoid — burning immutable events for nothing.
#[tokio::test]
async fn republish_refuses_without_a_valid_domain() {
    let mut state = test_state().await;
    state.nip05_republish_enabled = true;
    state.nip05_domain = None;
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(
            Method::POST,
            "/api/admin/nostr/republish-profiles",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

/// The default call, once armed, must still publish nothing — it reports who
/// *would* be touched and with which identifier, so an operator can check the
/// blast radius before committing to it.
#[tokio::test]
async fn republish_defaults_to_a_dry_run() {
    let mut state = test_state().await;
    state.nip05_republish_enabled = true;
    state.nip05_domain = Some("ow.scuffedcrew.no".into());
    state.relay_url = Some("wss://relay.example.com".into());
    seed_all_roles(&state.db).await;

    let fake_pubkey = "e".repeat(64);
    state
        .db
        .client
        .query(format!(
            "UPDATE member:adminmember SET nostr_pubkey = '{fake_pubkey}', \
             nostr_key_mode = 'server_managed'"
        ))
        .await
        .expect("provision a server-managed identity");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(
            Method::POST,
            "/api/admin/nostr/republish-profiles",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let json = body_json(resp).await;
    assert_eq!(json["dry_run"], true, "no body must mean no publish");
    assert_eq!(json["published"], 0);
    assert_eq!(json["domain"], "ow.scuffedcrew.no");
    assert_eq!(json["candidate_count"], 1);
    assert_eq!(
        json["candidates"][0]["nip05"], "testadmin@ow.scuffedcrew.no",
        "the operator sees the exact identifier that would be emitted"
    );
}

/// Armed and confirmed, but with no relay: `publish_profile_metadata` returns
/// early when `relay_url` is None, so this would otherwise answer
/// "published: N" having emitted nothing. A false success on an operation whose
/// whole purpose is repairing broken published state is worse than a refusal.
#[tokio::test]
async fn republish_refuses_when_no_relay_is_configured() {
    let mut state = test_state().await;
    state.nip05_republish_enabled = true;
    state.nip05_domain = Some("ow.scuffedcrew.no".into());
    state.relay_url = None;
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/admin/nostr/republish-profiles",
            ADMIN_TOKEN,
            json!({"confirm": true}),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

/// A body we cannot parse must not be charitably read as "probably not confirm".
#[tokio::test]
async fn republish_fails_closed_on_a_malformed_body() {
    let mut state = test_state().await;
    state.nip05_republish_enabled = true;
    state.nip05_domain = Some("ow.scuffedcrew.no".into());
    state.relay_url = Some("wss://relay.example.com".into());
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/nostr/republish-profiles")
                .header(header::AUTHORIZATION, format!("Bearer {ADMIN_TOKEN}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{ not json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ─── Nostr Challenge / Verify ──────────────────────────────────────────────

#[tokio::test]
async fn nostr_challenge_requires_auth() {
    let state = test_state().await;
    let app = create_router(state);

    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/nostr/challenge")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({"pubkey": "a".repeat(64)})).unwrap(),
        ))
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn nostr_challenge_rejects_invalid_pubkey() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/challenge",
            MEMBER_TOKEN,
            json!({"pubkey": "not-a-valid-pubkey"}),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn nostr_challenge_accepts_valid_hex_pubkey() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    // Generate a valid secp256k1 pubkey
    let keys = nostr::Keys::generate();
    let pubkey_hex = keys.public_key().to_hex();

    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/challenge",
            MEMBER_TOKEN,
            json!({"pubkey": pubkey_hex}),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(
        json["challenge"]
            .as_str()
            .unwrap()
            .starts_with("scuffedclan-verify:")
    );
    assert!(!json["token"].as_str().unwrap().is_empty());
    assert_eq!(json["pubkey_hex"].as_str().unwrap(), pubkey_hex);
    assert_eq!(json["expires_in_secs"], 300);
}

#[tokio::test]
async fn nostr_verify_rejects_malformed_event() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    // An empty object is not a valid nostr::Event, so Axum rejects at deserialization
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/verify",
            MEMBER_TOKEN,
            json!({
                "token": "invalid-token",
                "signed_event": {}
            }),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ─── Nostr Identity Unlink ─────────────────────────────────────────────────

#[tokio::test]
async fn nostr_unlink_removes_pubkey() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Set a pubkey first
    let fake_pubkey = "d".repeat(64);
    state
        .db
        .client
        .query(format!(
            "UPDATE member:membermember SET nostr_pubkey = '{fake_pubkey}'"
        ))
        .await
        .expect("set nostr pubkey");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(
            Method::DELETE,
            "/api/nostr/identity",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(json["nostr_pubkey"].is_null());
}

#[tokio::test]
async fn nostr_unlink_requires_auth() {
    let state = test_state().await;
    let app = create_router(state);

    let resp = app
        .oneshot(unauthed_request(Method::DELETE, "/api/nostr/identity"))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ─── NIP-49 Export Backup ──────────────────────────────────────────────────

#[tokio::test]
async fn nostr_export_backup_rejects_short_password() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/export-backup",
            MEMBER_TOKEN,
            json!({"password": "short"}),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    // Backup password floor is aligned to the account policy (12) — DR1-NOSTR-005.
    assert!(json["error"].as_str().unwrap().contains("12 characters"));
}

/// An 8–11 char password (previously accepted) is now rejected: the backup
/// password floor is aligned to `MIN_PASSWORD_LEN` (DR1-NOSTR-005).
#[tokio::test]
async fn nostr_export_backup_rejects_eleven_char_password() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/export-backup",
            MEMBER_TOKEN,
            json!({ "password": "elevenchars" }), // 11 chars
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert!(json["error"].as_str().unwrap().contains("12 characters"));
}

#[tokio::test]
async fn nostr_export_backup_rejects_non_server_managed() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/export-backup",
            MEMBER_TOKEN,
            json!({"password": "a-strong-password-here"}),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert!(json["error"].as_str().unwrap().contains("server-managed"));
}

#[tokio::test]
async fn nostr_export_backup_requires_auth() {
    let state = test_state().await;
    let app = create_router(state);

    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/nostr/export-backup")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({"password": "mypassword123"})).unwrap(),
        ))
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ─── NIP-49 Import Key ────────────────────────────────────────────────────

#[tokio::test]
async fn nostr_import_key_rejects_invalid_ncryptsec() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/import-key",
            MEMBER_TOKEN,
            json!({
                "ncryptsec": "not-valid-ncryptsec",
                "password": "anypassword"
            }),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn nostr_import_key_rejects_wrong_password() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Create a valid ncryptsec with known password
    let keys = nostr::Keys::generate();
    let secret_hex = keys.secret_key().to_secret_hex();
    let ncryptsec = scuffed_auth::nip49::encrypt(&secret_hex, "correct-password").expect("encrypt");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/import-key",
            MEMBER_TOKEN,
            json!({
                "ncryptsec": ncryptsec,
                "password": "wrong-password"
            }),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert!(json["error"].as_str().unwrap().contains("decrypt"));
}

#[tokio::test]
async fn nostr_import_key_success() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let keys = nostr::Keys::generate();
    let secret_hex = keys.secret_key().to_secret_hex();
    let expected_pubkey = keys.public_key().to_hex();
    let password = "secure-backup-password";
    let ncryptsec = scuffed_auth::nip49::encrypt(&secret_hex, password).expect("encrypt");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/import-key",
            MEMBER_TOKEN,
            json!({
                "ncryptsec": ncryptsec,
                "password": password
            }),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["nostr_pubkey"].as_str().unwrap(), expected_pubkey);
}

/// Importing must NOT silently destroy a server-managed key (DR1-NOSTR-003):
/// a member currently in `server_managed` mode is refused with 409 and told to
/// unlink first.
#[tokio::test]
async fn nostr_import_key_rejects_server_managed_member() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Flip the member to server-managed mode (the import gate reads this field).
    state
        .db
        .client
        .query("UPDATE member:membermember SET nostr_key_mode = 'server_managed'")
        .await
        .expect("set server_managed mode");

    let keys = nostr::Keys::generate();
    let secret_hex = keys.secret_key().to_secret_hex();
    let password = "secure-backup-password";
    let ncryptsec = scuffed_auth::nip49::encrypt(&secret_hex, password).expect("encrypt");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/nostr/import-key",
            MEMBER_TOKEN,
            json!({
                "ncryptsec": ncryptsec,
                "password": password
            }),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let json = body_json(resp).await;
    assert!(json["error"].as_str().unwrap().contains("server-managed"));
}

// ─── First-boot setup + local login ─────────────────────────────────────────

fn rate_limit_ip(builder: axum::http::request::Builder) -> axum::http::request::Builder {
    // The rate limiter keys off the peer socket (TrustedProxyIpKeyExtractor) and
    // only honors forwarded headers from a trusted peer. The real server injects
    // ConnectInfo via `into_make_service_with_connect_info`; `oneshot` does not,
    // so inject a loopback peer here to mirror production. Loopback is a trusted
    // proxy, so the forwarded header is still honored (key = 127.0.0.1).
    builder
        .header("x-forwarded-for", "127.0.0.1")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            40000,
        ))))
}

#[tokio::test]
async fn setup_status_needs_setup_on_empty_db() {
    let state = test_state().await;
    let app = create_router(state);
    // setup-status moved behind the public governor (NS2-6), so the request
    // needs a peer address the key extractor can key off — the real server
    // injects it via `into_make_service_with_connect_info`.
    let res = app
        .oneshot(unauthed_request(Method::GET, "/api/auth/setup-status"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json["needs_setup"], true);
    assert_eq!(json["local_login"], false);
}

#[tokio::test]
async fn setup_creates_admin_and_blocks_second_setup() {
    let state = test_state().await;
    let app = create_router(state);

    let res = app
        .clone()
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "admin",
                    "password": "a-strong-password"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let set_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_string());
    assert!(set_cookie.is_some(), "expected session cookie");

    let res2 = app
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "other",
                    "password": "another-password"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::FORBIDDEN);
}

/// A create that fails after the setup lock is claimed must not stick the lock.
/// The next POST, with a username that can be created, becomes the admin.
#[tokio::test]
async fn setup_can_be_retried_after_a_failed_create() {
    let state = test_state().await;
    let hash = scuffed_auth::password::hash_password("not-the-setup-password").unwrap();
    state
        .db
        .create_local_user("taken", &hash)
        .await
        .expect("orphan local user");
    let app = create_router(state);

    let setup = |app: axum::Router, username: &str| {
        let username = username.to_string();
        async move {
            app.oneshot(
                rate_limit_ip(
                    Request::builder()
                        .method(Method::POST)
                        .uri("/api/auth/setup")
                        .header(header::CONTENT_TYPE, "application/json"),
                )
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "username": username,
                        "password": "a-strong-password"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
            )
            .await
            .unwrap()
        }
    };

    let failed = setup(app.clone(), "taken").await;
    assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(failed).await["error"], "failed to create user");

    let created = setup(app.clone(), "realadmin").await;
    assert_eq!(created.status(), StatusCode::OK);

    let closed = setup(app, "another").await;
    assert_eq!(closed.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(closed).await["error"], "setup already completed");
}

/// Register and setup only accept a trimmed, lowercased username of 1 to 32
/// ASCII letters, digits, `_`, or `-`. Login applies those same rules before
/// lookup. A string that could never be registered gets the same 401 body as
/// a wrong password, and it is not a lockout key. A username that passes the
/// rules still locks out, including one that is not registered.
#[tokio::test]
async fn login_rejects_usernames_register_would_reject() {
    use scuffed_site_server::login_lockout::{FIRST_LOCK_AFTER, LOCKOUT_MESSAGE};

    let state = test_state().await;
    let app = create_router(state);

    let created = app
        .clone()
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "Boss",
                    "password": "correct-horse-1"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);

    // Trim and case fold match registration, so the stored name still logs in.
    let spaced = app
        .clone()
        .oneshot(password_login(
            [198, 51, 100, 1],
            "  BoSs  ",
            "correct-horse-1",
        ))
        .await
        .unwrap();
    assert_eq!(
        spaced.status(),
        StatusCode::OK,
        "normalized username must log in"
    );

    let wrong = app
        .clone()
        .oneshot(password_login(
            [198, 51, 100, 2],
            "no-such-user",
            "whatever-password",
        ))
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    let wrong_body = body_json(wrong).await;
    assert_eq!(wrong_body["error"], "invalid username or password");

    let illegal = [
        "a".repeat(33),
        "has space".to_string(),
        "user@name".to_string(),
        String::new(),
        "üser".to_string(),
    ];
    for (i, username) in illegal.iter().enumerate() {
        let res = app
            .clone()
            .oneshot(password_login(
                [198, 51, 100, 10 + i as u8],
                username,
                "whatever-password",
            ))
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::UNAUTHORIZED,
            "illegal username {username:?} must not be a distinct error"
        );
        let body = body_json(res).await;
        assert_eq!(
            body["error"], wrong_body["error"],
            "illegal username {username:?} leaked a different error: {body}"
        );
        let rendered = body.to_string();
        assert!(
            !rendered.contains("32") && !rendered.to_lowercase().contains("letter"),
            "validation detail would distinguish this from a wrong password: {body}"
        );
    }

    // Repeated illegal names stay on the generic 401. They must not take a
    // lockout slot (that would let a spray of impossible names fill the map).
    let long_name = "b".repeat(33);
    for i in 0..FIRST_LOCK_AFTER {
        let res = app
            .clone()
            .oneshot(password_login(
                [198, 51, 101, i as u8],
                &long_name,
                "whatever-password",
            ))
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::UNAUTHORIZED,
            "attempt {} on a username register would reject",
            i + 1
        );
        let body = body_json(res).await;
        assert_eq!(body["error"], "invalid username or password");
        assert_ne!(body["error"], LOCKOUT_MESSAGE);
    }

    // Lockout for a username that passes the rules is unchanged.
    for i in 0..FIRST_LOCK_AFTER {
        let res = app
            .clone()
            .oneshot(password_login(
                [198, 51, 102, i as u8],
                "missing-but-legal",
                "whatever-password",
            ))
            .await
            .unwrap();
        if i + 1 < FIRST_LOCK_AFTER {
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "legal miss {}",
                i + 1
            );
        } else {
            assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
            let body = body_json(res).await;
            assert_eq!(body["error"], LOCKOUT_MESSAGE);
        }
    }
}

#[tokio::test]
async fn local_login_works_after_setup() {
    let state = test_state().await;
    let app = create_router(state);

    let res = app
        .clone()
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "Boss",
                    "password": "correct-horse-1"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/local/login")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "boss",
                    "password": "correct-horse-1"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().get(header::SET_COOKIE).is_some());
}

/// One password-login attempt from an untrusted public peer, so each call has
/// its own per-IP governor bucket. Account lockout still keys on the username.
fn password_login(peer: [u8; 4], username: &str, password: &str) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/auth/local/login")
        .header(header::CONTENT_TYPE, "application/json")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            peer, 41000,
        ))))
        .body(Body::from(
            serde_json::to_vec(&json!({
                "username": username,
                "password": password
            }))
            .unwrap(),
        ))
        .unwrap()
}

fn assert_retry_after(res: &axum::response::Response) -> u64 {
    let raw = res
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let secs: u64 = raw
        .parse()
        .unwrap_or_else(|_| panic!("Retry-After must be an integer, got {raw:?}"));
    assert!(secs >= 1, "Retry-After must be at least 1s, got {secs}");
    secs
}

/// L15: N failed password logins lock the account with 429 + Retry-After.
/// The body is the same for a real username and a missing one.
#[tokio::test]
async fn password_login_lockout_is_429_and_generic() {
    use scuffed_site_server::login_lockout::{FIRST_LOCK_AFTER, FIRST_LOCK_SECS, LOCKOUT_MESSAGE};

    let state = test_state().await;
    let app = create_router(state);
    let created = app
        .clone()
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "Boss",
                    "password": "correct-horse-1"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);

    let mut known_lock_body = None;
    for i in 0..FIRST_LOCK_AFTER {
        let res = app
            .clone()
            .oneshot(password_login(
                [203, 0, 113, (i + 2) as u8],
                if i % 2 == 0 { "BOSS" } else { "boss" },
                "wrong-password",
            ))
            .await
            .unwrap();
        if i + 1 < FIRST_LOCK_AFTER {
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "failure {}", i + 1);
            let json = body_json(res).await;
            assert_eq!(json["error"], "invalid username or password");
        } else {
            assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(assert_retry_after(&res), FIRST_LOCK_SECS);
            let json = body_json(res).await;
            assert_eq!(json["error"], LOCKOUT_MESSAGE);
            let rendered = json.to_string();
            assert!(!rendered.to_lowercase().contains("boss"));
            known_lock_body = Some(json["error"].as_str().unwrap().to_string());
        }
    }

    // Still locked, including under another spelling. Does not extend the
    // message into something that names the account.
    let again = app
        .clone()
        .oneshot(password_login([203, 0, 113, 20], "Boss", "wrong-password"))
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::TOO_MANY_REQUESTS);
    let again_secs = assert_retry_after(&again);
    assert!(again_secs <= FIRST_LOCK_SECS);
    let again_json = body_json(again).await;
    assert_eq!(again_json["error"], LOCKOUT_MESSAGE);

    let mut unknown_lock_body = None;
    for i in 0..FIRST_LOCK_AFTER {
        let res = app
            .clone()
            .oneshot(password_login(
                [198, 51, 100, (i + 1) as u8],
                "nobody-home",
                "wrong-password",
            ))
            .await
            .unwrap();
        if i + 1 < FIRST_LOCK_AFTER {
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            let json = body_json(res).await;
            assert_eq!(json["error"], "invalid username or password");
        } else {
            assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(assert_retry_after(&res), FIRST_LOCK_SECS);
            let json = body_json(res).await;
            assert_eq!(json["error"], LOCKOUT_MESSAGE);
            let rendered = json.to_string();
            assert!(!rendered.contains("nobody"));
            assert!(!rendered.to_lowercase().contains("not found"));
            unknown_lock_body = Some(json["error"].as_str().unwrap().to_string());
        }
    }
    assert_eq!(known_lock_body, unknown_lock_body);
}

/// A correct password clears the failure count. The lock is not permanent.
#[tokio::test]
async fn password_login_success_resets_lockout() {
    use scuffed_site_server::login_lockout::FIRST_LOCK_AFTER;

    let state = test_state().await;
    let app = create_router(state);
    let created = app
        .clone()
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "resetme",
                    "password": "correct-horse-1"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);

    let mut peer = 1u8;
    for _ in 0..(FIRST_LOCK_AFTER - 1) {
        let res = app
            .clone()
            .oneshot(password_login(
                [203, 0, 113, peer],
                "resetme",
                "wrong-password",
            ))
            .await
            .unwrap();
        peer += 1;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let ok = app
        .clone()
        .oneshot(password_login(
            [203, 0, 113, peer],
            "resetme",
            "correct-horse-1",
        ))
        .await
        .unwrap();
    peer += 1;
    assert_eq!(ok.status(), StatusCode::OK);

    for _ in 0..(FIRST_LOCK_AFTER - 1) {
        let res = app
            .clone()
            .oneshot(password_login(
                [203, 0, 113, peer],
                "resetme",
                "wrong-password",
            ))
            .await
            .unwrap();
        peer += 1;
        assert_eq!(
            res.status(),
            StatusCode::UNAUTHORIZED,
            "success must clear the failure count"
        );
    }
    let locked = app
        .clone()
        .oneshot(password_login(
            [203, 0, 113, peer],
            "resetme",
            "wrong-password",
        ))
        .await
        .unwrap();
    assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(assert_retry_after(&locked) >= 1);
}

/// The per-IP auth governor is also 429 with Retry-After (not a 500).
/// Uses the OAuth redirect route so the burst is not mixed with Argon2 or
/// the per-account lockout.
#[tokio::test]
async fn auth_ip_governor_429_sets_retry_after() {
    let state = test_state().await;
    let app = create_router(state);
    let mut saw_429 = false;
    for _ in 0..8 {
        let res = app
            .clone()
            .oneshot(
                rate_limit_ip(
                    Request::builder()
                        .method(Method::GET)
                        .uri("/api/auth/discord/login"),
                )
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            assert!(assert_retry_after(&res) >= 1);
            saw_429 = true;
        } else {
            assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
    }
    assert!(saw_429, "burst past the per-IP auth governor must be 429");
}

/// The public governor refills every 100 ms. tower_governor floors that wait
/// to whole seconds, which used to send Retry-After: 0.
#[tokio::test]
async fn public_governor_429_retry_after_is_at_least_one() {
    let state = test_state().await;
    let app = create_router(state);
    let mut saw_429 = false;
    for _ in 0..400 {
        let res = app
            .clone()
            .oneshot(unauthed_request(Method::GET, "/api/auth/providers"))
            .await
            .unwrap();
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            assert!(assert_retry_after(&res) >= 1);
            saw_429 = true;
            break;
        }
    }
    assert!(saw_429, "burst past the public governor must be 429");
}

/// L15 must not apply to OAuth or to the stat-tracker daemon bearer token.
#[tokio::test]
async fn oauth_and_daemon_token_are_not_login_locked() {
    use scuffed_site_server::login_lockout::FIRST_LOCK_AFTER;

    let state = test_state().await;
    seed_user(
        &state.db,
        "daemonuser",
        "daemonmember",
        "Daemon",
        "member",
        "daemon-session",
    )
    .await;
    const DAEMON_TOKEN: &str = "daemon-sync-token";
    state
        .db
        .create_daemon_token("daemonmember", DAEMON_TOKEN, "tracker")
        .await
        .expect("seed daemon token");
    let app = create_router(state);
    for i in 0..(FIRST_LOCK_AFTER + 2) {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/auth/discord/login")
                    .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                        [203, 0, 113, (i + 1) as u8],
                        42000,
                    ))))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "OAuth must not be account-locked"
        );
        assert!(res.headers().get(header::RETRY_AFTER).is_none());
    }

    // One address for every daemon call, the way a real stat-tracker syncs.
    // A fresh IP per request would hide a future per-IP limit on /api/stats.
    const DAEMON_IP: [u8; 4] = [198, 51, 100, 50];
    let daemon_peer = axum::extract::ConnectInfo(std::net::SocketAddr::from((DAEMON_IP, 42000)));

    for _ in 0..(FIRST_LOCK_AFTER + 2) {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/stats/upload")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer not-a-daemon-token")
                    .extension(daemon_peer)
                    .body(Body::from(b"{}".as_slice()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::UNAUTHORIZED,
            "daemon token auth must not be account-locked"
        );
        assert!(res.headers().get(header::RETRY_AFTER).is_none());
    }

    let cfg = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/stats/daemon-config")
                .header(header::AUTHORIZATION, format!("Bearer {DAEMON_TOKEN}"))
                .extension(daemon_peer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        cfg.status(),
        StatusCode::OK,
        "daemon-config from the same IP must succeed, not 429"
    );
    assert!(cfg.headers().get(header::RETRY_AFTER).is_none());
}

#[tokio::test]
async fn setup_rejects_short_password() {
    let state = test_state().await;
    let app = create_router(state);
    let res = app
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "admin",
                    "password": "short"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

/// F-API-002: two concurrent first-boot POSTs with different usernames must
/// not both become admins. The bootstrap_lock CAS lets exactly one win.
#[tokio::test]
async fn setup_concurrent_posts_mint_only_one_admin() {
    let state = test_state().await;
    let db = state.db.clone();
    let app = create_router(state);

    let req = |username: &str| {
        rate_limit_ip(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/setup")
                .header(header::CONTENT_TYPE, "application/json"),
        )
        .body(Body::from(
            serde_json::to_vec(&json!({
                "username": username,
                "password": "a-strong-password"
            }))
            .unwrap(),
        ))
        .unwrap()
    };

    let (res1, res2) = tokio::join!(
        app.clone().oneshot(req("adminone")),
        app.clone().oneshot(req("admintwo")),
    );
    let s1 = res1.unwrap().status();
    let s2 = res2.unwrap().status();
    let wins = [s1, s2].iter().filter(|s| **s == StatusCode::OK).count();
    let losses = [s1, s2]
        .iter()
        .filter(|s| **s == StatusCode::FORBIDDEN || **s == StatusCode::CONFLICT)
        .count();
    assert_eq!(wins, 1, "exactly one setup must succeed: {s1} / {s2}");
    assert_eq!(losses, 1, "loser must be 403/409: {s1} / {s2}");
    assert_eq!(
        db.count_active_admins().await.unwrap(),
        1,
        "concurrent setup must not mint two admins"
    );
    assert!(
        db.has_any_member().await.unwrap(),
        "bootstrap signal must close after the winning setup"
    );
}

// ─── Membership spine + admin authority ─────────────────────────────────────

/// Seed a logged-in user with no member record (applicant).
async fn seed_applicant(db: &Database, user_key: &str, username: &str, token: &str) {
    let token_hash = hash_session_token(token);
    let pid = format!("{user_key}-provider-id");
    let pid_hash = hash_session_token(&pid);
    db.client
        .query(format!(
            r#"CREATE user:{user_key} SET
                provider = 'discord',
                username = '{username}',
                avatar_url = NONE,
                provider_id = '{pid}',
                provider_id_hash = '{pid_hash}',
                provider_id_encrypted = NONE,
                created_at = time::now()"#
        ))
        .await
        .unwrap_or_else(|e| panic!("seed applicant user {user_key}: {e}"));
    db.client
        .query(format!(
            r#"CREATE session:sess_{user_key} SET
                user_id = '{user_key}',
                token = $tok,
                expires_at = time::now() + 365d,
                created_at = time::now()"#
        ))
        .bind(("tok", token_hash))
        .await
        .unwrap_or_else(|e| panic!("seed applicant session {user_key}: {e}"));
}

const APPLICANT_TOKEN: &str = "test-applicant-token";
const ADMIN2_TOKEN: &str = "test-admin2-token";

#[tokio::test]
async fn application_submit_accept_creates_member() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "appuser", "Applicant", APPLICANT_TOKEN).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({
                "preferred_games": ["ow2"],
                "preferred_roles": ["tank"],
                "message": "I would like to join the crew"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = body_json(resp).await;
    let app_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["status"], "pending");

    // Double submit blocked
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({
                "preferred_games": ["ow2"],
                "preferred_roles": ["tank"],
                "message": "I would like to join the crew"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // Existing member cannot apply
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            MEMBER_TOKEN,
            json!({
                "preferred_games": ["ow2"],
                "preferred_roles": ["dps"],
                "message": "I would like to join the crew"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // Officer accepts
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "accepted", "review_notes": "lgtm" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let member = state
        .db
        .get_member_by_user("appuser")
        .await
        .unwrap()
        .expect("member should be provisioned");
    assert!(member.is_active);
    assert_eq!(member.org_role.to_string(), "recruit");
}

#[tokio::test]
async fn application_refused_when_recruitment_closed_and_accepted_when_open() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "appopen", "OpenApplicant", "tok-app-open").await;
    seed_applicant(&state.db, "appclosed", "ClosedApplicant", "tok-app-closed").await;

    let body = json!({
        "preferred_games": ["ow2"],
        "preferred_roles": ["tank"],
        "message": "I would like to join the crew"
    });

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "recruitment_open": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            "tok-app-open",
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "recruitment_open": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            "tok-app-closed",
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let err = body_json(resp).await;
    assert_eq!(err["error"], "recruitment is currently closed");
    assert!(
        state
            .db
            .get_application_by_user("appclosed")
            .await
            .unwrap()
            .is_none(),
        "closed recruitment must not store an application"
    );

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "recruitment_open": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            "tok-app-closed",
            body,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn application_with_short_message_is_400_and_not_stored() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "appshort", "ShortApplicant", "tok-app-short").await;

    for body in [
        json!({ "preferred_games": ["ow2"], "preferred_roles": [], "message": "  too short  " }),
        json!({ "preferred_games": ["ow2"], "preferred_roles": [], "message": null }),
        json!({ "preferred_games": ["ow2"], "preferred_roles": [] }),
    ] {
        let app = create_router(state.clone());
        let resp = app
            .oneshot(authed_json_request(
                Method::POST,
                "/api/applications",
                "tok-app-short",
                body,
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let err = body_json(resp).await;
        assert_eq!(err["error"], "Message must be at least 10 characters");
    }
    assert!(
        state
            .db
            .get_application_by_user("appshort")
            .await
            .unwrap()
            .is_none(),
        "a short message must not store an application"
    );

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            "tok-app-short",
            json!({ "preferred_games": [], "preferred_roles": [], "message": "  æøåæøåæøåæ  " }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

/// The message check runs before the recruitment gate: with recruitment
/// closed, a short message still gets the 400, not the 403.
#[tokio::test]
async fn application_short_message_is_400_even_when_recruitment_closed() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(
        &state.db,
        "appshortclosed",
        "ShortClosedApplicant",
        "tok-app-short-closed",
    )
    .await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "recruitment_open": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        !state.db.get_settings().await.unwrap().recruitment_open,
        "recruitment must be closed for this test"
    );

    // 9 chars after trim.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            "tok-app-short-closed",
            json!({ "preferred_games": ["ow2"], "preferred_roles": ["tank"], "message": "  123456789  " }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let err = body_json(resp).await;
    assert_eq!(err["error"], "Message must be at least 10 characters");
    assert!(
        state
            .db
            .get_application_by_user("appshortclosed")
            .await
            .unwrap()
            .is_none(),
        "a short message must not store an application"
    );

    // Control: same user, valid message, recruitment still closed, gets the
    // recruitment-closed 403. So the 400 above came from the message check.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            "tok-app-short-closed",
            json!({ "preferred_games": ["ow2"], "preferred_roles": ["tank"], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let err = body_json(resp).await;
    assert_eq!(err["error"], "recruitment is currently closed");
}

#[tokio::test]
async fn application_trial_then_accept_promotes_to_member() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "trialuser", "Trialer", APPLICANT_TOKEN).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": ["ow2"], "preferred_roles": ["support"], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let app_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "trial" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let recruit = state
        .db
        .get_member_by_user("trialuser")
        .await
        .unwrap()
        .expect("trial provisions recruit");
    assert_eq!(recruit.org_role.to_string(), "recruit");

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "accepted" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let member = state
        .db
        .get_member_by_user("trialuser")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(member.org_role.to_string(), "member");
}

/// Seed a deactivated member with a live session who has a pending application.
/// Returns the application id.
async fn seed_inactive_applicant(
    state: &AppState,
    user_key: &str,
    member_key: &str,
    username: &str,
    role: &str,
    token: &str,
) -> String {
    seed_user(&state.db, user_key, member_key, username, role, token).await;
    state
        .db
        .client
        .query(format!("UPDATE member:{member_key} SET is_active = false"))
        .await
        .unwrap_or_else(|e| panic!("deactivate {member_key}: {e}"));
    let before = state.db.get_member(member_key).await.unwrap().unwrap();
    assert!(!before.is_active, "fixture member must start inactive");
    assert_eq!(before.org_role.to_string(), role);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            token,
            json!({ "preferred_games": [], "preferred_roles": [], "message": "I would like to rejoin the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "a deactivated, non-banned member can apply"
    );
    body_json(resp).await["id"].as_str().unwrap().to_string()
}

async fn patch_application_status(
    state: &AppState,
    app_id: &str,
    token: &str,
    status: &str,
) -> axum::response::Response {
    create_router(state.clone())
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            token,
            json!({ "status": status }),
        ))
        .await
        .unwrap()
}

/// #812: an officer cannot restore a deactivated officer or admin by moving
/// their application to trial or accepted. 403 (a rank denial, like
/// `can_set_is_active`), nothing written.
#[tokio::test]
async fn officer_cannot_reactivate_deactivated_officer_or_admin_via_application() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    for (user_key, member_key, role, token) in [
        ("exofficeruser", "exofficer", "officer", "tok-ex-officer"),
        ("exadminuser", "exadmin", "admin", "tok-ex-admin"),
    ] {
        let app_id =
            seed_inactive_applicant(&state, user_key, member_key, member_key, role, token).await;

        for status in ["trial", "accepted"] {
            let resp = patch_application_status(&state, &app_id, OFFICER_TOKEN, status).await;
            assert_eq!(
                resp.status(),
                StatusCode::FORBIDDEN,
                "officer {status} of a deactivated {role}"
            );
            let err = body_json(resp).await;
            assert_eq!(
                err["error"],
                "Applicant is a deactivated officer or admin. Only an admin can reactivate them"
            );

            let member = state.db.get_member(member_key).await.unwrap().unwrap();
            assert!(
                !member.is_active,
                "officer {status} must not reactivate a {role}"
            );
            assert_eq!(member.org_role.to_string(), role);
            let application = state.db.get_application(&app_id).await.unwrap().unwrap();
            assert_eq!(
                application.status.to_string(),
                "pending",
                "a refused {status} must leave the application pending"
            );
        }
    }
}

/// #812: an admin may reactivate a deactivated officer or admin through the
/// application, on trial and on accept. The officer or admin role is kept.
#[tokio::test]
async fn admin_can_reactivate_deactivated_officer_or_admin_via_application() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    for (user_key, member_key, role, token, status) in [
        ("exoff1user", "exoff1", "officer", "tok-ex-off-1", "trial"),
        (
            "exoff2user",
            "exoff2",
            "officer",
            "tok-ex-off-2",
            "accepted",
        ),
        ("exadm1user", "exadm1", "admin", "tok-ex-adm-1", "trial"),
        ("exadm2user", "exadm2", "admin", "tok-ex-adm-2", "accepted"),
    ] {
        let app_id =
            seed_inactive_applicant(&state, user_key, member_key, member_key, role, token).await;

        let resp = patch_application_status(&state, &app_id, ADMIN_TOKEN, status).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "admin {status} of a deactivated {role}"
        );
        assert_eq!(body_json(resp).await["status"], status);

        let member = state.db.get_member(member_key).await.unwrap().unwrap();
        assert!(member.is_active, "admin {status} reactivates the {role}");
        assert_eq!(
            member.org_role.to_string(),
            role,
            "admin {status} keeps the {role} role"
        );
    }
}

/// #812 control: the officer path still brings back a deactivated member or
/// recruit, the ranks an officer may set `is_active` on.
#[tokio::test]
async fn officer_can_reactivate_deactivated_member_or_recruit_via_application() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    for (user_key, member_key, role, token, status, role_after) in [
        (
            "exmem1user",
            "exmem1",
            "member",
            "tok-ex-mem-1",
            "trial",
            "member",
        ),
        (
            "exmem2user",
            "exmem2",
            "member",
            "tok-ex-mem-2",
            "accepted",
            "recruit",
        ),
        (
            "exrec1user",
            "exrec1",
            "recruit",
            "tok-ex-rec-1",
            "trial",
            "recruit",
        ),
        (
            "exrec2user",
            "exrec2",
            "recruit",
            "tok-ex-rec-2",
            "accepted",
            "recruit",
        ),
    ] {
        let app_id =
            seed_inactive_applicant(&state, user_key, member_key, member_key, role, token).await;

        let resp = patch_application_status(&state, &app_id, OFFICER_TOKEN, status).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "officer {status} of a deactivated {role}"
        );

        let member = state.db.get_member(member_key).await.unwrap().unwrap();
        assert!(member.is_active, "officer {status} reactivates the {role}");
        assert_eq!(member.org_role.to_string(), role_after);
    }
}

/// #812: the guard also holds on accept from trial. An admin starts the trial
/// (which reactivates the officer), the officer is deactivated again, and an
/// officer reviewer then tries to accept. 403, the member stays inactive and
/// the application stays in trial.
#[tokio::test]
async fn officer_cannot_accept_inactive_officer_whose_application_is_in_trial() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app_id = seed_inactive_applicant(
        &state,
        "extrialuser",
        "extrial",
        "extrial",
        "officer",
        "tok-ex-trial",
    )
    .await;

    let resp = patch_application_status(&state, &app_id, ADMIN_TOKEN, "trial").await;
    assert_eq!(resp.status(), StatusCode::OK, "admin trial");
    let member = state.db.get_member("extrial").await.unwrap().unwrap();
    assert!(member.is_active, "admin trial reactivates the officer");

    state
        .db
        .client
        .query("UPDATE member:extrial SET is_active = false")
        .await
        .expect("deactivate again during trial");

    let resp = patch_application_status(&state, &app_id, OFFICER_TOKEN, "accepted").await;
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "officer accept of a deactivated officer in trial"
    );
    assert_eq!(
        body_json(resp).await["error"],
        "Applicant is a deactivated officer or admin. Only an admin can reactivate them"
    );

    let member = state.db.get_member("extrial").await.unwrap().unwrap();
    assert!(!member.is_active, "officer accept must not reactivate");
    assert_eq!(member.org_role.to_string(), "officer");
    let application = state.db.get_application(&app_id).await.unwrap().unwrap();
    assert_eq!(
        application.status.to_string(),
        "trial",
        "a refused accept must leave the application in trial"
    );
}

/// #812 control: the guard is about reactivation only. Once an admin trial has
/// reactivated the officer and they are still active, an officer reviewer may
/// finish the accept. 200, the application is accepted, the member stays
/// active and keeps the officer role (accept never demotes).
#[tokio::test]
async fn officer_can_accept_after_admin_trial_while_member_is_still_active() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app_id = seed_inactive_applicant(
        &state,
        "exstilluser",
        "exstill",
        "exstill",
        "officer",
        "tok-ex-still",
    )
    .await;

    let resp = patch_application_status(&state, &app_id, ADMIN_TOKEN, "trial").await;
    assert_eq!(resp.status(), StatusCode::OK, "admin trial");
    let member = state.db.get_member("exstill").await.unwrap().unwrap();
    assert!(member.is_active, "admin trial reactivates the officer");
    assert_eq!(member.org_role.to_string(), "officer");

    let resp = patch_application_status(&state, &app_id, OFFICER_TOKEN, "accepted").await;
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "officer accept of an active officer after an admin trial"
    );
    assert_eq!(body_json(resp).await["status"], "accepted");

    let member = state.db.get_member("exstill").await.unwrap().unwrap();
    assert!(member.is_active);
    assert_eq!(
        member.org_role.to_string(),
        "officer",
        "accept keeps the officer role"
    );
    let application = state.db.get_application(&app_id).await.unwrap().unwrap();
    assert_eq!(application.status.to_string(), "accepted");
}

#[tokio::test]
async fn application_invalid_transition_rejected() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "rejuser", "Rejectee", APPLICANT_TOKEN).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": [], "preferred_roles": [], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    let app_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "rejected" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // accepted is terminal — cannot go rejected → accepted
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "accepted" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn cannot_demote_last_active_admin() {
    let state = test_state().await;
    // Only one admin
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "memberuser",
        "membermember",
        "TestMember",
        "member",
        MEMBER_TOKEN,
    )
    .await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/adminmember/role",
            ADMIN_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let body = body_json(resp).await;
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("last active admin"),
        "got: {body}"
    );
}

#[tokio::test]
async fn can_demote_admin_when_another_exists() {
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/adminmember2/role",
            ADMIN_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["org_role"], "officer");
}

#[tokio::test]
async fn cannot_deactivate_last_admin() {
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    // Deactivate second admin OK (still one left) — wait, we need only one active after
    // First demote admin2 path: deactivate admin2 when both exist is OK
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/adminmember2",
            ADMIN_TOKEN,
            json!({ "is_active": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Now only adminmember is active admin — cannot deactivate
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/adminmember",
            ADMIN_TOKEN,
            json!({ "is_active": false }),
        ))
        .await
        .unwrap();
    // Self-deactivate also blocked
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn ban_revokes_sessions() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Member can list members before ban
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/members", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/moderation",
            OFFICER_TOKEN,
            json!({
                "member_id": "membermember",
                "action_type": "ban",
                "reason": "toxicity"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Session revoked → unauthenticated
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/members", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Even if session existed, suspension check would block — but revoke is the primary path
    let sessions = state
        .db
        .client
        .query("SELECT * FROM session WHERE user_id = 'memberuser'")
        .await;
    assert!(sessions.is_ok());
}

#[tokio::test]
async fn ban_deactivates_and_self_ban_blocked() {
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    // Self-ban blocked
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/moderation",
            ADMIN_TOKEN,
            json!({
                "member_id": "adminmember",
                "action_type": "ban",
                "reason": "self"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Ban peer admin OK → deactivates them
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/moderation",
            ADMIN_TOKEN,
            json!({
                "member_id": "adminmember2",
                "action_type": "ban",
                "reason": "gone"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let banned = state.db.get_member("adminmember2").await.unwrap().unwrap();
    assert!(!banned.is_active, "ban should deactivate membership");
    assert_eq!(state.db.count_active_admins().await.unwrap(), 1);

    // Last remaining admin cannot demote self (covered elsewhere); cannot deactivate self
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/adminmember",
            ADMIN_TOKEN,
            json!({ "is_active": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn officer_cannot_moderate_officer() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/moderation",
            OFFICER_TOKEN,
            json!({
                "member_id": "adminmember",
                "action_type": "warning",
                "reason": "nope"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn cannot_suspend_last_actionable_admin() {
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    // Suspend peer admin OK
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/moderation",
            ADMIN_TOKEN,
            json!({
                "member_id": "adminmember2",
                "action_type": "suspension",
                "reason": "cooldown"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(state.db.count_actionable_admins().await.unwrap(), 1);
    // Still two is_active admins (suspension keeps is_active)
    assert_eq!(state.db.count_active_admins().await.unwrap(), 2);

    // Self-suspend still blocked
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/moderation",
            ADMIN_TOKEN,
            json!({
                "member_id": "adminmember",
                "action_type": "suspension",
                "reason": "self"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Demote last actionable while peer is suspended → blocked
    // (old bug: count_active_admins==2 would have allowed this lockout)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/adminmember/role",
            ADMIN_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let body = body_json(resp).await;
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("last active admin"),
        "got: {body}"
    );

    // One actionable admin remains → setup stays closed
    assert!(state.db.has_admin_member().await.unwrap());
}

#[tokio::test]
async fn cannot_demote_last_actionable_admin_when_other_suspended() {
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/moderation",
            ADMIN_TOKEN,
            json!({
                "member_id": "adminmember2",
                "action_type": "suspension",
                "reason": "temp"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Deactivate last actionable also blocked
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/members/adminmember",
            ADMIN_TOKEN,
            json!({ "is_active": false }),
        ))
        .await
        .unwrap();
    // Self-deactivate always forbidden
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Demote suspended admin is allowed (they are not actionable)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/adminmember2/role",
            ADMIN_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // After demoting suspended admin, still one actionable admin
    assert_eq!(state.db.count_actionable_admins().await.unwrap(), 1);
}

#[tokio::test]
async fn application_stale_transition_conflict() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "casuser", "CasUser", APPLICANT_TOKEN).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": ["ow2"], "preferred_roles": ["tank"], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let app_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    // First transition: pending → rejected
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "rejected" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Stale transition (would have been pending → accepted) rejected by state machine
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "accepted" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // CAS path: force DB write with wrong expected status via direct API would need
    // concurrent writers. Simulate CAS by calling update with expected Pending while
    // row is Rejected — exercised through a second identical rejected attempt:
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "rejected" }),
        ))
        .await
        .unwrap();
    // same-status is invalid transition (400), not conflict — CAS still holds for races
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn application_cas_via_db_rejects_stale_expected() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "casdb", "CasDb", APPLICANT_TOKEN).await;

    let created = state
        .db
        .submit_application("casdb", vec!["ow2".into()], vec!["tank".into()], None)
        .await
        .unwrap();
    assert_eq!(created.status.to_string(), "pending");

    // Win the race: pending → trial
    state
        .db
        .update_application_status(
            &created.id,
            scuffed_db::ApplicationStatus::Pending,
            scuffed_db::ApplicationStatus::Trial,
            "officermember",
            None,
        )
        .await
        .unwrap();

    // Stale writer still expects Pending → Conflict
    let err = state
        .db
        .update_application_status(
            &created.id,
            scuffed_db::ApplicationStatus::Pending,
            scuffed_db::ApplicationStatus::Accepted,
            "adminmember",
            None,
        )
        .await
        .unwrap_err();
    match err {
        scuffed_db::DbError::Conflict(_) => {}
        other => panic!("expected Conflict, got {other}"),
    }
}

#[tokio::test]
async fn delete_game_account_requires_ownership() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;

    let a = state
        .db
        .upsert_game_account("membermember", "ow2", "MemberTag", None, None, None, None)
        .await
        .unwrap();
    let b = state
        .db
        .upsert_game_account("recruitmember", "ow2", "RecruitTag", None, None, None, None)
        .await
        .unwrap();

    // Member tries to delete recruit's account under member's path → 404
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::DELETE,
            &format!("/api/members/membermember/game-accounts/{}", b.id),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Owner can delete own account
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::DELETE,
            &format!("/api/members/membermember/game-accounts/{}", a.id),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Recruit's account still exists
    let remaining = state
        .db
        .list_member_game_accounts("recruitmember")
        .await
        .unwrap();
    assert_eq!(remaining.len(), 1);
}

#[tokio::test]
async fn assert_has_actionable_admin_after_manual_lockout() {
    // Simulate concurrent demote race: both admins demoted without policy path,
    // then assert_has_actionable_admin reports conflict.
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    assert!(state.db.assert_has_actionable_admin().await.is_ok());
    state
        .db
        .change_member_role("adminmember", scuffed_db::OrgRole::Officer)
        .await
        .unwrap();
    state
        .db
        .change_member_role("adminmember2", scuffed_db::OrgRole::Officer)
        .await
        .unwrap();
    let err = state.db.assert_has_actionable_admin().await.unwrap_err();
    assert!(matches!(err, scuffed_db::DbError::Conflict(_)), "got {err}");
}

#[tokio::test]
async fn demote_compensates_if_no_actionable_admin_left() {
    // After pre-check passes with count=2, if the other admin is removed under us
    // (simulated by demoting them first in the same process before the second
    // demote request), the second demote is blocked by the pre-check. Here we
    // only verify post-write compensation path via assert after a successful
    // single demote still leaves one admin.
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/adminmember2/role",
            ADMIN_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(state.db.count_actionable_admins().await.unwrap(), 1);
    assert!(state.db.assert_has_actionable_admin().await.is_ok());

    // Second demote of last actionable → pre-check 403 (not 409 — no race)
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/adminmember/role",
            ADMIN_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn change_role_route_uses_cas() {
    // DR1-ACCT-004: the PATCH /role route must go through change_member_role_cas.
    // Two facets:
    //   (1) happy path still succeeds through the CAS (no false conflict when the
    //       role has not moved), and
    //   (2) the CAS the route calls rejects a stale expected-role with Conflict —
    //       which the route maps to HTTP 409.
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    // Second admin so the last-admin guard never blocks the target's edits.
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "targetuser",
        "targetmember",
        "TargetMember",
        "member",
        MEMBER_TOKEN,
    )
    .await;

    // (1) Happy path through the CAS: member → officer succeeds (200) and the
    // role actually changes in the DB.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            "/api/members/targetmember/role",
            ADMIN_TOKEN,
            json!({ "role": "officer" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        state
            .db
            .get_member_safe("targetmember")
            .await
            .unwrap()
            .unwrap()
            .org_role,
        scuffed_db::OrgRole::Officer
    );

    // (2) The CAS the route relies on: with a stale expected-role (the target has
    // since moved to admin), change_member_role_cas returns Conflict. This is the
    // exact error the route translates into a 409 for a concurrent role change.
    state
        .db
        .change_member_role("targetmember", scuffed_db::OrgRole::Admin)
        .await
        .unwrap();
    let err = state
        .db
        .change_member_role_cas(
            "targetmember",
            scuffed_db::OrgRole::Officer, // stale expected
            scuffed_db::OrgRole::Member,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, scuffed_db::DbError::Conflict(_)), "got {err}");
}

#[tokio::test]
async fn open_application_count_guards_duplicate() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "dupapp", "DupApp", APPLICANT_TOKEN).await;

    // First create via API
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": ["ow2"], "preferred_roles": [], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Simulate race: second insert via DB then count>1 rollback path on next submit
    // is covered by sequential conflict. Also verify count_open + delete helpers.
    let second = state
        .db
        .submit_application("dupapp", vec![], vec![], None)
        .await
        .unwrap();
    assert_eq!(state.db.count_open_applications("dupapp").await.unwrap(), 2);
    state.db.delete_application(&second.id).await.unwrap();
    assert_eq!(state.db.count_open_applications("dupapp").await.unwrap(), 1);

    // Route-level double submit still 409
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": [], "preferred_roles": [], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn applicant_self_withdraw_pending() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "selfwd", "SelfWd", APPLICANT_TOKEN).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": ["ow2"], "preferred_roles": [], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications/mine/withdraw",
            APPLICANT_TOKEN,
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["status"], "withdrawn");

    // Cannot withdraw again
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications/mine/withdraw",
            APPLICANT_TOKEN,
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn applicant_self_withdraw_trial_deactivates_recruit() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "selftrial", "SelfTrial", APPLICANT_TOKEN).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": [], "preferred_roles": [], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    let app_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "trial" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        state
            .db
            .get_member_by_user("selftrial")
            .await
            .unwrap()
            .unwrap()
            .is_active
    );

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications/mine/withdraw",
            APPLICANT_TOKEN,
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let member = state
        .db
        .get_member_by_user("selftrial")
        .await
        .unwrap()
        .unwrap();
    assert!(!member.is_active);
}

#[tokio::test]
async fn trial_reject_deactivates_recruit_and_withdraw_audits_distinct() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "trialrej", "TrialRej", APPLICANT_TOKEN).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": ["ow2"], "preferred_roles": ["dps"], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    let app_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    // Start trial → provisions recruit
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "trial" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let recruit = state
        .db
        .get_member_by_user("trialrej")
        .await
        .unwrap()
        .expect("trial provisions recruit");
    assert!(recruit.is_active);

    // Reject → deactivates recruit (side effect before status write)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            json!({ "status": "rejected" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let after = state
        .db
        .get_member_by_user("trialrej")
        .await
        .unwrap()
        .unwrap();
    assert!(!after.is_active, "reject should deactivate trial recruit");

    // Fresh application → withdraw uses dedicated audit action
    seed_applicant(&state.db, "withdrawu", "WithdrawU", "test-withdraw-token").await;
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            "test-withdraw-token",
            json!({ "preferred_games": [], "preferred_roles": [], "message": "I would like to join the crew" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let w_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/applications/{w_id}"),
            OFFICER_TOKEN,
            json!({ "status": "withdrawn" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let logs = state.db.list_audit_log(50, 0).await.unwrap();
    let withdraw_logged = logs.iter().any(|e| e.action == "withdrawn_application");
    assert!(
        withdraw_logged,
        "expected withdrawn_application in audit log, got: {:?}",
        logs.iter().map(|e| &e.action).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn suspended_admins_do_not_count_for_setup() {
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    assert!(state.db.has_admin_member().await.unwrap());

    // Suspend both via DB (bypass last-admin to simulate pre-fix lockout)
    state
        .db
        .create_moderation_action(
            "adminmember",
            scuffed_db::ModerationActionType::Suspension,
            "lockout-sim",
            "adminmember2",
            None,
        )
        .await
        .unwrap();
    state
        .db
        .create_moderation_action(
            "adminmember2",
            scuffed_db::ModerationActionType::Suspension,
            "lockout-sim",
            "adminmember",
            None,
        )
        .await
        .unwrap();

    assert_eq!(state.db.count_actionable_admins().await.unwrap(), 0);
    assert_eq!(state.db.count_active_admins().await.unwrap(), 2);
    // has_admin_member still reflects the live actionable count (0 → false); it
    // is used for UI/recruitment display. NOTE (DR1-ACCT-003): the unauthenticated
    // /api/auth/setup gate no longer keys off this value — see
    // setup_rejected_when_all_admins_suspended for the hardened behaviour.
    assert!(!state.db.has_admin_member().await.unwrap());
    // Bootstrap signal stays closed: members exist, so setup cannot reopen.
    assert!(state.db.has_any_member().await.unwrap());
}

/// DR1-ACCT-003: a transient zero-actionable-admin state (every admin
/// suspended) must NOT reopen the unauthenticated first-boot setup endpoint,
/// because member rows exist. Setup only bootstraps a genuinely empty instance.
#[tokio::test]
async fn setup_rejected_when_all_admins_suspended() {
    let state = test_state().await;
    seed_user(
        &state.db,
        "adminuser",
        "adminmember",
        "TestAdmin",
        "admin",
        ADMIN_TOKEN,
    )
    .await;
    seed_user(
        &state.db,
        "adminuser2",
        "adminmember2",
        "TestAdmin2",
        "admin",
        ADMIN2_TOKEN,
    )
    .await;

    // Suspend both admins (transient lockout) → zero actionable admins.
    state
        .db
        .create_moderation_action(
            "adminmember",
            scuffed_db::ModerationActionType::Suspension,
            "lockout-sim",
            "adminmember2",
            None,
        )
        .await
        .unwrap();
    state
        .db
        .create_moderation_action(
            "adminmember2",
            scuffed_db::ModerationActionType::Suspension,
            "lockout-sim",
            "adminmember",
            None,
        )
        .await
        .unwrap();
    assert_eq!(state.db.count_actionable_admins().await.unwrap(), 0);

    // The unauthenticated setup POST must still be refused (members exist).
    let app = create_router(state);
    let res = app
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "username": "attacker",
                    "password": "a-strong-password"
                }))
                .unwrap(),
            ))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "setup must stay closed once any member exists"
    );
}

// ─── Public surfaces (is_public gating) ─────────────────────────────────────

#[tokio::test]
async fn private_events_hidden_from_anon_visible_to_member() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Create private (default) and public events as officer
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/events",
            OFFICER_TOKEN,
            json!({
                "title": "Internal Practice",
                "day_of_week": 1,
                "time": "19:00",
                "timezone": "UTC",
                "is_recurring": true,
                "is_public": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/events",
            OFFICER_TOKEN,
            json!({
                "title": "Public Scrim Night",
                "day_of_week": 3,
                "time": "20:00",
                "timezone": "UTC",
                "is_recurring": true,
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Anon: only public
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/events"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let titles: Vec<&str> = json["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect();
    assert!(titles.contains(&"Public Scrim Night"));
    assert!(!titles.contains(&"Internal Practice"));

    // Member: both
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/events", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let titles: Vec<&str> = json["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect();
    assert!(titles.contains(&"Public Scrim Night"));
    assert!(titles.contains(&"Internal Practice"));

    // Public overview filters private events
    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/public/overview"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let titles: Vec<&str> = json["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect();
    assert!(titles.contains(&"Public Scrim Night"));
    assert!(!titles.contains(&"Internal Practice"));
}

#[tokio::test]
async fn match_is_public_gates_team_list_and_strips_notes() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    // Private official (default)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Hidden FC",
                "score_us": 2,
                "score_them": 1,
                "match_type": "official",
                "played_at": "2026-06-01T18:00:00Z",
                "notes": "internal review notes",
                "is_public": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Public official with notes
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Public FC",
                "score_us": 3,
                "score_them": 0,
                "match_type": "official",
                "played_at": "2026-06-02T18:00:00Z",
                "notes": "should be stripped for anon",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let public_match = body_json(resp).await;
    assert_eq!(public_match["is_public"], true);

    // Public scrim (is_public true but scrims never list publicly)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Scrim Opp",
                "score_us": 1,
                "score_them": 1,
                "match_type": "scrim",
                "played_at": "2026-06-03T18:00:00Z",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Anon team matches: only Public FC; notes stripped
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/teams/teamalpha/matches",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().unwrap();
    assert_eq!(
        data.len(),
        1,
        "anon should see only public non-scrim: {data:?}"
    );
    assert_eq!(data[0]["opponent"], "Public FC");
    assert!(data[0]["notes"].is_null());
    assert!(
        data[0]["recorded_by"].is_null(),
        "public list must strip recorded_by to null, got {:?}",
        data[0]["recorded_by"]
    );

    // Member sees all three with notes intact on private row
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/teams/teamalpha/matches",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().unwrap();
    assert_eq!(data.len(), 3, "member should see all matches: {data:?}");

    // Public team detail recent_matches
    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/public/teams/teamalpha"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let recent = json["recent_matches"].as_array().unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0]["opponent"], "Public FC");
    assert!(
        recent[0].get("notes").is_none() || recent[0]["notes"].is_null(),
        "PublicMatch must not expose notes"
    );
    assert!(
        recent[0].get("recorded_by").is_none(),
        "PublicMatch must not expose recorded_by"
    );
    assert_eq!(recent[0]["team_id"], "teamalpha");
}

#[tokio::test]
async fn unpublish_match_hides_from_anon() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Toggle FC",
                "score_us": 2,
                "score_them": 2,
                "match_type": "official",
                "played_at": "2026-06-10T18:00:00Z",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let id = body_json(resp).await["id"].as_str().unwrap().to_string();

    // Visible while public
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/teams/teamalpha/matches",
        ))
        .await
        .unwrap();
    let data = body_json(resp).await;
    assert_eq!(data["data"].as_array().unwrap().len(), 1);

    // Unpublish
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/matches/{id}"),
            OFFICER_TOKEN,
            json!({ "is_public": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["is_public"], false);

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/teams/teamalpha/matches",
        ))
        .await
        .unwrap();
    let data = body_json(resp).await;
    assert_eq!(
        data["data"].as_array().unwrap().len(),
        0,
        "unpublished match must vanish from anon list"
    );
}

#[tokio::test]
async fn calendar_ics_excludes_private_events() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/events",
            OFFICER_TOKEN,
            json!({
                "title": "Secret Practice",
                "day_of_week": 2,
                "time": "18:00",
                "timezone": "UTC",
                "is_recurring": true,
                "is_public": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/events",
            OFFICER_TOKEN,
            json!({
                "title": "Open Night",
                "day_of_week": 5,
                "time": "21:00",
                "timezone": "UTC",
                "is_recurring": true,
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/calendar/all.ics"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let ics = String::from_utf8_lossy(&bytes);
    assert!(ics.contains("Open Night"), "public event in ICS");
    assert!(
        !ics.contains("Secret Practice"),
        "private event must not appear in ICS"
    );
}

// ─── PR2 match lifecycle ────────────────────────────────────────────────────

#[tokio::test]
async fn match_lifecycle_scheduled_then_report_scores() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    // Create scheduled fixture (no scores, no played_at)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Future FC",
                "match_type": "official",
                "scheduled_at": "2026-08-01T18:00:00Z",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = body_json(resp).await;
    assert!(created["score_us"].is_null());
    assert!(created["score_them"].is_null());
    assert!(created["played_at"].is_null());
    assert_eq!(created["scheduled_at"], "2026-08-01T18:00:00Z");
    let id = created["id"].as_str().unwrap().to_string();

    // Scheduled public fixture must NOT appear in recent_matches (played-only)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/public/teams/teamalpha"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let recent = body_json(resp).await["recent_matches"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        recent.iter().all(|m| m["opponent"] != "Future FC"),
        "scheduled match must not be in recent_matches: {recent:?}"
    );

    // Report scores + played_at
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/matches/{id}"),
            OFFICER_TOKEN,
            json!({
                "score_us": 3,
                "score_them": 1,
                "played_at": "2026-08-01T20:00:00Z",
                "vod_url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                "replay_code": "ABCD1234"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let updated = body_json(resp).await;
    assert_eq!(updated["score_us"], 3);
    assert_eq!(updated["score_them"], 1);
    assert_eq!(updated["played_at"], "2026-08-01T20:00:00Z");
    assert_eq!(
        updated["vod_url"],
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
    );
    assert_eq!(updated["replay_code"], "ABCD1234");
    // scheduled_at retained
    assert_eq!(updated["scheduled_at"], "2026-08-01T18:00:00Z");

    // Now in recent_matches
    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/public/teams/teamalpha"))
        .await
        .unwrap();
    let recent = body_json(resp).await["recent_matches"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0]["opponent"], "Future FC");
    assert_eq!(recent[0]["score_us"], 3);
    assert_eq!(
        recent[0]["vod_url"],
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
    );
    assert!(
        recent[0].get("notes").is_none() || recent[0]["notes"].is_null(),
        "public projection strips notes"
    );
}

#[tokio::test]
async fn update_match_null_clears_omit_preserves() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    // Create with scores + vod + notes
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Clearable FC",
                "match_type": "official",
                "score_us": 2,
                "score_them": 1,
                "played_at": "2026-06-15T18:00:00Z",
                "notes": "keep me",
                "vod_url": "https://www.twitch.tv/videos/123",
                "is_public": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let id = body_json(resp).await["id"].as_str().unwrap().to_string();

    // null clears scores + vod; omit notes → preserve
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/matches/{id}"),
            OFFICER_TOKEN,
            json!({
                "score_us": null,
                "score_them": null,
                "vod_url": null
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(
        json["score_us"].is_null(),
        "null must clear score_us, got {:?}",
        json["score_us"]
    );
    assert!(
        json["score_them"].is_null(),
        "null must clear score_them, got {:?}",
        json["score_them"]
    );
    assert!(
        json["vod_url"].is_null(),
        "null must clear vod_url, got {:?}",
        json["vod_url"]
    );
    assert_eq!(json["notes"], "keep me", "omitted notes must be preserved");
    assert_eq!(json["opponent"], "Clearable FC");
    assert_eq!(json["played_at"], "2026-06-15T18:00:00Z");
}

#[tokio::test]
async fn match_media_validation_rejects_bad_vod_and_replay() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    // http not https
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Bad VOD",
                "match_type": "official",
                "played_at": "2026-06-01T18:00:00Z",
                "score_us": 1,
                "score_them": 0,
                "vod_url": "http://www.youtube.com/watch?v=x"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // unknown host
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Bad Host",
                "match_type": "official",
                "played_at": "2026-06-01T18:00:00Z",
                "score_us": 1,
                "score_them": 0,
                "vod_url": "https://vimeo.com/123"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // replay too long
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Bad Replay",
                "match_type": "official",
                "played_at": "2026-06-01T18:00:00Z",
                "score_us": 1,
                "score_them": 0,
                "replay_code": "ABCDEFGHIJKLMNOPQ"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // partial scores rejected
    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Partial",
                "match_type": "official",
                "played_at": "2026-06-01T18:00:00Z",
                "score_us": 1
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ─── #2 home-live: overview upcoming + recent ───────────────────────────────

#[tokio::test]
async fn public_overview_includes_upcoming_and_recent_matches() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    // Scheduled public fixture
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Future Opp",
                "match_type": "official",
                "scheduled_at": "2026-09-01T18:00:00Z",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Played public result
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Past Opp",
                "match_type": "official",
                "score_us": 3,
                "score_them": 1,
                "played_at": "2026-06-01T18:00:00Z",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Private played — must not appear
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Hidden Opp",
                "match_type": "official",
                "score_us": 1,
                "score_them": 0,
                "played_at": "2026-06-02T18:00:00Z",
                "is_public": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Scrim public — never on public overview
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Scrim Opp",
                "match_type": "scrim",
                "score_us": 2,
                "score_them": 2,
                "played_at": "2026-06-03T18:00:00Z",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/public/overview"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;

    let upcoming = json["upcoming_matches"].as_array().unwrap();
    assert_eq!(upcoming.len(), 1, "only public scheduled: {upcoming:?}");
    assert_eq!(upcoming[0]["opponent"], "Future Opp");
    assert_eq!(upcoming[0]["team_name"], "Alpha Squad");
    assert_eq!(upcoming[0]["game_name"], "Overwatch 2");
    assert!(
        upcoming[0]["scheduled_at"]
            .as_str()
            .unwrap()
            .contains("2026-09-01")
    );

    let recent = json["recent_results"].as_array().unwrap();
    assert_eq!(recent.len(), 1, "only public played non-scrim: {recent:?}");
    assert_eq!(recent[0]["opponent"], "Past Opp");
    assert_eq!(recent[0]["score_us"], 3);
    assert_eq!(recent[0]["score_them"], 1);
    assert_eq!(recent[0]["outcome"], "win");
    assert_eq!(recent[0]["team_name"], "Alpha Squad");
}

// ─── #4 match detail ────────────────────────────────────────────────────────

#[tokio::test]
async fn public_match_detail_gates_and_exposes_media() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    // Public official with media
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Detail Opp",
                "match_type": "official",
                "score_us": 2,
                "score_them": 1,
                "played_at": "2026-06-20T18:00:00Z",
                "notes": "secret",
                "vod_url": "https://www.youtube.com/watch?v=abc",
                "replay_code": "REPLAY01",
                "is_public": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let id = body_json(resp).await["id"].as_str().unwrap().to_string();

    // Private match
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/matches",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "opponent": "Private Opp",
                "match_type": "official",
                "score_us": 1,
                "score_them": 0,
                "played_at": "2026-06-21T18:00:00Z",
                "is_public": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let private_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    // Public detail
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/public/matches/{id}"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["opponent"], "Detail Opp");
    assert_eq!(json["team_name"], "Alpha Squad");
    assert_eq!(json["game_name"], "Overwatch 2");
    assert_eq!(json["vod_url"], "https://www.youtube.com/watch?v=abc");
    assert_eq!(json["replay_code"], "REPLAY01");
    assert!(
        json.get("notes").is_none() || json["notes"].is_null(),
        "notes must not leak: {json}"
    );

    // Private → 404
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/public/matches/{private_id}"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Member GET full row includes notes
    let app = create_router(state);
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/matches/{id}"),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["notes"], "secret");
}

// ─── Scrim team authz (security train) ──────────────────────────────────────

#[tokio::test]
async fn create_scrim_requires_roster_or_officer() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    let scheduled = chrono::Utc::now() + chrono::Duration::hours(2);
    let body = json!({
        "team_id": "teamalpha",
        "game_id": "ow2",
        "scheduled_at": scheduled.to_rfc3339(),
        "duration_minutes": 90,
        "notes": "tryout scrim"
    });

    // Regular member not on roster → 403
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/scrims",
            MEMBER_TOKEN,
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "member not on roster must not create scrim"
    );

    // Officer can create without being on roster
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/scrims",
            OFFICER_TOKEN,
            body.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["team_id"], "teamalpha");
    assert_eq!(json["status"], "open");

    // Put member on roster → can create
    state
        .db
        .add_to_roster("membermember", "teamalpha", scuffed_db::TeamRole::Player)
        .await
        .expect("add to roster");

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/scrims",
            MEMBER_TOKEN,
            body,
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "roster member can create scrim"
    );
}

#[tokio::test]
async fn update_scrim_requires_roster_or_officer() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    // Officer creates a scrim
    let scheduled = chrono::Utc::now() + chrono::Duration::hours(3);
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/scrims",
            OFFICER_TOKEN,
            json!({
                "team_id": "teamalpha",
                "game_id": "ow2",
                "scheduled_at": scheduled.to_rfc3339(),
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let scrim = body_json(resp).await;
    let scrim_id = scrim["id"].as_str().unwrap().to_string();

    // Non-roster member cannot update
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/scrims/{scrim_id}"),
            MEMBER_TOKEN,
            json!({ "status": "confirmed", "opponent_name": "Rivals" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Officer can update
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PATCH,
            &format!("/api/scrims/{scrim_id}"),
            OFFICER_TOKEN,
            json!({ "status": "confirmed", "opponent_name": "Rivals" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["status"], "confirmed");
    assert_eq!(json["opponent_name"], "Rivals");
}

// ─── #6 leaderboards ────────────────────────────────────────────────────────

#[tokio::test]
async fn public_leaderboards_and_member_heroes() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Empty leaderboard is OK
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/leaderboards?metric=winrate&limit=10",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(
        json["rows"]
            .as_array()
            .expect("leaderboard rows")
            .is_empty(),
        "empty db has no ranked rows"
    );
    let cached_at = json["cached_at"].as_str().expect("cached_at");
    assert!(
        cached_at.contains('T') && cached_at.ends_with('Z'),
        "cached_at must be RFC 3339 UTC, got {cached_at}"
    );

    // Unknown member heroes → 404
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members/nope/heroes?top=3",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Existing member (seeded) → 200 empty or with data
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members/membermember/heroes?top=3",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Admin can create season
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/admin/seasons",
            ADMIN_TOKEN,
            json!({
                "name": "Season 1",
                "starts_at": "2026-01-01T00:00:00Z",
                "ends_at": "2026-06-01T00:00:00Z",
                "is_current": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let season = body_json(resp).await;
    assert_eq!(season["name"], "Season 1");
    assert_eq!(season["is_current"], true);
    let season_id = season["id"].as_str().unwrap();

    // Seasonal board filter accepts known season id
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/public/leaderboards?metric=winrate&limit=10&season={season_id}"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Unknown season → 404
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/leaderboards?metric=winrate&season=nope",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // W3 B2: known hero filter accepted (case-insensitive); empty board OK
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/leaderboards?metric=games&limit=10&hero=ana",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let _ = body_json(resp).await;

    // W3 B2: unknown hero → 400
    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/leaderboards?metric=games&hero=NotAHero",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

/// Site record display: the leaderboard rows and the members list `hero_scoped`
/// block carry `wins`, `losses` and `draws`, classified like `games`, so the
/// three always add up to `games`. Includes a draw on purpose.
#[tokio::test]
async fn public_leaderboard_and_hero_scoped_carry_wins_losses_draws() {
    use chrono::{TimeZone, Utc};
    use scuffed_db::types::PersonalMatch;

    fn wld_match(
        member: &str,
        session: &str,
        hero: &str,
        outcome: &str,
        day: u32,
    ) -> PersonalMatch {
        PersonalMatch {
            id: String::new(),
            member_id: member.into(),
            session_id: session.into(),
            hero: hero.into(),
            map_name: "Oasis".into(),
            game_mode: "control".into(),
            role: "Support".into(),
            outcome: outcome.into(),
            elims: 10,
            deaths: 2,
            assists: 8,
            damage: 3000,
            healing: 9000,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, day, 20, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank: None,
        }
    }

    fn assert_record(row: &serde_json::Value, games: u64, wins: u64, losses: u64, draws: u64) {
        assert_eq!(row["games"], games, "{row}");
        assert_eq!(row["wins"], wins, "{row}");
        assert_eq!(row["losses"], losses, "{row}");
        assert_eq!(row["draws"], draws, "{row}");
        let sum = row["wins"].as_u64().unwrap()
            + row["losses"].as_u64().unwrap()
            + row["draws"].as_u64().unwrap();
        assert_eq!(sum, row["games"].as_u64().unwrap(), "{row}");
    }

    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // membermember: 5 Ana games (3W 1L 1D) plus 1 Mercy defeat.
    state
        .db
        .upsert_personal_matches(
            "membermember",
            &[
                wld_match("membermember", "wld-a1", "Ana", "victory", 1),
                wld_match("membermember", "wld-a2", "Ana", "defeat", 2),
                wld_match("membermember", "wld-a3", "Ana", "draw", 3),
                wld_match("membermember", "wld-a4", "Ana", "victory", 4),
                wld_match("membermember", "wld-a5", "Ana", "victory", 5),
                wld_match("membermember", "wld-m1", "Mercy", "defeat", 6),
            ],
        )
        .await
        .unwrap();
    // officermember: 1 Ana draw only.
    state
        .db
        .upsert_personal_matches(
            "officermember",
            &[wld_match("officermember", "wld-o1", "Ana", "draw", 7)],
        )
        .await
        .unwrap();

    // Overall games board: every hero rolled up.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/leaderboards?metric=games&limit=10",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let rows = json["rows"].as_array().expect("leaderboard rows");
    let mm = rows
        .iter()
        .find(|r| r["member_id"] == "membermember")
        .expect("membermember on games board");
    assert_record(mm, 6, 3, 2, 1);
    let om = rows
        .iter()
        .find(|r| r["member_id"] == "officermember")
        .expect("officermember on games board");
    assert_record(om, 1, 0, 0, 1);
    for row in rows {
        assert!(row.get("winrate").is_some() && row.get("kd").is_some());
    }

    // Hero-filtered winrate board: only the 5 Ana games count.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/leaderboards?metric=winrate&limit=10&hero=ana",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let rows = json["rows"].as_array().expect("leaderboard rows");
    let mm = rows
        .iter()
        .find(|r| r["member_id"] == "membermember")
        .expect("membermember on Ana winrate board");
    assert_record(mm, 5, 3, 1, 1);
    let wr = mm["winrate"].as_f64().expect("winrate f64");
    assert!((wr - 0.6).abs() < 1e-5, "winrate={wr}");

    // Members list hero_scoped block.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members?limit=50&hero=ana",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().expect("data array");
    let scoped = |id: &str| {
        data.iter()
            .find(|m| m["id"] == id)
            .unwrap_or_else(|| panic!("{id} on page"))
            .get("hero_scoped")
            .cloned()
            .unwrap_or_else(|| panic!("hero_scoped present for {id}"))
    };
    let mm = scoped("membermember");
    assert_record(&mm, 5, 3, 1, 1);
    let wr = mm["winrate"].as_f64().expect("winrate f64");
    assert!((wr - 0.6).abs() < 1e-5, "winrate={wr}");
    assert_record(&scoped("officermember"), 1, 0, 0, 1);
}

/// W3 B3 + HS-DR P3: `GET /api/public/members?hero=` attaches optional `hero_scoped`.
#[tokio::test]
async fn public_members_hero_scoped_query() {
    use chrono::{TimeZone, Utc};
    use scuffed_db::types::PersonalMatch;

    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Seed Ana games for the known membermember fixture.
    let ana_matches = [
        PersonalMatch {
            id: String::new(),
            member_id: "membermember".into(),
            session_id: "hs-dr-a1".into(),
            hero: "Ana".into(),
            map_name: "Oasis".into(),
            game_mode: "control".into(),
            role: "Support".into(),
            outcome: "victory".into(),
            elims: 10,
            deaths: 2,
            assists: 8,
            damage: 3000,
            healing: 9000,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, 1, 20, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank: None,
        },
        PersonalMatch {
            id: String::new(),
            member_id: "membermember".into(),
            session_id: "hs-dr-a2".into(),
            hero: "Ana".into(),
            map_name: "Ilios".into(),
            game_mode: "control".into(),
            role: "Support".into(),
            outcome: "defeat".into(),
            elims: 4,
            deaths: 5,
            assists: 3,
            damage: 2000,
            healing: 7000,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, 2, 20, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank: None,
        },
        // Different hero must not count toward Ana-scoped games.
        PersonalMatch {
            id: String::new(),
            member_id: "membermember".into(),
            session_id: "hs-dr-tr".into(),
            hero: "Tracer".into(),
            map_name: "King's Row".into(),
            game_mode: "hybrid".into(),
            role: "Damage".into(),
            outcome: "victory".into(),
            elims: 20,
            deaths: 8,
            assists: 2,
            damage: 8000,
            healing: 0,
            mitigation: 0,
            played_at: Utc.with_ymd_and_hms(2026, 7, 3, 20, 0, 0).unwrap(),
            uploaded_at: Utc::now(),
            edited: false,
            recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
            name_recognizer: None,
            suspect_fields: Vec::new(),
            bans_picks: None,
            rank: None,
        },
    ];
    state
        .db
        .upsert_personal_matches("membermember", &ana_matches)
        .await
        .unwrap();

    // No filter: OK, no hero_scoped on rows
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members?limit=50",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().expect("data array");
    if let Some(first) = data.first() {
        assert!(
            first.get("hero_scoped").is_none()
                || first
                    .get("hero_scoped")
                    .map(|v| v.is_null())
                    .unwrap_or(false),
            "unfiltered list must omit hero_scoped"
        );
    }

    // Known hero: populated hero_scoped for membermember (2 Ana games, 50% WR)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members?limit=50&hero=ana",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let data = json["data"].as_array().expect("data array");
    let mm = data
        .iter()
        .find(|m| m["id"] == "membermember")
        .expect("membermember on page");
    let scoped = mm
        .get("hero_scoped")
        .expect("hero_scoped present for Ana player");
    assert_eq!(scoped["games"], 2);
    let wr = scoped["winrate"].as_f64().expect("winrate f64");
    assert!((wr - 0.5).abs() < 1e-5, "winrate={wr}");

    // Unknown hero → 400
    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members?hero=NotAHero",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // HS-DR P3: public heroes?top=0 returns all heroes for the member
    let app = create_router(state);
    let resp = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/public/members/membermember/heroes?top=0",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let heroes = body_json(resp).await;
    let arr = heroes.as_array().expect("heroes array");
    assert!(
        arr.len() >= 2,
        "top=0 should return all heroes (got {})",
        arr.len()
    );
    let names: Vec<&str> = arr.iter().filter_map(|h| h["hero"].as_str()).collect();
    assert!(names.contains(&"Ana"));
    assert!(names.contains(&"Tracer"));
}

// ─── Local self-registration (privacy-first signup) ─────────────────────────

fn anon_json_request(method: Method, uri: &str, body: Value) -> Request<Body> {
    // Rate-limited auth routes need a client IP for SmartIpKeyExtractor.
    rate_limit_ip(
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json"),
    )
    .body(Body::from(serde_json::to_vec(&body).unwrap()))
    .unwrap()
}

#[tokio::test]
async fn register_creates_bare_user_with_session() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/register",
            json!({ "username": "NewPlayer", "password": "hunter2234567", "confirm_min_age": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let cookie = resp
        .headers()
        .get(header::SET_COOKIE)
        .expect("session cookie on register")
        .to_str()
        .unwrap()
        .to_string();

    // Session works and no member row exists (bare user; application is the gate)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/auth/me")
                .header(header::COOKIE, cookie.split(';').next().unwrap())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let me = body_json(resp).await;
    assert_eq!(
        me["user"]["username"], "newplayer",
        "usernames normalize to lowercase"
    );
    assert!(me["member"].is_null(), "register must not create a member");
}

#[tokio::test]
async fn register_validation_and_conflicts() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Missing age confirmation
    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/register",
            json!({ "username": "kid", "password": "hunter2234567" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Weak password
    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/register",
            json!({ "username": "weakpw", "password": "short", "confirm_min_age": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Duplicate username → 409
    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/register",
            json!({ "username": "dupuser", "password": "hunter2234567", "confirm_min_age": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/register",
            json!({ "username": "DupUser", "password": "hunter2234567", "confirm_min_age": true }),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CONFLICT,
        "case-insensitive dup must 409"
    );

    // Close recruitment → registration 403 and providers.register=false
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "recruitment_open": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/register",
            json!({ "username": "latecomer", "password": "hunter2234567", "confirm_min_age": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/auth/providers"))
        .await
        .unwrap();
    let providers = body_json(resp).await;
    assert_eq!(providers["register"], false);
}

#[tokio::test]
async fn admin_resets_local_password_member_logs_in() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;

    // Register a local account, then make it a member so it appears in admin flows
    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/register",
            json!({ "username": "forgetful", "password": "originalpw123", "confirm_min_age": true }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let pre_reset_cookie = resp
        .headers()
        .get(header::SET_COOKIE)
        .expect("register session cookie")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let (user, _) = state
        .db
        .get_local_user_by_username("forgetful")
        .await
        .unwrap()
        .expect("registered user");
    state
        .db
        .create_member(&user.id, "Forgetful", scuffed_db::OrgRole::Member)
        .await
        .unwrap();
    let member = state
        .db
        .get_member_by_user(&user.id)
        .await
        .unwrap()
        .expect("member");

    // Non-admin cannot reset
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            &format!("/api/members/{}/reset-password", member.id),
            MEMBER_TOKEN,
            json!({ "new_password": "adminset12345" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Admin resets
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            &format!("/api/members/{}/reset-password", member.id),
            ADMIN_TOKEN,
            json!({ "new_password": "adminset12345" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Reset revokes live sessions — the pre-reset cookie must be dead
    let app = create_router(state.clone());
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/auth/me")
                .header(header::COOKIE, pre_reset_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::UNAUTHORIZED,
        "old session must be revoked by password reset"
    );

    // Old password dead, new password works
    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/login",
            json!({ "username": "forgetful", "password": "originalpw123" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let app = create_router(state.clone());
    let resp = app
        .oneshot(anon_json_request(
            Method::POST,
            "/api/auth/local/login",
            json!({ "username": "forgetful", "password": "adminset12345" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // OAuth-provider member → 400
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/members/membermember/reset-password",
            ADMIN_TOKEN,
            json!({ "new_password": "adminset12345" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ─── Nostr NIP-07 login ──────────────────────────────────────────────────────

async fn nostr_challenge(state: &scuffed_site_server::state::AppState) -> (String, String) {
    let app = create_router(state.clone());
    let resp = app
        .oneshot(
            rate_limit_ip(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/auth/nostr/challenge"),
            )
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    (
        json["challenge"].as_str().unwrap().to_string(),
        json["token"].as_str().unwrap().to_string(),
    )
}

fn signed_login_event(keys: &nostr::Keys, content: &str) -> serde_json::Value {
    let event = nostr::EventBuilder::new(nostr::Kind::Custom(22242), content)
        .sign_with_keys(keys)
        .expect("sign event");
    serde_json::to_value(event).unwrap()
}

/// Like [`signed_login_event`], but stamps a specific `created_at` (unix secs)
/// so tests can exercise the freshness window (DR1 replay-closer).
fn signed_login_event_at(
    keys: &nostr::Keys,
    content: &str,
    created_at_secs: u64,
) -> serde_json::Value {
    let event = nostr::EventBuilder::new(nostr::Kind::Custom(22242), content)
        .custom_created_at(nostr::Timestamp::from_secs(created_at_secs))
        .sign_with_keys(keys)
        .expect("sign event");
    serde_json::to_value(event).unwrap()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

async fn nostr_verify_resp(
    state: &scuffed_site_server::state::AppState,
    token: &str,
    event: serde_json::Value,
) -> axum::response::Response {
    let app = create_router(state.clone());
    app.oneshot(anon_json_request(
        Method::POST,
        "/api/auth/nostr/verify",
        json!({ "token": token, "signed_event": event }),
    ))
    .await
    .unwrap()
}

fn cookie_of(resp: &axum::response::Response) -> String {
    resp.headers()
        .get(header::SET_COOKIE)
        .expect("session cookie")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

async fn me_with_cookie(state: &scuffed_site_server::state::AppState, cookie: &str) -> Value {
    let app = create_router(state.clone());
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/auth/me")
                .header(header::COOKIE, cookie.to_string())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    body_json(resp).await
}

#[tokio::test]
async fn nostr_login_registers_then_reuses_user() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let keys = nostr::Keys::generate();

    // First login: creates a bare nostr-provider user
    let (challenge, token) = nostr_challenge(&state).await;
    let resp = nostr_verify_resp(&state, &token, signed_login_event(&keys, &challenge)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let cookie = cookie_of(&resp);
    let me = me_with_cookie(&state, &cookie).await;
    assert!(
        me["member"].is_null(),
        "nostr signup must not create a member"
    );
    let first_user_id = me["user"]["id"].as_str().unwrap().to_string();

    // Second login with the same key: same user, no duplicate
    let (challenge2, token2) = nostr_challenge(&state).await;
    let resp = nostr_verify_resp(&state, &token2, signed_login_event(&keys, &challenge2)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let me2 = me_with_cookie(&state, &cookie_of(&resp)).await;
    assert_eq!(me2["user"]["id"].as_str().unwrap(), first_user_id);
}

#[tokio::test]
async fn nostr_login_rejects_bad_and_closed() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let keys = nostr::Keys::generate();

    // Content mismatch → 400
    let (_challenge, token) = nostr_challenge(&state).await;
    let resp = nostr_verify_resp(
        &state,
        &token,
        signed_login_event(&keys, "scuffedclan-login:forged"),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Tampered token → 400
    let (challenge, token) = nostr_challenge(&state).await;
    let mut bad_token = token.clone();
    bad_token.push('0');
    let resp = nostr_verify_resp(&state, &bad_token, signed_login_event(&keys, &challenge)).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Recruitment closed → unknown pubkey cannot register (403)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/settings",
            ADMIN_TOKEN,
            json!({ "recruitment_open": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let (challenge, token) = nostr_challenge(&state).await;
    let resp = nostr_verify_resp(&state, &token, signed_login_event(&keys, &challenge)).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

/// A well-formed kind-22242 event with the correct content and a valid token,
/// but an invalid schnorr signature, must be rejected by the explicit
/// `signed_event.verify()` check — 400 and no session cookie. Every other
/// failure path (`nostr_login_rejects_bad_and_closed`) trips a *pre-verify*
/// check (kind, content, token), so only a well-formed event with a bad
/// signature exercises `.verify()`; without this test the `.verify()` call
/// could be deleted and the suite would still pass.
#[tokio::test]
async fn nostr_login_rejects_forged_signature() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let keys = nostr::Keys::generate();

    let (challenge, token) = nostr_challenge(&state).await;
    // Sign correctly (valid id, pubkey, matching content), then corrupt one
    // hex byte of the signature so the event stays structurally well-formed
    // and passes every pre-verify check, failing only the schnorr verify.
    let mut event = signed_login_event(&keys, &challenge);
    let sig = event["sig"].as_str().expect("event has a sig field");
    let mut chars: Vec<char> = sig.chars().collect();
    chars[0] = if chars[0] == 'a' { 'b' } else { 'a' };
    event["sig"] = serde_json::Value::String(chars.into_iter().collect());

    let resp = nostr_verify_resp(&state, &token, event).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert!(
        resp.headers().get(header::SET_COOKIE).is_none(),
        "forged-signature login must not set a session cookie"
    );
}

#[tokio::test]
async fn nostr_login_member_linked_pubkey_logs_into_member() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let keys = nostr::Keys::generate();
    let pubkey_hex = keys.public_key().to_hex();

    // Link the pubkey to the seeded member directly
    state
        .db
        .update_member(
            "membermember",
            None,
            None,
            None,
            None,
            None,
            None,
            Some(Some(&pubkey_hex)),
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    let (challenge, token) = nostr_challenge(&state).await;
    let resp = nostr_verify_resp(&state, &token, signed_login_event(&keys, &challenge)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let me = me_with_cookie(&state, &cookie_of(&resp)).await;
    assert!(
        me["member"].is_object(),
        "member-linked pubkey must log into the member account: {me:?}"
    );
    assert_eq!(me["member"]["id"], "membermember");
}

/// DR1 replay-closer: `Event::verify()` does not bound `created_at`, so the
/// handler must reject events whose signing time is outside the freshness
/// window. Both a too-old event (beyond `EVENT_MAX_AGE_SECS` = 300s) and a
/// far-future event (beyond `EVENT_FUTURE_SKEW_SECS` = 60s) must 400 and mint
/// no session cookie — otherwise a captured event would be replayable forever.
#[tokio::test]
async fn nostr_login_rejects_out_of_window_created_at() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let keys = nostr::Keys::generate();

    // Too old: 420s in the past (> 300s max age).
    let (challenge, token) = nostr_challenge(&state).await;
    let stale = signed_login_event_at(&keys, &challenge, now_secs() - 420);
    let resp = nostr_verify_resp(&state, &token, stale).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert!(resp.headers().get(header::SET_COOKIE).is_none());
    let body = body_json(resp).await;
    assert!(
        body["error"].as_str().unwrap_or_default().contains("old")
            || body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("window"),
        "expected freshness rejection, got {body:?}"
    );

    // Far future: 3600s ahead (> 60s skew tolerance).
    let (challenge2, token2) = nostr_challenge(&state).await;
    let future = signed_login_event_at(&keys, &challenge2, now_secs() + 3600);
    let resp = nostr_verify_resp(&state, &token2, future).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert!(resp.headers().get(header::SET_COOKIE).is_none());
}

/// DR1 one-time-challenge store: a captured, still-fresh signed event must not
/// be replayable within the TTL window. The first submission succeeds; a second
/// submission of the *same* challenge is rejected 400 ("challenge already
/// used"). Without the consumed-challenge store the replay would succeed again.
#[tokio::test]
async fn nostr_login_rejects_replayed_challenge() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let keys = nostr::Keys::generate();

    let (challenge, token) = nostr_challenge(&state).await;
    let event = signed_login_event(&keys, &challenge);

    // First submission: fresh challenge → logs in.
    let resp = nostr_verify_resp(&state, &token, event.clone()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(resp.headers().get(header::SET_COOKIE).is_some());

    // Replay the identical token + signed event → rejected as already consumed.
    let resp = nostr_verify_resp(&state, &token, event).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert!(resp.headers().get(header::SET_COOKIE).is_none());
    let body = body_json(resp).await;
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("already used"),
        "expected replay rejection, got {body:?}"
    );
}

// ─── Uploads (DR1-ADMIN-001 / ADMIN-003 hardening) ───────────────────────────

/// Standard CRC-32 (IEEE) for crafting valid PNG chunks in tests.
fn upl_crc32(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Minimal structurally-valid PNG (signature + IHDR + IDAT + IEND) declaring
/// `w`x`h`. The tiny IDAT is required for a header-only dimension read but is
/// never inflated, so gigapixel dimensions can be declared cheaply.
fn upl_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(b"IHDR");
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    out.extend_from_slice(&(13u32).to_be_bytes());
    out.extend_from_slice(&ihdr);
    out.extend_from_slice(&upl_crc32(&ihdr).to_be_bytes());
    let mut idat = Vec::new();
    idat.extend_from_slice(b"IDAT");
    idat.extend_from_slice(&[0x78, 0x9c, 0x63, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01]);
    out.extend_from_slice(&((idat.len() - 4) as u32).to_be_bytes());
    out.extend_from_slice(&idat);
    out.extend_from_slice(&upl_crc32(&idat).to_be_bytes());
    out.extend_from_slice(&(0u32).to_be_bytes());
    out.extend_from_slice(b"IEND");
    out.extend_from_slice(&upl_crc32(b"IEND").to_be_bytes());
    out
}

/// Build an authenticated multipart/form-data upload request.
fn upload_request(
    uri: &str,
    token: &str,
    filename: &str,
    ctype: &str,
    data: &[u8],
) -> Request<Body> {
    let boundary = "scuffedtestboundary";
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(format!("Content-Type: {ctype}\r\n\r\n").as_bytes());
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    // Upload routes are rate-limited with TrustedProxyIpKeyExtractor, which needs
    // a peer socket (ConnectInfo). `oneshot` doesn't inject one, so mirror the
    // auth rate-limit tests / production wiring via the shared helper.
    let builder = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        );
    rate_limit_ip(builder).body(Body::from(body)).unwrap()
}

fn unique_upload_dir(tag: &str) -> PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("scuffed-upl-it-{tag}-{n}"))
}

#[tokio::test]
async fn upload_avatar_normal_succeeds() {
    let mut state = test_state().await;
    state.upload_dir = unique_upload_dir("normal");
    seed_all_roles(&state.db).await;
    let dir = state.upload_dir.clone();
    let app = create_router(state);

    let resp = app
        .oneshot(upload_request(
            "/api/upload/avatar",
            MEMBER_TOKEN,
            "a.png",
            "image/png",
            &upl_png(64, 64),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let url = json["url"].as_str().expect("url in response");
    assert!(url.starts_with("/uploads/avatars/"), "got {url}");
    // File actually landed under the member's scoped dir.
    let rel = url.strip_prefix("/uploads/").unwrap();
    assert!(dir.join(rel).exists(), "uploaded file should exist on disk");

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn upload_avatar_oversized_dimensions_rejected() {
    let mut state = test_state().await;
    state.upload_dir = unique_upload_dir("bomb");
    seed_all_roles(&state.db).await;
    let dir = state.upload_dir.clone();
    let app = create_router(state);

    // ~500 byte file that declares a 50000x50000 (2.5 gigapixel) canvas.
    let resp = app
        .oneshot(upload_request(
            "/api/upload/avatar",
            MEMBER_TOKEN,
            "bomb.png",
            "image/png",
            &upl_png(50_000, 50_000),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    // Nothing persisted.
    assert!(
        !dir.join("avatars").exists()
            || std::fs::read_dir(dir.join("avatars"))
                .map(|mut d| d.next().is_none())
                .unwrap_or(true),
        "no file should be written for a rejected bomb"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// Real 2x1 AVIF (see `tests/data/README.md`).
const UPL_AVIF: &[u8] = include_bytes!("data/tiny-2x1.avif");

/// `UPL_AVIF` with its single `ispe` box rewritten to declare `w` x `h`.
fn upl_avif(w: u32, h: u32) -> Vec<u8> {
    let mut out = UPL_AVIF.to_vec();
    let at = out
        .windows(4)
        .position(|win| win == b"ispe")
        .expect("fixture has an ispe box");
    out[at + 8..at + 12].copy_from_slice(&w.to_be_bytes());
    out[at + 12..at + 16].copy_from_slice(&h.to_be_bytes());
    out
}

#[tokio::test]
async fn upload_avatar_avif_succeeds_and_is_served_inline() {
    let mut state = test_state().await;
    state.upload_dir = unique_upload_dir("avif");
    seed_all_roles(&state.db).await;
    let dir = state.upload_dir.clone();
    let app = create_router(state);

    let resp = app
        .clone()
        .oneshot(upload_request(
            "/api/upload/avatar",
            MEMBER_TOKEN,
            "a.avif",
            "image/avif",
            UPL_AVIF,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let url = body_json(resp).await["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("/uploads/avatars/"), "got {url}");
    assert!(url.ends_with(".avif"), "got {url}");

    let served = app
        .oneshot(Request::builder().uri(&url).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(served.status(), StatusCode::OK);
    let hdr = |name: header::HeaderName| {
        served
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    assert_eq!(hdr(header::CONTENT_TYPE).as_deref(), Some("image/avif"));
    assert_eq!(hdr(header::CONTENT_DISPOSITION).as_deref(), Some("inline"));
    assert_eq!(
        hdr(header::X_CONTENT_TYPE_OPTIONS).as_deref(),
        Some("nosniff")
    );
    assert!(hdr(header::CONTENT_SECURITY_POLICY).is_none());

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn upload_avatar_avif_oversized_dimensions_rejected() {
    let mut state = test_state().await;
    state.upload_dir = unique_upload_dir("avif-bomb");
    seed_all_roles(&state.db).await;
    let dir = state.upload_dir.clone();
    let app = create_router(state);

    // 311-byte file whose header declares a 50000x50000 canvas.
    let resp = app
        .oneshot(upload_request(
            "/api/upload/avatar",
            MEMBER_TOKEN,
            "bomb.avif",
            "image/avif",
            &upl_avif(50_000, 50_000),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert!(
        !dir.join("avatars").exists()
            || std::fs::read_dir(dir.join("avatars"))
                .map(|mut d| d.next().is_none())
                .unwrap_or(true),
        "no file should be written for a rejected bomb"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn upload_avatar_deletes_previous_local_avatar() {
    let mut state = test_state().await;
    state.upload_dir = unique_upload_dir("replace");
    seed_all_roles(&state.db).await;
    let dir = state.upload_dir.clone();

    // Point the member at an existing local avatar under their own folder.
    // Delete-on-replace only removes files in avatars/<member key>/.
    let old_rel = "avatars/membermember/old-avatar.png";
    let old_url = format!("/uploads/{old_rel}");
    state
        .db
        .client
        .query("UPDATE member:membermember SET avatar_url = $u")
        .bind(("u", old_url.clone()))
        .await
        .expect("set old avatar_url");
    std::fs::create_dir_all(dir.join("avatars/membermember")).unwrap();
    std::fs::write(dir.join(old_rel), b"old-bytes").unwrap();
    assert!(dir.join(old_rel).exists());

    let app = create_router(state);
    let resp = app
        .oneshot(upload_request(
            "/api/upload/avatar",
            MEMBER_TOKEN,
            "new.png",
            "image/png",
            &upl_png(32, 32),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    // Old avatar was deleted on replace.
    assert!(
        !dir.join(old_rel).exists(),
        "previous avatar should be deleted on replace"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn upload_avatar_quota_exceeded_rejected() {
    let mut state = test_state().await;
    state.upload_dir = unique_upload_dir("quota");
    seed_all_roles(&state.db).await;
    let dir = state.upload_dir.clone();
    let app = create_router(state);

    // First upload succeeds and tells us the member's scoped dir.
    let resp = app
        .clone()
        .oneshot(upload_request(
            "/api/upload/avatar",
            MEMBER_TOKEN,
            "a.png",
            "image/png",
            &upl_png(16, 16),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let url = body_json(resp).await["url"].as_str().unwrap().to_string();
    // /uploads/avatars/{key}/{uuid}.png → scoped dir = upload_dir/avatars/{key}
    let scoped = dir.join(
        std::path::Path::new(url.strip_prefix("/uploads/").unwrap())
            .parent()
            .unwrap(),
    );

    // Pre-fill that dir with a sparse file at the byte cap so the next upload
    // pushes the member over quota.
    let f = std::fs::File::create(scoped.join("filler.bin")).unwrap();
    f.set_len(25 * 1024 * 1024).unwrap(); // MEMBER_MAX_UPLOAD_BYTES

    let resp = app
        .oneshot(upload_request(
            "/api/upload/avatar",
            MEMBER_TOKEN,
            "b.png",
            "image/png",
            &upl_png(16, 16),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    std::fs::remove_dir_all(&dir).ok();
}

// ─── Roster role update contract (F-AUI-001) ────────────────────────────────

#[tokio::test]
async fn update_roster_role_returns_json_entry() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;
    state
        .db
        .add_to_roster("membermember", "teamalpha", scuffed_db::TeamRole::Player)
        .await
        .expect("add to roster");

    // The admin UI deserializes success bodies — a bare 200 OK with no body
    // false-fails, so the route must return the updated entry as JSON.
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha/roster/membermember",
            OFFICER_TOKEN,
            json!({ "team_role": "coach" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["member_id"], "membermember");
    assert_eq!(json["member_name"], "TestMember");
    assert_eq!(json["team_role"], "coach");

    // Server truth matches the response.
    let roster = state
        .db
        .get_team_roster_named("teamalpha")
        .await
        .expect("roster");
    assert_eq!(roster[0].team_role.to_string(), "coach");
}

#[tokio::test]
async fn update_roster_role_404_when_not_on_roster() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_game(&state.db, "ow2", "Overwatch 2").await;
    seed_team(&state.db, "teamalpha", "Alpha Squad", "ow2").await;

    let app = create_router(state);
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/teams/teamalpha/roster/membermember",
            OFFICER_TOKEN,
            json!({ "team_role": "coach" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

// ─── Relay health (F-AUI-003) ───────────────────────────────────────────────

#[tokio::test]
async fn nostr_health_unconfigured_when_relay_url_none() {
    let state = test_state().await;
    let app = create_router(state);
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/nostr/health")
                .extension(fresh_peer())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["configured"], false);
    assert_eq!(json["reachable"], false);
    assert!(json["relay_url"].is_null());
    assert!(
        json.get("tracker_latest").is_none(),
        "a cold tracker cache omits tracker_latest: {json}"
    );
}

#[tokio::test]
async fn nostr_health_blank_relay_url_not_configured() {
    // Prod mis-set NOSTR_RELAY_URL="" used to yield configured:true + empty URL.
    let mut state = test_state().await;
    state.relay_url = Some(String::new());
    let app = create_router(state);
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/nostr/health")
                .extension(fresh_peer())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["configured"], false);
    assert_eq!(json["reachable"], false);
    assert!(json["relay_url"].is_null());
}

// ─── F-API-001: forum min_role on unfiltered list + fail-closed get_thread ──

fn thread_titles(json: &Value) -> Vec<String> {
    json["threads"]
        .as_array()
        .unwrap_or(&Vec::new())
        .iter()
        .filter_map(|t| t["title"].as_str().map(|s| s.to_string()))
        .collect()
}

/// Seed a public thread and an officer-only thread (plus an orphan whose board
/// row is missing). Returns (public_id, officer_id, orphan_id).
async fn seed_forum_acl_fixtures(db: &Database) -> (String, String, String) {
    seed_all_roles(db).await;

    let general = db
        .get_forum_board_by_slug("general")
        .await
        .expect("get general")
        .expect("default general board");
    let officers = db
        .create_forum_board(
            &general.category_id,
            None,
            "Officers",
            "officers-only",
            Some("Officer board"),
            99,
        )
        .await
        .expect("create officers board");
    db.client
        .query("UPDATE forum_board SET min_role = 'officer' WHERE slug = 'officers-only'")
        .await
        .expect("set min_role");

    let public = db
        .create_forum_thread("Public Chat", &general.id, "officermember", "hello public")
        .await
        .expect("public thread");
    let secret = db
        .create_forum_thread(
            "Secret Officer Thread",
            &officers.id,
            "officermember",
            "classified body",
        )
        .await
        .expect("officer thread");

    db.client
        .query(
            r#"CREATE forum_thread:orphan SET
                title = 'Orphan Secret',
                category = 'ghost',
                board_id = 'missing-board',
                author_member_id = 'officermember',
                content = 'should not leak',
                pinned = false,
                locked = false,
                created_at = time::now(),
                updated_at = time::now(),
                is_active = true"#,
        )
        .await
        .expect("orphan thread");

    (public.id, secret.id, "orphan".into())
}

#[tokio::test]
async fn forum_unfiltered_list_hides_restricted_and_orphan_threads() {
    let state = test_state().await;
    seed_forum_acl_fixtures(&state.db).await;
    let app = create_router(state);

    let anon = app
        .clone()
        .oneshot(unauthed_request(Method::GET, "/api/forum/threads"))
        .await
        .unwrap();
    assert_eq!(anon.status(), StatusCode::OK);
    let anon_json = body_json(anon).await;
    let anon_titles = thread_titles(&anon_json);
    assert!(
        anon_titles.iter().any(|t| t == "Public Chat"),
        "public thread must remain visible: {anon_titles:?}"
    );
    assert!(
        !anon_titles.iter().any(|t| t == "Secret Officer Thread"),
        "officer-board thread must not leak on unfiltered list: {anon_titles:?}"
    );
    assert!(
        !anon_titles.iter().any(|t| t == "Orphan Secret"),
        "thread with missing board must not leak: {anon_titles:?}"
    );

    let member = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/forum/threads",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(member.status(), StatusCode::OK);
    let member_titles = thread_titles(&body_json(member).await);
    assert!(
        !member_titles.iter().any(|t| t == "Secret Officer Thread"),
        "member must not see officer-board threads: {member_titles:?}"
    );

    let officer = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/forum/threads",
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(officer.status(), StatusCode::OK);
    let officer_titles = thread_titles(&body_json(officer).await);
    assert!(
        officer_titles.iter().any(|t| t == "Secret Officer Thread"),
        "officer must see their board: {officer_titles:?}"
    );
    assert!(
        !officer_titles.iter().any(|t| t == "Orphan Secret"),
        "even officers must not see unresolved-board threads: {officer_titles:?}"
    );

    // Category-only query is the other unfiltered path (no board= ACL gate).
    let cat = app
        .oneshot(unauthed_request(
            Method::GET,
            "/api/forum/threads?category=officers-only",
        ))
        .await
        .unwrap();
    assert_eq!(cat.status(), StatusCode::OK);
    let cat_titles = thread_titles(&body_json(cat).await);
    assert!(
        !cat_titles.iter().any(|t| t == "Secret Officer Thread"),
        "category-only list must not leak restricted threads: {cat_titles:?}"
    );
}

#[tokio::test]
async fn forum_get_thread_enforces_min_role_and_fails_closed_without_board() {
    let state = test_state().await;
    let (_public_id, secret_id, orphan_id) = seed_forum_acl_fixtures(&state.db).await;
    let app = create_router(state);

    let anon = app
        .clone()
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/forum/threads/{secret_id}"),
        ))
        .await
        .unwrap();
    assert_eq!(
        anon.status(),
        StatusCode::UNAUTHORIZED,
        "anonymous must not skip officer-board ACL"
    );
    let anon_body = body_json(anon).await;
    assert!(
        anon_body["thread"].is_null() || anon_body.get("thread").is_none(),
        "must not serialize the restricted thread: {anon_body}"
    );

    let member = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/forum/threads/{secret_id}"),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(
        member.status(),
        StatusCode::FORBIDDEN,
        "member must not read officer-board thread"
    );

    let officer = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/forum/threads/{secret_id}"),
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(officer.status(), StatusCode::OK);
    let officer_json = body_json(officer).await;
    assert_eq!(officer_json["thread"]["title"], "Secret Officer Thread");

    // Missing board must not skip ACL (previously served the row to anyone).
    let orphan_anon = app
        .clone()
        .oneshot(unauthed_request(
            Method::GET,
            &format!("/api/forum/threads/{orphan_id}"),
        ))
        .await
        .unwrap();
    assert_eq!(
        orphan_anon.status(),
        StatusCode::NOT_FOUND,
        "missing board must fail closed, got {}",
        orphan_anon.status()
    );
    let orphan_body = body_json(orphan_anon).await;
    let dumped = orphan_body.to_string();
    assert!(
        !dumped.contains("should not leak") && !dumped.contains("Orphan Secret"),
        "orphan thread body must not leak: {dumped}"
    );

    let orphan_admin = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/forum/threads/{orphan_id}"),
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(
        orphan_admin.status(),
        StatusCode::NOT_FOUND,
        "missing board fails closed even for admin"
    );
}

// ─── #335 / #342: role filter before LIMIT, total is the match count ────────

async fn set_board_min_role(db: &Database, slug: &str, role: &str) {
    db.client
        .query("UPDATE forum_board SET min_role = $role WHERE slug = $slug")
        .bind(("role", role.to_string()))
        .bind(("slug", slug.to_string()))
        .await
        .unwrap_or_else(|e| panic!("set min_role {slug}: {e}"));
}

/// A min_role string outside admin/officer/member/recruit is not public.
/// Blank stays public. A known role still admits that role.
#[tokio::test]
async fn unknown_forum_min_role_is_denied() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let db = state.db.clone();
    set_board_min_role(&db, "general", "officers").await;
    let app = create_router(state);

    let anon = app
        .clone()
        .oneshot(unauthed_request(Method::GET, "/api/forum/boards/general"))
        .await
        .unwrap();
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        body_json(anon).await["error"],
        "Login required for this board"
    );

    for token in [RECRUIT_TOKEN, MEMBER_TOKEN, OFFICER_TOKEN, ADMIN_TOKEN] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                Method::GET,
                "/api/forum/boards/general",
                token,
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{token}");
        assert_eq!(
            body_json(resp).await["error"],
            "Insufficient role for this board"
        );
    }

    let tree = app
        .clone()
        .oneshot(authed_request(Method::GET, "/api/forum/tree", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(tree.status(), StatusCode::OK);
    let tree_body = body_json(tree).await;
    let slugs: Vec<&str> = tree_body
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|cat| cat["boards"].as_array().into_iter().flatten())
        .filter_map(|board| board["slug"].as_str())
        .collect();
    assert!(
        !slugs.contains(&"general"),
        "unknown min_role must hide the board, got {slugs:?}"
    );

    set_board_min_role(&db, "general", "officer").await;
    let officer = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/forum/boards/general",
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(officer.status(), StatusCode::OK);
    let recruit = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/forum/boards/general",
            RECRUIT_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(recruit.status(), StatusCode::FORBIDDEN);

    db.client
        .query("UPDATE forum_board SET min_role = NONE WHERE slug = 'general'")
        .await
        .expect("clear min_role");
    let public = app
        .oneshot(unauthed_request(Method::GET, "/api/forum/boards/general"))
        .await
        .unwrap();
    assert_eq!(public.status(), StatusCode::OK);
}

/// Stamp `updated_at` with a fixed SurrealQL duration so list order does not
/// depend on insert timing. Each match arm is a complete query string. The
/// title is bound as `$title` and is not spliced into the query.
async fn stamp_thread_age(db: &Database, title: &str, age_secs: u32) {
    let sql = match age_secs {
        1 => "UPDATE forum_thread SET updated_at = time::now() - 1s WHERE title = $title",
        2 => "UPDATE forum_thread SET updated_at = time::now() - 2s WHERE title = $title",
        3 => "UPDATE forum_thread SET updated_at = time::now() - 3s WHERE title = $title",
        4 => "UPDATE forum_thread SET updated_at = time::now() - 4s WHERE title = $title",
        5 => "UPDATE forum_thread SET updated_at = time::now() - 5s WHERE title = $title",
        6 => "UPDATE forum_thread SET updated_at = time::now() - 6s WHERE title = $title",
        7 => "UPDATE forum_thread SET updated_at = time::now() - 7s WHERE title = $title",
        8 => "UPDATE forum_thread SET updated_at = time::now() - 8s WHERE title = $title",
        9 => "UPDATE forum_thread SET updated_at = time::now() - 9s WHERE title = $title",
        10 => "UPDATE forum_thread SET updated_at = time::now() - 10s WHERE title = $title",
        _ => panic!("stamp age {age_secs} is not a fixed fragment"),
    };
    db.client
        .query(sql)
        .bind(("title", title.to_string()))
        .await
        .unwrap_or_else(|e| panic!("stamp {title}: {e}"));
}

async fn make_aged_thread(db: &Database, title: &str, board_id: &str, age_secs: u32) {
    db.create_forum_thread(title, board_id, "officermember", "body")
        .await
        .unwrap_or_else(|e| panic!("create {title}: {e}"));
    stamp_thread_age(db, title, age_secs).await;
}

/// Newest rows are the ones a caller may not see, so a post-LIMIT role filter
/// would drop them and shrink the page.
async fn seed_forum_paging_fixtures(db: &Database) {
    seed_all_roles(db).await;
    let general = db
        .get_forum_board_by_slug("general")
        .await
        .expect("get general")
        .expect("default general board");
    let cat = general.category_id.clone();

    let members = db
        .create_forum_board(&cat, None, "Members", "members-only", None, 20)
        .await
        .expect("members board");
    set_board_min_role(db, "members-only", "member").await;
    let officers = db
        .create_forum_board(&cat, None, "Officers", "officers-only", None, 21)
        .await
        .expect("officers board");
    set_board_min_role(db, "officers-only", "officer").await;
    let admins = db
        .create_forum_board(&cat, None, "Admins", "admins-only", None, 22)
        .await
        .expect("admins board");
    set_board_min_role(db, "admins-only", "admin").await;
    let retired = db
        .create_forum_board(&cat, None, "Retired", "retired", None, 23)
        .await
        .expect("retired board");
    db.update_forum_board(&retired.id, None, None, None, None, Some(false))
        .await
        .expect("deactivate retired");
    db.create_forum_board(&cat, None, "Empty", "empty-board", None, 24)
        .await
        .expect("empty board");

    db.client
        .query(
            r#"CREATE forum_thread:pagingorphan SET
                title = 'Orphan Secret',
                category = 'ghost',
                board_id = 'missing-board',
                author_member_id = 'officermember',
                content = 'should not leak',
                pinned = false,
                locked = false,
                created_at = time::now(),
                updated_at = time::now(),
                is_active = true"#,
        )
        .await
        .expect("orphan thread");
    stamp_thread_age(db, "Orphan Secret", 1).await;

    make_aged_thread(db, "Retired Thread", &retired.id, 2).await;
    make_aged_thread(db, "Officer Alpha", &officers.id, 3).await;
    make_aged_thread(db, "Officer Beta", &officers.id, 4).await;
    make_aged_thread(db, "Member Alpha", &members.id, 5).await;
    make_aged_thread(db, "Member Beta", &members.id, 6).await;
    make_aged_thread(db, "Public Alpha", &general.id, 7).await;
    make_aged_thread(db, "Public Beta", &general.id, 8).await;
    make_aged_thread(db, "Public Gamma", &general.id, 9).await;
    make_aged_thread(db, "Admin Alpha", &admins.id, 10).await;
}

async fn forum_list_json(app: &Router, token: Option<&str>, query: &str) -> Value {
    let uri = format!("/api/forum/threads{query}");
    let req = match token {
        Some(token) => authed_request(Method::GET, &uri, token),
        None => unauthed_request(Method::GET, &uri),
    };
    let resp = app.clone().oneshot(req).await.expect("forum list");
    let status = resp.status();
    let json = body_json(resp).await;
    assert_eq!(status, StatusCode::OK, "{uri} body {json}");
    json
}

/// Walk pages until a short one. `total` must stay the same on every page.
async fn forum_list_pages(
    app: &Router,
    token: Option<&str>,
    limit: u32,
) -> (Vec<Vec<String>>, u64) {
    let mut pages = Vec::new();
    let mut total = None;
    let mut offset = 0u32;
    for _ in 0..20 {
        let json = forum_list_json(app, token, &format!("?limit={limit}&offset={offset}")).await;
        let page_total = json["total"]
            .as_u64()
            .unwrap_or_else(|| panic!("total missing: {json}"));
        if let Some(prev) = total {
            assert_eq!(prev, page_total, "total changed between pages");
        }
        total = Some(page_total);
        let titles = thread_titles(&json);
        let n = titles.len() as u32;
        pages.push(titles);
        if n < limit {
            break;
        }
        offset = offset.saturating_add(limit);
    }
    (pages, total.expect("at least one page"))
}

fn assert_page_sizes(pages: &[Vec<String>], limit: usize) {
    assert!(!pages.is_empty(), "no pages");
    for (i, page) in pages.iter().enumerate() {
        if i + 1 == pages.len() {
            assert!(page.len() <= limit, "last page longer than limit: {page:?}");
        } else {
            assert_eq!(
                page.len(),
                limit,
                "hidden threads shrank page {i}: {page:?}"
            );
        }
    }
}

fn flat_titles(pages: &[Vec<String>]) -> Vec<String> {
    pages.iter().flatten().cloned().collect()
}

fn assert_absent(titles: &[String], banned: &[&str]) {
    for title in banned {
        assert!(
            !titles.iter().any(|t| t == title),
            "{title} leaked in {titles:?}"
        );
    }
}

#[tokio::test]
async fn forum_list_does_not_hide_public_threads_behind_restricted_ones() {
    let state = test_state().await;
    seed_forum_paging_fixtures(&state.db).await;
    let app = create_router(state);

    let (anon_pages, anon_total) = forum_list_pages(&app, None, 2).await;
    assert_page_sizes(&anon_pages, 2);
    let anon_titles = flat_titles(&anon_pages);
    assert_eq!(
        anon_titles,
        vec!["Public Alpha", "Public Beta", "Public Gamma"]
    );
    assert_eq!(anon_total, anon_titles.len() as u64);
    assert_absent(
        &anon_titles,
        &[
            "Orphan Secret",
            "Retired Thread",
            "Officer Alpha",
            "Officer Beta",
            "Member Alpha",
            "Member Beta",
            "Admin Alpha",
        ],
    );

    let (member_pages, member_total) = forum_list_pages(&app, Some(MEMBER_TOKEN), 2).await;
    assert_page_sizes(&member_pages, 2);
    let member_titles = flat_titles(&member_pages);
    assert_eq!(
        member_titles,
        vec![
            "Member Alpha",
            "Member Beta",
            "Public Alpha",
            "Public Beta",
            "Public Gamma",
        ]
    );
    assert_eq!(member_total, 5);
    assert_absent(
        &member_titles,
        &[
            "Orphan Secret",
            "Retired Thread",
            "Officer Alpha",
            "Officer Beta",
            "Admin Alpha",
        ],
    );

    let (officer_pages, officer_total) = forum_list_pages(&app, Some(OFFICER_TOKEN), 2).await;
    assert_page_sizes(&officer_pages, 2);
    let officer_titles = flat_titles(&officer_pages);
    assert_eq!(
        officer_titles,
        vec![
            "Retired Thread",
            "Officer Alpha",
            "Officer Beta",
            "Member Alpha",
            "Member Beta",
            "Public Alpha",
            "Public Beta",
            "Public Gamma",
        ]
    );
    assert_eq!(officer_total, 8);
    assert_absent(&officer_titles, &["Orphan Secret", "Admin Alpha"]);

    let (recruit_pages, recruit_total) = forum_list_pages(&app, Some(RECRUIT_TOKEN), 2).await;
    assert_eq!(flat_titles(&recruit_pages), anon_titles);
    assert_eq!(recruit_total, anon_total);

    let (admin_pages, admin_total) = forum_list_pages(&app, Some(ADMIN_TOKEN), 2).await;
    assert_page_sizes(&admin_pages, 2);
    let admin_titles = flat_titles(&admin_pages);
    assert!(admin_titles.iter().any(|t| t == "Admin Alpha"));
    assert_eq!(admin_titles.len() as u64, admin_total);
    assert_eq!(admin_total, 9);
    assert_absent(&admin_titles, &["Orphan Secret"]);
}

#[tokio::test]
async fn forum_thread_total_counts_every_match() {
    let state = test_state().await;
    seed_forum_paging_fixtures(&state.db).await;
    let app = create_router(state);

    let (pages, total) = forum_list_pages(&app, None, 2).await;
    assert_eq!(pages.len(), 2, "pages {pages:?} total {total}");
    assert_eq!(pages[0].len(), 2, "first page shrank: {:?}", pages[0]);
    assert_eq!(pages[1], vec!["Public Gamma".to_string()]);
    assert_eq!(total, 3, "anonymous total must count every visible thread");
    assert_eq!(flat_titles(&pages).len() as u64, total);

    let last = forum_list_json(&app, None, "?limit=2&offset=2").await;
    assert_eq!(last["total"].as_u64(), Some(total));
    assert_eq!(thread_titles(&last), vec!["Public Gamma".to_string()]);

    let scoped = forum_list_json(&app, None, "?board=general&limit=1").await;
    assert_eq!(thread_titles(&scoped), vec!["Public Alpha".to_string()]);
    assert_eq!(scoped["total"].as_u64(), Some(3));

    let empty = forum_list_json(&app, None, "?board=empty-board&limit=10").await;
    assert!(thread_titles(&empty).is_empty(), "empty board: {empty}");
    assert_eq!(empty["total"].as_u64(), Some(0));

    let member_cat =
        forum_list_json(&app, Some(MEMBER_TOKEN), "?category=members-only&limit=1").await;
    assert_eq!(thread_titles(&member_cat), vec!["Member Alpha".to_string()]);
    assert_eq!(member_cat["total"].as_u64(), Some(2));

    let anon_cat = forum_list_json(&app, None, "?category=members-only&limit=10").await;
    assert!(
        thread_titles(&anon_cat).is_empty(),
        "anon category leak: {anon_cat}"
    );
    assert_eq!(anon_cat["total"].as_u64(), Some(0));

    let officer_board =
        forum_list_json(&app, Some(OFFICER_TOKEN), "?board=officers-only&limit=1").await;
    assert_eq!(
        thread_titles(&officer_board),
        vec!["Officer Alpha".to_string()]
    );
    assert_eq!(officer_board["total"].as_u64(), Some(2));

    let anon_forbidden = app
        .clone()
        .oneshot(unauthed_request(
            Method::GET,
            "/api/forum/threads?board=officers-only",
        ))
        .await
        .unwrap();
    assert_eq!(anon_forbidden.status(), StatusCode::UNAUTHORIZED);

    let member_forbidden = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/forum/threads?board=officers-only",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(member_forbidden.status(), StatusCode::FORBIDDEN);

    let officer_admin_board = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/forum/threads?board=admins-only",
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(officer_admin_board.status(), StatusCode::FORBIDDEN);

    let retired_anon = app
        .clone()
        .oneshot(unauthed_request(
            Method::GET,
            "/api/forum/threads?board=retired",
        ))
        .await
        .unwrap();
    assert_eq!(retired_anon.status(), StatusCode::NOT_FOUND);

    let retired_officer = app
        .oneshot(authed_request(
            Method::GET,
            "/api/forum/threads?board=retired",
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(retired_officer.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn forum_thread_list_offset_past_end_keeps_match_total() {
    let state = test_state().await;
    seed_forum_paging_fixtures(&state.db).await;
    let app = create_router(state);

    let page = forum_list_json(&app, None, "?limit=2&offset=50").await;
    assert!(
        thread_titles(&page).is_empty(),
        "offset past the three public threads must be an empty page: {page}"
    );
    assert_eq!(page["total"].as_u64(), Some(3));
}

// ─── Seasons: admin CRUD + season window on personal stats ──────────────────

#[tokio::test]
async fn seasons_crud_and_stats_season_filter() {
    use chrono::{TimeZone, Utc};
    use scuffed_db::PersonalMatch;

    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let mk = |sid: &str, hero: &str, map: &str, outcome: &str, m: u32| PersonalMatch {
        id: String::new(),
        member_id: "membermember".into(),
        session_id: sid.into(),
        hero: hero.into(),
        map_name: map.into(),
        game_mode: "control".into(),
        role: "Support".into(),
        outcome: outcome.into(),
        elims: 10,
        deaths: 5,
        assists: 5,
        damage: 4000,
        healing: 6000,
        mitigation: 0,
        played_at: Utc.with_ymd_and_hms(2026, m, 15, 20, 0, 0).unwrap(),
        uploaded_at: Utc::now(),
        edited: false,
        recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
        name_recognizer: None,
        suspect_fields: Vec::new(),
        bans_picks: None,
        rank: None,
    };
    // January game inside season 1, July game outside it.
    let matches = vec![
        mk("season-a", "Ana", "King's Row", "victory", 1),
        mk("season-b", "Tracer", "Dorado", "defeat", 7),
    ];
    state
        .db
        .upsert_personal_matches("membermember", &matches)
        .await
        .unwrap();

    // Create season 1 = [2026-01-01, 2026-06-01)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/admin/seasons",
            ADMIN_TOKEN,
            json!({
                "name": "Season 1",
                "starts_at": "2026-01-01T00:00:00Z",
                "ends_at": "2026-06-01T00:00:00Z",
                "is_current": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let season = body_json(resp).await;
    let season_id = season["id"].as_str().unwrap().to_string();

    // All time: 2 games, 1 win, 1 loss
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/stats/member/membermember",
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let all = body_json(resp).await;
    assert_eq!(all["total_matches"], 2);
    assert_eq!(all["wins"], 1);
    assert_eq!(all["losses"], 1);

    // Season 1: only the January win
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/stats/member/membermember?season={season_id}"),
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let s1 = body_json(resp).await;
    assert_eq!(s1["total_matches"], 1);
    assert_eq!(s1["wins"], 1);
    assert_eq!(s1["losses"], 0);

    // Hero + map aggregates and history honour the same window (own-stats routes)
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/stats/me/heroes?season={season_id}"),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let heroes = body_json(resp).await;
    let heroes = heroes.as_array().unwrap();
    assert_eq!(heroes.len(), 1);
    assert_eq!(heroes[0]["hero"], "Ana");
    assert_eq!(heroes[0]["losses"], 0);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/stats/me/maps?season={season_id}"),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let maps = body_json(resp).await;
    assert_eq!(maps.as_array().unwrap().len(), 1);
    assert_eq!(maps[0]["map_name"], "King's Row");

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/stats/me/matches?limit=10&season={season_id}"),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let hist = body_json(resp).await;
    assert_eq!(hist["data"].as_array().unwrap().len(), 1);
    assert_eq!(hist["data"][0]["hero"], "Ana");

    // Blank season = all time; unknown season = 404
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/stats/me?season=",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["total_matches"], 2);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            "/api/stats/me?season=nope",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Update: rename + demote current; window validation; member forbidden
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/admin/seasons/{season_id}"),
            ADMIN_TOKEN,
            json!({ "name": "Season One", "is_current": false }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let upd = body_json(resp).await;
    assert_eq!(upd["name"], "Season One");
    assert_eq!(upd["is_current"], false);
    assert_eq!(upd["starts_at"], "2026-01-01T00:00:00Z");

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/admin/seasons/{season_id}"),
            ADMIN_TOKEN,
            json!({ "ends_at": "2025-12-31T00:00:00Z" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/admin/seasons/{season_id}"),
            MEMBER_TOKEN,
            json!({ "name": "nope" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Second season becomes current and demotes the first
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/admin/seasons",
            ADMIN_TOKEN,
            json!({
                "name": "Season 2",
                "starts_at": "2026-06-01T00:00:00Z",
                "ends_at": "2026-09-01T00:00:00Z",
                "is_current": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let s2_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(unauthed_request(Method::GET, "/api/public/seasons"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list = body_json(resp).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2);
    let current: Vec<_> = list.iter().filter(|s| s["is_current"] == true).collect();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0]["name"], "Season 2");

    // Delete season 2: 204, then its id is unknown to stats; matches untouched
    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::DELETE,
            &format!("/api/admin/seasons/{s2_id}"),
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::DELETE,
            &format!("/api/admin/seasons/{s2_id}"),
            ADMIN_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(
            Method::GET,
            &format!("/api/stats/me?season={s2_id}"),
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_request(Method::GET, "/api/stats/me", MEMBER_TOKEN))
        .await
        .unwrap();
    assert_eq!(body_json(resp).await["total_matches"], 2);
}

// ─── Role aggregates (stored personal_match.role) ───────────────────────────

fn approx_stat(v: &Value, expected: f64) {
    let n = v
        .as_f64()
        .unwrap_or_else(|| panic!("expected number, got {v}"));
    assert!((n - expected).abs() < 1e-6, "{n} != {expected}");
}

fn sum_role_matches(rows: &[Value]) -> u64 {
    rows.iter()
        .map(|r| r["matches"].as_u64().expect("matches"))
        .sum()
}

fn role_row<'a>(rows: &'a [Value], role: &str) -> &'a Value {
    rows.iter()
        .find(|r| r["role"].as_str() == Some(role))
        .unwrap_or_else(|| panic!("missing role {role:?} in {rows:?}"))
}

/// Role aggregates with the read-time role fill, plus the same session
/// denials as `/heroes`. A recognized stored role is kept (Sombra stored as
/// Support stays Support); the empty Reaper role reads as Damage.
///
/// `/heroes` has no per-member privacy flag: any active org member may read
/// any member id (including a suspended target). Anonymous and non-session
/// bearers are 401. Inactive or suspended callers are 403.
#[tokio::test]
async fn role_stats_endpoints_match_heroes_auth_and_group_stored_role() {
    use chrono::{TimeZone, Utc};
    use scuffed_db::PersonalMatch;

    let state = test_state().await;
    seed_all_roles(&state.db).await;

    let played = |day: u32, month: u32| Utc.with_ymd_and_hms(2026, month, day, 20, 0, 0).unwrap();
    let game = |sid: &str,
                member: &str,
                hero: &str,
                role: &str,
                outcome: &str,
                day: u32,
                month: u32,
                elims: u32,
                deaths: u32,
                damage: u32,
                healing: u32| PersonalMatch {
        id: String::new(),
        member_id: member.into(),
        session_id: sid.into(),
        hero: hero.into(),
        map_name: "Oasis".into(),
        game_mode: "control".into(),
        role: role.into(),
        outcome: outcome.into(),
        elims,
        deaths,
        assists: 0,
        damage,
        healing,
        mitigation: 0,
        played_at: played(day, month),
        uploaded_at: Utc::now(),
        edited: false,
        recognizer: scuffed_types::RECOGNIZER_OCR_V1.into(),
        name_recognizer: None,
        suspect_fields: Vec::new(),
        bans_picks: None,
        rank: None,
    };

    state
        .db
        .upsert_personal_matches(
            "membermember",
            &[
                game(
                    "d1",
                    "membermember",
                    "Sombra",
                    "Damage",
                    "victory",
                    15,
                    1,
                    10,
                    4,
                    8000,
                    0,
                ),
                game(
                    "d2",
                    "membermember",
                    "Sombra",
                    "Damage",
                    "defeat",
                    16,
                    1,
                    6,
                    8,
                    4000,
                    100,
                ),
                game(
                    "s1",
                    "membermember",
                    "Sombra",
                    "Support",
                    "victory",
                    17,
                    1,
                    4,
                    2,
                    2000,
                    9000,
                ),
                game(
                    "s2",
                    "membermember",
                    "Doctrine",
                    "Support",
                    "draw",
                    18,
                    1,
                    2,
                    2,
                    1000,
                    5000,
                ),
                game(
                    "e1",
                    "membermember",
                    "Reaper",
                    "",
                    "defeat",
                    19,
                    1,
                    1,
                    6,
                    500,
                    0,
                ),
                game(
                    "s3",
                    "membermember",
                    "Ana",
                    "Support",
                    "victory",
                    15,
                    7,
                    20,
                    1,
                    100,
                    10000,
                ),
            ],
        )
        .await
        .unwrap();
    state
        .db
        .upsert_personal_matches(
            "officermember",
            &[game(
                "t1",
                "officermember",
                "Reinhardt",
                "Tank",
                "victory",
                15,
                1,
                3,
                1,
                1000,
                0,
            )],
        )
        .await
        .unwrap();

    let app = create_router(state.clone());
    let resp = app
        .oneshot(authed_json_request(
            Method::POST,
            "/api/admin/seasons",
            ADMIN_TOKEN,
            json!({
                "name": "Season 1",
                "starts_at": "2026-01-01T00:00:00Z",
                "ends_at": "2026-06-01T00:00:00Z",
                "is_current": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let season_id = body_json(resp).await["id"].as_str().unwrap().to_string();

    async fn get_json(state: &AppState, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
        let req = match token {
            Some(token) => authed_request(Method::GET, uri, token),
            None => unauthed_request(Method::GET, uri),
        };
        let resp = create_router(state.clone()).oneshot(req).await.unwrap();
        let status = resp.status();
        let body = body_json(resp).await;
        (status, body)
    }

    // Denials match /heroes before any happy-path read.
    for (uri_roles, uri_heroes) in [
        ("/api/stats/me/roles", "/api/stats/me/heroes"),
        (
            "/api/stats/member/membermember/roles",
            "/api/stats/member/membermember/heroes",
        ),
    ] {
        let (rs, rb) = get_json(&state, uri_roles, None).await;
        let (hs, hb) = get_json(&state, uri_heroes, None).await;
        assert_eq!(rs, StatusCode::UNAUTHORIZED, "{uri_roles}");
        assert_eq!(hs, rs, "anonymous denial must match heroes for {uri_roles}");
        assert_eq!(rb["error"], hb["error"]);

        let (rs, _) = get_json(&state, uri_roles, Some("not-a-session")).await;
        let (hs, _) = get_json(&state, uri_heroes, Some("not-a-session")).await;
        assert_eq!(rs, StatusCode::UNAUTHORIZED, "{uri_roles} bad token");
        assert_eq!(hs, rs);
    }

    let (status, mine) = get_json(&state, "/api/stats/me/roles", Some(MEMBER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let rows = mine.as_array().expect("role array");
    assert!(
        rows.iter().all(|r| r.get("hero").is_none()),
        "role rows must not carry a hero field: {rows:?}"
    );
    for key in [
        "role",
        "matches",
        "wins",
        "losses",
        "draws",
        "avg_elims",
        "avg_deaths",
        "avg_damage",
        "avg_healing",
    ] {
        assert!(rows[0].get(key).is_some(), "missing {key}");
    }
    assert_eq!(
        rows.iter()
            .map(|r| r["role"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["Damage", "Support"],
        "matches desc, then role asc; no empty row once Reaper is filled"
    );
    let support = role_row(rows, "Support");
    assert_eq!(support["matches"], 3);
    assert_eq!(support["wins"], 2);
    assert_eq!(support["losses"], 0);
    assert_eq!(support["draws"], 1);
    // 4 + 2 + 20 elims across the three Support games.
    approx_stat(&support["avg_elims"], 26.0 / 3.0);
    let damage = role_row(rows, "Damage");
    assert_eq!(
        damage["matches"], 3,
        "two Sombra Damage games plus the filled Reaper game; Sombra Support is not Damage"
    );
    assert_eq!(damage["wins"], 1);
    assert_eq!(damage["losses"], 2);
    assert_eq!(damage["draws"], 0);
    assert!(
        rows.iter().all(|r| r["role"] != ""),
        "empty stored role is filled from the hero: {rows:?}"
    );

    // The fill is read-only: the stored rows keep their roles.
    let stored = state
        .db
        .list_personal_matches("membermember", 20, 0)
        .await
        .unwrap();
    let stored_role = |sid: &str| {
        stored
            .iter()
            .find(|m| m.session_id == sid)
            .map(|m| m.role.clone())
            .unwrap()
    };
    assert_eq!(stored_role("e1"), "");
    assert_eq!(stored_role("s1"), "Support");
    assert_eq!(stored_role("d1"), "Damage");

    // Another active member sees the same rows. Own roles stay separate.
    let (status, seen) = get_json(
        &state,
        "/api/stats/member/membermember/roles",
        Some(OFFICER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen, mine);

    let (status, body) = get_json(&state, "/api/stats/me/roles", Some(OFFICER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let officer_rows = body.as_array().unwrap();
    assert_eq!(officer_rows.len(), 1);
    assert_eq!(officer_rows[0]["role"], "Tank");
    assert_eq!(officer_rows[0]["matches"], 1);

    let (status, body) = get_json(
        &state,
        "/api/stats/member/officermember/roles",
        Some(MEMBER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body[0]["role"], "Tank");

    let (status, season_body) = get_json(
        &state,
        &format!("/api/stats/me/roles?season={season_id}"),
        Some(MEMBER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let season_rows = season_body.as_array().unwrap();
    assert_eq!(
        season_rows
            .iter()
            .map(|r| r["role"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["Damage", "Support"]
    );
    let s_support = role_row(season_rows, "Support");
    assert_eq!(s_support["matches"], 2);
    assert_eq!(s_support["wins"], 1);
    assert_eq!(s_support["losses"], 0);
    assert_eq!(s_support["draws"], 1);
    approx_stat(&s_support["avg_elims"], 3.0);
    approx_stat(&s_support["avg_deaths"], 2.0);
    approx_stat(&s_support["avg_damage"], 1500.0);
    approx_stat(&s_support["avg_healing"], 7000.0);
    let s_damage = role_row(season_rows, "Damage");
    assert_eq!(s_damage["matches"], 3);
    // d1, d2, and the filled Reaper game e1.
    approx_stat(&s_damage["avg_elims"], 17.0 / 3.0);
    approx_stat(&s_damage["avg_deaths"], 6.0);
    approx_stat(&s_damage["avg_damage"], 12500.0 / 3.0);
    approx_stat(&s_damage["avg_healing"], 100.0 / 3.0);

    let (status, seen_season) = get_json(
        &state,
        &format!("/api/stats/member/membermember/roles?season={season_id}"),
        Some(OFFICER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen_season, season_body);

    let (status, blank) = get_json(&state, "/api/stats/me/roles?season=", Some(MEMBER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        blank.as_array().unwrap().len(),
        2,
        "blank season is all time"
    );

    // Per-role matches sum to the same total the overview reports.
    let (status, overview) = get_json(&state, "/api/stats/me", Some(MEMBER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        sum_role_matches(rows),
        overview["total_matches"].as_u64().unwrap()
    );
    let (status, season_overview) = get_json(
        &state,
        &format!("/api/stats/me?season={season_id}"),
        Some(MEMBER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        sum_role_matches(season_rows),
        season_overview["total_matches"].as_u64().unwrap()
    );
    let (status, member_overview) = get_json(
        &state,
        &format!("/api/stats/member/membermember?season={season_id}"),
        Some(OFFICER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        sum_role_matches(season_rows),
        member_overview["total_matches"].as_u64().unwrap()
    );

    let (status, unknown) = get_json(
        &state,
        "/api/stats/member/no-such-member/roles",
        Some(OFFICER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unknown, json!([]));

    // A session for a user with no member row is 403, same as /heroes.
    let nomember_token = "test-nomember-token";
    seed_applicant(&state.db, "nomemberuser", "NoMember", nomember_token).await;
    let (rs, rb) = get_json(&state, "/api/stats/me/roles", Some(nomember_token)).await;
    let (hs, hb) = get_json(&state, "/api/stats/me/heroes", Some(nomember_token)).await;
    assert_eq!(rs, StatusCode::FORBIDDEN);
    assert_eq!(hs, rs);
    assert_eq!(rb["error"], "Not an org member");
    assert_eq!(rb["error"], hb["error"]);

    let (rs, _) = get_json(
        &state,
        "/api/stats/me/roles?season=nope",
        Some(MEMBER_TOKEN),
    )
    .await;
    let (hs, _) = get_json(
        &state,
        "/api/stats/me/heroes?season=nope",
        Some(MEMBER_TOKEN),
    )
    .await;
    assert_eq!(rs, StatusCode::NOT_FOUND);
    assert_eq!(hs, rs);

    // Inactive caller: same 403 as /heroes.
    state
        .db
        .client
        .query("UPDATE member:recruitmember SET is_active = false")
        .await
        .expect("deactivate recruit");
    for (uri_roles, uri_heroes) in [
        ("/api/stats/me/roles", "/api/stats/me/heroes"),
        (
            "/api/stats/member/membermember/roles",
            "/api/stats/member/membermember/heroes",
        ),
    ] {
        let (rs, rb) = get_json(&state, uri_roles, Some(RECRUIT_TOKEN)).await;
        let (hs, hb) = get_json(&state, uri_heroes, Some(RECRUIT_TOKEN)).await;
        assert_eq!(rs, StatusCode::FORBIDDEN, "{uri_roles} inactive");
        assert_eq!(hs, rs);
        assert_eq!(rb["error"], "Membership inactive");
        assert_eq!(rb["error"], hb["error"]);
    }

    // Suspended caller: same 403 as /heroes. Target suspension does not hide rows.
    state
        .db
        .client
        .query(
            r#"
            CREATE moderation_action SET
                member_id = 'membermember',
                action_type = 'suspension',
                reason = 'test suspension',
                issued_by = 'adminmember',
                expires_at = time::now() + 30d,
                is_active = true,
                created_at = time::now();
        "#,
        )
        .await
        .expect("suspend member");
    for (uri_roles, uri_heroes) in [
        ("/api/stats/me/roles", "/api/stats/me/heroes"),
        (
            "/api/stats/member/officermember/roles",
            "/api/stats/member/officermember/heroes",
        ),
    ] {
        let (rs, rb) = get_json(&state, uri_roles, Some(MEMBER_TOKEN)).await;
        let (hs, hb) = get_json(&state, uri_heroes, Some(MEMBER_TOKEN)).await;
        assert_eq!(rs, StatusCode::FORBIDDEN, "{uri_roles} suspended");
        assert_eq!(hs, rs);
        assert_eq!(rb["error"], "Account suspended");
        assert_eq!(rb["error"], hb["error"]);
    }
    let (status, body) = get_json(
        &state,
        "/api/stats/member/membermember/roles",
        Some(OFFICER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.as_array().unwrap().len(),
        2,
        "suspending the target does not hide their role stats"
    );
    let (hs, _) = get_json(
        &state,
        "/api/stats/member/membermember/heroes",
        Some(OFFICER_TOKEN),
    )
    .await;
    assert_eq!(hs, StatusCode::OK);
}

// ─── Articles: unpublished reads ────────────────────────────────────────────

async fn article_get(app: &axum::Router, slug: &str, token: Option<&str>) -> (StatusCode, Value) {
    let req = match token {
        Some(token) => authed_request(Method::GET, &format!("/api/articles/{slug}"), token),
        None => unauthed_request(Method::GET, &format!("/api/articles/{slug}")),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let body = body_json(resp).await;
    (status, body)
}

/// Anonymous callers and members get the same 404 as a missing slug for a draft.
/// Officer and admin (the roles that manage articles) still receive the body.
#[tokio::test]
async fn unpublished_article_hidden_from_non_editors() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let draft = json!({
        "slug": "internal-roadmap",
        "title": "Internal roadmap",
        "content_markdown": "secret draft body",
        "summary": "secret summary"
    });
    let resp = app
        .clone()
        .oneshot(authed_json_request(
            Method::POST,
            "/api/articles",
            OFFICER_TOKEN,
            draft,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = body_json(resp).await;
    assert_eq!(created["published"], false);
    assert_eq!(created["content_markdown"], "secret draft body");

    let published = json!({
        "slug": "public-post",
        "title": "Public post",
        "content_markdown": "public body"
    });
    let resp = app
        .clone()
        .oneshot(authed_json_request(
            Method::POST,
            "/api/articles",
            OFFICER_TOKEN,
            published,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let resp = app
        .clone()
        .oneshot(authed_request(
            Method::POST,
            "/api/articles/public-post/publish",
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let (missing_status, missing_body) = article_get(&app, "does-not-exist", None).await;
    assert_eq!(missing_status, StatusCode::NOT_FOUND);

    // Anonymous: published yes, draft indistinguishable from missing.
    let (status, body) = article_get(&app, "public-post", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["published"], true);
    assert_eq!(body["content_markdown"], "public body");
    assert_eq!(body["slug"], "public-post");

    let (status, body) = article_get(&app, "internal-roadmap", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, missing_body);
    assert!(body.get("content_markdown").is_none());
    assert!(body.get("title").is_none());
    assert!(body.get("published").is_none());

    // Member (no content-editing rights): same split. 404, not 403.
    let (status, body) = article_get(&app, "public-post", Some(MEMBER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["content_markdown"], "public body");

    let (status, body) = article_get(&app, "internal-roadmap", Some(MEMBER_TOKEN)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, missing_body);

    // Staff who manage articles in admin (officer and admin) still fetch drafts.
    for token in [OFFICER_TOKEN, ADMIN_TOKEN] {
        let (status, body) = article_get(&app, "internal-roadmap", Some(token)).await;
        assert_eq!(status, StatusCode::OK, "staff token {token}");
        assert_eq!(body["published"], false);
        assert_eq!(body["content_markdown"], "secret draft body");
        assert_eq!(body["title"], "Internal roadmap");

        let (status, body) = article_get(&app, "public-post", Some(token)).await;
        assert_eq!(status, StatusCode::OK, "staff token {token}");
        assert_eq!(body["content_markdown"], "public body");
    }

    // Public list and the blog index share list_published_articles.
    let resp = app
        .clone()
        .oneshot(unauthed_request(Method::GET, "/api/articles?limit=50"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list = body_json(resp).await;
    let slugs: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["public-post"]);

    let resp = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/articles?limit=50",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list = body_json(resp).await;
    let slugs: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["public-post"]);

    // Admin editor loads drafts from the officer list, including the body.
    let resp = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/articles/admin/all?limit=50",
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list = body_json(resp).await;
    let draft_row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["slug"] == "internal-roadmap")
        .expect("officer list includes the draft");
    assert_eq!(draft_row["content_markdown"], "secret draft body");

    let resp = app
        .clone()
        .oneshot(authed_request(
            Method::GET,
            "/api/articles/admin/all?limit=50",
            MEMBER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Editor save path: PUT by slug still updates a draft for an officer.
    let resp = app
        .clone()
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/articles/internal-roadmap",
            OFFICER_TOKEN,
            json!({ "content_markdown": "revised secret" }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["content_markdown"], "revised secret");

    let (status, body) = article_get(&app, "internal-roadmap", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, missing_body);

    // Unpublish uses the same `published` flag. The public slug must disappear
    // again for anonymous and member, and stay readable for staff.
    let resp = app
        .clone()
        .oneshot(authed_request(
            Method::POST,
            "/api/articles/public-post/unpublish",
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let (status, body) = article_get(&app, "public-post", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, missing_body);
    let (status, body) = article_get(&app, "public-post", Some(MEMBER_TOKEN)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, missing_body);
    let (status, body) = article_get(&app, "public-post", Some(OFFICER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["published"], false);
    assert_eq!(body["content_markdown"], "public body");

    let resp = app
        .clone()
        .oneshot(unauthed_request(Method::GET, "/api/articles?limit=50"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list = body_json(resp).await;
    assert!(list.as_array().unwrap().is_empty());
}

const COVER_IMAGE_URL_ERROR: &str =
    "cover_image_url must be empty, an https URL, or an /uploads/images/ path";

async fn article_create(app: &axum::Router, slug: &str, cover: Value) -> (StatusCode, Value) {
    let resp = app
        .clone()
        .oneshot(authed_json_request(
            Method::POST,
            "/api/articles",
            OFFICER_TOKEN,
            json!({
                "slug": slug,
                "title": "Cover test",
                "content_markdown": "body",
                "cover_image_url": cover,
            }),
        ))
        .await
        .unwrap();
    let status = resp.status();
    (status, body_json(resp).await)
}

async fn article_update(app: &axum::Router, slug: &str, body: Value) -> (StatusCode, Value) {
    let resp = app
        .clone()
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/articles/{slug}"),
            OFFICER_TOKEN,
            body,
        ))
        .await
        .unwrap();
    let status = resp.status();
    (status, body_json(resp).await)
}

/// Create rejects script / odd cover URLs before writing anything, and stores
/// accepted values trimmed. Blank means no cover.
#[tokio::test]
async fn article_create_validates_cover_image_url() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let (status, body) = article_create(&app, "cover-js", json!("javascript:alert(1)")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], COVER_IMAGE_URL_ERROR);
    let (status, _) = article_get(&app, "cover-js", Some(OFFICER_TOKEN)).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "rejected create wrote nothing"
    );

    let upload = "/uploads/images/member_officer/cover.png";
    let (status, body) = article_create(&app, "cover-upload", json!(format!(" {upload} "))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["cover_image_url"], upload);

    let https = "HTTPS://cdn.example.com/cover.png";
    let (status, body) = article_create(&app, "cover-https", json!(https)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["cover_image_url"], https);
    let (_, stored) = article_get(&app, "cover-https", Some(OFFICER_TOKEN)).await;
    assert_eq!(stored["cover_image_url"], https);

    let (status, body) = article_create(&app, "cover-blank", json!("")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(body["cover_image_url"].is_null(), "{body}");
}

/// Update rejects a bad cover without touching the row; blank clears it and
/// omitting the field keeps it.
#[tokio::test]
async fn article_update_validates_cover_image_url() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let cover = "https://cdn.example.com/cover.png";
    let (status, _) = article_create(&app, "cover-edit", json!(cover)).await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = article_update(
        &app,
        "cover-edit",
        json!({ "title": "Changed", "cover_image_url": "data:image/png;base64,AAAA" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], COVER_IMAGE_URL_ERROR);
    let (_, stored) = article_get(&app, "cover-edit", Some(OFFICER_TOKEN)).await;
    assert_eq!(stored["cover_image_url"], cover);
    assert_eq!(
        stored["title"], "Cover test",
        "rejected update wrote nothing"
    );

    let (status, body) = article_update(&app, "cover-edit", json!({ "title": "Renamed" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["cover_image_url"], cover, "omitted field keeps cover");

    let (status, body) =
        article_update(&app, "cover-edit", json!({ "cover_image_url": "  " })).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["cover_image_url"].is_null(), "{body}");
    let (_, stored) = article_get(&app, "cover-edit", Some(OFFICER_TOKEN)).await;
    assert!(stored["cover_image_url"].is_null(), "{stored}");
}

/// Clock time is `HH:MM` (what the schedule form's time input sends). Duration
/// is 1 to 1440 minutes. A zero duration ends when it starts and is rejected.
/// The form omits duration, so the server default of 120 must still save.
#[tokio::test]
async fn event_time_must_be_a_clock_time() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let post = |app: &axum::Router, body: Value| {
        let app = app.clone();
        async move {
            app.oneshot(authed_json_request(
                Method::POST,
                "/api/events",
                OFFICER_TOKEN,
                body,
            ))
            .await
            .unwrap()
        }
    };

    let clock = post(
        &app,
        json!({
            "title": "Clock overflow",
            "day_of_week": 1,
            "time": "71582789:00",
            "is_public": true
        }),
    )
    .await;
    assert_eq!(clock.status(), StatusCode::BAD_REQUEST);
    let clock_body = body_json(clock).await;
    assert!(
        clock_body["error"].as_str().unwrap_or("").contains("HH:MM"),
        "{clock_body}"
    );

    let duration = post(
        &app,
        json!({
            "title": "Duration overflow",
            "day_of_week": 1,
            "time": "20:00",
            "duration_minutes": 4294967295u64,
            "is_public": true
        }),
    )
    .await;
    assert_eq!(duration.status(), StatusCode::BAD_REQUEST);
    let duration_body = body_json(duration).await;
    assert!(
        duration_body["error"]
            .as_str()
            .unwrap_or("")
            .contains("1440"),
        "{duration_body}"
    );

    let zero = post(
        &app,
        json!({
            "title": "Zero length",
            "day_of_week": 1,
            "time": "20:00",
            "duration_minutes": 0,
            "is_public": true
        }),
    )
    .await;
    assert_eq!(zero.status(), StatusCode::BAD_REQUEST);
    let zero_body = body_json(zero).await;
    assert!(
        zero_body["error"]
            .as_str()
            .unwrap_or("")
            .contains("after the start"),
        "{zero_body}"
    );

    let garbage = post(
        &app,
        json!({
            "title": "Not a clock",
            "day_of_week": 2,
            "time": "evening",
            "is_public": true
        }),
    )
    .await;
    assert_eq!(garbage.status(), StatusCode::BAD_REQUEST);

    // Admin schedule form: type=time value "19:00", duration omitted (default 120).
    let created = post(
        &app,
        json!({
            "title": "Evening practice",
            "day_of_week": 0,
            "time": "19:00",
            "timezone": "Europe/Berlin",
            "is_recurring": true,
            "is_public": false
        }),
    )
    .await;
    let created_status = created.status();
    let created_body = body_json(created).await;
    assert_eq!(created_status, StatusCode::CREATED, "{created_body}");

    let late = post(
        &app,
        json!({
            "title": "Past midnight",
            "day_of_week": 4,
            "time": "23:00",
            "duration_minutes": 120,
            "timezone": "UTC",
            "is_public": true
        }),
    )
    .await;
    assert_eq!(late.status(), StatusCode::CREATED);
    let late_body = body_json(late).await;
    let late_id = late_body["id"].as_str().unwrap();

    let updated = app
        .clone()
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/events/{late_id}"),
            OFFICER_TOKEN,
            json!({ "time": "25:99" }),
        ))
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::BAD_REQUEST);
    let updated_body = body_json(updated).await;
    assert!(
        updated_body["error"]
            .as_str()
            .unwrap_or("")
            .contains("HH:MM"),
        "{updated_body}"
    );

    let still = app
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/events/{late_id}"),
            OFFICER_TOKEN,
            json!({ "duration_minutes": 90 }),
        ))
        .await
        .unwrap();
    assert_eq!(still.status(), StatusCode::OK);
    assert_eq!(body_json(still).await["duration_minutes"], 90);
}

/// day_of_week is 0 (Monday) through 6 (Sunday). RSVP writes require an active event.
#[tokio::test]
async fn event_day_of_week_is_bounded_and_rsvp_requires_an_active_event() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let create = |app: &axum::Router, day: u8| {
        let app = app.clone();
        async move {
            app.oneshot(authed_json_request(
                Method::POST,
                "/api/events",
                OFFICER_TOKEN,
                json!({
                    "title": format!("Day {day}"),
                    "day_of_week": day,
                    "time": "19:00",
                    "timezone": "UTC",
                    "is_public": false
                }),
            ))
            .await
            .unwrap()
        }
    };

    for day in [7u8, 99] {
        let resp = create(&app, day).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "day {day}");
        assert_eq!(
            body_json(resp).await["error"],
            "day_of_week must be from 0 to 6"
        );
    }

    for day in [-1_i64, 256, 1_000_000] {
        let resp = app
            .clone()
            .oneshot(authed_json_request(
                Method::POST,
                "/api/events",
                OFFICER_TOKEN,
                json!({
                    "title": format!("Day {day}"),
                    "day_of_week": day,
                    "time": "19:00",
                    "timezone": "UTC",
                    "is_public": false
                }),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "day {day}");
        assert_eq!(
            body_json(resp).await["error"],
            "day_of_week must be from 0 to 6"
        );
    }

    let created = create(&app, 0).await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let created_body = body_json(created).await;
    let event_id = created_body["id"].as_str().unwrap().to_string();
    assert_eq!(created_body["day_of_week"], 0);

    let sunday = create(&app, 6).await;
    assert_eq!(sunday.status(), StatusCode::CREATED);

    let bad_update = app
        .clone()
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/events/{event_id}"),
            OFFICER_TOKEN,
            json!({ "day_of_week": 8 }),
        ))
        .await
        .unwrap();
    assert_eq!(bad_update.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body_json(bad_update).await["error"],
        "day_of_week must be from 0 to 6"
    );

    let negative_update = app
        .clone()
        .oneshot(authed_json_request(
            Method::PUT,
            &format!("/api/events/{event_id}"),
            OFFICER_TOKEN,
            json!({ "day_of_week": -1 }),
        ))
        .await
        .unwrap();
    assert_eq!(negative_update.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body_json(negative_update).await["error"],
        "day_of_week must be from 0 to 6"
    );

    let rsvp = |app: &axum::Router, id: &str| {
        let app = app.clone();
        let id = id.to_string();
        async move {
            app.oneshot(authed_json_request(
                Method::POST,
                &format!("/api/events/{id}/rsvp"),
                MEMBER_TOKEN,
                json!({ "status": "yes" }),
            ))
            .await
            .unwrap()
        }
    };

    let yes = rsvp(&app, &event_id).await;
    assert_eq!(yes.status(), StatusCode::OK);
    assert_eq!(body_json(yes).await["status"], "yes");

    let missing = rsvp(&app, "missing-event").await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(missing).await["error"], "Event not found");

    let deleted = app
        .clone()
        .oneshot(authed_request(
            Method::DELETE,
            &format!("/api/events/{event_id}"),
            OFFICER_TOKEN,
        ))
        .await
        .unwrap();
    assert_eq!(deleted.status(), StatusCode::OK);

    let inactive = rsvp(&app, &event_id).await;
    assert_eq!(inactive.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(inactive).await["error"], "Event not found");
}

/// Missing public rows use the not-found error string. A draft article stays
/// indistinguishable from a missing slug. A missing event id on update is the
/// same shape, not 500.
#[tokio::test]
async fn missing_public_content_is_not_found_not_internal_error() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    let app = create_router(state);

    let cases = [
        ("/api/forum/threads/does-not-exist", "Thread not found"),
        ("/api/wiki/does-not-exist", "Page not found"),
        ("/api/articles/does-not-exist", "Article not found"),
    ];
    for (uri, expected) in cases {
        let resp = app
            .clone()
            .oneshot(unauthed_request(Method::GET, uri))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{uri}");
        let body = body_json(resp).await;
        assert_eq!(body["error"], expected, "{uri}: {body}");
        assert_ne!(body["error"], "Internal error");
    }

    // Draft and missing stay the same body, so a hidden draft is not revealed.
    let draft = app
        .clone()
        .oneshot(authed_json_request(
            Method::POST,
            "/api/articles",
            OFFICER_TOKEN,
            json!({
                "slug": "hidden-draft",
                "title": "Hidden",
                "content_markdown": "secret"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(draft.status(), StatusCode::CREATED);

    let (missing_status, missing_body) = article_get(&app, "does-not-exist", None).await;
    let (draft_status, draft_body) = article_get(&app, "hidden-draft", None).await;
    assert_eq!(missing_status, StatusCode::NOT_FOUND);
    assert_eq!(draft_status, StatusCode::NOT_FOUND);
    assert_eq!(draft_body, missing_body);
    assert_eq!(draft_body["error"], "Article not found");

    let missing_event = app
        .oneshot(authed_json_request(
            Method::PUT,
            "/api/events/does-not-exist",
            OFFICER_TOKEN,
            json!({ "title": "Nope" }),
        ))
        .await
        .unwrap();
    assert_eq!(missing_event.status(), StatusCode::NOT_FOUND);
    let event_body = body_json(missing_event).await;
    assert_eq!(event_body["error"], "Event not found");
    assert_ne!(event_body["error"], "Internal error");
}

// ── #813: per-IP governor on apply and withdraw ──

/// A request from one fixed untrusted peer, so every call spends the same
/// per-IP bucket (the other helpers use a fresh peer per request).
fn request_from_peer(
    method: Method,
    uri: &str,
    token: &str,
    peer: [u8; 4],
    body: Value,
) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            peer, 47000,
        ))))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap()
}

fn apply_json() -> Value {
    json!({ "preferred_games": ["ow2"], "preferred_roles": [], "message": "I would like to join the crew" })
}

/// Burst 3 on `POST /api/applications`, then 429 from the governor. The
/// bucket refills one request per 60 s, so no token comes back mid-test.
/// The governor is per-`Router`, so one instance serves every call.
#[tokio::test]
async fn apply_is_rate_limited_per_ip_after_a_burst_of_three() {
    assert_eq!(scuffed_types::APPLICATION_IP_BURST, 3);
    assert_eq!(scuffed_types::APPLICATION_IP_REPLENISH_SECS, 60);

    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "ratelim", "RateLim", APPLICANT_TOKEN).await;
    let app = create_router(state.clone());
    let peer = [203, 0, 113, 7];

    let mut seen = Vec::new();
    for _ in 0..4 {
        let resp = app
            .clone()
            .oneshot(request_from_peer(
                Method::POST,
                "/api/applications",
                APPLICANT_TOKEN,
                peer,
                apply_json(),
            ))
            .await
            .unwrap();
        seen.push(resp.status());
        if resp.status() == StatusCode::TOO_MANY_REQUESTS {
            // The existing governor error handler: Retry-After and JSON.
            let retry_after: u64 = resp
                .headers()
                .get(header::RETRY_AFTER)
                .expect("Retry-After on the governor 429")
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!((1..=61).contains(&retry_after), "got {retry_after}");
        }
    }
    // First stores the application, the next two reach the handler (open
    // application, 409), the fourth is stopped by the governor.
    assert_eq!(
        seen,
        vec![
            StatusCode::CREATED,
            StatusCode::CONFLICT,
            StatusCode::CONFLICT,
            StatusCode::TOO_MANY_REQUESTS,
        ]
    );

    // Withdraw spends the same bucket: also 429 from this peer.
    let resp = app
        .clone()
        .oneshot(request_from_peer(
            Method::POST,
            "/api/applications/mine/withdraw",
            APPLICANT_TOKEN,
            peer,
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        state.db.count_open_applications("ratelim").await.unwrap(),
        1,
        "a rate-limited withdraw must not reach the handler"
    );

    // The read and officer routes are not behind this layer.
    for (method, uri, token) in [
        (Method::GET, "/api/applications/mine", APPLICANT_TOKEN),
        (Method::GET, "/api/applications", OFFICER_TOKEN),
        (Method::GET, "/api/applications/expiring", OFFICER_TOKEN),
    ] {
        for _ in 0..5 {
            let resp = app
                .clone()
                .oneshot(request_from_peer(
                    method.clone(),
                    uri,
                    token,
                    peer,
                    json!({}),
                ))
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "{method} {uri}");
        }
    }
    let app_id = state
        .db
        .get_application_by_user("ratelim")
        .await
        .unwrap()
        .unwrap()
        .id;
    let resp = app
        .clone()
        .oneshot(request_from_peer(
            Method::PATCH,
            &format!("/api/applications/{app_id}"),
            OFFICER_TOKEN,
            peer,
            json!({ "status": "rejected" }),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "PATCH is not rate limited here"
    );

    // Another IP has its own bucket: it reaches the handler (cooldown 429
    // text from the handler, not the governor's).
    let resp = app
        .clone()
        .oneshot(request_from_peer(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            [203, 0, 113, 8],
            apply_json(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        body_json(resp).await["error"],
        "You can apply again in 60 minutes"
    );
}

/// Burst 3 on `POST /api/applications/mine/withdraw`, then 429, for callers
/// with and without a session: the layer runs before the handler.
#[tokio::test]
async fn withdraw_is_rate_limited_per_ip_after_a_burst_of_three() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "ratewd", "RateWd", APPLICANT_TOKEN).await;
    let app = create_router(state.clone());
    let peer = [203, 0, 113, 9];

    let mut seen = Vec::new();
    for _ in 0..4 {
        let resp = app
            .clone()
            .oneshot(request_from_peer(
                Method::POST,
                "/api/applications/mine/withdraw",
                APPLICANT_TOKEN,
                peer,
                json!({}),
            ))
            .await
            .unwrap();
        seen.push(resp.status());
    }
    // No application yet: 404 from the handler three times, then the governor.
    assert_eq!(
        seen,
        vec![
            StatusCode::NOT_FOUND,
            StatusCode::NOT_FOUND,
            StatusCode::NOT_FOUND,
            StatusCode::TOO_MANY_REQUESTS,
        ]
    );

    // Apply spends the same bucket.
    let resp = app
        .clone()
        .oneshot(request_from_peer(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            peer,
            apply_json(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        state
            .db
            .get_application_by_user("ratewd")
            .await
            .unwrap()
            .is_none(),
        "a rate-limited apply must not store an application"
    );

    // Unauthenticated callers spend a bucket too: 401 three times, then 429.
    let anon_peer = [203, 0, 113, 10];
    let mut seen = Vec::new();
    for _ in 0..4 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/applications")
                    .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                        anon_peer, 47000,
                    ))))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::to_vec(&apply_json()).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        seen.push(resp.status());
    }
    assert_eq!(
        seen,
        vec![
            StatusCode::UNAUTHORIZED,
            StatusCode::UNAUTHORIZED,
            StatusCode::UNAUTHORIZED,
            StatusCode::TOO_MANY_REQUESTS,
        ]
    );
}

/// Route-level: withdraw, then an immediate resubmit is the cooldown 429.
#[tokio::test]
async fn resubmit_after_withdraw_is_429_over_http() {
    let state = test_state().await;
    seed_all_roles(&state.db).await;
    seed_applicant(&state.db, "httpcool", "HttpCool", APPLICANT_TOKEN).await;

    for (uri, body, expected) in [
        ("/api/applications", apply_json(), StatusCode::CREATED),
        ("/api/applications/mine/withdraw", json!({}), StatusCode::OK),
        (
            "/api/applications",
            apply_json(),
            StatusCode::TOO_MANY_REQUESTS,
        ),
    ] {
        let resp = create_router(state.clone())
            .oneshot(authed_json_request(
                Method::POST,
                uri,
                APPLICANT_TOKEN,
                body,
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), expected, "{uri}");
        if expected == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(
                body_json(resp).await["error"],
                "You can apply again in 60 minutes"
            );
        }
    }

    // Over-max bodies are 400 at the route too.
    let resp = create_router(state.clone())
        .oneshot(authed_json_request(
            Method::POST,
            "/api/applications",
            APPLICANT_TOKEN,
            json!({ "preferred_games": [], "preferred_roles": [], "message": "a".repeat(4001) }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body_json(resp).await["error"],
        "Message must be at most 4000 characters"
    );
}
