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

const RELAY_SOCKET_BUF_BYTES: i32 = 1024 * 1024; // 1 MB for high-RTT 30 Mbps+ cross-region relays

#[cfg(windows)]
struct HighResTimerGuard;

#[cfg(windows)]
impl HighResTimerGuard {
    fn acquire() -> Self {
        #[link(name = "winmm")]
        extern "system" {
            fn timeBeginPeriod(period: u32) -> u32;
        }
        unsafe {
            timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(windows)]
impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        #[link(name = "winmm")]
        extern "system" {
            fn timeEndPeriod(period: u32) -> u32;
        }
        unsafe {
            timeEndPeriod(1);
        }
    }
}

#[cfg(windows)]
fn tune_relay_tcp_buffers(stream: &TcpStream, bytes: i32) {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "ws2_32")]
    extern "system" {
        fn setsockopt(s: usize, level: i32, optname: i32, optval: *const i8, optlen: i32) -> i32;
    }
    const SOL_SOCKET: i32 = 0xFFFF;
    const SO_SNDBUF: i32 = 0x1001;
    const SO_RCVBUF: i32 = 0x1002;
    let raw = stream.as_raw_socket() as usize;
    unsafe {
        let _ = setsockopt(raw, SOL_SOCKET, SO_SNDBUF, (&bytes as *const i32).cast(), 4);
        let _ = setsockopt(raw, SOL_SOCKET, SO_RCVBUF, (&bytes as *const i32).cast(), 4);
    }
}

#[cfg(unix)]
fn tune_relay_tcp_buffers(stream: &TcpStream, bytes: i32) {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn setsockopt(
            fd: i32,
            level: i32,
            optname: i32,
            optval: *const std::ffi::c_void,
            optlen: u32,
        ) -> i32;
    }
    #[cfg(target_os = "linux")]
    const SOL_SOCKET: i32 = 1;
    #[cfg(target_os = "linux")]
    const SO_SNDBUF: i32 = 7;
    #[cfg(target_os = "linux")]
    const SO_RCVBUF: i32 = 8;
    #[cfg(not(target_os = "linux"))]
    const SOL_SOCKET: i32 = 0xFFFF;
    #[cfg(not(target_os = "linux"))]
    const SO_SNDBUF: i32 = 0x1001;
    #[cfg(not(target_os = "linux"))]
    const SO_RCVBUF: i32 = 0x1002;
    let fd = stream.as_raw_fd();
    unsafe {
        let _ = setsockopt(fd, SOL_SOCKET, SO_SNDBUF, (&bytes as *const i32).cast(), 4);
        let _ = setsockopt(fd, SOL_SOCKET, SO_RCVBUF, (&bytes as *const i32).cast(), 4);
    }
}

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
                        tune_relay_tcp_buffers(&stream, RELAY_SOCKET_BUF_BYTES);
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
    // 64 KB buffer balances high-FPS 30 Mbps+ bursts with low forwarding latency.
    #[cfg(windows)]
    let _timer_guard = HighResTimerGuard::acquire();

    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    let mut last_refill = Instant::now();
    let mut bucket_tokens: f64 = 32_768.0;

    loop {
        let rt = state.runtime_config();
        let idle_timeout = Duration::from_secs(rt.relay_idle_timeout_secs.max(15));
        let max_mbps = rt.relay_max_mbps_per_session;
        let read_cap = if max_mbps == 0 || max_mbps > 15 {
            buf.len()
        } else if max_mbps > 5 {
            32 * 1024
        } else {
            16 * 1024
        };

        let read_op = tokio::select! {
            _ = kill_rx.changed() => {
                if *kill_rx.borrow() {
                    break;
                }
                continue;
            }
            res = tokio::time::timeout(idle_timeout, reader.read(&mut buf[..read_cap])) => res,
        };

        let n = match read_op {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => n,
            Ok(Err(_)) | Err(_) => break,
        };

        // Smooth token-bucket pacing (true Mbps = mbps * 125_000 bytes/sec).
        // Carries over tokens earned during OS sleep overshoot so 10-30+ Mbps never hits a timer wall.
        if max_mbps > 0 {
            let bytes_per_sec = (max_mbps as f64) * 125_000.0;
            let burst_cap = (bytes_per_sec * 0.04).clamp(32_768.0, 256_000.0);
            let now = Instant::now();
            let dt = now.duration_since(last_refill).as_secs_f64().min(0.5);
            last_refill = now;
            bucket_tokens = (bucket_tokens + bytes_per_sec * dt).min(burst_cap);

            let needed = n as f64;
            if bucket_tokens < needed {
                let deficit = needed - bucket_tokens;
                let wait = Duration::from_secs_f64((deficit / bytes_per_sec).min(0.25));
                let sleep_start = Instant::now();
                tokio::select! {
                    _ = kill_rx.changed() => {
                        if *kill_rx.borrow() {
                            break;
                        }
                    }
                    _ = tokio::time::sleep(wait) => {}
                }
                let after_sleep = Instant::now();
                let actual_dt = after_sleep.duration_since(sleep_start).as_secs_f64().min(0.5);
                last_refill = after_sleep;
                bucket_tokens =
                    (bucket_tokens + bytes_per_sec * actual_dt - needed).clamp(-burst_cap, burst_cap);
            } else {
                bucket_tokens -= needed;
            }
        }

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
    }

    let _ = writer.shutdown().await;
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn smooth_token_bucket_respects_true_mbps_without_long_stalls() {
        let cfg = ServerConfig {
            relay_max_mbps_per_session: 2, // 2 Mbps = 250_000 B/s
            database_path: ":memory:".to_string(),
            ..ServerConfig::default()
        };
        let state = AppState::new(cfg).unwrap();

        let (mut src_write, src_read) = tokio::io::duplex(64 * 1024);
        let (dst_write, mut dst_read) = tokio::io::duplex(64 * 1024);
        let (_kill_tx, kill_rx) = watch::channel(false);
        let dir_counter = Arc::new(AtomicU64::new(0));

        // 100 KB at 2 Mbps (250 KB/s) with ~16 KB initial burst should take ~300-500 ms smoothly
        let payload = vec![0x5Au8; 100 * 1024];
        let writer_task = tokio::spawn(async move {
            let _ = src_write.write_all(&payload).await;
            let _ = src_write.shutdown().await;
        });

        let start = Instant::now();
        let pump_task = tokio::spawn(pump_half(
            src_read,
            dst_write,
            Arc::clone(&state),
            Arc::clone(&dir_counter),
            kill_rx,
        ));

        let mut received = Vec::new();
        dst_read.read_to_end(&mut received).await.unwrap();
        let elapsed = start.elapsed();
        let pumped = pump_task.await.unwrap();
        writer_task.await.unwrap();

        assert_eq!(received.len(), 100 * 1024);
        assert_eq!(pumped, 100 * 1024);
        assert!(
            elapsed >= Duration::from_millis(240) && elapsed <= Duration::from_millis(900),
            "expected ~330ms paced transfer at 2 Mbps, took {:?}",
            elapsed
        );
    }

    #[tokio::test]
    async fn token_bucket_achieves_full_3_to_30_mbps_without_windows_timer_wall() {
        for &limit_mbps in &[3u32, 5, 10, 15, 20, 30] {
            let cfg = ServerConfig {
                relay_max_mbps_per_session: limit_mbps,
                database_path: ":memory:".to_string(),
                ..ServerConfig::default()
            };
            let state = AppState::new(cfg).unwrap();
            let (mut src_write, src_read) = tokio::io::duplex(256 * 1024);
            let (dst_write, mut dst_read) = tokio::io::duplex(256 * 1024);
            let (_kill_tx, kill_rx) = watch::channel(false);
            let dir_counter = Arc::new(AtomicU64::new(0));

            // Transfer ~0.6s worth of traffic at `limit_mbps`
            let total_bytes = (limit_mbps as usize) * 75_000;
            let writer_task = tokio::spawn(async move {
                let chunk = vec![0x5Au8; 32 * 1024];
                let mut rem = total_bytes;
                while rem > 0 {
                    let n = rem.min(chunk.len());
                    if src_write.write_all(&chunk[..n]).await.is_err() {
                        break;
                    }
                    rem -= n;
                }
                let _ = src_write.shutdown().await;
            });

            let start = Instant::now();
            let pump_task = tokio::spawn(pump_half(
                src_read,
                dst_write,
                Arc::clone(&state),
                Arc::clone(&dir_counter),
                kill_rx,
            ));

            let mut rx = 0usize;
            let mut rbuf = vec![0u8; 64 * 1024];
            while let Ok(n) = dst_read.read(&mut rbuf).await {
                if n == 0 {
                    break;
                }
                rx += n;
            }
            let elapsed = start.elapsed().as_secs_f64();
            let _ = pump_task.await;
            let _ = writer_task.await;
            assert_eq!(rx, total_bytes);
            let actual_mbps = (rx as f64 * 8.0) / elapsed / 1_000_000.0;
            let eff = actual_mbps / (limit_mbps as f64);
            println!(
                "relay limit {:>2} Mbps -> measured {:>5.2} Mbps (efficiency {:>5.1}%)",
                limit_mbps,
                actual_mbps,
                eff * 100.0
            );
            assert!(
                eff >= 0.85 && eff <= 1.25,
                "relay limit {} Mbps produced {:.2} Mbps (eff {:.1}%)",
                limit_mbps,
                actual_mbps,
                eff * 100.0
            );
        }
    }
}
