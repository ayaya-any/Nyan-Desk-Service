use crate::accounts::{AccountError, AccountPublicInfo, AccountRole, SessionScope};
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
struct SetupAdminReq {
    username: String,
    #[serde(default)]
    display_name: String,
    password: String,
}

#[derive(Debug, Deserialize)]
struct LoginReq {
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreateAccountReq {
    username: String,
    #[serde(default)]
    display_name: Option<String>,
    password: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct UpdateAccountReq {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    password: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UpdateProfileReq {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    current_password: Option<String>,
    #[serde(default)]
    new_password: Option<String>,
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
    require_account_auth: Option<bool>,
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
    require_account_auth: bool,
}

#[derive(Debug, Serialize)]
struct ActionResponse {
    ok: bool,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
struct AuthUserDto {
    id: String,
    username: String,
    display_name: String,
    role: AccountRole,
    auth_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_login_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    online_device_count: Option<usize>,
}

#[derive(Debug, Serialize)]
struct AuthLoginResponse {
    ok: bool,
    message: String,
    token: String,
    user: AuthUserDto,
}

#[derive(Debug, Clone)]
struct AuthPrincipal {
    account_id: Option<String>,
    username: String,
    display_name: String,
    role: AccountRole,
    auth_mode: &'static str, // "account" | "legacy_token" | "local_open"
    raw_token: Option<String>,
}

impl AuthPrincipal {
    fn is_admin(&self) -> bool {
        self.role == AccountRole::Admin
    }

    fn to_user_dto(&self, state: &AppState) -> AuthUserDto {
        if let Some(ref aid) = self.account_id {
            if let Some(acc) = state.accounts.get_by_id(aid) {
                return AuthUserDto {
                    id: acc.id.clone(),
                    username: acc.username,
                    display_name: acc.display_name,
                    role: acc.role,
                    auth_mode: self.auth_mode.to_string(),
                    created_at_ms: Some(acc.created_at_ms),
                    last_login_at_ms: acc.last_login_at_ms,
                    online_device_count: Some(state.count_online_devices_for_account(&acc.id)),
                };
            }
        }
        AuthUserDto {
            id: self.account_id.clone().unwrap_or_else(|| self.auth_mode.to_string()),
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            role: self.role,
            auth_mode: self.auth_mode.to_string(),
            created_at_ms: None,
            last_login_at_ms: None,
            online_device_count: None,
        }
    }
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

fn extract_raw_token(headers: &HeaderMap, query_token: Option<&str>) -> Option<String> {
    if let Some(auth_val) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(bearer) = auth_val
            .strip_prefix("Bearer ")
            .or_else(|| auth_val.strip_prefix("bearer "))
        {
            let t = bearer.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    if let Some(q) = query_token {
        let t = q.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    None
}

fn resolve_principal(
    state: &AppState,
    headers: &HeaderMap,
    query_token: Option<&str>,
) -> Option<AuthPrincipal> {
    let raw_tok = extract_raw_token(headers, query_token);

    if let Some(ref tok) = raw_tok {
        if let Some(acc) = state.accounts.verify_session(tok, SessionScope::Web) {
            return Some(AuthPrincipal {
                account_id: Some(acc.id),
                username: acc.username,
                display_name: acc.display_name,
                role: acc.role,
                auth_mode: "account",
                raw_token: Some(tok.clone()),
            });
        }
        let legacy = state.config.admin_token.trim();
        if !legacy.is_empty() && constant_time_eq(legacy.as_bytes(), tok.as_bytes()) {
            return Some(AuthPrincipal {
                account_id: None,
                username: "admin".to_string(),
                display_name: "令牌管理员".to_string(),
                role: AccountRole::Admin,
                auth_mode: "legacy_token",
                raw_token: Some(tok.clone()),
            });
        }
        // Explicitly provided token is invalid -> reject instead of falling back to open mode
        return None;
    }

    let has_admin = state.accounts.has_admin();
    let has_legacy = !state.config.admin_token.trim().is_empty();
    if !has_admin && !has_legacy {
        return Some(AuthPrincipal {
            account_id: None,
            username: "local-admin".to_string(),
            display_name: "本地管理员".to_string(),
            role: AccountRole::Admin,
            auth_mode: "local_open",
            raw_token: None,
        });
    }

    None
}

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "ok": false, "error": "unauthorized", "message": "认证已失效，请重新登录" })),
    )
        .into_response()
}

fn forbidden_response(message: impl Into<String>) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({ "ok": false, "error": "forbidden", "message": message.into() })),
    )
        .into_response()
}

fn account_error_response(err: AccountError) -> Response {
    let status = match err {
        AccountError::Validation(_) => StatusCode::BAD_REQUEST,
        AccountError::Conflict(_) => StatusCode::CONFLICT,
        AccountError::NotFound(_) => StatusCode::NOT_FOUND,
        AccountError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
        AccountError::Forbidden(_) => StatusCode::FORBIDDEN,
        AccountError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(serde_json::json!({
            "ok": false,
            "message": err.to_string(),
        })),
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
        .route("/api/admin/auth/setup", post(handle_auth_setup))
        .route("/api/admin/auth/login", post(handle_auth_login))
        .route("/api/admin/auth/logout", post(handle_auth_logout))
        .route("/api/admin/auth/me", get(handle_auth_me).put(handle_update_me))
        .route("/api/admin/overview", get(handle_overview))
        .route("/api/admin/stream", get(handle_sse_stream))
        .route("/api/admin/peers", get(handle_list_peers))
        .route("/api/admin/peers/{device_id}/kick", post(handle_kick_peer))
        .route("/api/admin/relays", get(handle_list_relays))
        .route("/api/admin/relays/{token}/kick", post(handle_kick_relay))
        .route("/api/admin/acl/block", post(handle_acl_block))
        .route("/api/admin/acl/unblock", post(handle_acl_unblock))
        .route("/api/admin/config", get(handle_get_config).put(handle_update_config))
        .route(
            "/api/admin/accounts",
            get(handle_list_accounts).post(handle_create_account),
        )
        .route(
            "/api/admin/accounts/{id}",
            put(handle_update_account).delete(handle_delete_account),
        )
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
    info!(
        ?addr,
        tls_enabled = tls.is_some(),
        "Admin Console (M3) & Metrics server started"
    );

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
    let has_admin = state.accounts.has_admin();
    let legacy_token_enabled = !state.config.admin_token.trim().is_empty();
    let setup_required = !has_admin;
    let auth_required = has_admin || legacy_token_enabled;
    let principal = resolve_principal(&state, &headers, None);
    let authenticated = principal.is_some();
    let user = principal.map(|p| p.to_user_dto(&state));

    Json(serde_json::json!({
        "auth_required": auth_required,
        "authenticated": authenticated,
        "setup_required": setup_required,
        "legacy_token_enabled": legacy_token_enabled,
        "account_count": state.accounts.account_count(),
        "user": user,
    }))
}

async fn handle_auth_setup(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetupAdminReq>,
) -> Response {
    match state
        .accounts
        .bootstrap_admin(&req.username, &req.display_name, &req.password)
    {
        Ok(acc) => {
            let token = state.accounts.issue_session(&acc.id, SessionScope::Web);
            state.push_event(
                "success",
                "account",
                format!("已初始化系统管理员账号 {} ({})", acc.display_name, acc.username),
            );
            let user = AuthUserDto {
                id: acc.id.clone(),
                username: acc.username,
                display_name: acc.display_name,
                role: acc.role,
                auth_mode: "account".to_string(),
                created_at_ms: Some(acc.created_at_ms),
                last_login_at_ms: acc.last_login_at_ms,
                online_device_count: Some(0),
            };
            Json(AuthLoginResponse {
                ok: true,
                message: "管理员账号初始化成功".to_string(),
                token,
                user,
            })
            .into_response()
        }
        Err(err) => account_error_response(err),
    }
}

async fn handle_auth_login(
    State(state): State<Arc<AppState>>,
    Json(body): Json<LoginReq>,
) -> Response {
    // 1. Account username + password login (supports both Admin and Member for Web console)
    if let (Some(username), Some(password)) = (body.username.as_deref(), body.password.as_deref()) {
        if !username.trim().is_empty() || !password.is_empty() {
            return match state.accounts.authenticate_web(username, password) {
                Ok((acc, token)) => {
                    state.push_event(
                        "info",
                        "account",
                        format!(
                            "{} {} ({}) 登录了管理页面",
                            acc.role.label_zh(),
                            acc.display_name,
                            acc.username
                        ),
                    );
                    let user = AuthUserDto {
                        id: acc.id.clone(),
                        username: acc.username,
                        display_name: acc.display_name,
                        role: acc.role,
                        auth_mode: "account".to_string(),
                        created_at_ms: Some(acc.created_at_ms),
                        last_login_at_ms: acc.last_login_at_ms,
                        online_device_count: Some(state.count_online_devices_for_account(&acc.id)),
                    };
                    Json(AuthLoginResponse {
                        ok: true,
                        message: format!("{}身份验证成功", acc.role.label_zh()),
                        token,
                        user,
                    })
                    .into_response()
                }
                Err(err) => {
                    state.push_event(
                        "warn",
                        "account",
                        format!("管理页面账号登录失败 ({}): {}", username.trim(), err),
                    );
                    account_error_response(err)
                }
            };
        }
    }

    // 2. Legacy admin_token compatibility login
    if let Some(tok) = body.token.as_deref() {
        let expected = state.config.admin_token.trim();
        if expected.is_empty() && !state.accounts.has_admin() {
            return Json(AuthLoginResponse {
                ok: true,
                message: "本地管理员身份验证成功".to_string(),
                token: String::new(),
                user: AuthUserDto {
                    id: "local_open".to_string(),
                    username: "local-admin".to_string(),
                    display_name: "本地管理员".to_string(),
                    role: AccountRole::Admin,
                    auth_mode: "local_open".to_string(),
                    created_at_ms: None,
                    last_login_at_ms: None,
                    online_device_count: None,
                },
            })
            .into_response();
        }
        if !expected.is_empty() && constant_time_eq(expected.as_bytes(), tok.trim().as_bytes()) {
            state.push_event("info", "security", "令牌管理员通过 Admin Token 登录管理后台");
            return Json(AuthLoginResponse {
                ok: true,
                message: "管理员身份验证成功".to_string(),
                token: tok.trim().to_string(),
                user: AuthUserDto {
                    id: "legacy_token".to_string(),
                    username: "admin".to_string(),
                    display_name: "令牌管理员".to_string(),
                    role: AccountRole::Admin,
                    auth_mode: "legacy_token".to_string(),
                    created_at_ms: None,
                    last_login_at_ms: None,
                    online_device_count: None,
                },
            })
            .into_response();
        }
        state.push_event("warn", "security", "管理后台登录失败（Token 无效）");
        return unauthorized_response();
    }

    (
        StatusCode::BAD_REQUEST,
        Json(ActionResponse {
            ok: false,
            message: "请输入用户名和密码".to_string(),
        }),
    )
        .into_response()
}

async fn handle_auth_logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Some(tok) = extract_raw_token(&headers, None) {
        state.accounts.revoke_session(&tok);
    }
    Json(ActionResponse {
        ok: true,
        message: "已退出登录".to_string(),
    })
}

async fn handle_auth_me(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    Json(principal.to_user_dto(&state)).into_response()
}

async fn handle_update_me(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<UpdateProfileReq>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    let Some(ref account_id) = principal.account_id else {
        return forbidden_response("当前未使用账号密码登录，无法修改账号资料");
    };

    match state.accounts.update_self_profile(
        account_id,
        req.display_name,
        req.current_password,
        req.new_password,
        principal.raw_token.as_deref(),
    ) {
        Ok((acc, password_changed)) => {
            if password_changed {
                state.kick_account_sessions(&acc.id, "账号密码已修改");
                state.push_event(
                    "info",
                    "account",
                    format!("{} {} ({}) 修改了登录密码", acc.role.label_zh(), acc.display_name, acc.username),
                );
            }
            let user = AuthUserDto {
                id: acc.id.clone(),
                username: acc.username,
                display_name: acc.display_name,
                role: acc.role,
                auth_mode: "account".to_string(),
                created_at_ms: Some(acc.created_at_ms),
                last_login_at_ms: acc.last_login_at_ms,
                online_device_count: Some(state.count_online_devices_for_account(&acc.id)),
            };
            Json(serde_json::json!({
                "ok": true,
                "message": if password_changed { "密码已修改，其他终端需重新登录" } else { "个人资料已更新" },
                "user": user,
            }))
            .into_response()
        }
        Err(err) => account_error_response(err),
    }
}

async fn handle_overview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    let payload = if principal.is_admin() {
        state.admin_overview()
    } else {
        state.member_overview(principal.account_id.as_deref().unwrap_or(""))
    };
    Json(payload).into_response()
}

async fn handle_sse_stream(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, query.token.as_deref()) else {
        return unauthorized_response();
    };

    let raw_tok = principal.raw_token.clone();
    let is_account_session = principal.auth_mode == "account";
    let is_admin = principal.is_admin();
    let member_account_id = principal.account_id.clone().unwrap_or_default();

    let interval = tokio::time::interval(Duration::from_millis(1500));
    let stream = IntervalStream::new(interval).map(move |_| {
        if is_account_session {
            if let Some(ref tok) = raw_tok {
                if state.accounts.verify_session(tok, SessionScope::Web).is_none() {
                    return Ok::<Event, Infallible>(Event::default().event("auth_expired").data("{}"));
                }
            }
        }
        let payload = if is_admin {
            state.admin_overview()
        } else {
            state.member_overview(&member_account_id)
        };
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
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    let peers = if principal.is_admin() {
        state.list_peers()
    } else {
        state.list_peers_for_account(principal.account_id.as_deref())
    };
    Json(peers).into_response()
}

async fn handle_kick_peer(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };

    if !principal.is_admin() {
        let owns_peer = state
            .peers
            .get(&device_id)
            .map(|p| p.owner_account_id.as_deref() == principal.account_id.as_deref())
            .unwrap_or(false);
        if !owns_peer {
            return forbidden_response("普通成员只能管理自己账号名下的在线设备");
        }
    }

    let actor = if principal.is_admin() {
        format!("管理员 {}", principal.username)
    } else {
        format!("成员 {}", principal.username)
    };
    let kicked = state.kick_peer_with_actor(&device_id, &actor);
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
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    let filter_aid = if principal.is_admin() {
        None
    } else {
        principal.account_id.as_deref()
    };
    Json(serde_json::json!({
        "active": state.list_active_relays_for_account(filter_aid),
        "pending": state.list_pending_rooms_for_account(filter_aid),
    }))
    .into_response()
}

async fn handle_kick_relay(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };

    if !principal.is_admin() {
        let owns_relay = state
            .active_relays
            .get(&token)
            .map(|r| {
                r.host_account_id.as_deref() == principal.account_id.as_deref()
                    || r.client_account_id.as_deref() == principal.account_id.as_deref()
            })
            .unwrap_or(false);
        if !owns_relay {
            return forbidden_response("普通成员只能断开与自己相关的中继会话");
        }
    }

    let actor = if principal.is_admin() {
        format!("管理员 {}", principal.username)
    } else {
        format!("成员 {}", principal.username)
    };
    let ok = state.kick_relay_with_actor(&token, &actor);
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
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可管理安全封禁名单 (ACL)");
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
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可管理安全封禁名单 (ACL)");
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
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可查看和修改服务端运行参数");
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
        require_account_auth: rt.require_account_auth,
    })
    .into_response()
}

async fn handle_update_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<UpdateConfigReq>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可修改服务端运行参数");
    }

    let prev = state.runtime_config();
    let mut rt: RuntimeConfig = prev.clone();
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
    if let Some(req_auth) = req.require_account_auth {
        rt.require_account_auth = req_auth;
    }
    state.update_runtime_config(rt.clone());

    if !prev.require_account_auth && rt.require_account_auth {
        state.kick_anonymous_peers();
    }

    Json(ConfigResponse {
        max_relay_sessions: rt.max_relay_sessions,
        relay_idle_timeout_secs: rt.relay_idle_timeout_secs,
        relay_max_mbps_per_session: rt.relay_max_mbps_per_session,
        peer_ttl_secs: rt.peer_ttl_secs,
        punch_timeout_ms: rt.punch_timeout_ms,
        access_key_set: !rt.access_key.is_empty(),
        access_key_preview: mask_secret(&rt.access_key),
        require_account_auth: rt.require_account_auth,
    })
    .into_response()
}

// ---- Admin-Only Member Account Management Endpoints ----

async fn handle_list_accounts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可管理成员账号");
    }

    let accounts: Vec<AccountPublicInfo> = state
        .accounts
        .list_accounts()
        .into_iter()
        .map(|acc| {
            let online = state.count_online_devices_for_account(&acc.id);
            acc.to_public(online)
        })
        .collect();

    Json(serde_json::json!({
        "summary": state.accounts.summary(),
        "accounts": accounts,
    }))
    .into_response()
}

async fn handle_create_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateAccountReq>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可创建普通成员账号");
    }

    match state.accounts.create_member(
        &req.username,
        req.display_name.as_deref(),
        &req.password,
        req.enabled,
    ) {
        Ok(acc) => {
            state.push_event(
                "success",
                "account",
                format!(
                    "管理员 {} 创建了普通成员账号 {} ({})",
                    principal.username, acc.display_name, acc.username
                ),
            );
            (
                StatusCode::CREATED,
                Json(serde_json::json!({
                    "ok": true,
                    "message": format!("已创建普通成员账号 {}", acc.username),
                    "account": acc.to_public(0),
                })),
            )
                .into_response()
        }
        Err(err) => account_error_response(err),
    }
}

async fn handle_update_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateAccountReq>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可编辑普通成员账号");
    }

    let password_reset = req
        .password
        .as_deref()
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    let disabling = req.enabled == Some(false);

    match state
        .accounts
        .update_member(&id, req.display_name, req.enabled, req.password)
    {
        Ok((acc, revoked)) => {
            if revoked {
                let reason = if disabling {
                    format!("账号 {} 已被管理员禁用", acc.username)
                } else {
                    format!("账号 {} 密码已被管理员重置", acc.username)
                };
                state.kick_account_sessions(&acc.id, &reason);
            }
            let action_desc = if password_reset {
                "重置密码并更新资料"
            } else if disabling {
                "禁用账号"
            } else if req.enabled == Some(true) {
                "启用账号"
            } else {
                "更新资料"
            };
            state.push_event(
                if disabling { "warn" } else { "info" },
                "account",
                format!(
                    "管理员 {} 对普通成员 {} 执行了「{}」",
                    principal.username, acc.username, action_desc
                ),
            );
            let online = state.count_online_devices_for_account(&acc.id);
            Json(serde_json::json!({
                "ok": true,
                "message": format!("已{} ({})", action_desc, acc.username),
                "account": acc.to_public(online),
            }))
            .into_response()
        }
        Err(err) => account_error_response(err),
    }
}

async fn handle_delete_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(principal) = resolve_principal(&state, &headers, None) else {
        return unauthorized_response();
    };
    if !principal.is_admin() {
        return forbidden_response("仅管理员可删除普通成员账号");
    }

    match state.accounts.delete_member(&id) {
        Ok(removed) => {
            state.kick_account_sessions(&removed.id, &format!("账号 {} 已被管理员删除", removed.username));
            state.push_event(
                "warn",
                "account",
                format!(
                    "管理员 {} 删除了普通成员账号 {} ({})",
                    principal.username, removed.display_name, removed.username
                ),
            );
            Json(ActionResponse {
                ok: true,
                message: format!("已删除普通成员账号 {}", removed.username),
            })
            .into_response()
        }
        Err(err) => account_error_response(err),
    }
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
