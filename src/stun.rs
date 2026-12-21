use crate::protocol::{StunProbeResponse, STUN_MAGIC};
use crate::state::AppState;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tracing::{debug, info, warn};

/// Runs a UDP reflexive address (STUN-like) responder on `socket`.
/// Clients probe primary and secondary ports from the same local UDP socket to
/// determine their public IP:port mapping and classify Cone vs Symmetric NAT.
pub async fn run_stun_listener(
    socket: UdpSocket,
    state: Arc<AppState>,
    mut shutdown: watch::Receiver<bool>,
) {
    let local_port = socket.local_addr().map(|a| a.port()).unwrap_or(0);
    info!(port = local_port, "UDP STUN / Reflexive probe listener started");

    let mut buf = [0u8; 2048];
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            recv = socket.recv_from(&mut buf) => {
                match recv {
                    Ok((len, peer_addr)) => {
                        if len < 12 {
                            continue;
                        }
                        if buf[0..4] != STUN_MAGIC {
                            continue;
                        }
                        let tx_id = u64::from_be_bytes([
                            buf[4], buf[5], buf[6], buf[7],
                            buf[8], buf[9], buf[10], buf[11],
                        ]);

                        state.metrics.total_stun_probes.fetch_add(1, Ordering::Relaxed);
                        let resp = StunProbeResponse {
                            tx_id,
                            public_ip: peer_addr.ip().to_canonical().to_string(),
                            public_port: peer_addr.port(),
                            server_port: local_port,
                        };

                        if let Ok(json) = serde_json::to_vec(&resp) {
                            let mut packet = Vec::with_capacity(4 + json.len());
                            packet.extend_from_slice(&STUN_MAGIC);
                            packet.extend_from_slice(&json);
                            if let Err(err) = socket.send_to(&packet, peer_addr).await {
                                debug!(%peer_addr, error = %err, "Failed to send STUN probe response");
                            }
                        }
                    }
                    Err(err) => {
                        warn!(port = local_port, error = %err, "UDP STUN recv_from error");
                    }
                }
            }
        }
    }

    info!(port = local_port, "UDP STUN listener stopped");
}
