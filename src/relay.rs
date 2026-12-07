use crate::protocol::{
    RelayHandshake, RelayRole, RELAY_HANDSHAKE_LEN, RELAY_RESPONSE_ERR_DUPLICATE,
    RELAY_RESPONSE_ERR_EXPIRED, RELAY_RESPONSE_ERR_FULL, RELAY_RESPONSE_ERR_INVALID,
    RELAY_RESPONSE_OK,
};
use crate::state::{ActiveRelayRecord, AppState};
use chrono::Utc;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tracing::{debug, info, warn};

struct ActiveRelayGuard {
    state: Arc<AppState>,
    token: String,
}

impl Drop for ActiveRelayGuard {
    fn drop(&mut self) {
        self.state.active_relays.remove(&self.token);
        self.state
            .metrics
            .active_relay_sessions
            .fetch_sub(1, Ordering::Relaxed);
    }
}

struct PairedMetadata {
    host_device_id: String,
    host_name: String,
    host_account_id: Option<String>,
    host_username: Option<String>,
    client_device_id: String,
    client_name: String,
    client_account_id: Option<String>,
    client_username: Option<String>,
}

pub async fn run_relay_server(
    listener: TcpListener,
    state: Arc<AppState>,
    mut shutdown: watch::Receiver<bool>,
) {
    let addr = listener.local_addr().ok();
    info!(?addr, "TCP Relay forwarding server started");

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
                        tokio::spawn(async move {
                            handle_relay_incoming(stream, peer_addr, st).await;
                        });
                    }
                    Err(err) => {
                        warn!(error = %err, "Relay accept error");
                    }
                }
            }
        }
    }

    info!("TCP Relay forwarding server stopped");
}

async fn handle_relay_incoming(mut stream: TcpStream, peer_addr: SocketAddr, state: Arc<AppState>) {
    let mut hdr = [0u8; RELAY_HANDSHAKE_LEN];
    let read_res = tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut hdr)).await;
    if !matches!(read_res, Ok(Ok(_))) {
        debug!(%peer_addr, "Relay handshake read failed or timed out");
        return;
    }

    let Some(hs) = RelayHandshake::parse(&hdr) else {
        let _ = stream.write_all(&RELAY_RESPONSE_ERR_INVALID).await;
        warn!(%peer_addr, "Rejected invalid relay handshake header");
        return;
    };

    let rt = state.runtime_config();
    let active = state.metrics.active_relay_sessions.load(Ordering::Relaxed);
    if active >= rt.max_relay_sessions {
        let _ = stream.write_all(&RELAY_RESPONSE_ERR_FULL).await;
        state.push_event(
            "warn",
            "relay",
            format!("中继会话达到上限 ({})，已拒绝 {}", rt.max_relay_sessions, peer_addr),
        );
        return;
    }

    enum PairOutcome {
        Paired(TcpStream, TcpStream, Box<PairedMetadata>),
        Waiting,
        MissingRoom,
        DuplicateRole,
    }

    let mut opt_stream = Some(stream);
    let outcome = {
        let mut paired = None;
        let mut status = PairOutcome::MissingRoom;

        if let Some(mut room) = state.relay_rooms.get_mut(&hs.session_token) {
            let meta = PairedMetadata {
                host_device_id: room.host_device_id.clone(),
                host_name: room.host_name.clone(),
                host_account_id: room.host_account_id.clone(),
                host_username: room.host_username.clone(),
                client_device_id: room.client_device_id.clone(),
                client_name: room.client_name.clone(),
                client_account_id: room.client_account_id.clone(),
                client_username: room.client_username.clone(),
            };
            match hs.role {
                RelayRole::Host => {
                    if room.waiting_host.is_some() {
                        status = PairOutcome::DuplicateRole;
                    } else if let Some(client_stream) = room.waiting_client.take() {
                        paired = Some((opt_stream.take().unwrap(), client_stream, meta));
                        status = PairOutcome::Waiting;
                    } else {
                        room.waiting_host = opt_stream.take();
                        status = PairOutcome::Waiting;
                    }
                }
                RelayRole::Client => {
                    if room.waiting_client.is_some() {
                        status = PairOutcome::DuplicateRole;
                    } else if let Some(host_stream) = room.waiting_host.take() {
                        paired = Some((host_stream, opt_stream.take().unwrap(), meta));
                        status = PairOutcome::Waiting;
                    } else {
                        room.waiting_client = opt_stream.take();
                        status = PairOutcome::Waiting;
                    }
                }
            }
        }

        if let Some((host_s, client_s, meta)) = paired {
            state.relay_rooms.remove(&hs.session_token);
            PairOutcome::Paired(host_s, client_s, Box::new(meta))
        } else {
            status
        }
    };

    match outcome {
        PairOutcome::Waiting => {
            debug!(token = %hs.session_token, role = ?hs.role, %peer_addr, "Relay peer parked waiting for counterpart");
        }
        PairOutcome::MissingRoom => {
            if let Some(mut s) = opt_stream {
                let _ = s.write_all(&RELAY_RESPONSE_ERR_EXPIRED).await;
            }
            warn!(token = %hs.session_token, %peer_addr, "Relay room expired or not found");
        }
        PairOutcome::DuplicateRole => {
            if let Some(mut s) = opt_stream {
                let _ = s.write_all(&RELAY_RESPONSE_ERR_DUPLICATE).await;
            }
            warn!(token = %hs.session_token, role = ?hs.role, %peer_addr, "Duplicate relay role");
        }
        PairOutcome::Paired(host_stream, client_stream, meta) => {
            bridge_relay_streams(hs.session_token, host_stream, client_stream, *meta, state).await;
        }
    }
}

async fn bridge_relay_streams(
    token: String,
    mut host_stream: TcpStream,
    mut client_stream: TcpStream,
    meta: PairedMetadata,
    state: Arc<AppState>,
) {
    if host_stream.write_all(&RELAY_RESPONSE_OK).await.is_err()
        || client_stream.write_all(&RELAY_RESPONSE_OK).await.is_err()
    {
        warn!(%token, "Failed to send OK relay ack to paired streams");
        return;
    }
    let _ = host_stream.flush().await;
    let _ = client_stream.flush().await;

    let host_addr = host_stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_default();
    let client_addr = client_stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_default();

    let bytes_h2c = Arc::new(AtomicU64::new(0));
    let bytes_c2h = Arc::new(AtomicU64::new(0));
    let (kill_tx, kill_rx) = watch::channel(false);

    state.active_relays.insert(
        token.clone(),
        ActiveRelayRecord {
            session_token: token.clone(),
            host_device_id: meta.host_device_id.clone(),
            host_name: meta.host_name.clone(),
            host_account_id: meta.host_account_id.clone(),
            host_username: meta.host_username.clone(),
            client_device_id: meta.client_device_id.clone(),
            client_name: meta.client_name.clone(),
            client_account_id: meta.client_account_id.clone(),
            client_username: meta.client_username.clone(),
            host_addr: host_addr.clone(),
            client_addr: client_addr.clone(),
            started_at: Instant::now(),
            started_at_ms: Utc::now().timestamp_millis(),
            bytes_h2c: Arc::clone(&bytes_h2c),
            bytes_c2h: Arc::clone(&bytes_c2h),
            kill_tx,
        },
    );

    state
        .metrics
        .active_relay_sessions
        .fetch_add(1, Ordering::Relaxed);
    state
        .metrics
        .total_relay_sessions
        .fetch_add(1, Ordering::Relaxed);
    let _guard = ActiveRelayGuard {
        state: Arc::clone(&state),
        token: token.clone(),
    };

    state.push_event(
        "success",
        "relay",
        format!(
            "中继会话已建立: {} ({}) ↔ {} ({})",
            meta.client_name, meta.client_device_id, meta.host_name, meta.host_device_id
        ),
    );
    info!(%token, %host_addr, %client_addr, "Relay bridge active");

    let (h_read, h_write) = host_stream.into_split();
    let (c_read, c_write) = client_stream.into_split();

    let h2c = pump_half(
        h_read,
        c_write,
        Arc::clone(&state),
        Arc::clone(&bytes_h2c),
        kill_rx.clone(),
    );
    let c2h = pump_half(
        c_read,
        h_write,
        Arc::clone(&state),
        Arc::clone(&bytes_c2h),
        kill_rx,
    );

    let (tx_h2c, tx_c2h) = tokio::join!(h2c, c2h);
    state.push_event(
        "info",
        "relay",
        format!(
            "中继会话结束: {} ↔ {} (↑{} KB / ↓{} KB)",
            meta.client_name,
            meta.host_name,
            tx_c2h / 1024,
            tx_h2c / 1024
        ),
    );
    info!(%token, tx_h2c, tx_c2h, "Relay bridge closed");
}

async fn pump_half<R, W>(
    mut reader: R,
    mut writer: W,
    state: Arc<AppState>,
    dir_counter: Arc<AtomicU64>,
    mut kill_rx: watch::Receiver<bool>,
) -> u64
where
    R: AsyncReadExt + Unpin,
    W: AsyncWriteExt + Unpin,
{
    // 128 KB buffer optimizes 1080p/4K H.264 video burst throughput
    let mut buf = vec![0u8; 128 * 1024];
    let mut total = 0u64;
    let mut window_start = Instant::now();
    let mut window_bytes = 0u64;

    loop {
        let rt = state.runtime_config();
        let idle_timeout = Duration::from_secs(rt.relay_idle_timeout_secs.max(15));

        let read_op = tokio::select! {
            _ = kill_rx.changed() => {
                if *kill_rx.borrow() {
                    break;
                }
                continue;
            }
            res = tokio::time::timeout(idle_timeout, reader.read(&mut buf)) => res,
        };

        let n = match read_op {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => n,
            Ok(Err(_)) | Err(_) => break,
        };

        if writer.write_all(&buf[..n]).await.is_err() {
            break;
        }

        let n_u64 = n as u64;
        total += n_u64;
        dir_counter.fetch_add(n_u64, Ordering::Relaxed);
        state
            .metrics
            .total_relayed_bytes
            .fetch_add(n_u64, Ordering::Relaxed);

        // Smooth 100ms sub-window bandwidth limiter (avoids 1-second micro-stutters on video frames)
        if rt.relay_max_mbps_per_session > 0 {
            let limit_per_100ms = (rt.relay_max_mbps_per_session as u64) * 1024 * 1024 / 10;
            window_bytes += n_u64;
            let elapsed = window_start.elapsed();
            if elapsed >= Duration::from_millis(100) {
                window_start = Instant::now();
                window_bytes = 0;
            } else if window_bytes > limit_per_100ms {
                let remain = Duration::from_millis(100).saturating_sub(elapsed);
                tokio::time::sleep(remain).await;
                window_start = Instant::now();
                window_bytes = 0;
            }
        }
    }

    let _ = writer.shutdown().await;
    total
}
