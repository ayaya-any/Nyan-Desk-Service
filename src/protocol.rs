use crate::accounts::AccountRole;
use serde::{Deserialize, Serialize};

/// Maximum signaling JSON frame size (256 KB safety limit)
pub const MAX_SIGNAL_FRAME_LEN: usize = 256 * 1024;

/// Binary magic header for UDP STUN / Reflexive probe packets ("NYST")
pub const STUN_MAGIC: [u8; 4] = *b"NYST";

/// Binary magic header for TCP Relay pairing handshake ("NYRL")
pub const RELAY_MAGIC: [u8; 4] = *b"NYRL";
pub const RELAY_VERSION: u8 = 1;

/// Fixed 40-byte binary relay handshake:
/// [4B "NYRL"][1B version=1][1B role: 0=Host, 1=Client][2B reserved][32B ASCII hex session_token]
pub const RELAY_HANDSHAKE_LEN: usize = 40;

/// 4-byte relay server response:
/// [2B "OK" or "ER"][1B status_code][1B reserved]
pub const RELAY_RESPONSE_OK: [u8; 4] = [b'O', b'K', 0, 0];
pub const RELAY_RESPONSE_ERR_INVALID: [u8; 4] = [b'E', b'R', 1, 0];
pub const RELAY_RESPONSE_ERR_EXPIRED: [u8; 4] = [b'E', b'R', 2, 0];
pub const RELAY_RESPONSE_ERR_FULL: [u8; 4] = [b'E', b'R', 3, 0];
pub const RELAY_RESPONSE_ERR_DUPLICATE: [u8; 4] = [b'E', b'R', 4, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NatType {
    #[default]
    Unknown,
    OpenOrCone,
    Symmetric,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayRole {
    Host = 0,
    Client = 1,
}

impl RelayRole {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Host),
            1 => Some(Self::Client),
            _ => None,
        }
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountPeerItem {
    pub device_id: String,
    pub host_name: String,
    pub host_enabled: bool,
    pub nat_type: NatType,
    pub observed_ip: String,
    pub tcp_listen_port: u16,
    pub connected_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StunProbeResponse {
    pub tx_id: u64,
    pub public_ip: String,
    pub public_port: u16,
    pub server_port: u16,
}

/// Messages sent from Nyan-Desk Desktop Client -> Nyan-Desk-Service (Signaling TCP)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientSignal {
    Register {
        device_id: String,
        host_name: String,
        host_enabled: bool,
        tcp_listen_port: u16,
        local_ips: Vec<String>,
        udp_local_port: u16,
        public_udp_addr: Option<String>,
        nat_type: NatType,
        #[serde(default)]
        account_token: Option<String>,
    },
    AccountLogin {
        username: String,
        password: String,
    },
    AccountLogout {
        #[serde(default)]
        account_token: Option<String>,
    },
    Heartbeat {
        host_enabled: bool,
        udp_local_port: u16,
        public_udp_addr: Option<String>,
        nat_type: NatType,
    },
    QueryPeer {
        target_device_id: String,
    },
    ListAccountPeers,
    ConnectRequest {
        target_device_id: String,
        client_name: String,
        local_ips: Vec<String>,
        udp_local_port: u16,
        public_udp_addr: Option<String>,
        nat_type: NatType,
        prefer_p2p: bool,
    },
    PunchResult {
        session_token: String,
        succeeded: bool,
    },
    FallbackToRelay {
        session_token: String,
    },
}

/// Messages sent from Nyan-Desk-Service -> Nyan-Desk Desktop Client (Signaling TCP)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerSignal {
    RegisterAck {
        ok: bool,
        error: Option<String>,
        observed_ip: String,
        relay_port: u16,
        stun_primary_port: u16,
        stun_secondary_port: u16,
        #[serde(default)]
        account_invalid: bool,
        #[serde(default)]
        account_username: Option<String>,
        #[serde(default)]
        account_display_name: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        account_peers: Vec<AccountPeerItem>,
    },
    AccountLoginAck {
        ok: bool,
        error: Option<String>,
        session_token: Option<String>,
        account_id: Option<String>,
        username: Option<String>,
        display_name: Option<String>,
        role: Option<AccountRole>,
    },
    AccountLogoutAck {
        ok: bool,
    },
    HeartbeatAck {
        server_time_ms: i64,
    },
    PeerInfo {
        target_device_id: String,
        online: bool,
        host_enabled: bool,
        host_name: Option<String>,
        nat_type: NatType,
    },
    AccountPeersUpdated {
        peers: Vec<AccountPeerItem>,
    },
    ConnectError {
        target_device_id: String,
        error: String,
    },
    /// Coordinated P2P UDP Hole Punching instruction sent simultaneously to Host and Client
    PunchCoordinate {
        session_token: String,
        role: String, // "host" or "client"
        peer_device_id: String,
        peer_name: String,
        peer_public_udp_addr: Option<String>,
        peer_local_udp_addrs: Vec<String>,
        peer_local_tcp_addrs: Vec<String>,
        punch_timeout_ms: u32,
        relay_port: u16,
        #[serde(default, skip_serializing_if = "is_false")]
        same_account: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_auth_token: Option<String>,
    },
    /// Direct instruction to connect to Relay TCP port with `session_token`
    RelayReady {
        session_token: String,
        role: String, // "host" or "client"
        peer_device_id: String,
        peer_name: String,
        relay_port: u16,
        reason: String,
        #[serde(default, skip_serializing_if = "is_false")]
        same_account: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_auth_token: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct RelayHandshake {
    pub role: RelayRole,
    pub session_token: String,
}

impl RelayHandshake {
    pub fn parse(buf: &[u8; RELAY_HANDSHAKE_LEN]) -> Option<Self> {
        if buf[0..4] != RELAY_MAGIC || buf[4] != RELAY_VERSION {
            return None;
        }
        let role = RelayRole::from_u8(buf[5])?;
        let token = std::str::from_utf8(&buf[8..40]).ok()?.trim().to_string();
        if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self {
            role,
            session_token: token,
        })
    }

    pub fn encode(&self) -> [u8; RELAY_HANDSHAKE_LEN] {
        let mut out = [0u8; RELAY_HANDSHAKE_LEN];
        out[0..4].copy_from_slice(&RELAY_MAGIC);
        out[4] = RELAY_VERSION;
        out[5] = self.role as u8;
        let bytes = self.session_token.as_bytes();
        let copy_len = bytes.len().min(32);
        out[8..8 + copy_len].copy_from_slice(&bytes[..copy_len]);
        out
    }
}
