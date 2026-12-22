use axum::{
    extract::{
        ConnectInfo, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::CookieJar;
use futures::{SinkExt, StreamExt};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc};

use dashmap::DashMap;
use scuffed_site_server::rate_limit::TrustedProxyIpKeyExtractor;

use crate::collab::{JoinError, PersistError, RoomManager};
use scuffed_site_server::state::AppState;
use scuffed_types::strategy::{
    ClientMessage, CollabUserInfo, ServerMessage, Strategy, StrategyId, WsRequest, WsResponse,
};

use super::strategy::{MAX_STRATEGY_ELEMENTS, MAX_STRATEGY_PHASES};

/// Maximum WebSocket frame/message sizes
pub(crate) const MAX_WS_FRAME_SIZE: usize = 64 * 1024; // 64KB
pub(crate) const MAX_WS_MESSAGE_SIZE: usize = 256 * 1024; // 256KB

/// Strategy sockets that never send JoinRoom are closed after this long.
pub const WS_JOIN_TIMEOUT: Duration = Duration::from_secs(10);

/// Default global cap for strategy sockets (`WS_MAX_CONNECTIONS`).
pub const DEFAULT_WS_MAX_CONNECTIONS: usize = 512;
/// Default concurrent sockets per client IP (`WS_MAX_PER_IP`).
pub const DEFAULT_WS_MAX_PER_IP: usize = 32;

/// Extended state that includes both the original AppState and the RoomManager
#[derive(Clone)]
pub struct WsState {
    pub app: AppState,
    pub rooms: Arc<RoomManager>,
    pub admission: Arc<WsAdmission>,
    /// Join deadline for `/api/strategy/ws`.
    pub join_timeout: Duration,
}

/// Global semaphore plus a per-client-IP semaphore. One permit of each is held
/// for the whole life of a strategy socket.
#[derive(Clone)]
pub struct WsAdmission {
    global: Arc<Semaphore>,
    per_ip_limit: usize,
    buckets: Arc<DashMap<IpAddr, Arc<Semaphore>>>,
    extractor: TrustedProxyIpKeyExtractor,
}

pub struct WsPermit {
    _global: OwnedSemaphorePermit,
    _ip: OwnedSemaphorePermit,
}

#[derive(Debug)]
pub(crate) enum WsAdmitError {
    Global,
    PerIp,
}

impl WsAdmission {
    pub fn new(global: usize, per_ip: usize, extractor: TrustedProxyIpKeyExtractor) -> Self {
        Self {
            global: Arc::new(Semaphore::new(global.max(1))),
            per_ip_limit: per_ip.max(1),
            buckets: Arc::new(DashMap::new()),
            extractor,
        }
    }

    /// Read `WS_MAX_CONNECTIONS` (default 512) and `WS_MAX_PER_IP` (default 32).
    pub fn limits_from_env() -> (usize, usize) {
        (
            env_usize("WS_MAX_CONNECTIONS", DEFAULT_WS_MAX_CONNECTIONS),
            env_usize("WS_MAX_PER_IP", DEFAULT_WS_MAX_PER_IP),
        )
    }

    /// `peer` is the TCP socket. Forwarded headers count only when that peer
    /// is a trusted proxy (`TRUSTED_PROXIES` / loopback), same as the HTTP
    /// rate limiter.
    pub fn try_acquire(&self, peer: IpAddr, headers: &HeaderMap) -> Result<WsPermit, WsAdmitError> {
        let ip = self.extractor.client_ip(peer, headers);
        let global = self
            .global
            .clone()
            .try_acquire_owned()
            .map_err(|_| WsAdmitError::Global)?;
        let bucket = self
            .buckets
            .entry(ip)
            .or_insert_with(|| Arc::new(Semaphore::new(self.per_ip_limit)))
            .clone();
        match bucket.try_acquire_owned() {
            Ok(ip_permit) => Ok(WsPermit {
                _global: global,
                _ip: ip_permit,
            }),
            Err(_) => Err(WsAdmitError::PerIp),
        }
    }
}

fn env_usize(name: &str, default: usize) -> usize {
    match std::env::var(name) {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return default;
            }
            match trimmed.parse::<usize>() {
                Ok(0) => {
                    tracing::warn!("{name}=0 is not a connection cap; using {default}");
                    default
                }
                Ok(n) => n,
                Err(_) => {
                    tracing::warn!("{name}={raw:?} is not a number; using {default}");
                    default
                }
            }
        }
        Err(_) => default,
    }
}

pub(crate) fn ws_over_cap(err: WsAdmitError) -> Response {
    let status = match err {
        WsAdmitError::Global => StatusCode::SERVICE_UNAVAILABLE,
        WsAdmitError::PerIp => StatusCode::TOO_MANY_REQUESTS,
    };
    (
        status,
        [(header::RETRY_AFTER, HeaderValue::from_static("1"))],
        "too many websocket connections",
    )
        .into_response()
}

/// WebSocket upgrade handler for strategy collab.
///
/// Every accepted socket holds a global and per-IP permit until the handler
/// returns, including sockets that never join a room. A socket that has not
/// sent JoinRoom within [`WS_JOIN_TIMEOUT`] is closed.
pub async fn websocket_handler(
    ws: WebSocketUpgrade,
    State(state): State<WsState>,
    jar: CookieJar,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    // Same fail-closed gate as strategy REST. Patch notes are not on this path.
    if let Err(status) = super::strategy::ensure_strategies_enabled(&state.app).await {
        return status.into_response();
    }

    if !ws_origin_allowed(&state, &headers) {
        tracing::warn!("strategy WS rejected: Origin not allowed");
        return StatusCode::FORBIDDEN.into_response();
    }

    let permit = match state.admission.try_acquire(peer.ip(), &headers) {
        Ok(permit) => permit,
        Err(err) => {
            tracing::warn!("strategy WS rejected: connection cap");
            return ws_over_cap(err);
        }
    };

    // Same optional session as strategy REST: bearer, then cookie.
    let user = collab_user_from_request(&state.app, &headers, &jar).await;

    ws.max_frame_size(MAX_WS_FRAME_SIZE)
        .max_message_size(MAX_WS_MESSAGE_SIZE)
        .on_upgrade(move |socket| handle_socket(socket, state, user, permit))
        .into_response()
}

/// Browser WS requests include Origin; must match ALLOWED_ORIGINS.
/// Missing Origin is allowed only outside PRODUCTION (native / test clients).
///
/// `OAuthConfig::from_env` treats blank `ALLOWED_ORIGINS` as unset (F-API-004)
/// so this list is never `[""]` from compose's empty default.
pub(crate) fn ws_origin_allowed(state: &WsState, headers: &HeaderMap) -> bool {
    origin_is_allowed(
        &state.app.oauth_config.allowed_origins,
        headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()),
        scuffed_auth::is_production_env(),
    )
}

fn origin_is_allowed(allowed: &[String], origin: Option<&str>, production: bool) -> bool {
    match origin {
        Some(origin) => allowed.iter().any(|o| o == origin),
        None => !production,
    }
}

/// Collab identity from the same optional session as strategy REST.
async fn collab_user_from_request(
    app: &AppState,
    headers: &HeaderMap,
    jar: &CookieJar,
) -> Option<CollabUserInfo> {
    let user = scuffed_site_server::extractors::optional_session_user(app, headers, jar).await?;
    Some(CollabUserInfo {
        id: user.id,
        username: user.username,
        avatar_url: user.avatar_url,
    })
}

/// Drop idle strategy connections after this many seconds without a message.
const WS_IDLE_TIMEOUT_SECS: u64 = 120;

/// Handle WebSocket connection. `permit` is held until this function returns.
async fn handle_socket(
    socket: WebSocket,
    state: WsState,
    user: Option<CollabUserInfo>,
    permit: WsPermit,
) {
    let _permit = permit;
    let (mut ws_sender, mut ws_receiver) = socket.split();

    // Unique per socket so multi-tab does not clobber the same user id slot
    let connection_id = uuid::Uuid::new_v4().to_string();

    // Create channel for sending messages to this client
    let (tx, mut rx) = mpsc::channel::<WsResponse>(32);
    // Signalled when a room broadcast drops this connection because the
    // channel above was full or closed. The socket is then closed so the
    // client reconnects and resyncs instead of silently missing updates.
    let evicted = Arc::new(Notify::new());

    // Spawn task to forward messages to WebSocket
    let send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            match serde_json::to_string(&msg) {
                Ok(json) => {
                    if ws_sender.send(Message::Text(json.into())).await.is_err() {
                        break;
                    }
                }
                Err(e) => {
                    tracing::error!("Failed to serialize WebSocket message: {}", e);
                    if let Ok(error_json) =
                        serde_json::to_string(&WsResponse::from(ServerMessage::Error {
                            message: "Internal serialization error".into(),
                        }))
                    {
                        let _ = ws_sender.send(Message::Text(error_json.into())).await;
                    }
                }
            }
        }
    });

    // Track current room. `joined_a_room` stays set after the first successful
    // JoinRoom so LeaveRoom does not re-arm the connect-time join deadline.
    let mut current_room: Option<StrategyId> = None;
    let mut joined_a_room = false;
    let join_deadline = tokio::time::Instant::now() + state.join_timeout;
    let idle = tokio::time::Duration::from_secs(WS_IDLE_TIMEOUT_SECS);

    // Handle incoming messages with idle timeout (drop dead peers).
    // Pings do not extend the join deadline: it is fixed at connect.
    loop {
        let wait = if joined_a_room {
            idle
        } else {
            join_deadline.saturating_duration_since(tokio::time::Instant::now())
        };
        if !joined_a_room && wait.is_zero() {
            tracing::info!(
                connection_id = %connection_id,
                "strategy WS closed: no JoinRoom within {:?}",
                state.join_timeout
            );
            break;
        }
        let msg = tokio::select! {
            biased;
            () = evicted.notified() => {
                tracing::info!(
                    connection_id = %connection_id,
                    "strategy WS closed: client fell behind and was dropped from its room"
                );
                break;
            }
            msg = tokio::time::timeout(wait, ws_receiver.next()) => msg,
        };
        match msg {
            Ok(Some(Ok(msg))) => match msg {
                Message::Text(text) => {
                    if let Ok(request) = serde_json::from_str::<WsRequest>(&text) {
                        let response = handle_message(
                            &state,
                            request.message,
                            &user,
                            &connection_id,
                            &mut current_room,
                            tx.clone(),
                            &evicted,
                        )
                        .await;
                        if current_room.is_some() {
                            joined_a_room = true;
                        }

                        if let Some(msg) = response {
                            let response =
                                WsResponse::from(msg).with_request_id(request.request_id);
                            let _ = tx.send(response).await;
                        }
                    }
                }
                Message::Ping(_data) => {
                    let _ = tx.send(WsResponse::from(ServerMessage::Pong)).await;
                }
                Message::Close(_) => break,
                _ => {}
            },
            Ok(Some(Err(_))) | Ok(None) => break,
            Err(_) if !joined_a_room => {
                tracing::info!(
                    connection_id = %connection_id,
                    "strategy WS closed: no JoinRoom within {:?}",
                    state.join_timeout
                );
                break;
            }
            Err(_) => {
                tracing::debug!(
                    connection_id = %connection_id,
                    "strategy WS idle timeout ({WS_IDLE_TIMEOUT_SECS}s)"
                );
                break;
            }
        }
    }

    // Leave room on disconnect (connection-scoped)
    if let Some(room_id) = current_room {
        state.rooms.leave_room(&room_id, &connection_id);
    }

    send_task.abort();
}

// =============================================================================
// Message dispatch
// =============================================================================

fn busy_error() -> ServerMessage {
    ServerMessage::Error {
        message: "Server busy, retry shortly".into(),
    }
}

/// Same client string as the strategy content HTTP save, in the socket
/// `ServerMessage::Error` shape this handler already returns.
fn save_error() -> ServerMessage {
    ServerMessage::Error {
        message: "Failed to save strategy content".into(),
    }
}

/// Write first. Broadcast only when that write returns `Ok`.
async fn persist_edit<F, Fut>(
    state: &WsState,
    room_id: &StrategyId,
    connection_id: &str,
    message: ServerMessage,
    what: &str,
    work: F,
) -> Option<ServerMessage>
where
    F: FnOnce() -> Fut + Send,
    Fut: std::future::Future<Output = scuffed_db::DbResult<()>> + Send,
{
    match state
        .rooms
        .persist_then_broadcast(room_id, connection_id, message, work)
        .await
    {
        Ok(()) => None,
        Err(PersistError::Busy) => Some(busy_error()),
        Err(PersistError::Failed(e)) => {
            tracing::error!("Failed to persist {what} for strategy {room_id}: {e}");
            Some(save_error())
        }
    }
}

/// Gate for WebSocket edits. The caller must be signed in, an active org
/// member who is not suspended, and the strategy owner. Viewing and joining
/// stay open to whoever `can_access_strategy` allows.
///
/// Membership is checked on every edit, not once at connect, so a member who
/// is deactivated, suspended or banned mid-session loses edit rights at once.
/// Returns the stored strategy so callers can check content caps. The error
/// is the message for `ServerMessage::Error`.
async fn ws_edit_guard<'a>(
    state: &WsState,
    room_id: &StrategyId,
    user: &'a Option<CollabUserInfo>,
) -> Result<(&'a CollabUserInfo, Strategy), &'static str> {
    const DENIED: &str = "Permission denied";
    let Some(u) = user.as_ref() else {
        return Err("Authentication required");
    };
    match state.app.db.get_member_auth_by_user(&u.id).await {
        Ok(Some((member, suspended))) if member.is_active && !suspended => {}
        Ok(_) => return Err("Org membership required"),
        Err(e) => {
            tracing::error!("strategy WS member check failed: {e}");
            return Err(DENIED);
        }
    }
    match state.app.db.get_strategy(room_id).await {
        Ok(Some(strategy)) if strategy.owner_id == u.id => Ok((u, strategy)),
        Ok(_) => Err(DENIED),
        Err(e) => {
            tracing::error!("strategy WS edit check failed for {room_id}: {e}");
            Err(DENIED)
        }
    }
}

/// Handle a single client message
async fn handle_message(
    state: &WsState,
    message: ClientMessage,
    user: &Option<CollabUserInfo>,
    connection_id: &str,
    current_room: &mut Option<StrategyId>,
    tx: mpsc::Sender<WsResponse>,
    evicted: &Arc<Notify>,
) -> Option<ServerMessage> {
    match message {
        ClientMessage::JoinRoom { strategy_id } => {
            // Check access via DB
            let user_id_ref = user.as_ref().map(|u| u.id.as_str());
            let can_access = state
                .app
                .db
                .can_access_strategy(&strategy_id, user_id_ref)
                .await
                .unwrap_or(false);

            if !can_access {
                return Some(ServerMessage::Error {
                    message: "Access denied".into(),
                });
            }

            // Get strategy from DB
            let strategy = match state.app.db.get_strategy(&strategy_id).await {
                Ok(Some(s)) => s,
                Ok(None) => {
                    return Some(ServerMessage::Error {
                        message: "Strategy not found".into(),
                    });
                }
                Err(e) => {
                    tracing::error!("Failed to load strategy {strategy_id}: {e}");
                    return Some(ServerMessage::Error {
                        message: "Failed to load strategy".into(),
                    });
                }
            };

            // Leave current room if any (this connection only)
            if let Some(old_room) = current_room.take() {
                state.rooms.leave_room(&old_room, connection_id);
            }

            // Join new room (bounded)
            if let Some(u) = user.as_ref()
                && let Err(err) = state.rooms.join_room(
                    &strategy_id,
                    connection_id.to_string(),
                    u.clone(),
                    tx.clone(),
                    evicted.clone(),
                )
            {
                let message = match err {
                    JoinError::GlobalLimit => "Too many active strategy sessions".into(),
                    JoinError::RoomLimit => "Room is full".into(),
                };
                return Some(ServerMessage::Error { message });
            }

            *current_room = Some(strategy_id.clone());

            // Get users in room
            let users = state.rooms.get_room_users(&strategy_id).unwrap_or_default();

            Some(ServerMessage::RoomJoined { strategy, users })
        }

        ClientMessage::LeaveRoom => {
            if let Some(room_id) = current_room.take() {
                state.rooms.leave_room(&room_id, connection_id);
            }
            None
        }

        ClientMessage::ElementAdd { element } => {
            let Some(room_id) = current_room.as_ref() else {
                return Some(ServerMessage::Error {
                    message: "Not in a room".into(),
                });
            };

            let (u, strategy) = match ws_edit_guard(state, room_id, user).await {
                Ok(ok) => ok,
                Err(message) => {
                    return Some(ServerMessage::Error {
                        message: message.into(),
                    });
                }
            };

            if strategy.elements.len() >= MAX_STRATEGY_ELEMENTS {
                return Some(ServerMessage::Error {
                    message: format!(
                        "A strategy can hold at most {MAX_STRATEGY_ELEMENTS} elements"
                    ),
                });
            }

            let db = state.app.db.clone();
            let rid = room_id.clone();
            let elem = element.clone();
            return persist_edit(
                state,
                room_id,
                connection_id,
                ServerMessage::ElementAdded {
                    by: u.id.clone(),
                    element,
                },
                "element add",
                move || async move {
                    // The cap check above races with other connections.
                    // Re-check here: persists for one strategy run one at a time
                    // under its lock, so the stored count cannot pass the cap.
                    match db.get_strategy(&rid).await {
                        Ok(Some(s)) if s.elements.len() < MAX_STRATEGY_ELEMENTS => {}
                        Ok(Some(_)) => {
                            tracing::warn!(
                                "Element cap reached for strategy {rid}; add not stored"
                            );
                            return Err(scuffed_db::DbError::Conflict(format!(
                                "A strategy can hold at most {MAX_STRATEGY_ELEMENTS} elements"
                            )));
                        }
                        Ok(None) => {
                            return Err(scuffed_db::DbError::NotFound(format!(
                                "Strategy {rid} not found"
                            )));
                        }
                        Err(e) => {
                            tracing::error!(
                                "Failed to load strategy {rid} before element add: {e}"
                            );
                            return Err(e);
                        }
                    }
                    db.add_strategy_element(&rid, &elem).await
                },
            )
            .await;
        }

        ClientMessage::ElementUpdate { id, changes } => {
            let Some(room_id) = current_room.as_ref() else {
                return Some(ServerMessage::Error {
                    message: "Not in a room".into(),
                });
            };

            let (u, _strategy) = match ws_edit_guard(state, room_id, user).await {
                Ok(ok) => ok,
                Err(message) => {
                    return Some(ServerMessage::Error {
                        message: message.into(),
                    });
                }
            };

            // Load, patch, then save under the per-strategy lock. Broadcast
            // only after that write returns Ok.
            let db = state.app.db.clone();
            let rid = room_id.clone();
            let patch = changes.clone();
            return persist_edit(
                state,
                room_id,
                connection_id,
                ServerMessage::ElementUpdated {
                    by: u.id.clone(),
                    id,
                    changes,
                },
                "element update",
                move || async move {
                    if let Some(strategy) = db.get_strategy(&rid).await?
                        && let Some(mut elem) = strategy.elements.into_iter().find(|e| e.id == id)
                    {
                        elem.apply_patch(&patch);
                        db.update_strategy_element(&rid, id, &elem).await?;
                    }
                    Ok(())
                },
            )
            .await;
        }

        ClientMessage::ElementDelete { id } => {
            let Some(room_id) = current_room.as_ref() else {
                return Some(ServerMessage::Error {
                    message: "Not in a room".into(),
                });
            };

            let (u, _strategy) = match ws_edit_guard(state, room_id, user).await {
                Ok(ok) => ok,
                Err(message) => {
                    return Some(ServerMessage::Error {
                        message: message.into(),
                    });
                }
            };

            let db = state.app.db.clone();
            let rid = room_id.clone();
            return persist_edit(
                state,
                room_id,
                connection_id,
                ServerMessage::ElementDeleted {
                    by: u.id.clone(),
                    id,
                },
                "element delete",
                move || async move { db.delete_strategy_element(&rid, id).await },
            )
            .await;
        }

        ClientMessage::PhaseAdd { phase } => {
            let Some(room_id) = current_room.as_ref() else {
                return Some(ServerMessage::Error {
                    message: "Not in a room".into(),
                });
            };

            let (u, strategy) = match ws_edit_guard(state, room_id, user).await {
                Ok(ok) => ok,
                Err(message) => {
                    return Some(ServerMessage::Error {
                        message: message.into(),
                    });
                }
            };

            if strategy.phases.len() >= MAX_STRATEGY_PHASES {
                return Some(ServerMessage::Error {
                    message: format!("A strategy can hold at most {MAX_STRATEGY_PHASES} phases"),
                });
            }

            let db = state.app.db.clone();
            let rid = room_id.clone();
            let p = phase.clone();
            return persist_edit(
                state,
                room_id,
                connection_id,
                ServerMessage::PhaseAdded {
                    by: u.id.clone(),
                    phase,
                },
                "phase add",
                move || async move {
                    // Same re-check as element adds, under the per-strategy lock.
                    match db.get_strategy(&rid).await {
                        Ok(Some(s)) if s.phases.len() < MAX_STRATEGY_PHASES => {}
                        Ok(Some(_)) => {
                            tracing::warn!("Phase cap reached for strategy {rid}; add not stored");
                            return Err(scuffed_db::DbError::Conflict(format!(
                                "A strategy can hold at most {MAX_STRATEGY_PHASES} phases"
                            )));
                        }
                        Ok(None) => {
                            return Err(scuffed_db::DbError::NotFound(format!(
                                "Strategy {rid} not found"
                            )));
                        }
                        Err(e) => {
                            tracing::error!("Failed to load strategy {rid} before phase add: {e}");
                            return Err(e);
                        }
                    }
                    db.add_strategy_phase(&rid, &p).await
                },
            )
            .await;
        }

        ClientMessage::PhaseUpdate { id, changes } => {
            let Some(room_id) = current_room.as_ref() else {
                return Some(ServerMessage::Error {
                    message: "Not in a room".into(),
                });
            };

            let (u, _strategy) = match ws_edit_guard(state, room_id, user).await {
                Ok(ok) => ok,
                Err(message) => {
                    return Some(ServerMessage::Error {
                        message: message.into(),
                    });
                }
            };

            let db = state.app.db.clone();
            let rid = room_id.clone();
            let patch = changes.clone();
            return persist_edit(
                state,
                room_id,
                connection_id,
                ServerMessage::PhaseUpdated {
                    by: u.id.clone(),
                    id,
                    changes,
                },
                "phase update",
                move || async move {
                    if let Some(strategy) = db.get_strategy(&rid).await?
                        && let Some(mut phase) = strategy.phases.into_iter().find(|p| p.id == id)
                    {
                        phase.apply_patch(&patch);
                        db.update_strategy_phase(&rid, id, &phase).await?;
                    }
                    Ok(())
                },
            )
            .await;
        }

        ClientMessage::PhaseDelete { id } => {
            let Some(room_id) = current_room.as_ref() else {
                return Some(ServerMessage::Error {
                    message: "Not in a room".into(),
                });
            };

            let (u, _strategy) = match ws_edit_guard(state, room_id, user).await {
                Ok(ok) => ok,
                Err(message) => {
                    return Some(ServerMessage::Error {
                        message: message.into(),
                    });
                }
            };

            let db = state.app.db.clone();
            let rid = room_id.clone();
            return persist_edit(
                state,
                room_id,
                connection_id,
                ServerMessage::PhaseDeleted {
                    by: u.id.clone(),
                    id,
                },
                "phase delete",
                move || async move { db.delete_strategy_phase(&rid, id).await },
            )
            .await;
        }

        ClientMessage::CursorMove { position } => {
            if let (Some(room_id), Some(u)) = (current_room.as_ref(), user.as_ref()) {
                state.rooms.broadcast(
                    room_id,
                    connection_id,
                    ServerMessage::CursorMoved {
                        user_id: u.id.clone(),
                        position,
                    },
                );
            }
            None
        }

        ClientMessage::Ping => Some(ServerMessage::Pong),
    }
}

#[cfg(test)]
mod origin_tests {
    use super::origin_is_allowed;

    #[test]
    fn explicit_origin_must_match() {
        let allowed = vec!["https://ow.scuffedcrew.no".to_string()];
        assert!(origin_is_allowed(
            &allowed,
            Some("https://ow.scuffedcrew.no"),
            true
        ));
        assert!(!origin_is_allowed(
            &allowed,
            Some("http://localhost:3000"),
            true
        ));
    }

    #[test]
    fn empty_string_in_allowlist_does_not_match_browser_origin() {
        // Documents the F-API-004 landmine: compose `ALLOWED_ORIGINS=""` used
        // to parse as `[""]`, which never equals a real Origin → 403.
        let landmine = vec![String::new()];
        assert!(!origin_is_allowed(
            &landmine,
            Some("http://127.0.0.1:3000"),
            true
        ));
    }

    #[test]
    fn missing_origin_allowed_only_outside_production() {
        let allowed = vec!["http://localhost:3000".to_string()];
        assert!(origin_is_allowed(&allowed, None, false));
        assert!(!origin_is_allowed(&allowed, None, true));
    }

    // The old WS matcher only accepted 1/true/TRUE/yes/YES. `on`, `True`,
    // and a padded `yes` are production under `scuffed_auth::is_production_env`
    // and must require Origin.
    #[test]
    fn missing_origin_rejected_for_shared_production_variants() {
        let allowed = vec!["https://ow.scuffedcrew.no".to_string()];
        for v in [
            "1",
            "true",
            "TRUE",
            "True",
            "yes",
            "YES",
            "on",
            "ON",
            " yes ",
            "production",
        ] {
            assert!(
                scuffed_auth::production_value_enabled(v),
                "{v:?} must count as production"
            );
            assert!(
                !origin_is_allowed(&allowed, None, scuffed_auth::production_value_enabled(v)),
                "PRODUCTION={v:?} must reject a missing Origin"
            );
        }
    }

    #[test]
    fn missing_origin_allowed_for_falsy_production_values() {
        let allowed = vec!["http://localhost:3000".to_string()];
        for v in ["", " ", "0", "false", "FALSE", "False", "no", "off", "OFF"] {
            assert!(
                !scuffed_auth::production_value_enabled(v),
                "{v:?} must not count as production"
            );
            assert!(
                origin_is_allowed(&allowed, None, scuffed_auth::production_value_enabled(v)),
                "PRODUCTION={v:?} may omit Origin"
            );
        }
    }
}

#[cfg(test)]
mod strategies_gate_tests {
    use super::*;
    use axum::Router;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::get;
    use scuffed_auth::SessionConfig;
    use scuffed_db::Database;
    use scuffed_db::migrations::run_migrations;
    use scuffed_site_server::rate_limit::TrustedProxyIpKeyExtractor;
    use scuffed_site_server::state::OAuthConfig;
    use std::net::{IpAddr, SocketAddr};
    use std::path::PathBuf;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::super::strategy::strategies_gate_status;

    async fn test_state() -> AppState {
        let db = Database::connect_memory().await.expect("mem db");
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
            nostr_challenge_key: [0u8; 32],
            consumed_challenges: scuffed_site_server::challenge_store::ConsumedChallengeStore::new(
            ),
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

    async fn set_strategies_enabled(state: &AppState, enabled: bool) {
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
                None,
                None,
                None,
                None,
                Some(enabled),
                None,
                None,
            )
            .await
            .expect("update strategies_enabled");
    }

    fn test_ws_state(
        app: AppState,
        global: usize,
        per_ip: usize,
        join_timeout: Duration,
    ) -> WsState {
        WsState {
            app,
            rooms: Arc::new(RoomManager::with_global_limit(global)),
            admission: Arc::new(WsAdmission::new(
                global,
                per_ip,
                TrustedProxyIpKeyExtractor::with_proxies("10.89.0.1"),
            )),
            join_timeout,
        }
    }

    fn ws_router(state: AppState) -> Router {
        Router::new()
            .route("/api/strategy/ws", get(websocket_handler))
            .with_state(test_ws_state(state, 512, 32, WS_JOIN_TIMEOUT))
    }

    /// Real TCP handshake. `tower::oneshot` has no `hyper::upgrade::OnUpgrade`,
    /// so the extractor rejects with 426 before this handler runs.
    async fn handshake_status(state: AppState) -> StatusCode {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let app = ws_router(state).into_make_service_with_connect_info::<std::net::SocketAddr>();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });

        let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
        let req = format!(
            "GET /api/strategy/ws HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Origin: http://localhost:3000\r\n\
             Connection: Upgrade\r\n\
             Upgrade: websocket\r\n\
             Sec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             \r\n"
        );
        stream.write_all(req.as_bytes()).await.expect("write");
        let mut buf = [0u8; 1024];
        let n = tokio::time::timeout(std::time::Duration::from_secs(2), stream.read(&mut buf))
            .await
            .expect("handshake timed out")
            .expect("read");
        server.abort();

        let text = String::from_utf8_lossy(&buf[..n]);
        let code: u16 = text
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no HTTP status in {text:?}"));
        StatusCode::from_u16(code).unwrap_or_else(|_| panic!("invalid status {code} in {text:?}"))
    }

    #[test]
    fn gate_status_matches_rest_fail_closed() {
        assert_eq!(strategies_gate_status(Ok(true)), Ok(()));
        assert_eq!(
            strategies_gate_status(Ok(false)),
            Err(StatusCode::NOT_FOUND)
        );
        assert_eq!(
            strategies_gate_status(Err(())),
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        );
    }

    #[tokio::test]
    async fn strategies_disabled_rejects_ws_upgrade() {
        let state = test_state().await;
        set_strategies_enabled(&state, false).await;
        assert_eq!(handshake_status(state).await, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn strategies_enabled_accepts_ws_upgrade() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        assert_eq!(
            handshake_status(state).await,
            StatusCode::SWITCHING_PROTOCOLS
        );
    }

    #[test]
    fn default_caps_match_the_documented_env_defaults() {
        assert_eq!(DEFAULT_WS_MAX_CONNECTIONS, 512);
        assert_eq!(DEFAULT_WS_MAX_PER_IP, 32);
        assert_eq!(WS_JOIN_TIMEOUT, Duration::from_secs(10));
    }

    #[test]
    fn forwarded_client_ips_are_separate_buckets_and_untrusted_xff_is_ignored() {
        let admission =
            WsAdmission::new(8, 1, TrustedProxyIpKeyExtractor::with_proxies("10.89.0.1"));
        let trusted: IpAddr = "10.89.0.1".parse().unwrap();
        let mut home_a = HeaderMap::new();
        home_a.insert("x-forwarded-for", "203.0.113.10".parse().unwrap());
        let mut home_b = HeaderMap::new();
        home_b.insert("x-forwarded-for", "203.0.113.20".parse().unwrap());

        let permit_a = admission
            .try_acquire(trusted, &home_a)
            .expect("first client");
        let permit_b = admission
            .try_acquire(trusted, &home_b)
            .expect("second forwarded client is a different bucket");
        assert!(
            matches!(
                admission.try_acquire(trusted, &home_a),
                Err(WsAdmitError::PerIp)
            ),
            "same forwarded client must not get a second socket"
        );
        drop(permit_a);
        drop(permit_b);

        let untrusted: IpAddr = "198.51.100.8".parse().unwrap();
        let held = admission
            .try_acquire(untrusted, &home_a)
            .expect("untrusted peer is keyed by its socket address");
        assert!(
            matches!(
                admission.try_acquire(untrusted, &home_b),
                Err(WsAdmitError::PerIp)
            ),
            "an untrusted peer's X-Forwarded-For must not open another bucket"
        );
        drop(held);

        let other: IpAddr = "198.51.100.9".parse().unwrap();
        let _peer_a = admission.try_acquire(untrusted, &home_a).unwrap();
        let _peer_b = admission
            .try_acquire(other, &home_a)
            .expect("different untrusted peers stay separate even with the same XFF");
    }

    async fn serve_ws(
        state: AppState,
        global: usize,
        per_ip: usize,
        join_timeout: Duration,
    ) -> SocketAddr {
        serve_ws_state(test_ws_state(state, global, per_ip, join_timeout)).await
    }

    async fn serve_ws_state(ws_state: WsState) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let app = Router::new()
            .route("/api/strategy/ws", get(websocket_handler))
            .with_state(ws_state)
            .into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        addr
    }

    /// HTTP upgrade. On 101 the socket is returned still open so the permit stays held.
    async fn ws_upgrade(
        addr: SocketAddr,
        path: &str,
        forwarded_for: Option<&str>,
    ) -> (StatusCode, Option<u64>, Option<tokio::net::TcpStream>) {
        let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
        let extra = forwarded_for
            .map(|ip| format!("X-Forwarded-For: {ip}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Origin: http://localhost:3000\r\n\
             Connection: Upgrade\r\n\
             Upgrade: websocket\r\n\
             Sec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             {extra}\
             \r\n"
        );
        stream.write_all(req.as_bytes()).await.expect("write");
        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut byte))
                .await
                .expect("header timeout")
                .expect("read");
            if n == 0 {
                break;
            }
            buf.push(byte[0]);
            if buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let text = String::from_utf8_lossy(&buf);
        let mut lines = text.split("\r\n");
        let code: u16 = lines
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no status in {text:?}"));
        let status = StatusCode::from_u16(code).unwrap();
        let mut retry_after = None;
        for line in lines {
            if line.is_empty() {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(value) = lower.strip_prefix("retry-after:") {
                retry_after = value.trim().parse().ok();
            }
        }
        if status == StatusCode::SWITCHING_PROTOCOLS {
            (status, retry_after, Some(stream))
        } else {
            (status, retry_after, None)
        }
    }

    #[tokio::test]
    async fn unjoined_strategy_socket_counts_and_over_cap_sets_retry_after() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let addr = serve_ws(state, 1, 32, Duration::from_millis(200)).await;

        let (status, _, held) = ws_upgrade(addr, "/api/strategy/ws", None).await;
        assert_eq!(status, StatusCode::SWITCHING_PROTOCOLS);
        let _held = held.expect("first socket stays open");

        let (status, retry, _) = ws_upgrade(addr, "/api/strategy/ws", None).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            retry.unwrap_or(0) >= 1,
            "over-cap upgrade needs Retry-After >= 1, got {retry:?}"
        );
    }

    #[tokio::test]
    async fn trusted_proxy_forwarded_ips_do_not_share_a_bucket() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        // Loopback is a trusted proxy, so X-Forwarded-For is the client key.
        let addr = serve_ws(state, 8, 1, WS_JOIN_TIMEOUT).await;

        let (status, _, held_a) = ws_upgrade(addr, "/api/strategy/ws", Some("203.0.113.10")).await;
        assert_eq!(status, StatusCode::SWITCHING_PROTOCOLS);
        let _held_a = held_a.expect("first forwarded client");

        let (status, retry, _) = ws_upgrade(addr, "/api/strategy/ws", Some("203.0.113.10")).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(retry.unwrap_or(0) >= 1);

        let (status, _, held_b) = ws_upgrade(addr, "/api/strategy/ws", Some("203.0.113.20")).await;
        assert_eq!(
            status,
            StatusCode::SWITCHING_PROTOCOLS,
            "a different forwarded client must get its own bucket"
        );
        drop(held_b);
    }

    /// An unjoined strategy socket is closed once `join_timeout` elapses.
    /// The deadline is injected so the test does not sleep the production 10s.
    #[tokio::test]
    async fn unjoined_strategy_socket_closes_at_join_deadline() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let join = Duration::from_millis(40);
        let addr = serve_ws(state, 8, 32, join).await;

        let (status, _, held) = ws_upgrade(addr, "/api/strategy/ws", None).await;
        assert_eq!(status, StatusCode::SWITCHING_PROTOCOLS);
        let mut stream = held.expect("socket stays open until the deadline");

        let started = std::time::Instant::now();
        let mut buf = [0u8; 64];
        let closed = loop {
            match tokio::time::timeout(Duration::from_millis(30), stream.read(&mut buf)).await {
                Ok(Ok(0)) => break true,
                Ok(Ok(_)) if buf[0] & 0x0f == 0x8 => break true,
                Ok(Ok(n)) => panic!("unexpected payload before close: {n} bytes"),
                Ok(Err(err)) => panic!("read failed: {err}"),
                Err(_) if started.elapsed() > Duration::from_secs(2) => break false,
                Err(_) => continue,
            }
        };
        assert!(
            closed,
            "unjoined strategy socket was still open after the join deadline"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "close took too long for an injected deadline"
        );
    }

    async fn seed_account(state: &AppState, username: &str, token: &str, member: bool) -> String {
        let user = state
            .db
            .create_local_user(username, "unused-hash")
            .await
            .expect("user");
        if member {
            state
                .db
                .create_member(&user.id, username, scuffed_db::types::OrgRole::Member)
                .await
                .expect("member");
        }
        state
            .db
            .create_session(&user.id, token, 24)
            .await
            .expect("session");
        user.id
    }

    async fn insert_private(state: &AppState, owner_id: &str) -> String {
        state
            .db
            .create_strategy(
                "Private plan",
                None,
                "kings-row",
                None,
                scuffed_types::strategy::GameMode::Hybrid,
                owner_id,
                None,
                scuffed_types::strategy::Visibility::Private,
            )
            .await
            .expect("strategy")
            .id
    }

    type ClientSocket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    /// Join a strategy room. `bearer` and `cookie` are raw session tokens.
    async fn join_room(
        state: &AppState,
        addr: SocketAddr,
        strategy_id: &str,
        bearer: Option<&str>,
        cookie: Option<&str>,
    ) -> serde_json::Value {
        connect_and_join(state, addr, strategy_id, bearer, cookie)
            .await
            .1
    }

    async fn next_json(socket: &mut ClientSocket) -> serde_json::Value {
        let frame = tokio::time::timeout(Duration::from_secs(2), socket.next())
            .await
            .expect("reply timed out")
            .expect("socket closed")
            .expect("ws frame");
        let tokio_tungstenite::tungstenite::Message::Text(text) = frame else {
            panic!("expected text frame, got {frame:?}");
        };
        serde_json::from_str(&text).expect("json reply")
    }

    /// Like [`join_room`], but keeps the socket open for further messages.
    async fn connect_and_join(
        state: &AppState,
        addr: SocketAddr,
        strategy_id: &str,
        bearer: Option<&str>,
        cookie: Option<&str>,
    ) -> (ClientSocket, serde_json::Value) {
        use tokio_tungstenite::connect_async;
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;

        let mut request = format!("ws://{addr}/api/strategy/ws")
            .into_client_request()
            .expect("ws request");
        request
            .headers_mut()
            .insert("Origin", "http://localhost:3000".parse().expect("origin"));
        if let Some(token) = bearer {
            request.headers_mut().insert(
                "Authorization",
                format!("Bearer {token}").parse().expect("bearer"),
            );
        }
        if let Some(token) = cookie {
            let name = &state.session_config.cookie_name;
            request
                .headers_mut()
                .insert("Cookie", format!("{name}={token}").parse().expect("cookie"));
        }
        let (mut socket, response) = connect_async(request).await.expect("connect");
        assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);

        let payload = serde_json::json!({
            "type": "join_room",
            "strategy_id": strategy_id,
        })
        .to_string();
        socket
            .send(Message::Text(payload.into()))
            .await
            .expect("send join");

        let reply = next_json(&mut socket).await;
        (socket, reply)
    }

    async fn send_element_add(socket: &mut ClientSocket) -> serde_json::Value {
        use tokio_tungstenite::tungstenite::Message;
        let element = scuffed_types::strategy::StrategyElement::new(
            scuffed_types::strategy::ElementType::PlayerMarker,
            scuffed_types::strategy::Position::new(1.0, 2.0),
        );
        let payload = serde_json::json!({
            "request_id": "add-1",
            "type": "element_add",
            "element": element,
        })
        .to_string();
        socket
            .send(Message::Text(payload.into()))
            .await
            .expect("send element_add");
        // Owner edits are broadcast to others and get no reply, so ask for a
        // Pong to know the add was processed.
        let ping = serde_json::json!({ "request_id": "ping-1", "type": "ping" }).to_string();
        socket
            .send(Message::Text(ping.into()))
            .await
            .expect("send ping");
        next_json(socket).await
    }

    async fn element_count(state: &AppState, id: &str) -> usize {
        // Persists run on a spawned task; give it a moment.
        for _ in 0..20 {
            let n = state
                .db
                .get_strategy(id)
                .await
                .expect("read")
                .expect("strategy")
                .elements
                .len();
            if n > 0 {
                return n;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        0
    }

    /// SEC-4: a signed-in account that is not an org member may still join
    /// a strategy it can see, but WebSocket edits are refused, even on a
    /// strategy it owns from before membership was required.
    #[tokio::test]
    async fn non_member_owner_can_view_but_not_edit_over_ws() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "outsider", "outsider-token", false).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let (mut socket, joined) =
            connect_and_join(&state, addr, &id, Some("outsider-token"), None).await;
        assert_eq!(joined["type"], "room_joined", "{joined}");

        let reply = send_element_add(&mut socket).await;
        assert_eq!(reply["type"], "error", "{reply}");
        assert_eq!(reply["message"], "Org membership required");
        assert_eq!(element_count(&state, &id).await, 0);
    }

    /// F3: the element cap in `ws_edit_guard` is check-then-act. Adds that
    /// pass it while another persist holds the lock must not push the
    /// stored strategy past the cap. Two connections race so both guards
    /// observe the same stored count before either write runs.
    #[tokio::test]
    async fn ws_adds_queued_behind_the_lock_do_not_exceed_the_element_cap() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        let id = insert_private(&state, &owner_id).await;
        let almost_full: Vec<_> = (1..MAX_STRATEGY_ELEMENTS)
            .map(|_| {
                scuffed_types::strategy::StrategyElement::new(
                    scuffed_types::strategy::ElementType::PlayerMarker,
                    scuffed_types::strategy::Position::new(0.0, 0.0),
                )
            })
            .collect();
        let phases = state
            .db
            .get_strategy(&id)
            .await
            .expect("read")
            .expect("strategy")
            .phases;
        state
            .db
            .save_full_strategy(&id, &almost_full, &phases)
            .await
            .expect("fill");

        let ws_state = test_ws_state(state.clone(), 8, 32, WS_JOIN_TIMEOUT);
        let owner = CollabUserInfo {
            id: owner_id.clone(),
            username: "owner".into(),
            avatar_url: None,
        };
        let (tx_a, _rx_a) = tokio::sync::mpsc::channel(8);
        let (tx_b, _rx_b) = tokio::sync::mpsc::channel(8);
        let evict_a = Arc::new(Notify::new());
        let evict_b = Arc::new(Notify::new());
        ws_state
            .rooms
            .join_room(
                &id,
                "a".into(),
                owner.clone(),
                tx_a.clone(),
                evict_a.clone(),
            )
            .expect("join a");
        ws_state
            .rooms
            .join_room(
                &id,
                "b".into(),
                owner.clone(),
                tx_b.clone(),
                evict_b.clone(),
            )
            .expect("join b");

        let lock = ws_state.rooms.strategy_lock(&id);
        let held = lock.lock().await;

        let element_a = scuffed_types::strategy::StrategyElement::new(
            scuffed_types::strategy::ElementType::PlayerMarker,
            scuffed_types::strategy::Position::new(1.0, 1.0),
        );
        let element_b = scuffed_types::strategy::StrategyElement::new(
            scuffed_types::strategy::ElementType::PlayerMarker,
            scuffed_types::strategy::Position::new(2.0, 2.0),
        );
        let state_a = ws_state.clone();
        let state_b = ws_state.clone();
        let id_a = id.clone();
        let id_b = id.clone();
        let owner_a = owner.clone();
        let owner_b = owner.clone();
        let add_a = tokio::spawn(async move {
            let mut room = Some(id_a);
            handle_message(
                &state_a,
                ClientMessage::ElementAdd { element: element_a },
                &Some(owner_a),
                "a",
                &mut room,
                tx_a,
                &evict_a,
            )
            .await
        });
        let add_b = tokio::spawn(async move {
            let mut room = Some(id_b);
            handle_message(
                &state_b,
                ClientMessage::ElementAdd { element: element_b },
                &Some(owner_b),
                "b",
                &mut room,
                tx_b,
                &evict_b,
            )
            .await
        });
        // Both handlers should pass the guard and block on the held lock.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            !add_a.is_finished() && !add_b.is_finished(),
            "persist ran while the strategy lock was held"
        );
        drop(held);

        let _ = add_a.await.expect("add a");
        let _ = add_b.await.expect("add b");
        let stored = state
            .db
            .get_strategy(&id)
            .await
            .expect("read")
            .expect("strategy")
            .elements
            .len();
        assert_eq!(stored, MAX_STRATEGY_ELEMENTS);
    }

    #[tokio::test]
    async fn member_owner_can_edit_over_ws() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let (mut socket, joined) =
            connect_and_join(&state, addr, &id, Some("owner-token"), None).await;
        assert_eq!(joined["type"], "room_joined", "{joined}");

        let reply = send_element_add(&mut socket).await;
        assert_eq!(reply["type"], "pong", "{reply}");
        assert_eq!(element_count(&state, &id).await, 1);
    }

    #[tokio::test]
    async fn owner_bearer_can_join_private_strategy() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let body = join_room(&state, addr, &id, Some("owner-token"), None).await;
        assert_eq!(body["type"], "room_joined", "{body}");
        assert_eq!(body["strategy"]["name"], "Private plan");
    }

    #[tokio::test]
    async fn owner_cookie_can_join_private_strategy() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let body = join_room(&state, addr, &id, None, Some("owner-token")).await;
        assert_eq!(body["type"], "room_joined", "{body}");
        assert_eq!(body["strategy"]["name"], "Private plan");
    }

    #[tokio::test]
    async fn anonymous_cannot_join_private_strategy() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let body = join_room(&state, addr, &id, None, None).await;
        assert_eq!(body["type"], "error", "{body}");
        assert_eq!(body["message"], "Access denied");
    }

    #[tokio::test]
    async fn non_member_cannot_join_private_strategy() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        seed_account(&state, "outsider", "outsider-token", false).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let body = join_room(&state, addr, &id, Some("outsider-token"), None).await;
        assert_eq!(body["type"], "error", "{body}");
        assert_eq!(body["message"], "Access denied");
    }

    #[tokio::test]
    async fn outsider_bearer_with_owner_cookie_cannot_join_private_strategy() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        seed_account(&state, "outsider", "outsider-token", false).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let body = join_room(
            &state,
            addr,
            &id,
            Some("outsider-token"),
            Some("owner-token"),
        )
        .await;
        assert_eq!(body["type"], "error", "{body}");
        assert_eq!(body["message"], "Access denied");
    }

    #[tokio::test]
    async fn other_member_cannot_join_private_strategy() {
        let state = test_state().await;
        set_strategies_enabled(&state, true).await;
        let owner_id = seed_account(&state, "owner", "owner-token", true).await;
        seed_account(&state, "other", "other-token", true).await;
        let id = insert_private(&state, &owner_id).await;
        let addr = serve_ws(state.clone(), 8, 32, WS_JOIN_TIMEOUT).await;

        let body = join_room(&state, addr, &id, Some("other-token"), None).await;
        assert_eq!(body["type"], "error", "{body}");
        assert_eq!(body["message"], "Access denied");
    }

    /// A rejected content write must not fan the edit out. The sender gets the
    /// existing socket error shape; the peer channel stays empty.
    #[tokio::test]
    async fn failed_element_add_persist_does_not_broadcast() {
        let app = test_state().await;
        set_strategies_enabled(&app, true).await;
        let owner_id = seed_account(&app, "owner", "owner-token", true).await;
        let strategy_id = insert_private(&app, &owner_id).await;

        // Reads used by the edit check still succeed. The next content UPDATE
        // writes `name` and fails this ASSERT.
        app.db
            .client
            .query(
                "DEFINE FIELD OVERWRITE name ON strategy TYPE string \
                 ASSERT $value = 'reject-writes'",
            )
            .await
            .expect("define field")
            .check()
            .expect("schema assert");

        let can_edit = app
            .db
            .can_edit_strategy(&strategy_id, &owner_id)
            .await
            .expect("edit check still reads");
        assert!(can_edit, "owner can still edit before the rejected write");

        let state = test_ws_state(app.clone(), 8, 32, WS_JOIN_TIMEOUT);
        let (sender_tx, _sender_rx) = tokio::sync::mpsc::channel(8);
        let (peer_tx, mut peer_rx) = tokio::sync::mpsc::channel(8);
        let owner = CollabUserInfo {
            id: owner_id.clone(),
            username: "owner".into(),
            avatar_url: None,
        };
        let sender_evict = Arc::new(Notify::new());
        let peer_evict = Arc::new(Notify::new());
        state
            .rooms
            .join_room(
                &strategy_id,
                "sender".into(),
                owner.clone(),
                sender_tx.clone(),
                sender_evict.clone(),
            )
            .expect("sender join");
        state
            .rooms
            .join_room(
                &strategy_id,
                "peer".into(),
                owner.clone(),
                peer_tx,
                peer_evict,
            )
            .expect("peer join");
        assert!(
            peer_rx.try_recv().is_err(),
            "peer should have no message before the edit"
        );

        let element = scuffed_types::strategy::StrategyElement::new(
            scuffed_types::strategy::ElementType::PlayerMarker,
            scuffed_types::strategy::Position::new(1.0, 2.0),
        );
        let mut room = Some(strategy_id.clone());
        let reply = handle_message(
            &state,
            ClientMessage::ElementAdd { element },
            &Some(owner),
            "sender",
            &mut room,
            sender_tx,
            &sender_evict,
        )
        .await;

        match reply {
            Some(ServerMessage::Error { message }) => {
                assert_eq!(message, "Failed to save strategy content");
            }
            other => panic!("expected save error, got {other:?}"),
        }
        assert!(
            peer_rx.try_recv().is_err(),
            "failed persist must not broadcast to the peer"
        );
        let stored = app
            .db
            .get_strategy(&strategy_id)
            .await
            .expect("read strategy")
            .expect("strategy remains");
        assert!(
            stored.elements.is_empty(),
            "rejected write must not store the element"
        );
    }
}
