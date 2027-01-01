//! Per-account Overwatch stats (#1333): ingest, owner routes, `?account=`,
//! and crew-facing hide rules.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use scuffed_auth::SessionConfig;
use scuffed_auth::crypto::hash_session_token;
use scuffed_db::Database;
use scuffed_db::migrations::run_migrations;
use scuffed_site_server::create_router;
use scuffed_site_server::state::{AppState, OAuthConfig};

const OWNER: &str = "acctowner";
const OTHER: &str = "acctother";
const OFFICER: &str = "acctofficer";
const OWNER_SESSION: &str = "acct-owner-session";
const OTHER_SESSION: &str = "acct-other-session";
const OFFICER_SESSION: &str = "acct-officer-session";
const OWNER_DAEMON: &str = "acct-owner-daemon";

async fn test_state() -> AppState {
    let db = Database::connect_memory().await.expect("in-memory DB");
    run_migrations(&db.client).await.expect("migrations");
    run_migrations(&db.client)
        .await
        .expect("migrations stay idempotent");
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
        nostr_challenge_key: [0u8; 32],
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
    }
}

async fn seed_member(
    db: &Database,
    user: &str,
    member: &str,
    name: &str,
    role: &str,
    session: &str,
) {
    let pid = format!("{user}-provider-id");
    let pid_hash = hash_session_token(&pid);
    db.client
        .query(format!(
            r#"CREATE user:{user} SET
                provider = 'discord',
                username = '{name}',
                avatar_url = NONE,
                provider_id = '{pid}',
                provider_id_hash = '{pid_hash}',
                provider_id_encrypted = NONE,
                created_at = time::now()"#
        ))
        .await
        .expect("seed user")
        .check()
        .expect("seed user");
    db.client
        .query(format!(
            r#"CREATE member:{member} SET
                user_id = '{user}',
                org_role = '{role}',
                display_name = '{name}',
                bio = NONE,
                avatar_url = NONE,
                timezone = NONE,
                pronouns = NONE,
                availability_status = NONE,
                joined_at = time::now(),
                is_active = true"#
        ))
        .await
        .expect("seed member")
        .check()
        .expect("seed member");
    db.client
        .query(format!(
            r#"CREATE session:sess_{member} SET
                user_id = '{user}',
                token = $tok,
                expires_at = time::now() + 365d,
                created_at = time::now()"#
        ))
        .bind(("tok", hash_session_token(session)))
        .await
        .expect("seed session")
        .check()
        .expect("seed session");
}

async fn harness() -> (AppState, axum::Router) {
    let state = test_state().await;
    seed_member(
        &state.db,
        "owneruser",
        OWNER,
        "RiverHawk",
        "member",
        OWNER_SESSION,
    )
    .await;
    seed_member(
        &state.db,
        "otheruser",
        OTHER,
        "MossLane",
        "member",
        OTHER_SESSION,
    )
    .await;
    seed_member(
        &state.db,
        "officeruser",
        OFFICER,
        "PikeWard",
        "officer",
        OFFICER_SESSION,
    )
    .await;
    state
        .db
        .create_daemon_token(OWNER, OWNER_DAEMON, "tracker")
        .await
        .expect("daemon token");
    let app = create_router(state.clone());
    (state, app)
}

fn game(session_id: &str, account: Option<Value>) -> Value {
    let mut row = json!({
        "session_id": session_id,
        "hero": "Ana",
        "map_name": "Oasis",
        "game_mode": "control",
        "role": "Support",
        "outcome": "victory",
        "elims": 10,
        "deaths": 2,
        "assists": 5,
        "damage": 4000,
        "healing": 8000,
        "mitigation": 0,
        "played_at": "2026-10-21T13:40:00Z",
        "edited": false,
        "recognizer": "ocr-v1"
    });
    if let Some(account) = account {
        row["account"] = account;
    }
    row
}

fn stadium_game(session_id: &str) -> Value {
    let mut row = game(session_id, None);
    row["rank"] = json!({
        "queue": { "value": "stadium", "confidence": 1.0 }
    });
    row
}

fn request(method: Method, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 41)),
            9,
        )));
    if !token.is_empty() {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&value).unwrap())
        }
        None => Body::empty(),
    };
    builder.body(body).unwrap()
}

async fn send(app: &axum::Router, req: Request<Body>) -> (StatusCode, Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(json!({}));
    (status, body)
}

async fn upload(app: &axum::Router, body: Value) -> Value {
    let (status, json) = send(
        app,
        request(Method::POST, "/api/stats/upload", OWNER_DAEMON, Some(body)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    json
}

async fn get(app: &axum::Router, uri: &str, token: &str) -> (StatusCode, Value) {
    send(app, request(Method::GET, uri, token, None)).await
}

async fn board_games(app: &axum::Router) -> u64 {
    let (status, board) = get(app, "/api/public/leaderboards?metric=games&limit=10", "").await;
    assert_eq!(status, StatusCode::OK, "{board}");
    board["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["member_id"] == OWNER)
        .and_then(|r| r["games"].as_u64())
        .unwrap_or(0)
}

#[tokio::test]
async fn older_upload_without_account_keeps_previous_totals() {
    let (_state, app) = harness().await;
    let uploaded = upload(
        &app,
        json!({ "matches": [game("legacy-1", None), game("legacy-2", None)] }),
    )
    .await;
    assert_eq!(uploaded["inserted"], 2);
    assert!(uploaded.get("account_ignored").is_none(), "{uploaded}");

    let (status, accounts) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(accounts["accounts"], json!([]));

    let (status, stats) = get(&app, "/api/stats/me", OWNER_SESSION).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stats["total_matches"], 2);
}

#[tokio::test]
async fn upload_strips_discriminator_and_counts_invalid_account() {
    let (state, app) = harness().await;
    let uploaded = upload(
        &app,
        json!({
            "main_account": "RiverMain#9999",
            "matches": [
                game("s-main", Some(json!("RiverMain#9999"))),
                game("s-bad", Some(json!(12))),
                game("s-short", Some(json!("ab")))
            ]
        }),
    )
    .await;
    assert_eq!(uploaded["inserted"], 3);
    assert_eq!(uploaded["account_ignored"], 2);

    let (status, accounts) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    assert_eq!(status, StatusCode::OK);
    let rows = accounts["accounts"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "RiverMain");
    assert_eq!(rows[0]["is_main"], true);
    assert_eq!(rows[0]["hidden"], false);
    assert!(!rows[0]["name"].as_str().unwrap().contains('#'));

    let stored: Vec<String> = state
        .db
        .client
        .query("SELECT VALUE name FROM member_ow_account")
        .await
        .unwrap()
        .take(0)
        .unwrap();
    assert_eq!(stored, vec!["RiverMain".to_string()]);
}

#[tokio::test]
async fn reupload_without_account_keeps_the_stored_tag() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({ "matches": [game("keep-1", Some(json!("RiverMain")))] }),
    )
    .await;
    upload(&app, json!({ "matches": [game("keep-1", None)] })).await;

    let (status, page) = get(&app, "/api/stats/me/matches", OWNER_SESSION).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["data"][0]["account"]["name"], "RiverMain");
}

#[tokio::test]
async fn second_account_starts_hidden_and_crew_default_is_main() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({
            "matches": [
                game("main-1", Some(json!("RiverMain"))),
                game("alt-1", Some(json!("RiverAlt")))
            ]
        }),
    )
    .await;

    let (_status, owner) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    let rows = owner["accounts"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let alt = rows.iter().find(|r| r["name"] == "RiverAlt").unwrap();
    assert_eq!(alt["hidden"], true);
    assert_eq!(alt["is_main"], false);

    let (_status, me) = get(&app, "/api/stats/me", OWNER_SESSION).await;
    assert_eq!(me["total_matches"], 1);
    let (_status, all) = get(&app, "/api/stats/me?account=all", OWNER_SESSION).await;
    assert_eq!(all["total_matches"], 2);
    let (_status, alt_only) = get(
        &app,
        &format!("/api/stats/me?account={}", alt["id"].as_str().unwrap()),
        OWNER_SESSION,
    )
    .await;
    assert_eq!(alt_only["total_matches"], 1);

    let (status, crew_accounts) = get(
        &app,
        &format!("/api/stats/member/{OWNER}/accounts"),
        OTHER_SESSION,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let crew_rows = crew_accounts["accounts"].as_array().unwrap();
    assert_eq!(crew_rows.len(), 1);
    assert_eq!(crew_rows[0]["name"], "RiverMain");
    assert!(crew_rows[0].get("hidden").is_none());
    assert!(crew_rows[0].get("aliases").is_none());

    let (_status, crew) = get(&app, &format!("/api/stats/member/{OWNER}"), OTHER_SESSION).await;
    assert_eq!(crew["total_matches"], 1);

    let (status, hidden) = get(
        &app,
        &format!(
            "/api/stats/member/{OWNER}?account={}",
            alt["id"].as_str().unwrap()
        ),
        OTHER_SESSION,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(hidden["error"], "Account not found");
}

#[tokio::test]
async fn hidden_games_stay_off_crew_match_reads_and_leaderboards() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({
            "matches": [
                game("main-1", Some(json!("RiverMain"))),
                game("alt-1", Some(json!("RiverAlt")))
            ]
        }),
    )
    .await;

    let (_status, owner_page) = get(&app, "/api/stats/me/matches?account=all", OWNER_SESSION).await;
    let alt_match = owner_page["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["session_id"] == "alt-1")
        .unwrap();
    let alt_id = alt_match["id"].as_str().unwrap();

    let (status, hidden) = get(
        &app,
        &format!("/api/stats/member/{OWNER}/matches/{alt_id}"),
        OFFICER_SESSION,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    assert_eq!(hidden["error"], "Match not found");

    let (status, list) = get(
        &app,
        &format!("/api/stats/member/{OWNER}/matches?account=all"),
        OFFICER_SESSION,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let sessions: Vec<&str> = list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["session_id"].as_str().unwrap())
        .collect();
    assert_eq!(sessions, vec!["main-1"]);

    let (status, board) = get(&app, "/api/public/leaderboards?metric=games&limit=10", "").await;
    assert_eq!(status, StatusCode::OK);
    let row = board["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["member_id"] == OWNER)
        .expect("owner on board");
    assert_eq!(row["games"], 1);

    let (status, heroes) = get(
        &app,
        &format!("/api/public/members/{OWNER}/heroes?top=3"),
        OTHER_SESSION,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(heroes[0]["games"], 1);

    let (status, roster) = get(&app, "/api/public/members?hero=ana", OTHER_SESSION).await;
    assert_eq!(status, StatusCode::OK);
    let member = roster["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == OWNER)
        .expect("owner on roster");
    assert_eq!(member["hero_scoped"]["games"], 1);
}

/// The members list and the leaderboard find Lúcio games for the name the
/// hero list sends now and for the plain one older links carry.
#[tokio::test]
async fn hero_filter_finds_an_accented_hero_in_either_spelling() {
    let (_state, app) = harness().await;
    let mut lucio = game("lucio-1", Some(json!("RiverMain")));
    lucio["hero"] = json!("Lucio");
    upload(&app, json!({ "matches": [lucio] })).await;
    for hero in ["L%C3%BAcio", "Lucio"] {
        let (status, roster) = get(
            &app,
            &format!("/api/public/members?hero={hero}"),
            OTHER_SESSION,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{hero}");
        let member = roster["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == OWNER)
            .expect("owner on roster");
        assert_eq!(member["hero_scoped"]["games"], 1, "{hero}");
        let (status, board) = get(
            &app,
            &format!("/api/public/leaderboards?metric=games&limit=10&hero={hero}"),
            "",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{hero}");
        assert_eq!(board["rows"][0]["games"], 1, "{hero}: {board}");
    }
}

#[tokio::test]
async fn hiding_main_empties_crew_default_and_invalidates_leaderboard() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({ "matches": [game("main-1", Some(json!("RiverMain")))] }),
    )
    .await;
    assert_eq!(board_games(&app).await, 1);

    let (_status, accounts) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    let id = accounts["accounts"][0]["id"].as_str().unwrap();
    let (status, patched) = send(
        &app,
        request(
            Method::PATCH,
            &format!("/api/stats/me/accounts/{id}"),
            OWNER_SESSION,
            Some(json!({ "hidden": true })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["hidden"], true);

    let (_status, crew) = get(&app, &format!("/api/stats/member/{OWNER}"), OTHER_SESSION).await;
    assert_eq!(crew["total_matches"], 0);

    assert_eq!(board_games(&app).await, 0);
}

#[tokio::test]
async fn merge_moves_games_and_keeps_the_old_name_as_an_alias() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({
            "matches": [
                game("old-1", Some(json!("RiverOld"))),
                game("new-1", Some(json!("RiverNew")))
            ]
        }),
    )
    .await;
    let (_status, accounts) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    let rows = accounts["accounts"].as_array().unwrap();
    let source = rows.iter().find(|r| r["name"] == "RiverNew").unwrap();
    let target = rows.iter().find(|r| r["name"] == "RiverOld").unwrap();

    let (status, merged) = send(
        &app,
        request(
            Method::POST,
            &format!(
                "/api/stats/me/accounts/{}/merge",
                source["id"].as_str().unwrap()
            ),
            OWNER_SESSION,
            Some(json!({ "into": target["id"] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{merged}");
    assert_eq!(merged["name"], "RiverOld");
    assert!(
        merged["aliases"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "RiverNew")
    );
    assert_eq!(merged["matches"], 2);

    upload(
        &app,
        json!({ "matches": [game("later-1", Some(json!("rivernew")))] }),
    )
    .await;
    let (_status, page) = get(&app, "/api/stats/me/matches?account=all", OWNER_SESSION).await;
    let later = page["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["session_id"] == "later-1")
        .unwrap();
    assert_eq!(later["account"]["name"], "RiverOld");
}

#[tokio::test]
async fn omitted_queue_still_drops_stadium_from_main_averages() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({
            "matches": [
                game("main-1", Some(json!("RiverMain"))),
                stadium_game("stad-1")
            ]
        }),
    )
    .await;
    let (_status, stats) = get(&app, "/api/stats/me", OWNER_SESSION).await;
    assert_eq!(stats["total_matches"], 1);
    let (_status, listed) = get(&app, "/api/stats/me/matches", OWNER_SESSION).await;
    assert_eq!(listed["data"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn owner_routes_require_a_session_and_reject_is_main_false() {
    let (_state, app) = harness().await;
    let (status, body) = get(&app, "/api/stats/me/accounts", "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");

    upload(
        &app,
        json!({ "matches": [game("main-1", Some(json!("RiverMain")))] }),
    )
    .await;
    let (_status, accounts) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    let id = accounts["accounts"][0]["id"].as_str().unwrap();
    let (status, body) = send(
        &app,
        request(
            Method::PATCH,
            &format!("/api/stats/me/accounts/{id}"),
            OWNER_SESSION,
            Some(json!({ "is_main": false })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        "is_main can only be set to true; make another account main instead"
    );
}

#[tokio::test]
async fn concurrent_first_uploads_keep_one_main() {
    let (state, app) = harness().await;
    let left = upload(
        &app,
        json!({ "matches": [game("race-a", Some(json!("RiverMain")))] }),
    );
    let right = upload(
        &app,
        json!({ "matches": [game("race-b", Some(json!("RiverAlt")))] }),
    );
    let (a, b) = tokio::join!(left, right);
    assert_eq!(a["inserted"], 1);
    assert_eq!(b["inserted"], 1);

    let rows: Vec<(String, bool, bool)> = state
        .db
        .client
        .query(
            "SELECT VALUE [name, is_main, hidden] FROM member_ow_account WHERE merged_into IS NONE",
        )
        .await
        .unwrap()
        .take(0)
        .unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows.iter().filter(|r| r.1).count(), 1, "{rows:?}");
    let hidden_non_main: Vec<_> = rows.iter().filter(|r| !r.1).collect();
    assert_eq!(hidden_non_main.len(), 1, "{rows:?}");
    assert!(hidden_non_main[0].2, "{rows:?}");

    let (status, crew) = get(
        &app,
        &format!("/api/stats/member/{OWNER}/accounts"),
        OTHER_SESSION,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{crew}");
    assert_eq!(crew["accounts"].as_array().unwrap().len(), 1, "{crew}");
}

#[tokio::test]
async fn ordinary_upload_does_not_refresh_cached_leaderboard() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({ "matches": [game("main-1", Some(json!("RiverMain")))] }),
    )
    .await;
    assert_eq!(board_games(&app).await, 1);

    upload(
        &app,
        json!({ "matches": [game("main-2", Some(json!("RiverMain")))] }),
    )
    .await;
    assert_eq!(
        board_games(&app).await,
        1,
        "ordinary uploads must leave the cached board until the TTL"
    );
}

#[tokio::test]
async fn retagging_untagged_game_onto_hidden_account_invalidates_leaderboard() {
    let (_state, app) = harness().await;
    upload(
        &app,
        json!({
            "matches": [
                game("main-1", Some(json!("RiverMain"))),
                game("alt-1", Some(json!("RiverAlt"))),
                game("loose-1", None)
            ]
        }),
    )
    .await;
    assert_eq!(board_games(&app).await, 2);

    upload(
        &app,
        json!({ "matches": [game("loose-1", Some(json!("RiverAlt")))] }),
    )
    .await;
    assert_eq!(board_games(&app).await, 1);

    let (status, crew) = get(&app, &format!("/api/stats/member/{OWNER}"), OTHER_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{crew}");
    assert_eq!(crew["total_matches"], 1);
}

#[tokio::test]
async fn concurrent_creates_respect_the_account_cap() {
    let (state, app) = harness().await;
    for i in 1..=19 {
        let name = format!("River{i:02}");
        let key = name.to_lowercase();
        let main = i == 1;
        state
            .db
            .client
            .query(format!(
                "CREATE member_ow_account:cap{i:02} SET
                    member_id = $mid, name = $name, name_key = $key,
                    aliases = [], alias_keys = [],
                    is_main = $main, hidden = $hidden,
                    merged_into = NONE, created_at = time::now()"
            ))
            .bind(("mid", OWNER.to_string()))
            .bind(("name", name))
            .bind(("key", key))
            .bind(("main", main))
            .bind(("hidden", !main))
            .await
            .unwrap()
            .check()
            .unwrap();
    }

    let left = upload(
        &app,
        json!({ "matches": [game("cap-20", Some(json!("River20")))] }),
    );
    let right = upload(
        &app,
        json!({ "matches": [game("cap-21", Some(json!("River21")))] }),
    );
    let (a, b) = tokio::join!(left, right);
    assert_eq!(a["inserted"], 1);
    assert_eq!(b["inserted"], 1);

    let names: Vec<String> = state
        .db
        .client
        .query("SELECT VALUE name FROM member_ow_account")
        .await
        .unwrap()
        .take(0)
        .unwrap();
    assert_eq!(names.len(), 20, "{names:?}");
    let ignored = a
        .get("account_ignored")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        + b.get("account_ignored")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
    assert_eq!(ignored, 1, "{a} {b}");
}

#[tokio::test]
async fn upload_racing_main_change_keeps_one_main_and_does_not_rehide() {
    let (state, app) = harness().await;
    upload(
        &app,
        json!({
            "matches": [
                game("main-1", Some(json!("RiverMain"))),
                game("alt-1", Some(json!("RiverAlt")))
            ]
        }),
    )
    .await;
    let (_status, accounts) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    let alt = accounts["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "RiverAlt")
        .unwrap();
    let alt_id = alt["id"].as_str().unwrap().to_string();
    let (status, patched) = send(
        &app,
        request(
            Method::PATCH,
            &format!("/api/stats/me/accounts/{alt_id}"),
            OWNER_SESSION,
            Some(json!({ "hidden": false })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");

    let upload_fut = upload(
        &app,
        json!({ "matches": [game("third-1", Some(json!("RiverThird")))] }),
    );
    let patch_fut = send(
        &app,
        request(
            Method::PATCH,
            &format!("/api/stats/me/accounts/{alt_id}"),
            OWNER_SESSION,
            Some(json!({ "is_main": true })),
        ),
    );
    let (uploaded, (patch_status, patch_body)) = tokio::join!(upload_fut, patch_fut);
    assert_eq!(uploaded["inserted"], 1);
    assert_eq!(patch_status, StatusCode::OK, "{patch_body}");

    let (_status, owner) = get(&app, "/api/stats/me/accounts", OWNER_SESSION).await;
    let rows = owner["accounts"].as_array().unwrap();
    assert_eq!(rows.iter().filter(|r| r["is_main"] == true).count(), 1);
    let alt = rows.iter().find(|r| r["name"] == "RiverAlt").unwrap();
    assert_eq!(alt["hidden"], false, "{owner}");
    let third = rows.iter().find(|r| r["name"] == "RiverThird").unwrap();
    assert_eq!(third["hidden"], true, "{owner}");
    assert_eq!(third["is_main"], false, "{owner}");

    let mains: Vec<bool> = state
        .db
        .client
        .query("SELECT VALUE is_main FROM member_ow_account WHERE merged_into IS NONE")
        .await
        .unwrap()
        .take(0)
        .unwrap();
    assert_eq!(mains.iter().filter(|m| **m).count(), 1, "{mains:?}");
}
