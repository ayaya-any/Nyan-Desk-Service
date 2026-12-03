pub mod admin;
pub mod config;
pub mod protocol;
pub mod relay;
pub mod signal;
pub mod state;
pub mod stun;

use anyhow::{Context, Result};
use config::ServerConfig;
use state::AppState;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::info;

pub struct RunningService {
    pub signal_addr: SocketAddr,
    pub stun_primary_addr: SocketAddr,
    pub stun_secondary_addr: Option<SocketAddr>,
    pub relay_addr: SocketAddr,
    pub metrics_addr: Option<SocketAddr>,
    pub state: Arc<AppState>,
    shutdown_tx: watch::Sender<bool>,
    handles: Vec<JoinHandle<()>>,
}

impl RunningService {
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        for h in self.handles {
            let _ = h.await;
        }
    }
}

pub async fn start_service(config: ServerConfig) -> Result<RunningService> {
    let state = AppState::new(config.clone());
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let mut handles = Vec::new();

    // 1. Bind Relay TCP listener
    let relay_listener = TcpListener::bind(config.relay_addr())
        .await
        .with_context(|| format!("Failed to bind relay TCP port on {}", config.relay_addr()))?;
    let relay_addr = relay_listener.local_addr()?;
    state
        .actual_relay_port
        .store(relay_addr.port() as u64, Ordering::Relaxed);

    // 2. Bind Dual-port UDP STUN / Reflexive listeners
    let stun_primary_sock = UdpSocket::bind(config.stun_primary_addr())
        .await
        .with_context(|| {
            format!(
                "Failed to bind primary UDP STUN port on {}",
                config.stun_primary_addr()
            )
        })?;
    let stun_primary_addr = stun_primary_sock.local_addr()?;
    state
        .actual_stun_primary_port
        .store(stun_primary_addr.port() as u64, Ordering::Relaxed);

    let stun_secondary_addr = if config.stun_secondary_port > 0 || config.stun_primary_port == 0 {
        let sec_sock = UdpSocket::bind(config.stun_secondary_addr())
            .await
            .with_context(|| {
                format!(
                    "Failed to bind secondary UDP STUN port on {}",
                    config.stun_secondary_addr()
                )
            })?;
        let sec_addr = sec_sock.local_addr()?;
        state
            .actual_stun_secondary_port
            .store(sec_addr.port() as u64, Ordering::Relaxed);
        handles.push(tokio::spawn(stun::run_stun_listener(
            sec_sock,
            Arc::clone(&state),
            shutdown_rx.clone(),
        )));
        Some(sec_addr)
    } else {
        None
    };

    // 3. Bind Signaling TCP listener
    let signal_listener = TcpListener::bind(config.signal_addr())
        .await
        .with_context(|| format!("Failed to bind signaling TCP port on {}", config.signal_addr()))?;
    let signal_addr = signal_listener.local_addr()?;
    state
        .actual_signal_port
        .store(signal_addr.port() as u64, Ordering::Relaxed);

    // 4. Optional HTTP Admin Console (M3) & Metrics listener
    let metrics_addr =
        if !config.metrics_bind.trim().is_empty() && config.metrics_bind.trim() != "0" {
            let m_listener = TcpListener::bind(config.metrics_bind.trim())
                .await
                .with_context(|| {
                    format!("Failed to bind admin/metrics HTTP on {}", config.metrics_bind)
                })?;
            let m_addr = m_listener.local_addr()?;
            handles.push(tokio::spawn(admin::run_admin_server(
                m_listener,
                Arc::clone(&state),
                shutdown_rx.clone(),
            )));
            Some(m_addr)
        } else {
            None
        };

    // Spawn core listeners
    handles.push(tokio::spawn(stun::run_stun_listener(
        stun_primary_sock,
        Arc::clone(&state),
        shutdown_rx.clone(),
    )));
    handles.push(tokio::spawn(signal::run_signal_server(
        signal_listener,
        Arc::clone(&state),
        shutdown_rx.clone(),
    )));
    handles.push(tokio::spawn(relay::run_relay_server(
        relay_listener,
        Arc::clone(&state),
        shutdown_rx.clone(),
    )));

    // Record initial baseline telemetry point immediately
    state.record_telemetry_sample(2);

    // Spawn 2-second time-series telemetry sampler
    let sample_state = Arc::clone(&state);
    let mut sample_rx = shutdown_rx.clone();
    handles.push(tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.tick().await; // skip immediate tick
        loop {
            tokio::select! {
                _ = sample_rx.changed() => {
                    if *sample_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    sample_state.record_telemetry_sample(2);
                }
            }
        }
    }));

    // Spawn periodic cleanup janitor
    let janitor_state = Arc::clone(&state);
    let mut janitor_rx = shutdown_rx.clone();
    handles.push(tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(10));
        loop {
            tokio::select! {
                _ = janitor_rx.changed() => {
                    if *janitor_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    janitor_state.cleanup_expired();
                }
            }
        }
    }));

    info!(
        %signal_addr,
        %stun_primary_addr,
        ?stun_secondary_addr,
        %relay_addr,
        ?metrics_addr,
        "Nyan-Desk-Service is online"
    );
    if let Some(m) = metrics_addr {
        info!("Material 3 Admin Console ready at http://{}", m);
    }

    Ok(RunningService {
        signal_addr,
        stun_primary_addr,
        stun_secondary_addr,
        relay_addr,
        metrics_addr,
        state,
        shutdown_tx,
        handles,
    })
}
