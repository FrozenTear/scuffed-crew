//! Opt-in training crops from the tracker (`/api/training-crops`, alpha.3
//! item 14): sync token auth on exactly upload, own consent read and own
//! deletes (setting consent is session only), per-kind consent, `full_screen`
//! refusal (upload and consent), metadata, per-kind PNG bounds, caps, the
//! per-kind and per-IP limiters, officer counts, admin reads, and the hero
//! icon routes still seeing only hero icons.
//!
//! Members: an owner who contributes, another member, an officer and an
//! admin, each with a session and a tracker sync token. Crops are written to
//! a fresh directory under the system temp dir, which each test removes.

use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use chrono::Utc;
use http_body_util::BodyExt;
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};
use tower::ServiceExt;

use scuffed_auth::SessionConfig;
use scuffed_auth::crypto::hash_session_token;
use scuffed_db::migrations::run_migrations;
use scuffed_db::{Database, NewTrainingCrop, TrainingCrop};
use scuffed_site_server::create_router;
use scuffed_site_server::hero_icons::HeroIconStore;
use scuffed_site_server::state::{AppState, OAuthConfig};
use scuffed_types::{
    CropKind, HERO_ICON_MAX_FILES_PER_UPLOAD, HERO_ICON_MAX_REQUEST_BYTES, HERO_ICON_RATE_BURST,
    MAP_NAME_MAX_BYTES, MAP_NAME_MAX_PER_MEMBER, MAP_NAME_MAX_WIDTH, RANK_MAX_BYTES,
    RANK_MAX_HEIGHT, RANK_MAX_PER_MEMBER, RANK_MAX_WIDTH, RANK_MIN_SCREEN_HEIGHT,
    RANK_MIN_SCREEN_WIDTH, STATS_UPLOAD_IP_BURST, TrainingCropMeta,
};

const OWNER: &str = "cropowner";
const OTHER: &str = "cropother";
const OFFICER: &str = "cropofficer";
const ADMIN: &str = "cropadmin";

const OWNER_SESSION: &str = "crops-owner-session";
const OTHER_SESSION: &str = "crops-other-session";
const OFFICER_SESSION: &str = "crops-officer-session";
const ADMIN_SESSION: &str = "crops-admin-session";

const OWNER_TOKEN: &str = "crops-owner-sync-token";
const OTHER_TOKEN: &str = "crops-other-sync-token";
const OFFICER_TOKEN: &str = "crops-officer-sync-token";
const ADMIN_TOKEN: &str = "crops-admin-sync-token";

const BOUNDARY: &str = "training-crop-test-boundary";
const TRACKER_UA: &str = "scuffed-stat-tracker/0.6.0-alpha.3";

type Got = (StatusCode, Value);

async fn test_state(hero_icons: HeroIconStore) -> AppState {
    let db = Database::connect_memory().await.expect("in-memory DB");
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
        hero_icons,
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
        nostr_status: scuffed_site_server::nostr_status::NostrStatus::new(),
    }
}

/// Seed a user, an active member, a session and a sync token. The display
/// name is the member id.
async fn seed_member(db: &Database, member: &str, role: &str, session: &str, token: &str) {
    let user = format!("u_{member}");
    let pid = format!("{user}-provider-id");
    let pid_hash = hash_session_token(&pid);
    db.client
        .query(format!(
            r#"CREATE user:{user} SET
                provider = 'discord',
                username = '{member}',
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
                display_name = '{member}',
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
    db.create_daemon_token(member, token, "tracker")
        .await
        .expect("sync token");
}

struct World {
    app: axum::Router,
    state: AppState,
}

impl World {
    fn dir(&self) -> &Path {
        self.state.hero_icons.dir()
    }

    fn db(&self) -> &Database {
        &self.state.db
    }

    fn cleanup(&self) {
        let _ = std::fs::remove_dir_all(self.dir());
    }

    async fn rows_of(&self, member: &str) -> Vec<TrainingCrop> {
        self.db()
            .list_training_crops_for_member(member, None, None)
            .await
            .expect("rows")
    }
}

async fn world_with(hero_icons: HeroIconStore) -> World {
    let state = test_state(hero_icons).await;
    seed_member(&state.db, OWNER, "member", OWNER_SESSION, OWNER_TOKEN).await;
    seed_member(&state.db, OTHER, "member", OTHER_SESSION, OTHER_TOKEN).await;
    seed_member(
        &state.db,
        OFFICER,
        "officer",
        OFFICER_SESSION,
        OFFICER_TOKEN,
    )
    .await;
    seed_member(&state.db, ADMIN, "admin", ADMIN_SESSION, ADMIN_TOKEN).await;
    let app = create_router(state.clone());
    World { app, state }
}

async fn world() -> World {
    world_with(HeroIconStore::in_temp_dir()).await
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let canvas = RgbaImage::from_pixel(width, height, Rgba([30, 140, 220, 255]));
    let mut out = Cursor::new(Vec::new());
    canvas.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A PNG of random pixels, so it does not compress: about `width * height * 4`
/// bytes.
fn noise_png(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let canvas = RgbaImage::from_fn(width, height, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [a, b, c, d] = state.to_le_bytes();
        Rgba([a, b, c, d | 1])
    });
    let mut out = Cursor::new(Vec::new());
    canvas.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

/// One multipart part: name and bytes.
type Part = (&'static str, Vec<u8>);

fn meta(value: Value) -> Part {
    ("meta", serde_json::to_vec(&value).unwrap())
}

fn crop(width: u32, height: u32) -> Part {
    ("crop", png(width, height))
}

/// `pairs` meta and crop pairs with the same metadata.
fn pairs(count: usize, value: Value) -> Vec<Part> {
    let mut parts = Vec::new();
    for _ in 0..count {
        parts.push(meta(value.clone()));
        parts.push(crop(40, 16));
    }
    parts
}

fn multipart_body(parts: &[Part]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, bytes) in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        let head = if *name == "crop" {
            format!(
                "Content-Disposition: form-data; name=\"{name}\"; filename=\"crop.png\"\r\n\
                 Content-Type: image/png\r\n\r\n"
            )
        } else {
            format!(
                "Content-Disposition: form-data; name=\"{name}\"\r\n\
                 Content-Type: application/json\r\n\r\n"
            )
        };
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// A fresh client address per request, so the per-IP training crop limit
/// only trips in the test that is about it.
fn next_ip() -> IpAddr {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // 198.18.0.0/15, the benchmarking range.
    let n = NEXT.fetch_add(1, Ordering::Relaxed) % (1 << 17);
    IpAddr::V4(Ipv4Addr::from(0xC612_0000u32 + n))
}

fn base_request(method: Method, uri: &str, token: Option<&str>) -> axum::http::request::Builder {
    base_request_from(next_ip(), method, uri, token)
}

fn base_request_from(
    ip: IpAddr,
    method: Method,
    uri: &str,
    token: Option<&str>,
) -> axum::http::request::Builder {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(SocketAddr::new(ip, 9)))
        .header(header::USER_AGENT, TRACKER_UA);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder
}

async fn read_json(resp: Response) -> Got {
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Got {
    let mut builder = base_request(method, uri, token);
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&value).unwrap())
        }
        None => Body::empty(),
    };
    let resp = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    read_json(resp).await
}

async fn get(app: &axum::Router, uri: &str, token: &str) -> Got {
    call(app, Method::GET, uri, Some(token), None).await
}

async fn delete(app: &axum::Router, uri: &str, token: &str) -> Got {
    call(app, Method::DELETE, uri, Some(token), None).await
}

async fn upload(app: &axum::Router, token: &str, kind: &str, parts: &[Part]) -> Got {
    let uri = format!("/api/training-crops?kind={kind}");
    let request = base_request(Method::POST, &uri, Some(token))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(multipart_body(parts)))
        .unwrap();
    read_json(app.clone().oneshot(request).await.unwrap()).await
}

async fn set_consent(app: &axum::Router, token: &str, body: Value) -> Value {
    let uri = "/api/training-crops/consent";
    let (status, got) = call(app, Method::PUT, uri, Some(token), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "consent put: {got}");
    got
}

fn files_on_disk(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn crop_ids(got: &Got) -> Vec<String> {
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    got.1["crops"]
        .as_array()
        .expect("crops")
        .iter()
        .map(|c| c["id"].as_str().expect("id").to_string())
        .collect()
}

fn assert_error(got: &Got, status: StatusCode, code: &str) {
    assert_eq!(got.0, status, "{}", got.1);
    assert_eq!(got.1["error"], json!(code), "{}", got.1);
}

fn full_meta() -> Value {
    json!({
        "screen": "scoreboard",
        "slot_type": "ally",
        "slot_index": 3,
        "game_token": "4f2a9c1e7b0d3e5f6a7b8c9d0e1f2a3b",
        "score": 0.93,
        "runner_up": 0.41,
        "margin": 0.52,
        "icon_set_version": "2026.11.1",
        "spot_version": "v3",
        "vote_card_filled": true,
        "locked_in": false,
        "screen_width": 2560,
        "screen_height": 1440,
        "ui_scale": 100.0,
        "found_spot": { "x": 10, "y": 20, "w": 40, "h": 16 },
        "found_confidence": 0.8
    })
}

/// Seed `count` crop rows (no files) of `kind` for `member`.
async fn seed_rows(db: &Database, member: &str, kind: CropKind, count: u32, prefix: u32) {
    for i in 0..count {
        let id = format!("{prefix:08x}{i:024x}");
        let row = NewTrainingCrop {
            id: id.clone(),
            member_id: member.to_string(),
            kind,
            hero: (kind == CropKind::HeroIcon).then(|| "Ana".to_string()),
            file_name: format!("{id}.png"),
            size_bytes: 10,
            width: 40,
            height: 16,
            created_at: Utc::now(),
            tracker_version: None,
            meta: TrainingCropMeta::default(),
        };
        db.insert_training_crop(&row).await.expect("seed crop row");
    }
}

#[tokio::test]
async fn sync_token_upload_with_consent_stores_every_field() {
    let w = world().await;
    let consent = set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": false, "stat_digits": true, "map_name": false, "rank": false })
    );
    let (status, read) = get(&w.app, "/api/training-crops/consent", OWNER_TOKEN).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read, consent);

    let parts = vec![
        meta(full_meta()),
        crop(40, 16),
        meta(json!({})),
        crop(24, 12),
    ];
    let got = upload(&w.app, OWNER_TOKEN, "stat_digits", &parts).await;
    let ids = crop_ids(&got);
    assert_eq!(ids.len(), 2);
    assert_eq!(got.1["kind"], json!("stat_digits"));
    let first = &got.1["crops"][0];
    assert_eq!(first["kind"], json!("stat_digits"));
    assert_eq!(first["tracker_version"], json!("0.6.0-alpha.3"));
    assert_eq!(first["meta"], full_meta());
    assert_eq!(first["width"], json!(40));
    assert_eq!(first["height"], json!(16));
    assert_eq!(
        first["thumbnail_url"],
        json!(format!("/api/training-crops/{}/image", ids[0]))
    );
    assert_eq!(got.1["crops"][1]["meta"], json!({}));
    assert!(got.1["crops"][1].get("hero").is_none());

    let stored = w.rows_of(OWNER).await;
    assert_eq!(stored.len(), 2);
    let row = stored.iter().find(|c| c.id == ids[0]).expect("row");
    assert_eq!(row.kind, CropKind::StatDigits);
    assert_eq!(
        row.meta.game_token.as_deref(),
        Some("4f2a9c1e7b0d3e5f6a7b8c9d0e1f2a3b")
    );
    assert_eq!(row.meta.found_spot.map(|s| s.w), Some(40));
    assert_eq!(row.meta.screen_width, Some(2560));
    let mut expected: Vec<String> = ids.iter().map(|id| format!("{id}.png")).collect();
    expected.sort();
    assert_eq!(files_on_disk(w.dir()), expected);

    // The owner reads them back with a session, newest (last part) first.
    let (status, mine) = get(&w.app, "/api/training-crops/mine", OWNER_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    assert_eq!(mine["consent"]["stat_digits"], json!(true));
    let listed: Vec<&str> = mine["crops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, vec![ids[1].as_str(), ids[0].as_str()]);
    let kinds = mine["kinds"].as_array().unwrap();
    assert_eq!(kinds.len(), 4, "full_screen is never stored");
    assert_eq!(kinds[1]["kind"], json!("stat_digits"));
    assert_eq!(kinds[1]["count"], json!(2));
    assert_eq!(kinds[1]["max"], json!(1000));

    let uri = format!("/api/training-crops/{}/image", ids[0]);
    let request = base_request(Method::GET, &uri, Some(OWNER_SESSION))
        .body(Body::empty())
        .unwrap();
    let resp = w.app.clone().oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/png");
    w.cleanup();
}

#[tokio::test]
async fn no_tracker_user_agent_stores_no_version() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "map_name": true })).await;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/training-crops?kind=map_name")
        .extension(ConnectInfo(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 60)),
            9,
        )))
        .header(header::AUTHORIZATION, format!("Bearer {OWNER_TOKEN}"))
        .header(header::USER_AGENT, "curl/8.0")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(multipart_body(&pairs(1, json!({})))))
        .unwrap();
    let got = read_json(w.app.clone().oneshot(request).await.unwrap()).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    assert!(got.1["crops"][0].get("tracker_version").is_none());
    assert_eq!(w.rows_of(OWNER).await[0].tracker_version, None);
    w.cleanup();
}

#[tokio::test]
async fn sync_token_is_refused_on_session_only_routes() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let ids = crop_ids(&upload(&w.app, OWNER_SESSION, "stat_digits", &pairs(1, json!({}))).await);
    let unauthorized = StatusCode::UNAUTHORIZED;
    let image = format!("/api/training-crops/{}/image", ids[0]);

    // Admin and officer routes, the own list and images need a session.
    for (uri, token) in [
        ("/api/training-crops", ADMIN_TOKEN),
        ("/api/training-crops/members", ADMIN_TOKEN),
        ("/api/training-crops/members", OFFICER_TOKEN),
        ("/api/training-crops/resolutions", ADMIN_TOKEN),
        ("/api/training-crops/resolutions", OFFICER_TOKEN),
        ("/api/training-crops/mine", OWNER_TOKEN),
        (image.as_str(), OWNER_TOKEN),
        (image.as_str(), ADMIN_TOKEN),
        ("/api/hero-icons", ADMIN_TOKEN),
        ("/api/hero-icons/members", OFFICER_TOKEN),
        ("/api/hero-icons/mine", OWNER_TOKEN),
        ("/api/hero-icons/opt-in", OWNER_TOKEN),
    ] {
        let got = get(&w.app, uri, token).await;
        assert_eq!(got.0, unauthorized, "{uri}: {}", got.1);
    }
    let got = delete(
        &w.app,
        &format!("/api/hero-icons/members/{OWNER}"),
        ADMIN_TOKEN,
    )
    .await;
    assert_eq!(got.0, unauthorized, "{}", got.1);

    // On the single delete a sync token never acts as staff: an admin's
    // token gets the same 404 as anyone for another member's crop.
    let uri = format!("/api/training-crops/{}", ids[0]);
    let got = delete(&w.app, &uri, ADMIN_TOKEN).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    let got = delete(&w.app, &uri, OFFICER_TOKEN).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    let got = delete(&w.app, &uri, OTHER_TOKEN).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    assert_eq!(w.rows_of(OWNER).await.len(), 1);
    assert_eq!(files_on_disk(w.dir()).len(), 1);

    // A bad token is the opaque 401, like stat reports.
    let got = get(&w.app, "/api/training-crops/consent", "not-a-token").await;
    assert_error(&got, unauthorized, "Unauthorized");
    w.cleanup();
}

#[tokio::test]
async fn upload_without_consent_is_403_and_stores_nothing() {
    let w = world().await;
    // Consent to stat digits only, then forge map name and hero icon uploads.
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &pairs(2, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    let hero = pairs(1, json!({ "hero": "ana" }));
    let got = upload(&w.app, OWNER_TOKEN, "hero_icon", &hero).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    // No consent row at all.
    let got = upload(&w.app, OTHER_SESSION, "stat_digits", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    assert!(w.rows_of(OWNER).await.is_empty());
    assert!(w.rows_of(OTHER).await.is_empty());
    assert!(files_on_disk(w.dir()).is_empty());
    w.cleanup();
}

#[tokio::test]
async fn full_screen_is_refused_and_stored_nowhere() {
    let w = world().await;
    // Its consent cannot be stored: the field is unknown, so the body is
    // refused like any other unknown kind and nothing changes.
    for body in [
        json!({ "full_screen": true }),
        json!({ "full_screen": false }),
        json!({ "map_name": true, "full_screen": true }),
    ] {
        let got = call(
            &w.app,
            Method::PUT,
            "/api/training-crops/consent",
            Some(OWNER_SESSION),
            Some(body),
        )
        .await;
        assert_error(&got, StatusCode::BAD_REQUEST, "invalid_consent");
    }
    let (_, consent) = get(&w.app, "/api/training-crops/consent", OWNER_SESSION).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": false, "stat_digits": false, "map_name": false, "rank": false })
    );
    assert!(consent.get("full_screen").is_none());
    let (_, mine) = get(&w.app, "/api/training-crops/mine", OWNER_SESSION).await;
    assert!(mine["consent"].get("full_screen").is_none());
    for token in [OWNER_TOKEN, OWNER_SESSION, OTHER_SESSION] {
        let got = upload(&w.app, token, "full_screen", &pairs(1, json!({}))).await;
        assert_error(
            &got,
            StatusCode::UNPROCESSABLE_ENTITY,
            "full_screen_not_accepted",
        );
    }
    assert!(w.rows_of(OWNER).await.is_empty());
    assert!(files_on_disk(w.dir()).is_empty());
    assert!(!w.dir().exists(), "the directory is not even created");
    w.cleanup();
}

#[tokio::test]
async fn own_deletes_via_sync_token_remove_rows_and_files() {
    let w = world().await;
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "stat_digits": true, "map_name": true }),
    )
    .await;
    let digits = crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(3, json!({}))).await);
    let maps = crop_ids(&upload(&w.app, OWNER_TOKEN, "map_name", &pairs(2, json!({}))).await);
    set_consent(&w.app, OTHER_SESSION, json!({ "map_name": true })).await;
    let theirs = crop_ids(&upload(&w.app, OTHER_TOKEN, "map_name", &pairs(1, json!({}))).await);
    assert_eq!(files_on_disk(w.dir()).len(), 6);

    // Single delete of an own crop.
    let got = delete(
        &w.app,
        &format!("/api/training-crops/{}", digits[0]),
        OWNER_TOKEN,
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    assert_eq!(got.1, json!({ "deleted": 1 }));
    assert!(!w.dir().join(format!("{}.png", digits[0])).exists());
    // Gone is 404 the second time.
    let got = delete(
        &w.app,
        &format!("/api/training-crops/{}", digits[0]),
        OWNER_TOKEN,
    )
    .await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    // Another member's crop is 404.
    let got = delete(
        &w.app,
        &format!("/api/training-crops/{}", theirs[0]),
        OWNER_TOKEN,
    )
    .await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");

    // Delete-all of one kind, then of everything.
    let got = delete(
        &w.app,
        "/api/training-crops/mine?kind=map_name",
        OWNER_TOKEN,
    )
    .await;
    assert_eq!(got.1, json!({ "deleted": 2 }));
    for id in &maps {
        assert!(!w.dir().join(format!("{id}.png")).exists());
    }
    let got = delete(&w.app, "/api/training-crops/mine?kind=bogus", OWNER_TOKEN).await;
    assert_error(&got, StatusCode::BAD_REQUEST, "unknown_crop_kind");
    let got = delete(&w.app, "/api/training-crops/mine", OWNER_TOKEN).await;
    assert_eq!(got.1, json!({ "deleted": 2 }));
    assert!(w.rows_of(OWNER).await.is_empty());
    assert_eq!(files_on_disk(w.dir()), vec![format!("{}.png", theirs[0])]);
    // Consent is kept.
    let (_, consent) = get(&w.app, "/api/training-crops/consent", OWNER_TOKEN).await;
    assert_eq!(consent["map_name"], json!(true));
    w.cleanup();
}

#[tokio::test]
async fn caps_are_per_kind() {
    let w = world().await;
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "stat_digits": true, "map_name": true }),
    )
    .await;
    seed_rows(
        w.db(),
        OWNER,
        CropKind::MapName,
        MAP_NAME_MAX_PER_MEMBER - 1,
        1,
    )
    .await;
    let limit = StatusCode::CONFLICT;

    // Two would pass the cap: none of it is stored.
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &pairs(2, json!({}))).await;
    assert_error(&got, limit, "crop_limit_reached");
    assert!(files_on_disk(w.dir()).is_empty());
    // Exactly to the cap is fine.
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, json!({}))).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    // At the cap the request is refused before the body is read.
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, json!({}))).await;
    assert_error(&got, limit, "crop_limit_reached");
    // Another kind has its own cap.
    let got = upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, json!({}))).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    assert_eq!(files_on_disk(w.dir()).len(), 2);

    // Too many crops in one request is 413.
    let got = upload(
        &w.app,
        OWNER_TOKEN,
        "stat_digits",
        &pairs(HERO_ICON_MAX_FILES_PER_UPLOAD + 1, json!({})),
    )
    .await;
    assert_error(
        &got,
        StatusCode::PAYLOAD_TOO_LARGE,
        "too_many_crops_in_request",
    );
    assert_eq!(files_on_disk(w.dir()).len(), 2);
    w.cleanup();
}

#[tokio::test]
async fn rate_limit_is_per_kind_and_hero_icons_share_the_old_bucket() {
    let w = world().await;
    // Without consent every request is 403, but each still spends a token.
    for i in 0..HERO_ICON_RATE_BURST {
        let got = upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, json!({}))).await;
        assert_eq!(got.0, StatusCode::FORBIDDEN, "request {i}: {}", got.1);
    }
    let got = upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, json!({}))).await;
    assert_eq!(got.0, StatusCode::TOO_MANY_REQUESTS, "{}", got.1);
    assert_eq!(got.1["error"], json!("rate_limited"));
    // Another kind has its own bucket.
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");

    // hero_icon via the new route spends the same bucket as /api/hero-icons.
    for _ in 0..HERO_ICON_RATE_BURST {
        let got = upload(&w.app, OTHER_TOKEN, "hero_icon", &pairs(1, json!({}))).await;
        assert_eq!(got.0, StatusCode::FORBIDDEN, "{}", got.1);
    }
    let request = base_request(
        Method::POST,
        "/api/hero-icons?hero=ana",
        Some(OTHER_SESSION),
    )
    .header(
        header::CONTENT_TYPE,
        format!("multipart/form-data; boundary={BOUNDARY}"),
    )
    .body(Body::from(multipart_body(&[("icon", png(16, 16))])))
    .unwrap();
    let resp = w.app.clone().oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    w.cleanup();
}

#[tokio::test]
async fn body_shape_and_meta_errors() {
    let w = world().await;
    // Cases rotate over four members so the per-kind limiter is not hit.
    let tokens = [OWNER_TOKEN, OTHER_TOKEN, OFFICER_TOKEN, ADMIN_TOKEN];
    for session in [OWNER_SESSION, OTHER_SESSION, OFFICER_SESSION, ADMIN_SESSION] {
        let both = json!({ "stat_digits": true, "hero_icon": true });
        set_consent(&w.app, session, both).await;
    }
    let bad = StatusCode::BAD_REQUEST;
    let cases: Vec<(&str, Vec<Part>, StatusCode, &str)> = vec![
        ("stat_digits", vec![crop(16, 16)], bad, "unexpected_field"),
        (
            "stat_digits",
            vec![meta(json!({}))],
            bad,
            "unexpected_field",
        ),
        (
            "stat_digits",
            vec![meta(json!({})), meta(json!({})), crop(16, 16)],
            bad,
            "unexpected_field",
        ),
        (
            "stat_digits",
            vec![("icon", png(16, 16))],
            bad,
            "unexpected_field",
        ),
        ("stat_digits", vec![], bad, "no_crops"),
        (
            "stat_digits",
            vec![meta(json!({ "kind": "map_name" })), crop(16, 16)],
            bad,
            "invalid_crop_meta",
        ),
        (
            "stat_digits",
            vec![
                meta(json!({ "found_confidence": 1.5, "found_spot": {"x":0,"y":0,"w":1,"h":1} })),
                crop(16, 16),
            ],
            bad,
            "invalid_crop_meta",
        ),
        (
            "stat_digits",
            vec![meta(json!({ "game_token": "x".repeat(65) })), crop(16, 16)],
            bad,
            "invalid_crop_meta",
        ),
        (
            "stat_digits",
            vec![("meta", vec![b' '; 5000]), crop(16, 16)],
            bad,
            "invalid_crop_meta",
        ),
        (
            "hero_icon",
            vec![meta(json!({})), crop(16, 16)],
            bad,
            "unknown_hero",
        ),
        (
            "stat_digits",
            vec![meta(json!({})), ("crop", b"GIF89a-not-a-png".to_vec())],
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "not_png",
        ),
        (
            "stat_digits",
            vec![meta(json!({})), crop(300, 16)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            "bogus",
            vec![meta(json!({})), crop(16, 16)],
            bad,
            "unknown_crop_kind",
        ),
        (
            "",
            vec![meta(json!({})), crop(16, 16)],
            bad,
            "unknown_crop_kind",
        ),
    ];
    for (index, (kind, parts, status, code)) in cases.into_iter().enumerate() {
        let got = upload(&w.app, tokens[index % tokens.len()], kind, &parts).await;
        assert_eq!(got.0, status, "{kind} {code}: {}", got.1);
        assert_eq!(got.1["error"], json!(code), "{kind}: {}", got.1);
    }
    assert!(files_on_disk(w.dir()).is_empty());
    for member in [OWNER, OTHER, OFFICER, ADMIN] {
        assert!(w.rows_of(member).await.is_empty());
    }

    // A bad consent body is 400 and changes nothing.
    let uri = "/api/training-crops/consent";
    let got = call(
        &w.app,
        Method::PUT,
        uri,
        Some(OWNER_SESSION),
        Some(json!({ "replays": true })),
    )
    .await;
    assert_error(&got, bad, "invalid_consent");
    let got = call(
        &w.app,
        Method::PUT,
        uri,
        Some(OWNER_SESSION),
        Some(json!({ "map_name": "yes" })),
    )
    .await;
    assert_error(&got, bad, "invalid_consent");
    let (_, consent) = get(&w.app, uri, OWNER_TOKEN).await;
    assert_eq!(consent["map_name"], json!(false));

    // null is not a bad value: it counts as leaving the kind out.
    set_consent(&w.app, OWNER_SESSION, json!({ "map_name": true })).await;
    let got = call(
        &w.app,
        Method::PUT,
        uri,
        Some(OWNER_SESSION),
        Some(json!({ "map_name": null })),
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    assert_eq!(got.1["map_name"], json!(true));
    let (_, consent) = get(&w.app, uri, OWNER_TOKEN).await;
    assert_eq!(consent["map_name"], json!(true));
    w.cleanup();
}

#[tokio::test]
async fn hero_icon_kind_is_the_hero_icon_store() {
    let w = world().await;
    // The old opt-in route turns on hero_icon consent, and only that.
    let body = json!({ "icon_contribution_opt_in": true });
    let got = call(
        &w.app,
        Method::PUT,
        "/api/hero-icons/opt-in",
        Some(OWNER_SESSION),
        Some(body),
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    let (_, consent) = get(&w.app, "/api/training-crops/consent", OWNER_TOKEN).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": true, "stat_digits": false, "map_name": false, "rank": false })
    );
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;

    let hero = upload(
        &w.app,
        OWNER_TOKEN,
        "hero_icon",
        &pairs(1, json!({ "hero": "lucio" })),
    )
    .await;
    let hero_ids = crop_ids(&hero);
    // Answered as the hero key; the hero icon routes still give the display
    // name.
    assert_eq!(hero.1["crops"][0]["hero"], json!("lucio"));
    let digits = crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, json!({}))).await);

    // The hero icon routes see the hero icon and nothing else.
    let (_, mine) = get(&w.app, "/api/hero-icons/mine", OWNER_SESSION).await;
    assert_eq!(mine["count"], json!(1));
    assert_eq!(mine["icons"][0]["id"], json!(hero_ids[0]));
    assert_eq!(mine["icons"][0]["hero"], json!("Lúcio"));
    let uri = format!("/api/hero-icons/{}/image", digits[0]);
    let got = get(&w.app, &uri, OWNER_SESSION).await;
    assert_error(&got, StatusCode::NOT_FOUND, "icon_not_found");
    let got = delete(
        &w.app,
        &format!("/api/hero-icons/{}", digits[0]),
        OWNER_SESSION,
    )
    .await;
    assert_error(&got, StatusCode::NOT_FOUND, "icon_not_found");
    let (_, counts) = get(&w.app, "/api/hero-icons/members", ADMIN_SESSION).await;
    assert_eq!(counts["data"][0]["icon_count"], json!(1));
    // Old delete-all removes hero icons only.
    let got = delete(&w.app, "/api/hero-icons/mine", OWNER_SESSION).await;
    assert_eq!(got.1, json!({ "deleted": 1 }));
    let rows = w.rows_of(OWNER).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, digits[0]);
    assert_eq!(files_on_disk(w.dir()), vec![format!("{}.png", digits[0])]);

    // Withdrawing hero_icon consent is the old opt-out.
    set_consent(&w.app, OWNER_SESSION, json!({ "hero_icon": false })).await;
    let (_, old) = get(&w.app, "/api/hero-icons/opt-in", OWNER_SESSION).await;
    assert_eq!(old, json!({ "icon_contribution_opt_in": false }));
    w.cleanup();
}

#[tokio::test]
async fn legacy_opt_in_rows_become_hero_icon_consent_only() {
    let w = world().await;
    // A member_settings row from before the per-kind fields existed.
    w.db()
        .client
        .query(format!(
            r#"
            REMOVE FIELD IF EXISTS stat_digits_opt_in ON member_settings;
            REMOVE FIELD IF EXISTS map_name_opt_in ON member_settings;
            CREATE member_settings SET member_id = '{OWNER}', player_name = 'Old',
                stats_visibility = 'public', hero_icon_opt_in = true;
            CREATE member_settings SET member_id = '{OTHER}', player_name = 'Old',
                stats_visibility = 'public', hero_icon_opt_in = false;
            "#
        ))
        .await
        .expect("legacy rows")
        .check()
        .expect("legacy rows");
    run_migrations(&w.db().client).await.expect("migrate");

    let (_, owner) = get(&w.app, "/api/training-crops/consent", OWNER_TOKEN).await;
    assert_eq!(
        owner,
        json!({ "hero_icon": true, "stat_digits": false, "map_name": false, "rank": false })
    );
    let (_, other) = get(&w.app, "/api/training-crops/consent", OTHER_TOKEN).await;
    assert_eq!(
        other,
        json!({ "hero_icon": false, "stat_digits": false, "map_name": false, "rank": false })
    );
    // The migrated opt-in allows hero icons and nothing else.
    let got = upload(
        &w.app,
        OWNER_TOKEN,
        "hero_icon",
        &pairs(1, json!({ "hero": "ana" })),
    )
    .await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    let got = upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    w.cleanup();
}

#[tokio::test]
async fn officer_counts_by_kind_admin_gets_resolutions_and_hidden_kinds() {
    let w = world().await;
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "stat_digits": true, "map_name": true }),
    )
    .await;
    let hd = json!({ "screen_width": 1920, "screen_height": 1080 });
    let qhd = json!({ "screen_width": 2560, "screen_height": 1440 });
    upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(2, hd.clone())).await;
    upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, qhd)).await;
    upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, hd)).await;
    // Then map_name consent goes off: its crop is hidden from officers.
    set_consent(&w.app, OWNER_SESSION, json!({ "map_name": false })).await;
    // OTHER consents to map_name only and sends one with no resolution.
    set_consent(&w.app, OTHER_SESSION, json!({ "map_name": true })).await;
    upload(&w.app, OTHER_TOKEN, "map_name", &pairs(1, json!({}))).await;

    let (status, page) = get(&w.app, "/api/training-crops/members", OFFICER_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let rows = page["data"].as_array().unwrap();
    // Sorted by display name: cropother before cropowner.
    assert_eq!(rows.len(), 2);
    let other = &rows[0];
    let owner = &rows[1];
    assert_eq!(owner["member_id"], json!(OWNER));
    assert_eq!(owner["total"], json!(3));
    assert_eq!(
        owner["kinds"],
        json!([{ "kind": "stat_digits", "count": 3, "consented": true, "max": 1000 }])
    );
    assert_eq!(other["member_id"], json!(OTHER));
    assert_eq!(
        other["kinds"],
        json!([{ "kind": "map_name", "count": 1, "consented": true, "max": 200 }])
    );
    // No per-member resolution breakdown, for officers or admins.
    for row in rows {
        assert!(row.get("resolutions").is_none(), "{row}");
    }

    // Resolution totals are admin only: matched against the per-member
    // counts above, they would give each member's resolution.
    let got = get(&w.app, "/api/training-crops/resolutions", OFFICER_SESSION).await;
    assert_error(&got, StatusCode::FORBIDDEN, "Admin access required");

    let (_, page) = get(&w.app, "/api/training-crops/members", ADMIN_SESSION).await;
    let owner = &page["data"][1];
    assert_eq!(owner["member_id"], json!(OWNER));
    assert_eq!(owner["total"], json!(4));
    assert_eq!(owner["kinds"][1]["kind"], json!("map_name"));
    assert_eq!(owner["kinds"][1]["consented"], json!(false));
    assert_eq!(owner["kinds"][1]["count"], json!(1));
    assert!(owner.get("resolutions").is_none(), "{owner}");
    // Resolutions only as totals across members, consented kinds only:
    // OWNER's hidden map_name crop is not counted.
    let expected = json!({ "resolutions": [
        { "kind": "stat_digits", "screen_width": 1920, "screen_height": 1080, "count": 2 },
        { "kind": "stat_digits", "screen_width": 2560, "screen_height": 1440, "count": 1 },
        { "kind": "map_name", "count": 1 }
    ]});
    let (status, totals) = get(&w.app, "/api/training-crops/resolutions", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{totals}");
    assert_eq!(totals, expected);

    // Plain members get 403, with no member or resolution data in the body.
    for uri in [
        "/api/training-crops/members",
        "/api/training-crops/resolutions",
    ] {
        let got = get(&w.app, uri, OTHER_SESSION).await;
        assert_eq!(got.0, StatusCode::FORBIDDEN, "{uri}: {}", got.1);
        assert!(got.1.get("data").is_none(), "{uri}: {}", got.1);
        assert!(got.1.get("resolutions").is_none(), "{uri}: {}", got.1);
    }
    w.cleanup();
}

#[tokio::test]
async fn admin_reads_follow_consent_and_officers_get_no_images() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let ids = crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, full_meta())).await);
    let image = format!("/api/training-crops/{}/image", ids[0]);

    let (status, page) = get(&w.app, "/api/training-crops", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["data"][0]["id"], json!(ids[0]));
    assert_eq!(page["data"][0]["member_id"], json!(OWNER));
    assert_eq!(page["data"][0]["meta"]["slot_index"], json!(3));
    let (status, filtered) = get(&w.app, "/api/training-crops?kind=map_name", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(filtered["data"], json!([]));
    let request = base_request(Method::GET, &image, Some(ADMIN_SESSION))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        w.app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );
    let got = get(&w.app, &image, OFFICER_SESSION).await;
    assert_error(&got, StatusCode::FORBIDDEN, "Admin access required");
    let got = get(&w.app, &image, OTHER_SESSION).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    let got = get(&w.app, "/api/training-crops", OFFICER_SESSION).await;
    assert_eq!(got.0, StatusCode::FORBIDDEN, "{}", got.1);

    // Consent off: the admin list still gives the id (so it can be deleted)
    // but marks it hidden and drops the metadata; the image is 404.
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": false })).await;
    let (_, page) = get(&w.app, "/api/training-crops", ADMIN_SESSION).await;
    let items = page["data"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(ids[0]));
    assert_eq!(items[0]["hidden"], json!(true));
    assert_eq!(items[0]["meta"], json!({}));
    assert!(items[0].get("tracker_version").is_none());
    // Size and dimensions are 0, so they give nothing of the resolution.
    assert_eq!(items[0]["size_bytes"], json!(0));
    assert_eq!(items[0]["width"], json!(0));
    assert_eq!(items[0]["height"], json!(0));
    assert_eq!(items[0]["kind"], json!("stat_digits"));
    let got = get(&w.app, &image, ADMIN_SESSION).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    let request = base_request(Method::GET, &image, Some(OWNER_SESSION))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        w.app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );
    // An admin session may still delete it, and that is audited.
    let got = delete(
        &w.app,
        &format!("/api/training-crops/{}", ids[0]),
        ADMIN_SESSION,
    )
    .await;
    assert_eq!(got.1, json!({ "deleted": 1 }));
    assert!(files_on_disk(w.dir()).is_empty());
    let audits = w.db().list_audit_log(50, 0).await.expect("audit");
    assert!(
        audits
            .iter()
            .any(|e| e.action == "deleted_training_crop" && e.target_id == OWNER)
    );
    assert!(!audits.iter().any(|e| e.action == "deleted_hero_icon"));
    w.cleanup();
}

#[tokio::test]
async fn disabled_store_keeps_consent_working() {
    let dir = std::env::temp_dir().join("scuffed-crops-disabled-never-created");
    let w = world_with(HeroIconStore::new(dir, false)).await;
    let consent = set_consent(&w.app, OWNER_SESSION, json!({ "map_name": true })).await;
    assert_eq!(consent["map_name"], json!(true));
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::SERVICE_UNAVAILABLE, "hero_icons_disabled");
    let got = delete(&w.app, "/api/training-crops/mine", OWNER_TOKEN).await;
    assert_error(&got, StatusCode::SERVICE_UNAVAILABLE, "hero_icons_disabled");
    assert!(!w.dir().exists());
}

async fn call_from(
    app: &axum::Router,
    ip: IpAddr,
    method: Method,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> Got {
    let mut builder = base_request_from(ip, method, uri, Some(token));
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&value).unwrap())
        }
        None => Body::empty(),
    };
    read_json(
        app.clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap(),
    )
    .await
}

async fn upload_from(app: &axum::Router, ip: IpAddr, token: &str, kind: &str) -> Got {
    let uri = format!("/api/training-crops?kind={kind}");
    let request = base_request_from(ip, Method::POST, &uri, Some(token))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(multipart_body(&pairs(1, json!({})))))
        .unwrap();
    read_json(app.clone().oneshot(request).await.unwrap()).await
}

#[tokio::test]
async fn sync_token_cannot_set_consent() {
    let w = world().await;
    let uri = "/api/training-crops/consent";
    for token in [OWNER_TOKEN, ADMIN_TOKEN] {
        let got = call(
            &w.app,
            Method::PUT,
            uri,
            Some(token),
            Some(json!({ "stat_digits": true, "map_name": true })),
        )
        .await;
        assert_eq!(got.0, StatusCode::UNAUTHORIZED, "{token}: {}", got.1);
    }
    // Nothing changed, and the token may still read its own consent.
    let (status, consent) = get(&w.app, uri, OWNER_TOKEN).await;
    assert_eq!(status, StatusCode::OK, "{consent}");
    assert_eq!(
        consent,
        json!({ "hero_icon": false, "stat_digits": false, "map_name": false, "rank": false })
    );
    // A session sets it, and the token sees the change.
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let (_, consent) = get(&w.app, uri, OWNER_TOKEN).await;
    assert_eq!(consent["stat_digits"], json!(true));
    // A token still turning consent off is refused too.
    let got = call(
        &w.app,
        Method::PUT,
        uri,
        Some(OWNER_TOKEN),
        Some(json!({ "stat_digits": false })),
    )
    .await;
    assert_eq!(got.0, StatusCode::UNAUTHORIZED, "{}", got.1);
    let (_, consent) = get(&w.app, uri, OWNER_TOKEN).await;
    assert_eq!(consent["stat_digits"], json!(true));
    w.cleanup();
}

#[tokio::test]
async fn overlong_tracker_version_is_not_stored() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let long = format!("scuffed-stat-tracker/1.0.0-{}", "a".repeat(80));
    let mut request = base_request(
        Method::POST,
        "/api/training-crops?kind=stat_digits",
        Some(OWNER_TOKEN),
    )
    .header(
        header::CONTENT_TYPE,
        format!("multipart/form-data; boundary={BOUNDARY}"),
    )
    .body(Body::from(multipart_body(&pairs(1, json!({})))))
    .unwrap();
    // Replace the default tracker User-Agent rather than adding a second one.
    request
        .headers_mut()
        .insert(header::USER_AGENT, long.parse().unwrap());
    let got = read_json(w.app.clone().oneshot(request).await.unwrap()).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    assert!(got.1["crops"][0].get("tracker_version").is_none());
    assert_eq!(w.rows_of(OWNER).await[0].tracker_version, None);
    w.cleanup();
}

#[tokio::test]
async fn crop_bounds_are_per_kind_and_map_names_may_be_wide() {
    let w = world().await;
    let all = json!({ "stat_digits": true, "map_name": true, "hero_icon": true });
    for session in [OWNER_SESSION, OTHER_SESSION, OFFICER_SESSION, ADMIN_SESSION] {
        set_consent(&w.app, session, all.clone()).await;
    }
    let bad = StatusCode::BAD_REQUEST;
    let too_large = StatusCode::PAYLOAD_TOO_LARGE;
    // A noise crop just over the map_name byte limit, inside its edges.
    let big_map = noise_png(300, 256, 1);
    assert!(big_map.len() > MAP_NAME_MAX_BYTES, "{}", big_map.len());
    // A noise crop over the 64 KiB limit of the other kinds.
    let big_digits = noise_png(130, 130, 2);
    assert!(big_digits.len() > 64 * 1024, "{}", big_digits.len());
    let hero = || meta(json!({ "hero": "ana" }));
    let cases: Vec<(&str, Vec<Part>, StatusCode, &str)> = vec![
        (
            "map_name",
            vec![meta(json!({})), crop(MAP_NAME_MAX_WIDTH + 1, 16)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            "map_name",
            vec![meta(json!({})), crop(64, 257)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            "map_name",
            vec![meta(json!({})), crop(7, 16)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            "map_name",
            vec![meta(json!({})), ("crop", big_map)],
            too_large,
            "icon_too_large",
        ),
        (
            "stat_digits",
            vec![meta(json!({})), crop(257, 16)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            "stat_digits",
            vec![meta(json!({})), ("crop", big_digits)],
            too_large,
            "icon_too_large",
        ),
        (
            "hero_icon",
            vec![hero(), crop(300, 64)],
            bad,
            "icon_bad_dimensions",
        ),
    ];
    let tokens = [OWNER_TOKEN, OTHER_TOKEN, OFFICER_TOKEN, ADMIN_TOKEN];
    for (index, (kind, parts, status, code)) in cases.into_iter().enumerate() {
        let got = upload(&w.app, tokens[index % tokens.len()], kind, &parts).await;
        assert_eq!(got.0, status, "case {index} {kind} {code}: {}", got.1);
        assert_eq!(got.1["error"], json!(code), "case {index}: {}", got.1);
    }
    assert!(files_on_disk(w.dir()).is_empty());

    // The largest map name banner, a native 4K one (1036 px wide) and a
    // noise one just under its byte limit are all accepted.
    assert_eq!(MAP_NAME_MAX_WIDTH, 1536);
    let wide = vec![
        meta(json!({})),
        crop(MAP_NAME_MAX_WIDTH, 256),
        meta(json!({})),
        crop(1036, 120),
        meta(json!({})),
        ("crop", noise_png(250, 256, 3)),
    ];
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &wide).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    assert_eq!(got.1["crops"][0]["width"], json!(1536));
    assert_eq!(got.1["crops"][0]["height"], json!(256));
    assert_eq!(got.1["crops"][1]["width"], json!(1036));
    assert_eq!(files_on_disk(w.dir()).len(), 3);
    w.cleanup();
}

#[tokio::test]
async fn bad_png_errors_on_the_training_crop_route() {
    let w = world().await;
    let all = json!({ "stat_digits": true, "map_name": true });
    for session in [OWNER_SESSION, OTHER_SESSION, OFFICER_SESSION, ADMIN_SESSION] {
        set_consent(&w.app, session, all.clone()).await;
    }
    let signature = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut garbage = signature.clone();
    garbage.extend_from_slice(&[0u8; 200]);
    let truncated = png(40, 16)[..40].to_vec();
    let cases: Vec<(&str, Vec<u8>, StatusCode, &str)> = vec![
        (
            "stat_digits",
            b"GIF89a-not-a-png".to_vec(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "not_png",
        ),
        (
            "map_name",
            b"\xff\xd8\xff\xe0 jpeg".to_vec(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "not_png",
        ),
        (
            "map_name",
            b"PNG".to_vec(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "not_png",
        ),
        (
            "stat_digits",
            signature,
            StatusCode::BAD_REQUEST,
            "invalid_png",
        ),
        ("map_name", garbage, StatusCode::BAD_REQUEST, "invalid_png"),
        (
            "stat_digits",
            truncated,
            StatusCode::BAD_REQUEST,
            "invalid_png",
        ),
    ];
    let tokens = [OWNER_TOKEN, OTHER_TOKEN, OFFICER_TOKEN, ADMIN_TOKEN];
    for (index, (kind, bytes, status, code)) in cases.into_iter().enumerate() {
        // A good pair first: a later bad crop still stores nothing.
        let parts = vec![
            meta(json!({})),
            crop(40, 16),
            meta(json!({})),
            ("crop", bytes),
        ];
        let got = upload(&w.app, tokens[index % tokens.len()], kind, &parts).await;
        assert_eq!(got.0, status, "case {index} {kind} {code}: {}", got.1);
        assert_eq!(got.1["error"], json!(code), "case {index}: {}", got.1);
    }
    assert!(files_on_disk(w.dir()).is_empty());
    for member in [OWNER, OTHER, OFFICER, ADMIN] {
        assert!(w.rows_of(member).await.is_empty());
    }
    w.cleanup();
}

#[tokio::test]
async fn request_over_2_mib_is_413_and_stores_nothing() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "map_name": true })).await;
    set_consent(&w.app, OTHER_SESSION, json!({ "map_name": true })).await;
    // Each banner fits the map_name crop limit; eleven of them pass 2 MiB.
    let banners: Vec<Vec<u8>> = (0..11).map(|i| noise_png(200, 256, 10 + i)).collect();
    let mut parts = Vec::new();
    for banner in &banners {
        assert!(banner.len() <= MAP_NAME_MAX_BYTES);
        parts.push(meta(json!({})));
        parts.push(("crop", banner.clone()));
    }
    assert!(multipart_body(&parts).len() > HERO_ICON_MAX_REQUEST_BYTES);
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &parts).await;
    assert_error(&got, StatusCode::PAYLOAD_TOO_LARGE, "icon_too_large");
    assert!(w.rows_of(OWNER).await.is_empty());
    assert!(files_on_disk(w.dir()).is_empty());

    // Nine of the same banners stay under 2 MiB and are stored.
    let under: Vec<Part> = parts[..18].to_vec();
    assert!(multipart_body(&under).len() < HERO_ICON_MAX_REQUEST_BYTES);
    let got = upload(&w.app, OTHER_TOKEN, "map_name", &under).await;
    assert_eq!(crop_ids(&got).len(), 9);
    assert_eq!(files_on_disk(w.dir()).len(), 9);
    w.cleanup();
}

#[tokio::test]
async fn per_ip_limit_covers_the_sync_token_routes() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let ids = crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, json!({}))).await);
    let hot = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 77));
    let consent = "/api/training-crops/consent";
    for i in 0..STATS_UPLOAD_IP_BURST {
        let got = call_from(&w.app, hot, Method::GET, consent, OWNER_TOKEN, None).await;
        assert_eq!(got.0, StatusCode::OK, "request {i}: {}", got.1);
    }
    let limited = StatusCode::TOO_MANY_REQUESTS;
    let got = call_from(&w.app, hot, Method::GET, consent, OWNER_TOKEN, None).await;
    assert_eq!(got.0, limited, "{}", got.1);
    // Upload and both deletes share the bucket, and are refused before the
    // credential is looked at.
    let got = upload_from(&w.app, hot, OWNER_TOKEN, "stat_digits").await;
    assert_eq!(got.0, limited, "{}", got.1);
    let got = call_from(
        &w.app,
        hot,
        Method::DELETE,
        "/api/training-crops/mine",
        OWNER_TOKEN,
        None,
    )
    .await;
    assert_eq!(got.0, limited, "{}", got.1);
    let one = format!("/api/training-crops/{}", ids[0]);
    let got = call_from(&w.app, hot, Method::DELETE, &one, "not-a-token", None).await;
    assert_eq!(got.0, limited, "{}", got.1);
    assert_eq!(w.rows_of(OWNER).await.len(), 1);
    // Session-only routes on the same IP are not in this bucket.
    let got = call_from(
        &w.app,
        hot,
        Method::GET,
        "/api/training-crops/mine",
        OWNER_SESSION,
        None,
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    let body = Some(json!({ "map_name": true }));
    let got = call_from(&w.app, hot, Method::PUT, consent, OWNER_SESSION, body).await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    // Another address has its own bucket.
    let got = call_from(&w.app, next_ip(), Method::GET, consent, OWNER_TOKEN, None).await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    w.cleanup();
}

#[tokio::test]
async fn admin_list_gives_ids_of_every_kind_to_delete() {
    let w = world().await;
    let all = json!({ "stat_digits": true, "map_name": true, "hero_icon": true });
    set_consent(&w.app, OWNER_SESSION, all).await;
    let mut hero_meta = full_meta();
    hero_meta["hero"] = json!("Soldier: 76");
    let hero = crop_ids(&upload(&w.app, OWNER_TOKEN, "hero_icon", &pairs(1, hero_meta)).await);
    let digits =
        crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, full_meta())).await);
    let map = crop_ids(&upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, full_meta())).await);
    // map_name consent off: still listed for the admin, hidden.
    set_consent(&w.app, OWNER_SESSION, json!({ "map_name": false })).await;

    let (status, page) = get(&w.app, "/api/training-crops", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let items = page["data"].as_array().unwrap();
    // The order inside an hour is visible crops first (by a hash of the
    // game token, then id), then hidden crops by id (the db tests pin it),
    // so compare as a set here.
    let mut listed: Vec<&str> = items.iter().map(|c| c["id"].as_str().unwrap()).collect();
    listed.sort_unstable();
    let mut expected = vec![map[0].as_str(), digits[0].as_str(), hero[0].as_str()];
    expected.sort_unstable();
    assert_eq!(listed, expected);
    for item in items {
        assert_eq!(item["member_id"], json!(OWNER));
        // Upload times are cut to the hour.
        let at = item["uploaded_at"].as_str().unwrap();
        let parsed = chrono::DateTime::parse_from_rfc3339(at).expect("rfc3339");
        assert_eq!(parsed.timestamp() % 3600, 0, "{at}");
        assert_eq!(parsed.timestamp_subsec_nanos(), 0, "{at}");
    }
    let by_kind = |kind: &str| {
        items
            .iter()
            .find(|c| c["kind"] == json!(kind))
            .cloned()
            .unwrap()
    };
    let map_item = by_kind("map_name");
    assert_eq!(map_item["hidden"], json!(true));
    assert_eq!(map_item["meta"], json!({}));
    assert_eq!(map_item["id"], json!(map[0]));
    for field in ["size_bytes", "width", "height"] {
        assert_eq!(map_item[field], json!(0), "{field}");
    }
    let digit_item = by_kind("stat_digits");
    assert_eq!(digit_item["hidden"], json!(false));
    assert_eq!(digit_item["meta"]["slot_index"], json!(3));
    assert_eq!(digit_item["width"], json!(40));
    assert_eq!(digit_item["height"], json!(16));
    assert!(digit_item["size_bytes"].as_u64().unwrap() > 0);
    let hero_item = by_kind("hero_icon");
    assert_eq!(hero_item["hero"], json!("soldier-76"));

    // The kind filter works for every kind, hidden ones too.
    for (kind, id) in [
        ("hero_icon", &hero[0]),
        ("stat_digits", &digits[0]),
        ("map_name", &map[0]),
    ] {
        let uri = format!("/api/training-crops?kind={kind}");
        let (status, page) = get(&w.app, &uri, ADMIN_SESSION).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["data"].as_array().unwrap().len(), 1, "{kind}");
        assert_eq!(page["data"][0]["id"], json!(id));
    }
    let got = get(
        &w.app,
        "/api/training-crops?kind=full_screen",
        ADMIN_SESSION,
    )
    .await;
    assert_eq!(got.1["data"], json!([]));
    let got = get(&w.app, "/api/training-crops?kind=bogus", ADMIN_SESSION).await;
    assert_error(&got, StatusCode::BAD_REQUEST, "unknown_crop_kind");

    // Each listed id can be deleted by the admin, whatever its kind.
    for id in [&hero[0], &digits[0], &map[0]] {
        let got = delete(&w.app, &format!("/api/training-crops/{id}"), ADMIN_SESSION).await;
        assert_eq!(got.1, json!({ "deleted": 1 }), "{id}");
    }
    assert!(w.rows_of(OWNER).await.is_empty());
    assert!(files_on_disk(w.dir()).is_empty());

    // Audit names: hero icons keep theirs, the other kinds get their own.
    let audits = w.db().list_audit_log(100, 0).await.expect("audit");
    let count = |action: &str| audits.iter().filter(|e| e.action == action).count();
    assert_eq!(count("deleted_hero_icon"), 1);
    assert_eq!(count("deleted_training_crop"), 2);
    assert_eq!(count("viewed_hero_icons"), 1, "the hero_icon filtered read");
    assert_eq!(
        count("viewed_training_crops"),
        4,
        "unfiltered plus three filters"
    );
    for kind in ["stat_digits", "map_name"] {
        assert!(
            audits.iter().any(|e| e.action == "deleted_training_crop"
                && e.details.as_deref().is_some_and(|d| d.contains(kind))),
            "{kind}"
        );
    }
    w.cleanup();
}

#[tokio::test]
async fn inactive_members_leave_every_staff_view() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let meta = json!({ "screen_width": 1920, "screen_height": 1080 });
    let ids = crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, meta)).await);
    let image = format!("/api/training-crops/{}/image", ids[0]);
    let single = format!("/api/training-crops/{}", ids[0]);

    // Active: in all three staff views, and the admin may read the image.
    let (_, list) = get(&w.app, "/api/training-crops", ADMIN_SESSION).await;
    assert_eq!(list["data"][0]["id"], json!(ids[0]), "{list}");
    let (_, members) = get(&w.app, "/api/training-crops/members", ADMIN_SESSION).await;
    assert_eq!(members["data"][0]["member_id"], json!(OWNER), "{members}");
    let (_, totals) = get(&w.app, "/api/training-crops/resolutions", ADMIN_SESSION).await;
    assert_eq!(totals["resolutions"][0]["count"], json!(1), "{totals}");
    let request = base_request(Method::GET, &image, Some(ADMIN_SESSION))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        w.app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );

    w.db()
        .client
        .query(format!("UPDATE member:{OWNER} SET is_active = false"))
        .await
        .expect("deactivate")
        .check()
        .expect("deactivate");

    // Inactive: gone from every staff view, and admin reads and deletes 404.
    let (status, list) = get(&w.app, "/api/training-crops", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["data"], json!([]));
    for session in [OFFICER_SESSION, ADMIN_SESSION] {
        let (status, members) = get(&w.app, "/api/training-crops/members", session).await;
        assert_eq!(status, StatusCode::OK, "{members}");
        assert_eq!(members["data"], json!([]));
    }
    let (status, totals) = get(&w.app, "/api/training-crops/resolutions", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{totals}");
    assert_eq!(totals, json!({ "resolutions": [] }));
    let got = get(&w.app, &image, ADMIN_SESSION).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    let got = delete(&w.app, &single, ADMIN_SESSION).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    // The crop and its file are still there.
    assert_eq!(w.rows_of(OWNER).await.len(), 1);
    assert_eq!(files_on_disk(w.dir()).len(), 1);
    w.cleanup();
}

/// Break one stored row so it fails to parse: a negative found spot passes
/// the schema but not the read conversion.
async fn break_row(db: &Database, id: &str) {
    db.client
        .query(format!(
            "UPDATE hero_icon:{id} SET found_x = -1, found_y = 0, found_w = 4, found_h = 4, \
             found_confidence = 0.5"
        ))
        .await
        .expect("break row")
        .check()
        .expect("break row");
    assert!(
        db.get_training_crop(id).await.expect("read").is_none(),
        "the row no longer parses"
    );
}

#[tokio::test]
async fn rows_that_fail_to_parse_are_still_deleted() {
    let w = world().await;
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "hero_icon": true, "stat_digits": true, "map_name": true }),
    )
    .await;
    let digits = crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(3, json!({}))).await);
    let maps = crop_ids(&upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, json!({}))).await);
    let icons = crop_ids(
        &upload(
            &w.app,
            OWNER_TOKEN,
            "hero_icon",
            &pairs(1, json!({ "hero": "ana" })),
        )
        .await,
    );
    assert_eq!(files_on_disk(w.dir()).len(), 5);
    for id in [&digits[0], &digits[1], &maps[0], &icons[0]] {
        break_row(w.db(), id).await;
    }
    // The parsed views hide the broken rows from their owner.
    let rows = w.rows_of(OWNER).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, digits[2]);

    // Own single delete with the sync token.
    let got = delete(
        &w.app,
        &format!("/api/training-crops/{}", digits[0]),
        OWNER_TOKEN,
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    assert_eq!(got.1, json!({ "deleted": 1 }));
    assert!(!w.dir().join(format!("{}.png", digits[0])).exists());

    // Admin single delete of another member's broken crop.
    let got = delete(
        &w.app,
        &format!("/api/training-crops/{}", maps[0]),
        ADMIN_SESSION,
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    assert_eq!(got.1, json!({ "deleted": 1 }));
    assert!(!w.dir().join(format!("{}.png", maps[0])).exists());

    // Site's hero icon delete-all removes a broken hero icon.
    let got = delete(&w.app, "/api/hero-icons/mine", OWNER_SESSION).await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    assert_eq!(got.1, json!({ "deleted": 1 }));
    assert!(!w.dir().join(format!("{}.png", icons[0])).exists());

    // Delete-all of every kind: one broken row and one good row.
    let got = delete(&w.app, "/api/training-crops/mine", OWNER_TOKEN).await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    assert_eq!(got.1, json!({ "deleted": 2 }));
    assert!(
        w.db()
            .training_crop_ids_for_member(OWNER, None)
            .await
            .expect("ids")
            .is_empty()
    );
    assert!(files_on_disk(w.dir()).is_empty());
    w.cleanup();
}

// ---------------------------------------------------------------------------
// rank kind (rank screen regions: role, tier, rank bar, result, SR)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn rank_upload_needs_rank_consent() {
    let w = world().await;
    // No consent row at all.
    let got = upload(&w.app, OWNER_TOKEN, "rank", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    // Every other kind on is not rank consent.
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "hero_icon": true, "stat_digits": true, "map_name": true }),
    )
    .await;
    let got = upload(&w.app, OWNER_TOKEN, "rank", &pairs(2, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    let got = upload(&w.app, OWNER_SESSION, "rank", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    assert!(w.rows_of(OWNER).await.is_empty());
    assert!(files_on_disk(w.dir()).is_empty());

    // Consent on: accepted and stored as rank.
    let consent = set_consent(&w.app, OWNER_SESSION, json!({ "rank": true })).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": true, "stat_digits": true, "map_name": true, "rank": true })
    );
    let meta = json!({ "screen": "rank", "slot_type": "tier", "screen_width": 2560, "screen_height": 1440 });
    let got = upload(&w.app, OWNER_TOKEN, "rank", &pairs(2, meta)).await;
    let ids = crop_ids(&got);
    assert_eq!(got.1["kind"], json!("rank"));
    assert_eq!(got.1["crops"][0]["kind"], json!("rank"));
    let rows = w.rows_of(OWNER).await;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.kind == CropKind::Rank));
    assert_eq!(files_on_disk(w.dir()).len(), 2);

    // Consent off again: kept, new uploads refused.
    set_consent(&w.app, OWNER_SESSION, json!({ "rank": false })).await;
    let got = upload(&w.app, OWNER_TOKEN, "rank", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    assert_eq!(w.rows_of(OWNER).await.len(), 2);

    // The member can still delete their own rank crops, consent or not.
    let got = delete(
        &w.app,
        &format!("/api/training-crops/{}", ids[0]),
        OWNER_TOKEN,
    )
    .await;
    assert_eq!(got.1, json!({ "deleted": 1 }));
    let got = delete(&w.app, "/api/training-crops/mine?kind=rank", OWNER_SESSION).await;
    assert_eq!(got.1, json!({ "deleted": 1 }));
    assert!(w.rows_of(OWNER).await.is_empty());
    assert!(files_on_disk(w.dir()).is_empty());
    w.cleanup();
}

#[tokio::test]
async fn rank_consent_is_session_only_and_listed_on_get() {
    let w = world().await;
    let uri = "/api/training-crops/consent";
    // GET lists rank, off by default, for a session and a sync token.
    for token in [OWNER_SESSION, OWNER_TOKEN] {
        let (status, consent) = get(&w.app, uri, token).await;
        assert_eq!(status, StatusCode::OK, "{consent}");
        assert_eq!(consent["rank"], json!(false), "{token}: {consent}");
    }
    // A sync token cannot turn it on.
    let got = call(
        &w.app,
        Method::PUT,
        uri,
        Some(OWNER_TOKEN),
        Some(json!({ "rank": true })),
    )
    .await;
    assert_eq!(got.0, StatusCode::UNAUTHORIZED, "{}", got.1);
    let (_, consent) = get(&w.app, uri, OWNER_TOKEN).await;
    assert_eq!(consent["rank"], json!(false));
    // A non-bool is refused like any other kind.
    let got = call(
        &w.app,
        Method::PUT,
        uri,
        Some(OWNER_SESSION),
        Some(json!({ "rank": "yes" })),
    )
    .await;
    assert_error(&got, StatusCode::BAD_REQUEST, "invalid_consent");
    // A session can, and changing rank leaves the other kinds alone.
    set_consent(&w.app, OWNER_SESSION, json!({ "map_name": true })).await;
    let consent = set_consent(&w.app, OWNER_SESSION, json!({ "rank": true })).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": false, "stat_digits": false, "map_name": true, "rank": true })
    );
    let (_, consent) = get(&w.app, uri, OWNER_TOKEN).await;
    assert_eq!(consent["rank"], json!(true));
    let (_, mine) = get(&w.app, "/api/training-crops/mine", OWNER_SESSION).await;
    assert_eq!(mine["consent"]["rank"], json!(true));
    let rank_row = mine["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["kind"] == json!("rank"))
        .cloned()
        .expect("rank in own kinds");
    assert_eq!(
        rank_row,
        json!({ "kind": "rank", "count": 0, "consented": true, "max": RANK_MAX_PER_MEMBER })
    );
    w.cleanup();
}

#[tokio::test]
async fn rank_consent_reads_false_for_an_existing_member_row() {
    let w = world().await;
    // A member_settings row from before rank_opt_in existed, with every
    // other kind on.
    w.db()
        .client
        .query(format!(
            r#"
            REMOVE FIELD IF EXISTS rank_opt_in ON member_settings;
            CREATE member_settings SET member_id = '{OWNER}', player_name = 'Old',
                stats_visibility = 'public', hero_icon_opt_in = true,
                stat_digits_opt_in = true, map_name_opt_in = true;
            "#
        ))
        .await
        .expect("old row")
        .check()
        .expect("old row");
    run_migrations(&w.db().client).await.expect("migrate");

    // The migration does not rewrite the row: the field stays absent.
    let mut raw = w
        .db()
        .client
        .query(format!(
            "SELECT VALUE rank_opt_in FROM member_settings WHERE member_id = '{OWNER}'"
        ))
        .await
        .expect("raw read");
    let stored: Vec<Option<bool>> = raw.take(0).expect("raw rows");
    assert_eq!(stored, vec![None], "no row rewrite");

    let (_, consent) = get(&w.app, "/api/training-crops/consent", OWNER_TOKEN).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": true, "stat_digits": true, "map_name": true, "rank": false })
    );
    let got = upload(&w.app, OWNER_TOKEN, "rank", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::FORBIDDEN, "crop_consent_required");
    // Turning rank on keeps the old opt-ins.
    let consent = set_consent(&w.app, OWNER_SESSION, json!({ "rank": true })).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": true, "stat_digits": true, "map_name": true, "rank": true })
    );
    w.cleanup();
}

/// `meta` for a rank crop: the screen size every rank crop must report.
fn rank_meta() -> Value {
    json!({ "screen": "rank", "screen_width": 2560, "screen_height": 1440 })
}

/// CRC-32 (IEEE) of `bytes`, as PNG chunks use it.
fn png_crc(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// `png` padded to exactly `total` bytes with one private ancillary chunk
/// (`scFp`, valid CRC) before `IEND`. Decoders skip it, so the image is
/// unchanged.
fn padded_png(png: Vec<u8>, total: usize) -> Vec<u8> {
    const CHUNK_OVERHEAD: usize = 12; // length, type, CRC
    let iend = png.len() - CHUNK_OVERHEAD;
    assert_eq!(&png[iend + 4..iend + 8], b"IEND");
    let data_len = total
        .checked_sub(png.len() + CHUNK_OVERHEAD)
        .expect("png already larger than the target");
    let mut chunk = Vec::with_capacity(data_len + CHUNK_OVERHEAD);
    chunk.extend_from_slice(&u32::try_from(data_len).unwrap().to_be_bytes());
    let typed_start = chunk.len();
    chunk.extend_from_slice(b"scFp");
    chunk.resize(chunk.len() + data_len, 0x5a);
    let crc = png_crc(&chunk[typed_start..]);
    chunk.extend_from_slice(&crc.to_be_bytes());
    let mut out = png[..iend].to_vec();
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&png[iend..]);
    assert_eq!(out.len(), total);
    out
}

/// PNG chunk: length, type, data, CRC.
fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend_from_slice(kind);
    chunk.extend_from_slice(data);
    let crc = png_crc(&chunk[4..]);
    chunk.extend_from_slice(&crc.to_be_bytes());
    chunk
}

/// A palette PNG (8-bit indices, 256 random colours, random indices), its
/// image data in stored (uncompressed) deflate blocks. About one byte per
/// pixel as an upload; a decoder expands it to RGB, three bytes per pixel
/// of noise, so a re-encode is about three times larger.
fn palette_noise_png(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut raw = Vec::new();
    for _ in 0..height {
        // Filter byte 0 (none), then one random palette index per pixel.
        let row = std::iter::once(0u8).chain((0..width).map(|_| next() as u8));
        raw.extend(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(i + 1 == blocks.len()));
        let len = u16::try_from(block.len()).unwrap();
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let palette: Vec<u8> = (0..256 * 3).map(|_| next() as u8).collect();
    let mut ihdr = width.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]); // depth 8, palette
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(png_chunk(b"IHDR", &ihdr));
    png.extend(png_chunk(b"PLTE", &palette));
    png.extend(png_chunk(b"IDAT", &zlib));
    png.extend(png_chunk(b"IEND", &[]));
    png
}

#[test]
fn palette_noise_png_decodes() {
    let png = palette_noise_png(40, 30, 1);
    let image = image::load_from_memory_with_format(&png, ImageFormat::Png).expect("decodes");
    assert_eq!((image.width(), image.height()), (40, 30));
}

#[tokio::test]
async fn stored_rank_crops_stay_within_the_byte_limit() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "rank": true })).await;

    // A 16-bit RGBA 1536x720 upload (small as an upload, 8 bytes per pixel
    // decoded) is stored as 8-bit RGBA within the rank byte limit. This
    // input is written with fast compression and compresses well, so the
    // byte check alone would also pass on the old 16-bit re-encode; the
    // `Rgba8` check is what pins the 8-bit storage here, and the unit tests
    // in `routes/hero_icons.rs` pin the size bound.
    let sixteen = image::ImageBuffer::from_fn(1536, 720, |x, y| {
        let v = |k: u32| (((x / 64) * 7 + (y / 64) * 13 + k * 29) % 256) as u16 * 257;
        image::Rgba([v(0), v(1), v(2), 65535u16])
    });
    let mut upload = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba16(sixteen)
        .write_to(&mut upload, ImageFormat::Png)
        .unwrap();
    let upload = upload.into_inner();
    assert!(upload.len() <= RANK_MAX_BYTES, "{}", upload.len());
    let got = upload_parts(&w, "rank", vec![meta(rank_meta()), ("crop", upload)]).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    let stored_size = got.1["crops"][0]["size_bytes"].as_u64().unwrap();
    assert!(stored_size <= RANK_MAX_BYTES as u64, "{stored_size}");
    let files = files_on_disk(w.dir());
    assert_eq!(files.len(), 1);
    let stored = std::fs::read(w.dir().join(&files[0])).unwrap();
    assert_eq!(stored.len() as u64, stored_size);
    let decoded = image::load_from_memory_with_format(&stored, ImageFormat::Png).unwrap();
    assert_eq!(decoded.color(), image::ColorType::Rgba8);
    assert_eq!((decoded.width(), decoded.height()), (1536, 720));

    // A palette upload under the limit whose re-encode is over it: 413,
    // like an oversized upload, and nothing more is stored.
    let palette = palette_noise_png(600, 600, 3);
    assert!(palette.len() <= RANK_MAX_BYTES, "{}", palette.len());
    let got = upload_parts(&w, "rank", vec![meta(rank_meta()), ("crop", palette)]).await;
    assert_error(&got, StatusCode::PAYLOAD_TOO_LARGE, "icon_too_large");
    assert_eq!(files_on_disk(w.dir()).len(), 1);
    assert_eq!(w.rows_of(OWNER).await.len(), 1);

    // The same holds for another kind at its own limit (stat_digits, 64 KiB).
    set_consent(&w.app, OWNER_SESSION, json!({ "stat_digits": true })).await;
    let palette = palette_noise_png(200, 200, 4);
    assert!(palette.len() <= 64 * 1024, "{}", palette.len());
    let got = upload_parts(&w, "stat_digits", vec![meta(json!({})), ("crop", palette)]).await;
    assert_error(&got, StatusCode::PAYLOAD_TOO_LARGE, "icon_too_large");
    assert_eq!(files_on_disk(w.dir()).len(), 1);
    w.cleanup();
}

/// A plain RGB PNG with an `iCCP` chunk that inflates to `profile_bytes`
/// zeros, right after IHDR.
fn iccp_bomb_png(width: u32, height: u32, profile_bytes: usize) -> Vec<u8> {
    use std::io::Write;
    let mut plain = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(width, height, image::Rgb([20, 120, 220]))
        .write_to(&mut plain, ImageFormat::Png)
        .unwrap();
    let plain = plain.into_inner();
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let zeros = vec![0u8; 1024 * 1024];
    let mut left = profile_bytes;
    while left > 0 {
        let n = left.min(zeros.len());
        z.write_all(&zeros[..n]).unwrap();
        left -= n;
    }
    let mut data = b"bomb\0\0".to_vec();
    data.extend(z.finish().unwrap());
    let at = 8 + 12 + 13; // signature and IHDR
    let mut out = plain[..at].to_vec();
    out.extend(png_chunk(b"iCCP", &data));
    out.extend_from_slice(&plain[at..]);
    out
}

#[tokio::test]
async fn an_iccp_bomb_rank_crop_is_stored_without_its_profile() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "rank": true })).await;
    // 40 MiB of colour profile in a small upload. The server drops the
    // profile chunk before decoding (nothing is inflated) and stores the
    // pixels; the stored file has no iCCP chunk.
    let bomb = iccp_bomb_png(1536, 720, 40 * 1024 * 1024);
    assert!(bomb.len() <= RANK_MAX_BYTES, "{}", bomb.len());
    let got = upload_parts(&w, "rank", vec![meta(rank_meta()), ("crop", bomb)]).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    assert_eq!(got.1["crops"][0]["width"], json!(1536));
    let files = files_on_disk(w.dir());
    assert_eq!(files.len(), 1);
    let stored = std::fs::read(w.dir().join(&files[0])).unwrap();
    assert!(
        !stored.windows(4).any(|kind| kind == b"iCCP"),
        "the stored file has no colour profile"
    );
    w.cleanup();
}

#[tokio::test]
async fn a_palette_crop_with_a_broken_plte_is_400_not_500() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "rank": true })).await;
    // A palette PNG whose PLTE is 4 bytes (not whole RGB triples). png
    // 0.18.1 panics on it while decoding; the server must refuse it first.
    let good = palette_noise_png(16, 16, 9);
    let plte_len = u32::from_be_bytes([good[33], good[34], good[35], good[36]]) as usize;
    let mut bad = good[..33].to_vec();
    bad.extend(png_chunk(b"PLTE", &[0, 0, 0, 255]));
    bad.extend_from_slice(&good[33 + 12 + plte_len..]);
    let got = upload_parts(&w, "rank", vec![meta(rank_meta()), ("crop", bad)]).await;
    assert_error(&got, StatusCode::BAD_REQUEST, "invalid_png");
    assert!(files_on_disk(w.dir()).is_empty());
    // The same file with its whole palette is stored.
    let got = upload_parts(&w, "rank", vec![meta(rank_meta()), ("crop", good)]).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    w.cleanup();
}

/// Upload `parts` of `kind` with the owner's sync token.
async fn upload_parts(w: &World, kind: &str, parts: Vec<Part>) -> Got {
    upload(&w.app, OWNER_TOKEN, kind, &parts).await
}

#[test]
fn padded_png_decodes_at_its_exact_size() {
    let padded = padded_png(noise_png(64, 64, 1), 40_000);
    assert_eq!(padded.len(), 40_000);
    let image = image::load_from_memory_with_format(&padded, ImageFormat::Png).expect("decodes");
    assert_eq!((image.width(), image.height()), (64, 64));
}

#[tokio::test]
async fn rank_crops_have_their_own_bounds() {
    let w = world().await;
    let all = json!({ "rank": true, "stat_digits": true });
    for session in [OWNER_SESSION, OTHER_SESSION, OFFICER_SESSION, ADMIN_SESSION] {
        set_consent(&w.app, session, all.clone()).await;
    }
    assert_eq!((RANK_MAX_WIDTH, RANK_MAX_HEIGHT), (1536, 720));
    assert_eq!(RANK_MAX_BYTES, 384 * 1024);
    // A valid PNG padded to one byte over the rank byte limit.
    let over = padded_png(noise_png(300, 300, 7), RANK_MAX_BYTES + 1);
    let bad = StatusCode::BAD_REQUEST;
    let cases: Vec<(Vec<Part>, StatusCode, &str)> = vec![
        (
            vec![meta(rank_meta()), crop(1537, 16)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            vec![meta(rank_meta()), crop(64, 721)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            vec![meta(rank_meta()), crop(7, 16)],
            bad,
            "icon_bad_dimensions",
        ),
        (
            vec![meta(rank_meta()), ("crop", over)],
            StatusCode::PAYLOAD_TOO_LARGE,
            "icon_too_large",
        ),
    ];
    let tokens = [OWNER_TOKEN, OTHER_TOKEN, OFFICER_TOKEN, ADMIN_TOKEN];
    for (index, (parts, status, code)) in cases.into_iter().enumerate() {
        let got = upload(&w.app, tokens[index % tokens.len()], "rank", &parts).await;
        assert_eq!(got.0, status, "case {index} {code}: {}", got.1);
        assert_eq!(got.1["error"], json!(code), "case {index}: {}", got.1);
    }
    assert!(files_on_disk(w.dir()).is_empty());

    // The wider rank bound does not leak to another kind.
    let got = upload(
        &w.app,
        OWNER_TOKEN,
        "stat_digits",
        &[meta(json!({})), crop(RANK_MAX_WIDTH, 16)],
    )
    .await;
    assert_error(&got, bad, "icon_bad_dimensions");
    // Nor does the taller one: map_name stays at 256 tall.
    set_consent(&w.app, OWNER_SESSION, json!({ "map_name": true })).await;
    let got = upload(
        &w.app,
        OWNER_TOKEN,
        "map_name",
        &[meta(json!({})), crop(64, RANK_MAX_HEIGHT)],
    )
    .await;
    assert_error(&got, bad, "icon_bad_dimensions");

    // The real 1440p regions (rank bar 1500x184, tier 420x680), the largest
    // bound and a valid PNG of exactly the byte limit all pass.
    let exact = padded_png(noise_png(300, 300, 8), RANK_MAX_BYTES);
    assert_eq!(exact.len(), RANK_MAX_BYTES);
    let ok = vec![
        meta(rank_meta()),
        crop(1500, 184),
        meta(rank_meta()),
        crop(420, 680),
        meta(rank_meta()),
        crop(RANK_MAX_WIDTH, RANK_MAX_HEIGHT),
        meta(rank_meta()),
        ("crop", exact),
    ];
    let got = upload(&w.app, OWNER_TOKEN, "rank", &ok).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    let sizes: Vec<(Value, Value)> = got.1["crops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["width"].clone(), c["height"].clone()))
        .collect();
    assert_eq!(
        sizes,
        vec![
            (json!(1500), json!(184)),
            (json!(420), json!(680)),
            (json!(1536), json!(720)),
            (json!(300), json!(300)),
        ]
    );
    assert_eq!(files_on_disk(w.dir()).len(), 4);
    w.cleanup();
}

#[tokio::test]
async fn rank_crops_must_report_a_screen_larger_than_any_rank_crop() {
    let w = world().await;
    set_consent(&w.app, OWNER_SESSION, json!({ "rank": true })).await;
    assert_eq!(
        (RANK_MIN_SCREEN_WIDTH, RANK_MIN_SCREEN_HEIGHT),
        (1856, 1056)
    );
    for (body, why) in [
        (json!({}), "no screen size"),
        (
            json!({ "screen_width": 1280, "screen_height": 720 }),
            "a whole 720p screen fits",
        ),
        (
            json!({ "screen_width": 1855, "screen_height": 1080 }),
            "one px too narrow",
        ),
        (
            json!({ "screen_width": 1920, "screen_height": 1055 }),
            "one px too short",
        ),
    ] {
        let got = upload(&w.app, OWNER_TOKEN, "rank", &[meta(body), crop(1280, 720)]).await;
        assert_eq!(got.0, StatusCode::BAD_REQUEST, "{why}: {}", got.1);
        assert_eq!(
            got.1["error"],
            json!("invalid_crop_meta"),
            "{why}: {}",
            got.1
        );
    }
    assert!(w.rows_of(OWNER).await.is_empty());
    assert!(files_on_disk(w.dir()).is_empty());
    let smallest = json!({ "screen_width": 1856, "screen_height": 1056 });
    let got = upload(
        &w.app,
        OWNER_TOKEN,
        "rank",
        &[meta(smallest), crop(420, 680)],
    )
    .await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    let row = &w.rows_of(OWNER).await[0];
    assert_eq!(row.meta.screen_width, Some(1856));
    assert_eq!(row.meta.screen_height, Some(1056));
    w.cleanup();
}

#[tokio::test]
async fn rank_counts_and_staff_visibility_follow_rank_consent() {
    let w = world().await;
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "rank": true, "stat_digits": true }),
    )
    .await;
    let hd = json!({ "screen_width": 1920, "screen_height": 1080 });
    let ids = crop_ids(&upload(&w.app, OWNER_TOKEN, "rank", &pairs(3, hd.clone())).await);
    upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, hd)).await;

    // Officers: counts only, rank included.
    let (status, page) = get(&w.app, "/api/training-crops/members", OFFICER_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let rows = page["data"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["member_id"], json!(OWNER));
    assert_eq!(rows[0]["total"], json!(4));
    assert_eq!(
        rows[0]["kinds"],
        json!([
            { "kind": "stat_digits", "count": 1, "consented": true, "max": 1000 },
            { "kind": "rank", "count": 3, "consented": true, "max": RANK_MAX_PER_MEMBER }
        ])
    );
    let image = format!("/api/training-crops/{}/image", ids[0]);
    let got = get(&w.app, &image, OFFICER_SESSION).await;
    assert_error(&got, StatusCode::FORBIDDEN, "Admin access required");
    let got = get(&w.app, "/api/training-crops?kind=rank", OFFICER_SESSION).await;
    assert_eq!(got.0, StatusCode::FORBIDDEN, "{}", got.1);
    // Own list counts rank too.
    let (_, mine) = get(&w.app, "/api/training-crops/mine", OWNER_SESSION).await;
    let own_rank = mine["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["kind"] == json!("rank"))
        .cloned()
        .expect("rank in own kinds");
    assert_eq!(own_rank["count"], json!(3));
    // Admins see them while consented, and they are in the totals.
    let (_, page) = get(&w.app, "/api/training-crops?kind=rank", ADMIN_SESSION).await;
    let items = page["data"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|i| i["hidden"] != json!(true)), "{page}");
    let (_, totals) = get(&w.app, "/api/training-crops/resolutions", ADMIN_SESSION).await;
    let rank_total = totals["resolutions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == json!("rank"))
        .cloned()
        .expect("rank total");
    assert_eq!(rank_total["count"], json!(3));

    // Rank consent off: staff lose that kind, the rest stays.
    set_consent(&w.app, OWNER_SESSION, json!({ "rank": false })).await;
    let (_, page) = get(&w.app, "/api/training-crops/members", OFFICER_SESSION).await;
    assert_eq!(
        page["data"][0]["kinds"],
        json!([{ "kind": "stat_digits", "count": 1, "consented": true, "max": 1000 }])
    );
    let (_, page) = get(&w.app, "/api/training-crops?kind=rank", ADMIN_SESSION).await;
    let items = page["data"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|i| i["hidden"] == json!(true)), "{page}");
    let got = get(&w.app, &image, ADMIN_SESSION).await;
    assert_error(&got, StatusCode::NOT_FOUND, "crop_not_found");
    let (_, totals) = get(&w.app, "/api/training-crops/resolutions", ADMIN_SESSION).await;
    assert!(
        !totals["resolutions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == json!("rank")),
        "{totals}"
    );
    // The owner still sees and can delete them.
    let request = base_request(Method::GET, &image, Some(OWNER_SESSION))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        w.app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );
    let got = delete(&w.app, "/api/training-crops/mine?kind=rank", OWNER_TOKEN).await;
    assert_eq!(got.1, json!({ "deleted": 3 }));
    w.cleanup();
}

#[tokio::test]
async fn rank_cap_is_its_own() {
    let w = world().await;
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "rank": true, "map_name": true }),
    )
    .await;
    seed_rows(w.db(), OWNER, CropKind::Rank, RANK_MAX_PER_MEMBER, 1).await;
    let got = upload(&w.app, OWNER_TOKEN, "rank", &pairs(1, json!({}))).await;
    assert_error(&got, StatusCode::CONFLICT, "crop_limit_reached");
    let got = upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, json!({}))).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    w.cleanup();
}

/// Saving stats settings and the hero icon opt-in works for a member whose
/// settings row is from before the training crop opt-in fields.
#[tokio::test]
async fn settings_writes_work_on_rows_from_before_the_opt_in_fields() {
    let w = world().await;
    w.db()
        .client
        .query(format!(
            r#"
            REMOVE FIELD IF EXISTS stat_digits_opt_in ON member_settings;
            REMOVE FIELD IF EXISTS map_name_opt_in ON member_settings;
            REMOVE FIELD IF EXISTS rank_opt_in ON member_settings;
            CREATE member_settings SET member_id = '{OWNER}', player_name = 'Old',
                stats_visibility = 'public', hero_icon_opt_in = false;
            CREATE member_settings SET member_id = '{OTHER}', player_name = 'Old',
                stats_visibility = 'public', hero_icon_opt_in = false;
            "#
        ))
        .await
        .expect("old rows")
        .check()
        .expect("old rows");
    run_migrations(&w.db().client).await.expect("migrate");

    let got = call(
        &w.app,
        Method::PUT,
        "/api/stats/settings",
        Some(OWNER_SESSION),
        Some(json!({ "player_name": "Renamed", "stats_visibility": "members" })),
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    let got = call(
        &w.app,
        Method::PUT,
        "/api/hero-icons/opt-in",
        Some(OTHER_SESSION),
        Some(json!({ "icon_contribution_opt_in": true })),
    )
    .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    let (_, consent) = get(&w.app, "/api/training-crops/consent", OTHER_SESSION).await;
    assert_eq!(
        consent,
        json!({ "hero_icon": true, "stat_digits": false, "map_name": false, "rank": false })
    );
    w.cleanup();
}

/// A career panel portrait with no hero is stored. Every other missing or
/// unknown hero is still refused, and the lists that read the row stay 200.
#[tokio::test]
async fn unlabeled_career_panel_hero_icon_is_stored_and_listed() {
    let w = world().await;
    set_consent(
        &w.app,
        OWNER_SESSION,
        json!({ "hero_icon": true, "stat_digits": true, "map_name": true, "rank": true }),
    )
    .await;

    let panel = json!({
        "slot_type": "career_panel",
        "screen": "tab",
        "score": 0.2,
        "screen_width": 1920,
        "screen_height": 1080
    });
    let stored = upload(&w.app, OWNER_TOKEN, "hero_icon", &pairs(1, panel.clone())).await;
    assert_eq!(stored.0, StatusCode::CREATED, "{}", stored.1);
    let unlabeled_id = crop_ids(&stored)[0].clone();
    assert!(stored.1["crops"][0].get("hero").is_none());
    assert_eq!(stored.1["crops"][0]["kind"], json!("hero_icon"));
    assert_eq!(
        stored.1["crops"][0]["meta"]["slot_type"],
        json!("career_panel")
    );

    let mut labeled_meta = panel.clone();
    labeled_meta["hero"] = json!("lucio");
    let labeled = upload(&w.app, OWNER_TOKEN, "hero_icon", &pairs(1, labeled_meta)).await;
    let labeled_id = crop_ids(&labeled)[0].clone();
    assert_eq!(labeled.1["crops"][0]["hero"], json!("lucio"));
    assert_eq!(
        labeled.1["crops"][0]["meta"]["slot_type"],
        json!("career_panel")
    );

    // Other kinds still accept a missing hero.
    let digits = crop_ids(&upload(&w.app, OWNER_TOKEN, "stat_digits", &pairs(1, json!({}))).await);
    let map = crop_ids(&upload(&w.app, OWNER_TOKEN, "map_name", &pairs(1, json!({}))).await);
    let rank_meta = json!({ "screen_width": 1920, "screen_height": 1080 });
    let rank = crop_ids(&upload(&w.app, OWNER_TOKEN, "rank", &pairs(1, rank_meta)).await);

    let bad = StatusCode::BAD_REQUEST;
    let refused = [
        ("hero_icon", json!({ "slot_type": "ally" })),
        (
            "hero_icon",
            json!({ "slot_type": "career_panel", "hero": "nobody" }),
        ),
        ("hero_icon", json!({ "hero": "" })),
        ("map_name", json!({ "hero": "" })),
        ("stat_digits", json!({ "hero": "nobody" })),
    ];
    for (kind, meta) in refused {
        let got = upload(&w.app, OWNER_TOKEN, kind, &pairs(1, meta)).await;
        assert_error(&got, bad, "unknown_hero");
    }

    let rows = w.rows_of(OWNER).await;
    assert_eq!(rows.len(), 5, "refused uploads stored nothing");
    let unlabeled = rows.iter().find(|row| row.id == unlabeled_id).unwrap();
    assert_eq!(unlabeled.kind, CropKind::HeroIcon);
    assert_eq!(unlabeled.hero, None);
    assert_eq!(unlabeled.meta.slot_type.as_deref(), Some("career_panel"));
    let labeled_row = rows.iter().find(|row| row.id == labeled_id).unwrap();
    assert_eq!(labeled_row.hero.as_deref(), Some("lucio"));
    let icon = w
        .db()
        .get_hero_icon(&unlabeled_id)
        .await
        .unwrap()
        .expect("hero icon view");
    assert_eq!(icon.hero, "");
    let labeled_icon = w
        .db()
        .get_hero_icon(&labeled_id)
        .await
        .unwrap()
        .expect("labeled icon");
    assert_eq!(labeled_icon.hero, "Lúcio");

    let (status, mine) = get(&w.app, "/api/training-crops/mine", OWNER_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    let crop = |id: &str| {
        mine["crops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == json!(id))
            .unwrap()
            .clone()
    };
    assert!(crop(&unlabeled_id).get("hero").is_none());
    assert_eq!(crop(&labeled_id)["hero"], json!("lucio"));
    assert!(crop(&digits[0]).get("hero").is_none());
    assert!(crop(&map[0]).get("hero").is_none());
    assert!(crop(&rank[0]).get("hero").is_none());

    let (status, icons) = get(&w.app, "/api/hero-icons/mine", OWNER_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{icons}");
    assert_eq!(icons["count"], json!(2));
    let icon_hero = |id: &str| {
        icons["icons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == json!(id))
            .unwrap()["hero"]
            .clone()
    };
    assert_eq!(icon_hero(&unlabeled_id), json!(""));
    assert_eq!(icon_hero(&labeled_id), json!("Lúcio"));

    for (prefix, id) in [
        ("/api/training-crops", &unlabeled_id),
        ("/api/hero-icons", &unlabeled_id),
        ("/api/hero-icons", &labeled_id),
    ] {
        let uri = format!("{prefix}/{id}/image");
        let request = base_request(Method::GET, &uri, Some(OWNER_SESSION))
            .body(Body::empty())
            .unwrap();
        let resp = w.app.clone().oneshot(request).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{uri}");
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/png");
    }

    let (status, page) = get(&w.app, "/api/training-crops?kind=hero_icon", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let items = page["data"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let staff = |id: &str| {
        items
            .iter()
            .find(|row| row["id"] == json!(id))
            .unwrap()
            .clone()
    };
    let unlabeled_staff = staff(&unlabeled_id);
    assert_eq!(unlabeled_staff["hidden"], json!(false));
    assert!(unlabeled_staff.get("hero").is_none());
    assert_eq!(unlabeled_staff["meta"]["slot_type"], json!("career_panel"));
    assert_eq!(staff(&labeled_id)["hero"], json!("lucio"));
    assert!(unlabeled_staff["size_bytes"].as_u64().unwrap() > 0);

    let (status, admin_icons) = get(&w.app, "/api/hero-icons", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{admin_icons}");
    let admin_hero = |id: &str| {
        admin_icons["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == json!(id))
            .unwrap()["hero"]
            .clone()
    };
    assert_eq!(admin_hero(&unlabeled_id), json!(""));
    assert_eq!(admin_hero(&labeled_id), json!("Lúcio"));

    let member_icons = format!("/api/hero-icons/members/{OWNER}");
    let (status, member_page) = get(&w.app, &member_icons, ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{member_page}");
    assert_eq!(member_page["icons"].as_array().unwrap().len(), 2);

    for token in [ADMIN_SESSION, OFFICER_SESSION] {
        let (status, counts) = get(&w.app, "/api/hero-icons/members", token).await;
        assert_eq!(status, StatusCode::OK, "{counts}");
        let row = counts["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["member_id"] == json!(OWNER))
            .unwrap();
        assert_eq!(row["icon_count"], json!(2));
        let (status, crops) = get(&w.app, "/api/training-crops/members", token).await;
        assert_eq!(status, StatusCode::OK, "{crops}");
        let row = crops["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["member_id"] == json!(OWNER))
            .unwrap();
        let hero_count = row["kinds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|kind| kind["kind"] == json!("hero_icon"))
            .unwrap();
        assert_eq!(hero_count["count"], json!(2));
    }

    let (status, totals) = get(&w.app, "/api/training-crops/resolutions", ADMIN_SESSION).await;
    assert_eq!(status, StatusCode::OK, "{totals}");
    let hero_res = totals["resolutions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["kind"] == json!("hero_icon")
                && row["screen_width"] == json!(1920)
                && row["screen_height"] == json!(1080)
        })
        .unwrap();
    assert_eq!(hero_res["count"], json!(2));
    w.cleanup();
}
