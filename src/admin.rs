use crate::state::{AppState, RuntimeConfig};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;
use tokio_stream::wrappers::IntervalStream;
use tokio_stream::StreamExt;
use tower_http::cors::{Any, CorsLayer};
use tracing::{debug, info, warn};

#[derive(Embed)]
#[folder = "web/dist"]
struct WebAssets;

#[derive(Debug, Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LoginReq {
    token: String,
}

#[derive(Debug, Deserialize)]
struct AclReq {
    kind: String, // "device" or "ip"
    value: String,
}

#[derive(Debug, Deserialize)]
struct UpdateConfigReq {
    max_relay_sessions: Option<usize>,
    relay_idle_timeout_secs: Option<u64>,
    relay_max_mbps_per_session: Option<u32>,
    peer_ttl_secs: Option<u64>,
    punch_timeout_ms: Option<u32>,
    /// None = leave unchanged, Some("") = clear access key, Some("...") = set new key
    access_key: Option<String>,
}

#[derive(Debug, Serialize)]
struct ConfigResponse {
    max_relay_sessions: usize,
    relay_idle_timeout_secs: u64,
    relay_max_mbps_per_session: u32,
    peer_ttl_secs: u64,
    punch_timeout_ms: u32,
    access_key_set: bool,
    access_key_preview: String,
}

#[derive(Debug, Serialize)]
struct ActionResponse {
    ok: bool,
    message: String,
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_authorized(state: &AppState, headers: &HeaderMap, query_token: Option<&str>) -> bool {
    let expected = state.config.admin_token.trim();
    if expected.is_empty() {
        return true;
    }
    if let Some(auth_val) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(bearer) = auth_val.strip_prefix("Bearer ").or_else(|| auth_val.strip_prefix("bearer ")) {
            if constant_time_eq(expected.as_bytes(), bearer.trim().as_bytes()) {
                return true;
            }
        }
    }
    if let Some(q) = query_token {
        if constant_time_eq(expected.as_bytes(), q.trim().as_bytes()) {
            return true;
        }
    }
    false
}

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "ok": false, "error": "unauthorized" })),
    )
        .into_response()
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/health", get(handle_health))
        .route("/stats", get(handle_stats))
        .route("/api/admin/auth/status", get(handle_auth_status))
        .route("/api/admin/auth/login", post(handle_auth_login))
        .route("/api/admin/overview", get(handle_overview))
        .route("/api/admin/stream", get(handle_sse_stream))
        .route("/api/admin/peers", get(handle_list_peers))
        .route("/api/admin/peers/{device_id}/kick", post(handle_kick_peer))
        .route("/api/admin/relays", get(handle_list_relays))
        .route("/api/admin/relays/{token}/kick", post(handle_kick_relay))
        .route("/api/admin/acl/block", post(handle_acl_block))
        .route("/api/admin/acl/unblock", post(handle_acl_unblock))
        .route("/api/admin/config", get(handle_get_config))
        .route("/api/admin/config", put(handle_update_config))
        .fallback(handle_static_spa)
        .layer(cors)
        .with_state(state)
}

pub async fn run_admin_server(
    listener: TcpListener,
    state: Arc<AppState>,
    tls: Option<TlsAcceptor>,
    mut shutdown: watch::Receiver<bool>,
) {
    let addr = listener.local_addr().ok();
    info!(?addr, tls_enabled = tls.is_some(), "Admin Console (M3) & Metrics server started");

    let app = build_router(state);
    if let Some(acceptor) = tls {
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, peer_addr)) => {
                            let acc = acceptor.clone();
                            let router = app.clone();
                            tokio::spawn(async move {
                                match acc.accept(stream).await {
                                    Ok(tls_stream) => {
                                        let io = hyper_util::rt::TokioIo::new(tls_stream);
                                        let svc = hyper::service::service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                                            let mut r = router.clone();
                                            async move {
                                                tower::Service::call(&mut r, req).await
                                            }
                                        });
                                        if let Err(err) = hyper::server::conn::http1::Builder::new()
                                            .serve_connection(io, svc)
                                            .await
                                        {
                                            debug!(%peer_addr, error = %err, "HTTPS Admin connection error");
                                        }
                                    }
                                    Err(err) => {
                                        debug!(%peer_addr, error = %err, "HTTPS Admin TLS handshake failed");
                                    }
                                }
                            });
                        }
                        Err(err) => {
                            warn!(error = %err, "HTTPS Admin accept error");
                        }
                    }
                }
            }
        }
    } else {
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = shutdown.wait_for(|v| *v).await;
        });

        if let Err(err) = server.await {
            tracing::warn!(error = %err, "HTTP Admin server exited with error");
        }
    }
    info!("Admin Console server stopped");
}

async fn handle_health() -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "service": "nyan-desk-service",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn handle_stats(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let snap = state.snapshot();
    let pretty = serde_json::to_string_pretty(&snap).unwrap_or_else(|_| "{}".to_string());
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        pretty,
    )
}

async fn handle_auth_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let auth_required = !state.config.admin_token.trim().is_empty();
    let authenticated = is_authorized(&state, &headers, None);
    Json(serde_json::json!({
        "auth_required": auth_required,
        "authenticated": authenticated,
    }))
}

async fn handle_auth_login(
    State(state): State<Arc<AppState>>,
    Json(body): Json<LoginReq>,
) -> Response {
    let expected = state.config.admin_token.trim();
    if expected.is_empty() || constant_time_eq(expected.as_bytes(), body.token.trim().as_bytes()) {
        Json(ActionResponse {
            ok: true,
            message: "管理员身份验证成功".to_string(),
        })
        .into_response()
    } else {
        state.push_event("warn", "security", "管理后台登录失败（Token 无效）");
        unauthorized_response()
    }
}

async fn handle_overview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    Json(state.admin_overview()).into_response()
}

async fn handle_sse_stream(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !is_authorized(&state, &headers, query.token.as_deref()) {
        return unauthorized_response();
    }

    let interval = tokio::time::interval(Duration::from_millis(1500));
    let stream = IntervalStream::new(interval).map(move |_| {
        let payload = state.admin_overview();
        let json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
        Ok::<Event, Infallible>(Event::default().event("overview").data(json))
    });

    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
        .into_response()
}

async fn handle_list_peers(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    Json(state.list_peers()).into_response()
}

async fn handle_kick_peer(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    let kicked = state.kick_peer(&device_id);
    Json(ActionResponse {
        ok: kicked,
        message: if kicked {
            format!("已强制断开设备 {}", device_id)
        } else {
            format!("设备 {} 当前不在线", device_id)
        },
    })
    .into_response()
}

async fn handle_list_relays(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    Json(serde_json::json!({
        "active": state.list_active_relays(),
        "pending": state.list_pending_rooms(),
    }))
    .into_response()
}

async fn handle_kick_relay(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    let ok = state.kick_relay(&token);
    Json(ActionResponse {
        ok,
        message: if ok {
            "已断开指定中继转发会话".to_string()
        } else {
            "中继会话不存在或已结束".to_string()
        },
    })
    .into_response()
}

async fn handle_acl_block(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<AclReq>,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    let val = req.value.trim().to_string();
    if val.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(ActionResponse {
                ok: false,
                message: "封禁目标不能为空".to_string(),
            }),
        )
            .into_response();
    }

    match req.kind.as_str() {
        "device" => {
            let norm: String = val.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            state.blocked_devices.insert(norm.clone());
            let _ = state.kick_peer(&norm);
            state.push_event("warn", "security", format!("已将设备码 {} 加入封禁名单", norm));
            Json(ActionResponse {
                ok: true,
                message: format!("已封禁设备码 {}", norm),
            })
            .into_response()
        }
        "ip" => {
            state.blocked_ips.insert(val.clone());
            // Kick all currently connected peers matching this IP
            let to_kick: Vec<String> = state
                .peers
                .iter()
                .filter(|e| e.value().observed_ip == val)
                .map(|e| e.key().clone())
                .collect();
            for dev in to_kick {
                let _ = state.kick_peer(&dev);
            }
            state.push_event("warn", "security", format!("已将 IP {} 加入封禁名单", val));
            Json(ActionResponse {
                ok: true,
                message: format!("已封禁 IP {}", val),
            })
            .into_response()
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(ActionResponse {
                ok: false,
                message: "未知封禁类型（仅支持 device 或 ip）".to_string(),
            }),
        )
            .into_response(),
    }
}

async fn handle_acl_unblock(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<AclReq>,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    let val = req.value.trim();
    let removed = match req.kind.as_str() {
        "device" => state.blocked_devices.remove(val).is_some(),
        "ip" => state.blocked_ips.remove(val).is_some(),
        _ => false,
    };
    if removed {
        state.push_event(
            "info",
            "security",
            format!("已解除封禁 ({}): {}", req.kind, val),
        );
    }
    Json(ActionResponse {
        ok: removed,
        message: if removed {
            format!("已解除封禁 {}", val)
        } else {
            "未在封禁名单中找到该条目".to_string()
        },
    })
    .into_response()
}

fn mask_secret(secret: &str) -> String {
    if secret.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 4 {
        return "••••".to_string();
    }
    format!(
        "{}{}••••{}",
        chars[0],
        chars[1],
        chars[chars.len() - 2..].iter().collect::<String>()
    )
}

async fn handle_get_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    let rt = state.runtime_config();
    Json(ConfigResponse {
        max_relay_sessions: rt.max_relay_sessions,
        relay_idle_timeout_secs: rt.relay_idle_timeout_secs,
        relay_max_mbps_per_session: rt.relay_max_mbps_per_session,
        peer_ttl_secs: rt.peer_ttl_secs,
        punch_timeout_ms: rt.punch_timeout_ms,
        access_key_set: !rt.access_key.is_empty(),
        access_key_preview: mask_secret(&rt.access_key),
    })
    .into_response()
}

async fn handle_update_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<UpdateConfigReq>,
) -> Response {
    if !is_authorized(&state, &headers, None) {
        return unauthorized_response();
    }
    let mut rt: RuntimeConfig = state.runtime_config();
    if let Some(v) = req.max_relay_sessions {
        rt.max_relay_sessions = v.clamp(1, 10000);
    }
    if let Some(v) = req.relay_idle_timeout_secs {
        rt.relay_idle_timeout_secs = v.clamp(15, 86400);
    }
    if let Some(v) = req.relay_max_mbps_per_session {
        rt.relay_max_mbps_per_session = v.min(10000);
    }
    if let Some(v) = req.peer_ttl_secs {
        rt.peer_ttl_secs = v.clamp(15, 600);
    }
    if let Some(v) = req.punch_timeout_ms {
        rt.punch_timeout_ms = v.clamp(800, 15000);
    }
    if let Some(k) = req.access_key {
        rt.access_key = k.trim().to_string();
    }
    state.update_runtime_config(rt.clone());

    Json(ConfigResponse {
        max_relay_sessions: rt.max_relay_sessions,
        relay_idle_timeout_secs: rt.relay_idle_timeout_secs,
        relay_max_mbps_per_session: rt.relay_max_mbps_per_session,
        peer_ttl_secs: rt.peer_ttl_secs,
        punch_timeout_ms: rt.punch_timeout_ms,
        access_key_set: !rt.access_key.is_empty(),
        access_key_preview: mask_secret(&rt.access_key),
    })
    .into_response()
}

async fn handle_static_spa(uri: Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(file) = WebAssets::get(path) {
        return serve_embedded_file(path, file.data.into_owned());
    }

    // SPA client-side routing fallback (never swallow unknown /api/* paths)
    if !path.starts_with("api/") {
        if let Some(index) = WebAssets::get("index.html") {
            return serve_embedded_file("index.html", index.data.into_owned());
        }
    }

    (
        StatusCode::NOT_FOUND,
        "Resource not found (build web/ first)",
    )
        .into_response()
}

fn serve_embedded_file(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime.as_ref().to_string()),
            (header::CACHE_CONTROL, cache.to_string()),
        ],
        bytes,
    )
        .into_response()
}
