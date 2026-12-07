use crate::accounts::SessionScope;
use crate::protocol::{ClientSignal, NatType, ServerSignal, MAX_SIGNAL_FRAME_LEN};
use crate::state::{AppState, PeerRecord, RelayRoom};
use anyhow::{bail, Result};
use chrono::Utc;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio_rustls::TlsAcceptor;
use tracing::{debug, info, warn};

pub async fn run_signal_server(
    listener: TcpListener,
    state: Arc<AppState>,
    tls: Option<TlsAcceptor>,
    mut shutdown: watch::Receiver<bool>,
) {
    let addr = listener.local_addr().ok();
    info!(?addr, tls_enabled = tls.is_some(), "Signaling / Rendezvous server started");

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
                        let _ = stream.set_nodelay(true);
                        let st = Arc::clone(&state);
                        let acceptor = tls.clone();
                        tokio::spawn(async move {
                            let res = if let Some(acc) = acceptor {
                                match acc.accept(stream).await {
                                    Ok(tls_stream) => handle_signal_client(tls_stream, peer_addr, st).await,
                                    Err(err) => {
                                        debug!(%peer_addr, error = %err, "Signaling TLS handshake failed");
                                        Ok(())
                                    }
                                }
                            } else {
                                handle_signal_client(stream, peer_addr, st).await
                            };
                            if let Err(err) = res {
                                debug!(%peer_addr, error = %err, "Signaling client closed");
                            }
                        });
                    }
                    Err(err) => {
                        warn!(error = %err, "Signaling accept error");
                    }
                }
            }
        }
    }

    info!("Signaling server stopped");
}

async fn read_signal_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<Option<ClientSignal>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_SIGNAL_FRAME_LEN {
        bail!("Invalid signaling frame length: {}", len);
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).await?;
    let msg = serde_json::from_slice::<ClientSignal>(&body)?;
    Ok(Some(msg))
}

async fn write_signal_frame<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    msg: &ServerSignal,
) -> Result<()> {
    let body = serde_json::to_vec(msg)?;
    let len = (body.len() as u32).to_be_bytes();
    writer.write_all(&len).await?;
    writer.write_all(&body).await?;
    writer.flush().await?;
    Ok(())
}

fn normalize_device_id(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

fn is_global_ipv6(ip_str: &str) -> bool {
    let clean = ip_str.trim().trim_start_matches('[').trim_end_matches(']');
    match clean.parse::<IpAddr>() {
        Ok(IpAddr::V6(v6)) => {
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return false;
            }
            let seg0 = v6.segments()[0];
            // Global unicast IPv6: 2000::/3 (excludes link-local fe80::/10, ULA fc00::/7, IPv4-mapped ::ffff:)
            (seg0 & 0xE000) == 0x2000
        }
        _ => false,
    }
}

fn format_endpoint(ip_str: &str, port: u16) -> String {
    let clean = ip_str.trim().trim_start_matches('[').trim_end_matches(']');
    if clean.contains(':') {
        format!("[{clean}]:{port}")
    } else {
        format!("{clean}:{port}")
    }
}

fn format_udp_candidates(ips: &[String], port: u16) -> Vec<String> {
    if port == 0 {
        return Vec::new();
    }
    // Prioritize global unicast IPv6 candidates first (direct NAT-free P2P!), then IPv4
    let mut v6 = Vec::new();
    let mut v4 = Vec::new();
    for ip in ips.iter().filter(|s| !s.trim().is_empty()) {
        if is_global_ipv6(ip) {
            v6.push(format_endpoint(ip, port));
        } else if !ip.contains(':') {
            v4.push(format_endpoint(ip, port));
        }
    }
    v6.extend(v4);
    v6
}

fn format_tcp_candidates(ips: &[String], port: u16) -> Vec<String> {
    format_udp_candidates(ips, port)
}

async fn handle_signal_client<S>(
    stream: S,
    peer_addr: SocketAddr,
    state: Arc<AppState>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let observed_ip = peer_addr.ip().to_string();
    let conn_id = state.next_connection_id();
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (tx, mut rx) = mpsc::unbounded_channel::<ServerSignal>();
    let (kick_tx, mut kick_rx) = watch::channel(false);

    let mut writer_kick = kick_rx.clone();
    let writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = writer_kick.changed() => {
                    if *writer_kick.borrow() {
                        break;
                    }
                }
                msg = rx.recv() => {
                    match msg {
                        Some(m) => {
                            if write_signal_frame(&mut writer, &m).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    }
                }
            }
        }
    });

    let mut registered_device_id: Option<String> = None;
    let mut registered_account: Option<(String, String, String)> = None; // (id, username, display_name)

    loop {
        let next_msg = tokio::select! {
            _ = kick_rx.changed() => {
                if *kick_rx.borrow() {
                    break;
                }
                continue;
            }
            res = read_signal_frame(&mut reader) => res?,
        };

        let Some(msg) = next_msg else {
            break;
        };

        match msg {
            ClientSignal::AccountLogin { username, password } => {
                if state.blocked_ips.contains(&observed_ip) {
                    state
                        .metrics
                        .total_rejected_auths
                        .fetch_add(1, Ordering::Relaxed);
                    let _ = tx.send(ServerSignal::AccountLoginAck {
                        ok: false,
                        error: Some("当前来源 IP 已被管理员封禁".to_string()),
                        session_token: None,
                        account_id: None,
                        username: None,
                        display_name: None,
                        role: None,
                    });
                    continue;
                }

                match state.accounts.authenticate_client(&username, &password) {
                    Ok((acc, token)) => {
                        state.push_event(
                            "success",
                            "account",
                            format!(
                                "普通成员 {} ({}) 已登录客户端 · {}",
                                acc.display_name, acc.username, observed_ip
                            ),
                        );
                        registered_account = Some((
                            acc.id.clone(),
                            acc.username.clone(),
                            acc.display_name.clone(),
                        ));
                        let mut prev_account_id: Option<String> = None;
                        if let Some(ref dev_id) = registered_device_id {
                            if let Some(mut peer) = state.peers.get_mut(dev_id) {
                                if peer.conn_id == conn_id {
                                    prev_account_id = peer.owner_account_id.clone();
                                    peer.owner_account_id = Some(acc.id.clone());
                                    peer.owner_username = Some(acc.username.clone());
                                    peer.owner_display_name = Some(acc.display_name.clone());
                                }
                            }
                        }
                        let new_account_id = acc.id.clone();
                        let _ = tx.send(ServerSignal::AccountLoginAck {
                            ok: true,
                            error: None,
                            session_token: Some(token),
                            account_id: Some(acc.id),
                            username: Some(acc.username),
                            display_name: Some(acc.display_name),
                            role: Some(acc.role),
                        });
                        if registered_device_id.is_some() {
                            if let Some(prev_aid) = prev_account_id {
                                if prev_aid != new_account_id {
                                    state.broadcast_account_peers(&prev_aid, None);
                                }
                            }
                            state.broadcast_account_peers(&new_account_id, None);
                        }
                    }
                    Err(err) => {
                        state
                            .metrics
                            .total_rejected_auths
                            .fetch_add(1, Ordering::Relaxed);
                        state.push_event(
                            "warn",
                            "account",
                            format!(
                                "客户端登录被拒绝 ({}): {} · {}",
                                username.trim(),
                                err,
                                observed_ip
                            ),
                        );
                        let _ = tx.send(ServerSignal::AccountLoginAck {
                            ok: false,
                            error: Some(err.to_string()),
                            session_token: None,
                            account_id: None,
                            username: None,
                            display_name: None,
                            role: None,
                        });
                    }
                }
            }

            ClientSignal::AccountLogout { account_token } => {
                if let Some(tok) = account_token {
                    state.accounts.revoke_session(&tok);
                }
                let prev_aid = registered_account.take().map(|(aid, uname, _)| {
                    state.push_event(
                        "info",
                        "account",
                        format!("普通成员 {} 已退出客户端登录 · {}", uname, observed_ip),
                    );
                    aid
                });
                let mut removed_aid = prev_aid;
                if let Some(ref dev_id) = registered_device_id.take() {
                    if let Some((_, rec)) = state.peers.remove_if(dev_id, |_, p| p.conn_id == conn_id)
                    {
                        if removed_aid.is_none() {
                            removed_aid = rec.owner_account_id;
                        }
                    }
                }
                let _ = tx.send(ServerSignal::AccountLogoutAck { ok: true });
                if let Some(aid) = removed_aid {
                    state.broadcast_account_peers(&aid, None);
                }
            }

            ClientSignal::Register {
                device_id,
                host_name,
                host_enabled,
                tcp_listen_port,
                local_ips,
                udp_local_port,
                public_udp_addr,
                nat_type,
                account_token,
            } => {
                let norm_id = normalize_device_id(&device_id);

                if state.is_blocked(&norm_id, &observed_ip) {
                    state
                        .metrics
                        .total_rejected_auths
                        .fetch_add(1, Ordering::Relaxed);
                    state.push_event(
                        "error",
                        "security",
                        format!("拦截封禁来源注册请求: {} ({})", norm_id, observed_ip),
                    );
                    let _ = tx.send(ServerSignal::RegisterAck {
                        ok: false,
                        error: Some("该设备或 IP 已被管理员封禁".to_string()),
                        observed_ip: observed_ip.clone(),
                        relay_port: state.relay_port(),
                        stun_primary_port: state.stun_primary_port(),
                        stun_secondary_port: state.stun_secondary_port(),
                        account_invalid: false,
                        account_username: None,
                        account_display_name: None,
                        account_peers: Vec::new(),
                    });
                    continue;
                }

                let Some(tok) = account_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
                    state
                        .metrics
                        .total_rejected_auths
                        .fetch_add(1, Ordering::Relaxed);
                    state.push_event(
                        "warn",
                        "account",
                        format!("拒绝未登录账号的设备注册: {} ({})", norm_id, observed_ip),
                    );
                    let _ = tx.send(ServerSignal::RegisterAck {
                        ok: false,
                        error: Some("连接中继服务器必须先登录普通成员账号".to_string()),
                        observed_ip: observed_ip.clone(),
                        relay_port: state.relay_port(),
                        stun_primary_port: state.stun_primary_port(),
                        stun_secondary_port: state.stun_secondary_port(),
                        account_invalid: false,
                        account_username: None,
                        account_display_name: None,
                        account_peers: Vec::new(),
                    });
                    continue;
                };

                let Some(acc) = state.accounts.verify_session(tok, SessionScope::Client) else {
                    state
                        .metrics
                        .total_rejected_auths
                        .fetch_add(1, Ordering::Relaxed);
                    state.push_event(
                        "warn",
                        "account",
                        format!("拒绝失效或无权限成员令牌注册: {} ({})", norm_id, observed_ip),
                    );
                    let _ = tx.send(ServerSignal::RegisterAck {
                        ok: false,
                        error: Some("账号登录状态已失效，请重新登录普通成员账号".to_string()),
                        observed_ip: observed_ip.clone(),
                        relay_port: state.relay_port(),
                        stun_primary_port: state.stun_primary_port(),
                        stun_secondary_port: state.stun_secondary_port(),
                        account_invalid: true,
                        account_username: None,
                        account_display_name: None,
                        account_peers: Vec::new(),
                    });
                    continue;
                };

                if norm_id.len() < 6 {
                    let _ = tx.send(ServerSignal::RegisterAck {
                        ok: false,
                        error: Some("设备码格式无效（至少 6 位）".to_string()),
                        observed_ip: observed_ip.clone(),
                        relay_port: state.relay_port(),
                        stun_primary_port: state.stun_primary_port(),
                        stun_secondary_port: state.stun_secondary_port(),
                        account_invalid: false,
                        account_username: None,
                        account_display_name: None,
                        account_peers: Vec::new(),
                    });
                    continue;
                }

                let mut prev_account_ids = Vec::new();
                if let Some(prev_id) = &registered_device_id {
                    if prev_id != &norm_id {
                        if let Some((_, old_rec)) =
                            state.peers.remove_if(prev_id, |_, p| p.conn_id == conn_id)
                        {
                            if let Some(aid) = old_rec.owner_account_id {
                                prev_account_ids.push(aid);
                            }
                        }
                    }
                }

                let display_name = if host_name.is_empty() {
                    observed_ip.clone()
                } else {
                    host_name
                };

                let current_account_id = acc.id.clone();
                registered_account = Some((
                    acc.id.clone(),
                    acc.username.clone(),
                    acc.display_name.clone(),
                ));
                let owner_account_id = Some(acc.id);
                let owner_username = Some(acc.username);
                let owner_display_name = Some(acc.display_name);

                let rec = PeerRecord {
                    conn_id,
                    device_id: norm_id.clone(),
                    host_name: display_name.clone(),
                    host_enabled,
                    observed_ip: observed_ip.clone(),
                    tcp_listen_port,
                    local_ips,
                    udp_local_port,
                    public_udp_addr,
                    nat_type,
                    owner_account_id,
                    owner_username: owner_username.clone(),
                    owner_display_name: owner_display_name.clone(),
                    connected_at_ms: Utc::now().timestamp_millis(),
                    last_seen: Instant::now(),
                    signal_tx: tx.clone(),
                    kick_tx: kick_tx.clone(),
                };

                info!(
                    device_id = %norm_id,
                    %peer_addr,
                    host_enabled,
                    ?nat_type,
                    owner = ?owner_username,
                    "Peer registered"
                );
                let owner_tag = owner_username
                    .as_deref()
                    .map(|u| format!(" [成员 @{u}]"))
                    .unwrap_or_default();
                state.push_event(
                    "info",
                    "peer",
                    format!(
                        "设备 {} ({}){} 已上线 · {}",
                        norm_id, display_name, owner_tag, observed_ip
                    ),
                );
                if let Some(replaced) = state.peers.insert(norm_id.clone(), rec) {
                    if let Some(aid) = replaced.owner_account_id {
                        if aid != current_account_id {
                            prev_account_ids.push(aid);
                        }
                    }
                }
                registered_device_id = Some(norm_id.clone());

                let initial_account_peers =
                    state.list_account_peer_items(&current_account_id, Some(&norm_id));
                let _ = tx.send(ServerSignal::RegisterAck {
                    ok: true,
                    error: None,
                    observed_ip: observed_ip.clone(),
                    relay_port: state.relay_port(),
                    stun_primary_port: state.stun_primary_port(),
                    stun_secondary_port: state.stun_secondary_port(),
                    account_invalid: false,
                    account_username: owner_username,
                    account_display_name: owner_display_name,
                    account_peers: initial_account_peers,
                });

                for prev_aid in prev_account_ids {
                    if prev_aid != current_account_id {
                        state.broadcast_account_peers(&prev_aid, None);
                    }
                }
                // Notify other online peers under the same account immediately
                state.broadcast_account_peers(&current_account_id, Some(&norm_id));
            }

            ClientSignal::Heartbeat {
                host_enabled,
                udp_local_port,
                public_udp_addr,
                nat_type,
            } => {
                let mut changed_account: Option<(String, String)> = None;
                if let Some(ref dev_id) = registered_device_id {
                    if let Some(mut peer) = state.peers.get_mut(dev_id) {
                        if peer.conn_id == conn_id {
                            let status_changed =
                                peer.host_enabled != host_enabled || peer.nat_type != nat_type;
                            peer.host_enabled = host_enabled;
                            peer.udp_local_port = udp_local_port;
                            peer.public_udp_addr = public_udp_addr;
                            peer.nat_type = nat_type;
                            peer.last_seen = Instant::now();
                            if status_changed {
                                if let Some(aid) = peer.owner_account_id.clone() {
                                    changed_account = Some((aid, dev_id.clone()));
                                }
                            }
                        }
                    }
                }
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let _ = tx.send(ServerSignal::HeartbeatAck {
                    server_time_ms: now_ms,
                });
                if let Some((aid, dev_id)) = changed_account {
                    state.broadcast_account_peers(&aid, Some(&dev_id));
                }
            }

            ClientSignal::ListAccountPeers => {
                let peers = match (&registered_account, &registered_device_id) {
                    (Some((aid, _, _)), dev_opt) => {
                        state.list_account_peer_items(aid, dev_opt.as_deref())
                    }
                    _ => Vec::new(),
                };
                let _ = tx.send(ServerSignal::AccountPeersUpdated { peers });
            }

            ClientSignal::QueryPeer { target_device_id } => {
                let norm = normalize_device_id(&target_device_id);
                if let Some(peer) = state.peers.get(&norm) {
                    let _ = tx.send(ServerSignal::PeerInfo {
                        target_device_id: norm,
                        online: true,
                        host_enabled: peer.host_enabled,
                        host_name: Some(peer.host_name.clone()),
                        nat_type: peer.nat_type,
                    });
                } else {
                    let _ = tx.send(ServerSignal::PeerInfo {
                        target_device_id: norm,
                        online: false,
                        host_enabled: false,
                        host_name: None,
                        nat_type: NatType::Unknown,
                    });
                }
            }

            ClientSignal::ConnectRequest {
                target_device_id,
                client_name,
                local_ips: client_local_ips,
                udp_local_port: client_udp_port,
                public_udp_addr: client_public_udp,
                nat_type: client_nat,
                prefer_p2p,
            } => {
                let Some(ref my_id) = registered_device_id else {
                    let _ = tx.send(ServerSignal::ConnectError {
                        target_device_id,
                        error: "客户端尚未注册到信令服务器".to_string(),
                    });
                    continue;
                };

                let target_id = normalize_device_id(&target_device_id);
                let target_snapshot = state.peers.get(&target_id).map(|p| {
                    (
                        p.device_id.clone(),
                        p.host_name.clone(),
                        p.owner_account_id.clone(),
                        p.owner_username.clone(),
                        p.host_enabled,
                        p.tcp_listen_port,
                        p.local_ips.clone(),
                        p.udp_local_port,
                        p.public_udp_addr.clone(),
                        p.nat_type,
                        p.signal_tx.clone(),
                    )
                });

                let Some((
                    host_id,
                    host_name,
                    host_account_id,
                    host_username,
                    host_enabled,
                    host_tcp_port,
                    host_local_ips,
                    host_udp_port,
                    host_public_udp,
                    host_nat,
                    host_tx,
                )) = target_snapshot
                else {
                    let _ = tx.send(ServerSignal::ConnectError {
                        target_device_id: target_id,
                        error: "目标设备不在线或未连接到中继服务".to_string(),
                    });
                    continue;
                };

                if !host_enabled {
                    let _ = tx.send(ServerSignal::ConnectError {
                        target_device_id: target_id,
                        error: "目标设备当前已关闭被控开关".to_string(),
                    });
                    continue;
                }

                let rt = state.runtime_config();
                let session_token = AppState::generate_session_token();
                let relay_port = state.relay_port();
                let client_display = if client_name.is_empty() {
                    observed_ip.clone()
                } else {
                    client_name
                };

                let both_symmetric =
                    host_nat == NatType::Symmetric && client_nat == NatType::Symmetric;
                let host_has_v6 = host_local_ips.iter().any(|ip| is_global_ipv6(ip))
                    || host_public_udp
                        .as_deref()
                        .map(|s| s.starts_with('['))
                        .unwrap_or(false);
                let client_has_v6 = client_local_ips.iter().any(|ip| is_global_ipv6(ip))
                    || client_public_udp
                        .as_deref()
                        .map(|s| s.starts_with('['))
                        .unwrap_or(false);
                let both_global_ipv6 = host_has_v6 && client_has_v6 && host_udp_port > 0 && client_udp_port > 0;

                let has_udp_candidates = host_public_udp.is_some()
                    || !format_udp_candidates(&host_local_ips, host_udp_port).is_empty();
                let client_has_udp = client_public_udp.is_some() || client_udp_port > 0;
                let try_p2p = prefer_p2p
                    && (!both_symmetric || both_global_ipv6)
                    && has_udp_candidates
                    && client_has_udp;

                let (client_account_id, client_username) = match &registered_account {
                    Some((aid, uname, _)) => (Some(aid.clone()), Some(uname.clone())),
                    None => (None, None),
                };

                let same_account = matches!(
                    (&host_account_id, &client_account_id),
                    (Some(h), Some(c)) if !h.is_empty() && h == c
                );
                let account_auth_token = if same_account {
                    Some(AppState::generate_account_auth_token())
                } else {
                    None
                };

                state.relay_rooms.insert(
                    session_token.clone(),
                    RelayRoom {
                        session_token: session_token.clone(),
                        host_device_id: host_id.clone(),
                        host_name: host_name.clone(),
                        host_account_id,
                        host_username,
                        client_device_id: my_id.clone(),
                        client_name: client_display.clone(),
                        client_account_id,
                        client_username,
                        same_account,
                        account_auth_token: account_auth_token.clone(),
                        created_at: Instant::now(),
                        created_at_ms: Utc::now().timestamp_millis(),
                        relay_notified: !try_p2p,
                        waiting_host: None,
                        waiting_client: None,
                    },
                );

                let same_account_tag = if same_account { " [同账号免密]" } else { "" };

                if try_p2p {
                    state
                        .metrics
                        .total_punch_attempts
                        .fetch_add(1, Ordering::Relaxed);
                    state.push_event(
                        "info",
                        "punch",
                        format!(
                            "协调 P2P 打洞: {} ({}) → {} ({}){}",
                            client_display, my_id, host_name, host_id, same_account_tag
                        ),
                    );

                    let host_msg = ServerSignal::PunchCoordinate {
                        session_token: session_token.clone(),
                        role: "host".to_string(),
                        peer_device_id: my_id.clone(),
                        peer_name: client_display.clone(),
                        peer_public_udp_addr: client_public_udp.clone(),
                        peer_local_udp_addrs: format_udp_candidates(
                            &client_local_ips,
                            client_udp_port,
                        ),
                        peer_local_tcp_addrs: Vec::new(),
                        punch_timeout_ms: rt.punch_timeout_ms,
                        relay_port,
                        same_account,
                        account_auth_token: account_auth_token.clone(),
                    };

                    let client_msg = ServerSignal::PunchCoordinate {
                        session_token: session_token.clone(),
                        role: "client".to_string(),
                        peer_device_id: host_id.clone(),
                        peer_name: host_name.clone(),
                        peer_public_udp_addr: host_public_udp.clone(),
                        peer_local_udp_addrs: format_udp_candidates(&host_local_ips, host_udp_port),
                        peer_local_tcp_addrs: format_tcp_candidates(&host_local_ips, host_tcp_port),
                        punch_timeout_ms: rt.punch_timeout_ms,
                        relay_port,
                        same_account,
                        account_auth_token,
                    };

                    if host_tx.send(host_msg).is_err() {
                        state.relay_rooms.remove(&session_token);
                        let _ = tx.send(ServerSignal::ConnectError {
                            target_device_id: host_id,
                            error: "目标设备信令通道已断开".to_string(),
                        });
                        continue;
                    }
                    let _ = tx.send(client_msg);
                } else {
                    let reason = if !prefer_p2p {
                        "用户配置为优先中继模式"
                    } else if both_symmetric {
                        "双方均为对称型 NAT，自动启用中继转发"
                    } else {
                        "缺少 UDP 公网映射候选，自动启用中继转发"
                    }
                    .to_string();

                    state
                        .metrics
                        .total_relay_fallbacks
                        .fetch_add(1, Ordering::Relaxed);
                    state.push_event(
                        "info",
                        "relay",
                        format!(
                            "分配中继通道: {} → {} ({}){}",
                            client_display, host_name, reason, same_account_tag
                        ),
                    );

                    let host_msg = ServerSignal::RelayReady {
                        session_token: session_token.clone(),
                        role: "host".to_string(),
                        peer_device_id: my_id.clone(),
                        peer_name: client_display,
                        relay_port,
                        reason: reason.clone(),
                        same_account,
                        account_auth_token: account_auth_token.clone(),
                    };
                    let client_msg = ServerSignal::RelayReady {
                        session_token: session_token.clone(),
                        role: "client".to_string(),
                        peer_device_id: host_id.clone(),
                        peer_name: host_name,
                        relay_port,
                        reason,
                        same_account,
                        account_auth_token,
                    };

                    if host_tx.send(host_msg).is_err() {
                        state.relay_rooms.remove(&session_token);
                        let _ = tx.send(ServerSignal::ConnectError {
                            target_device_id: host_id,
                            error: "目标设备信令通道已断开".to_string(),
                        });
                        continue;
                    }
                    let _ = tx.send(client_msg);
                }
            }

            ClientSignal::PunchResult {
                session_token,
                succeeded,
            } => {
                if succeeded {
                    state
                        .metrics
                        .total_punch_successes
                        .fetch_add(1, Ordering::Relaxed);
                    let removed = state.relay_rooms.remove(&session_token);
                    let desc = removed
                        .map(|(_, r)| format!("{} ↔ {}", r.client_name, r.host_name))
                        .unwrap_or_else(|| session_token[..session_token.len().min(8)].to_string());
                    state.push_event(
                        "success",
                        "punch",
                        format!("P2P UDP 打洞直连成功: {}", desc),
                    );
                } else {
                    trigger_relay_fallback(&state, &session_token, "P2P 打洞超时，自动切换至中继转发");
                }
            }

            ClientSignal::FallbackToRelay { session_token } => {
                trigger_relay_fallback(&state, &session_token, "P2P 打洞未成功，切换至中继转发");
            }
        }
    }

    if let Some(dev_id) = registered_device_id {
        if let Some((_, rec)) = state.peers.remove_if(&dev_id, |_, p| p.conn_id == conn_id) {
            state.push_event("info", "peer", format!("设备 {} 已断开信令连接", dev_id));
            if let Some(aid) = rec.owner_account_id {
                state.broadcast_account_peers(&aid, None);
            }
        }
    }

    drop(tx);
    let _ = writer_task.await;
    Ok(())
}

fn trigger_relay_fallback(state: &Arc<AppState>, session_token: &str, reason: &str) {
    let room_info = state.relay_rooms.get_mut(session_token).and_then(|mut room| {
        if room.relay_notified {
            return None;
        }
        room.relay_notified = true;
        Some((
            room.host_device_id.clone(),
            room.host_name.clone(),
            room.client_device_id.clone(),
            room.client_name.clone(),
            room.same_account,
            room.account_auth_token.clone(),
        ))
    });

    let Some((host_id, host_name, client_id, client_name, same_account, account_auth_token)) =
        room_info
    else {
        return;
    };

    state
        .metrics
        .total_relay_fallbacks
        .fetch_add(1, Ordering::Relaxed);
    state.push_event(
        "warn",
        "relay",
        format!("打洞回退中继: {} → {} ({})", client_name, host_name, reason),
    );
    let relay_port = state.relay_port();

    if let Some(host_peer) = state.peers.get(&host_id) {
        let _ = host_peer.signal_tx.send(ServerSignal::RelayReady {
            session_token: session_token.to_string(),
            role: "host".to_string(),
            peer_device_id: client_id.clone(),
            peer_name: client_name,
            relay_port,
            reason: reason.to_string(),
            same_account,
            account_auth_token: account_auth_token.clone(),
        });
    }

    if let Some(client_peer) = state.peers.get(&client_id) {
        let _ = client_peer.signal_tx.send(ServerSignal::RelayReady {
            session_token: session_token.to_string(),
            role: "client".to_string(),
            peer_device_id: host_id,
            peer_name: host_name,
            relay_port,
            reason: reason.to_string(),
            same_account,
            account_auth_token,
        });
    }
}
