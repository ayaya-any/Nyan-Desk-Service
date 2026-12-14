use nyan_desk_service::accounts::SessionScope;
use nyan_desk_service::config::ServerConfig;
use nyan_desk_service::protocol::{
    ClientSignal, NatType, RelayHandshake, RelayRole, ServerSignal, StunProbeResponse,
    RELAY_RESPONSE_ERR_EXPIRED, RELAY_RESPONSE_OK, STUN_MAGIC,
};
use nyan_desk_service::{start_service, RunningService};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

fn test_config() -> ServerConfig {
    ServerConfig {
        bind_addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
        signal_port: 0,
        stun_primary_port: 0,
        stun_secondary_port: 0,
        relay_port: 0,
        metrics_bind: "127.0.0.1:0".to_string(),
        ..ServerConfig::default()
    }
}

fn issue_member_client_token(svc: &RunningService, username: &str) -> String {
    let acc = svc
        .state
        .accounts
        .create_member(username, Some(username), "MemberPass123", true)
        .unwrap();
    svc.state.accounts.issue_session(&acc.id, SessionScope::Client)
}

async fn send_signal(stream: &mut TcpStream, msg: &ClientSignal) {
    let body = serde_json::to_vec(msg).unwrap();
    stream
        .write_all(&(body.len() as u32).to_be_bytes())
        .await
        .unwrap();
    stream.write_all(&body).await.unwrap();
    stream.flush().await.unwrap();
}

async fn recv_signal(stream: &mut TcpStream) -> ServerSignal {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await.unwrap();
    let len = u32::from_be_bytes(len_buf) as usize;
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

async fn stun_probe(sock: &UdpSocket, server: SocketAddr, tx_id: u64) -> StunProbeResponse {
    let mut req = [0u8; 12];
    req[0..4].copy_from_slice(&STUN_MAGIC);
    req[4..12].copy_from_slice(&tx_id.to_be_bytes());
    sock.send_to(&req, server).await.unwrap();

    let mut resp_buf = [0u8; 512];
    let (n, _) = sock.recv_from(&mut resp_buf).await.unwrap();
    assert!(n > 4);
    assert_eq!(&resp_buf[0..4], &STUN_MAGIC);
    serde_json::from_slice(&resp_buf[4..n]).unwrap()
}

#[tokio::test]
async fn test_dual_port_stun_and_nat_detection() {
    let svc = start_service(test_config()).await.unwrap();
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let local_port = sock.local_addr().unwrap().port();

    let r1 = stun_probe(&sock, svc.stun_primary_addr, 1001).await;
    let r2 = stun_probe(&sock, svc.stun_secondary_addr.unwrap(), 1002).await;

    assert_eq!(r1.tx_id, 1001);
    assert_eq!(r2.tx_id, 1002);
    assert_eq!(r1.public_port, local_port);
    assert_eq!(r2.public_port, local_port);
    assert_eq!(r1.public_ip, "127.0.0.1");
    assert_ne!(r1.server_port, r2.server_port);

    svc.shutdown().await;
}

#[tokio::test]
async fn test_mandatory_member_login_and_peer_query() {
    let svc = start_service(test_config()).await.unwrap();
    svc.state
        .accounts
        .create_member("alice", Some("Alice"), "AlicePass123", true)
        .unwrap();

    let mut s = TcpStream::connect(svc.signal_addr).await.unwrap();

    // 1. Anonymous register without account_token MUST be rejected
    send_signal(
        &mut s,
        &ClientSignal::Register {
            device_id: "123456789".into(),
            host_name: "PC-A".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 50000,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: None,
        },
    )
    .await;
    match recv_signal(&mut s).await {
        ServerSignal::RegisterAck {
            ok,
            error,
            account_invalid,
            ..
        } => {
            assert!(!ok);
            assert!(!account_invalid);
            assert!(error.unwrap_or_default().contains("登录"));
        }
        other => panic!("Unexpected: {other:?}"),
    }

    // 2. Invalid token MUST be rejected with account_invalid = true
    send_signal(
        &mut s,
        &ClientSignal::Register {
            device_id: "123456789".into(),
            host_name: "PC-A".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 50000,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some("invalid-token".into()),
        },
    )
    .await;
    match recv_signal(&mut s).await {
        ServerSignal::RegisterAck {
            ok,
            account_invalid,
            ..
        } => {
            assert!(!ok);
            assert!(account_invalid);
        }
        other => panic!("Unexpected: {other:?}"),
    }

    // 3. Log in as member alice, then register and query peer
    send_signal(
        &mut s,
        &ClientSignal::AccountLogin {
            username: "alice".into(),
            password: "AlicePass123".into(),
        },
    )
    .await;
    let tok = match recv_signal(&mut s).await {
        ServerSignal::AccountLoginAck {
            ok, session_token, ..
        } => {
            assert!(ok);
            session_token.unwrap()
        }
        other => panic!("Unexpected: {other:?}"),
    };

    send_signal(
        &mut s,
        &ClientSignal::Register {
            device_id: "123 456 789".into(),
            host_name: "PC-A".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 50000,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok),
        },
    )
    .await;
    match recv_signal(&mut s).await {
        ServerSignal::RegisterAck {
            ok,
            relay_port,
            account_username,
            ..
        } => {
            assert!(ok);
            assert_eq!(relay_port, svc.relay_addr.port());
            assert_eq!(account_username.as_deref(), Some("alice"));
        }
        other => panic!("Unexpected: {other:?}"),
    }

    send_signal(
        &mut s,
        &ClientSignal::QueryPeer {
            target_device_id: "123456789".into(),
        },
    )
    .await;
    match recv_signal(&mut s).await {
        ServerSignal::PeerInfo {
            online,
            host_enabled,
            host_name,
            ..
        } => {
            assert!(online);
            assert!(host_enabled);
            assert_eq!(host_name.as_deref(), Some("PC-A"));
        }
        other => panic!("Unexpected: {other:?}"),
    }

    svc.shutdown().await;
}

#[tokio::test]
async fn test_p2p_hole_punch_coordination_and_udp_exchange() {
    let svc = start_service(test_config()).await.unwrap();
    let tok_host = issue_member_client_token(&svc, "p2p_host");
    let tok_client = issue_member_client_token(&svc, "p2p_client");

    let host_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let client_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();

    let host_stun = stun_probe(&host_udp, svc.stun_primary_addr, 1).await;
    let client_stun = stun_probe(&client_udp, svc.stun_primary_addr, 2).await;

    let mut host_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut client_sig = TcpStream::connect(svc.signal_addr).await.unwrap();

    send_signal(
        &mut host_sig,
        &ClientSignal::Register {
            device_id: "111222333".into(),
            host_name: "HostPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: host_udp.local_addr().unwrap().port(),
            public_udp_addr: Some(format!("{}:{}", host_stun.public_ip, host_stun.public_port)),
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok_host),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut host_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut client_sig,
        &ClientSignal::Register {
            device_id: "999888777".into(),
            host_name: "ClientPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: client_udp.local_addr().unwrap().port(),
            public_udp_addr: Some(format!(
                "{}:{}",
                client_stun.public_ip, client_stun.public_port
            )),
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok_client),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut client_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    // Client requests P2P connection to Host
    send_signal(
        &mut client_sig,
        &ClientSignal::ConnectRequest {
            target_device_id: "111222333".into(),
            client_name: "ClientPC".into(),
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: client_udp.local_addr().unwrap().port(),
            public_udp_addr: Some(format!(
                "{}:{}",
                client_stun.public_ip, client_stun.public_port
            )),
            nat_type: NatType::OpenOrCone,
            prefer_p2p: true,
        },
    )
    .await;

    let (host_token, host_target) = match recv_signal(&mut host_sig).await {
        ServerSignal::PunchCoordinate {
            session_token,
            role,
            peer_public_udp_addr,
            ..
        } => {
            assert_eq!(role, "host");
            (session_token, peer_public_udp_addr.unwrap())
        }
        other => panic!("Host expected PunchCoordinate, got {other:?}"),
    };

    let (client_token, client_target) = match recv_signal(&mut client_sig).await {
        ServerSignal::PunchCoordinate {
            session_token,
            role,
            peer_public_udp_addr,
            ..
        } => {
            assert_eq!(role, "client");
            (session_token, peer_public_udp_addr.unwrap())
        }
        other => panic!("Client expected PunchCoordinate, got {other:?}"),
    };

    assert_eq!(host_token, client_token);

    // Direct UDP hole-punch exchange between Host and Client!
    host_udp.send_to(b"PUNCH_FROM_HOST", &host_target).await.unwrap();
    client_udp
        .send_to(b"PUNCH_FROM_CLIENT", &client_target)
        .await
        .unwrap();

    let mut b1 = [0u8; 64];
    let mut b2 = [0u8; 64];
    let (n1, _) = client_udp.recv_from(&mut b1).await.unwrap();
    let (n2, _) = host_udp.recv_from(&mut b2).await.unwrap();
    assert_eq!(&b1[..n1], b"PUNCH_FROM_HOST");
    assert_eq!(&b2[..n2], b"PUNCH_FROM_CLIENT");

    send_signal(
        &mut client_sig,
        &ClientSignal::PunchResult {
            session_token: client_token,
            succeeded: true,
        },
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let snap = svc.state.snapshot();
    assert_eq!(snap.total_punch_attempts, 1);
    assert_eq!(snap.total_punch_successes, 1);
    assert_eq!(snap.pending_rooms, 0);

    svc.shutdown().await;
}

#[tokio::test]
async fn test_relay_fallback_full_duplex_and_metrics_http() {
    let svc = start_service(test_config()).await.unwrap();
    let tok_h = issue_member_client_token(&svc, "sym_host");
    let tok_c = issue_member_client_token(&svc, "sym_client");

    let mut host_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut client_sig = TcpStream::connect(svc.signal_addr).await.unwrap();

    // Both symmetric NAT -> service routes directly to TCP Relay!
    send_signal(
        &mut host_sig,
        &ClientSignal::Register {
            device_id: "555666777".into(),
            host_name: "SymHost".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 40001,
            public_udp_addr: Some("127.0.0.1:40001".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok_h),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut host_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut client_sig,
        &ClientSignal::Register {
            device_id: "777666555".into(),
            host_name: "SymClient".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 40002,
            public_udp_addr: Some("127.0.0.1:40002".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok_c),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut client_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut client_sig,
        &ClientSignal::ConnectRequest {
            target_device_id: "555666777".into(),
            client_name: "SymClient".into(),
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 40002,
            public_udp_addr: Some("127.0.0.1:40002".into()),
            nat_type: NatType::Symmetric,
            prefer_p2p: true,
        },
    )
    .await;

    let token_h = match recv_signal(&mut host_sig).await {
        ServerSignal::RelayReady {
            session_token,
            role,
            ..
        } => {
            assert_eq!(role, "host");
            session_token
        }
        other => panic!("Expected RelayReady for host, got {other:?}"),
    };
    let token_c = match recv_signal(&mut client_sig).await {
        ServerSignal::RelayReady {
            session_token,
            role,
            ..
        } => {
            assert_eq!(role, "client");
            session_token
        }
        other => panic!("Expected RelayReady for client, got {other:?}"),
    };
    assert_eq!(token_h, token_c);

    // Verify unknown token is rejected cleanly on relay port
    {
        let mut bad = TcpStream::connect(svc.relay_addr).await.unwrap();
        let bad_hs = RelayHandshake {
            role: RelayRole::Client,
            session_token: "0123456789abcdef0123456789abcdef".into(),
        };
        bad.write_all(&bad_hs.encode()).await.unwrap();
        let mut ack = [0u8; 4];
        bad.read_exact(&mut ack).await.unwrap();
        assert_eq!(ack, RELAY_RESPONSE_ERR_EXPIRED);
    }

    // Connect both Host & Client to TCP Relay port
    let mut host_relay = TcpStream::connect(svc.relay_addr).await.unwrap();
    let mut client_relay = TcpStream::connect(svc.relay_addr).await.unwrap();

    host_relay
        .write_all(
            &RelayHandshake {
                role: RelayRole::Host,
                session_token: token_h.clone(),
            }
            .encode(),
        )
        .await
        .unwrap();
    client_relay
        .write_all(
            &RelayHandshake {
                role: RelayRole::Client,
                session_token: token_c.clone(),
            }
            .encode(),
        )
        .await
        .unwrap();

    let mut ack_h = [0u8; 4];
    let mut ack_c = [0u8; 4];
    host_relay.read_exact(&mut ack_h).await.unwrap();
    client_relay.read_exact(&mut ack_c).await.unwrap();
    assert_eq!(ack_h, RELAY_RESPONSE_OK);
    assert_eq!(ack_c, RELAY_RESPONSE_OK);

    // Full-duplex 128 KB encrypted-opaque payload test
    let payload_c2h: Vec<u8> = (0..(128 * 1024)).map(|i| (i % 251) as u8).collect();
    let payload_h2c: Vec<u8> = (0..(128 * 1024)).map(|i| ((i * 7) % 251) as u8).collect();

    let c2h_expected = payload_c2h.clone();
    let h2c_expected = payload_h2c.clone();

    let (mut hr, mut hw) = host_relay.into_split();
    let (mut cr, mut cw) = client_relay.into_split();

    let t1 = tokio::spawn(async move {
        cw.write_all(&payload_c2h).await.unwrap();
        cw.shutdown().await.unwrap();
    });
    let t2 = tokio::spawn(async move {
        hw.write_all(&payload_h2c).await.unwrap();
        hw.shutdown().await.unwrap();
    });

    let mut got_at_host = Vec::new();
    let mut got_at_client = Vec::new();
    let (r1, r2) = tokio::join!(
        hr.read_to_end(&mut got_at_host),
        cr.read_to_end(&mut got_at_client)
    );
    r1.unwrap();
    r2.unwrap();
    t1.await.unwrap();
    t2.await.unwrap();

    assert_eq!(got_at_host, c2h_expected);
    assert_eq!(got_at_client, h2c_expected);

    // Verify HTTP /stats endpoint
    let (status, _, body) =
        http_request(svc.metrics_addr.unwrap(), "GET", "/stats", None, None).await;
    assert!(status.contains("200 OK"), "status={status}");
    assert!(body.contains("\"total_relay_sessions\": 1"));
    assert!(body.contains("\"total_relayed_bytes\": 262144"));

    svc.shutdown().await;
}

async fn http_request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    bearer_token: Option<&str>,
    json_body: Option<&str>,
) -> (String, String, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if let Some(tok) = bearer_token {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if let Some(body) = json_body {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
        req.push_str("\r\n");
        req.push_str(body);
    } else {
        req.push_str("\r\n");
    }
    stream.write_all(req.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.lines().next().unwrap_or("").to_string();
    (status, head.to_string(), body.to_string())
}

#[tokio::test]
async fn test_admin_embedded_m3_spa_and_auth_token() {
    let mut cfg = test_config();
    cfg.admin_token = "super-secret-admin".to_string();
    let svc = start_service(cfg).await.unwrap();
    let addr = svc.metrics_addr.unwrap();

    // 1. Embedded React Material 3 SPA index served at /
    let (status, headers, body) = http_request(addr, "GET", "/", None, None).await;
    assert!(status.contains("200 OK"), "status={status}");
    assert!(headers.to_lowercase().contains("text/html"));
    assert!(body.contains("Material 3"));

    // 2. Unknown /api/* path must return 404 (not SPA fallback)
    let (status_404, _, _) = http_request(addr, "GET", "/api/does-not-exist", None, None).await;
    assert!(status_404.contains("404"), "status={status_404}");

    // 3. Auth status & unauthorized rejection
    let (st_auth, _, body_auth) =
        http_request(addr, "GET", "/api/admin/auth/status", None, None).await;
    assert!(st_auth.contains("200 OK"));
    let auth_json: serde_json::Value = serde_json::from_str(&body_auth).unwrap();
    assert_eq!(auth_json["auth_required"], true);
    assert_eq!(auth_json["authenticated"], false);

    let (st_unauth, _, _) = http_request(addr, "GET", "/api/admin/overview", None, None).await;
    assert!(st_unauth.contains("401"), "expected 401, got {st_unauth}");

    // 4. Login verification
    let (st_bad_login, _, _) = http_request(
        addr,
        "POST",
        "/api/admin/auth/login",
        None,
        Some(r#"{"token":"wrong-token"}"#),
    )
    .await;
    assert!(st_bad_login.contains("401"));

    let (st_ok_login, _, _) = http_request(
        addr,
        "POST",
        "/api/admin/auth/login",
        None,
        Some(r#"{"token":"super-secret-admin"}"#),
    )
    .await;
    assert!(st_ok_login.contains("200 OK"));

    // 5. Authorized overview returns full JSON payload
    let (st_ov, _, body_ov) = http_request(
        addr,
        "GET",
        "/api/admin/overview",
        Some("super-secret-admin"),
        None,
    )
    .await;
    assert!(st_ov.contains("200 OK"));
    let ov: serde_json::Value = serde_json::from_str(&body_ov).unwrap();
    assert_eq!(ov["server"]["admin_auth_enabled"], true);
    assert_eq!(ov["server"]["signal_port"], svc.signal_addr.port());
    assert_eq!(ov["server"]["relay_port"], svc.relay_addr.port());

    svc.shutdown().await;
}

#[tokio::test]
async fn test_admin_peer_kick_and_acl_block_unblock() {
    let svc = start_service(test_config()).await.unwrap();
    let addr = svc.metrics_addr.unwrap();
    let tok = issue_member_client_token(&svc, "acl_user");

    // Register a peer
    let mut peer_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut peer_sig,
        &ClientSignal::Register {
            device_id: "314159265".into(),
            host_name: "ManagedPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 41234,
            public_udp_addr: Some("127.0.0.1:41234".into()),
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok.clone()),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut peer_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    // Confirm peer shows up in /api/admin/peers
    let (_, _, peers_body) = http_request(addr, "GET", "/api/admin/peers", None, None).await;
    assert!(peers_body.contains("314159265"));
    assert!(peers_body.contains("ManagedPC"));

    // Kick peer via Admin API
    let (st_kick, _, body_kick) =
        http_request(addr, "POST", "/api/admin/peers/314159265/kick", None, None).await;
    assert!(st_kick.contains("200 OK"));
    assert!(body_kick.contains("\"ok\":true"));

    // Peer's TCP signaling socket should observe EOF promptly
    let mut eof_buf = [0u8; 8];
    let read_res = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        peer_sig.read(&mut eof_buf),
    )
    .await
    .unwrap();
    assert_eq!(read_res.unwrap(), 0, "kicked peer stream should close");
    assert_eq!(svc.state.peers.len(), 0);

    // Block device via ACL API
    let (st_blk, _, _) = http_request(
        addr,
        "POST",
        "/api/admin/acl/block",
        None,
        Some(r#"{"kind":"device","value":"314 159 265"}"#),
    )
    .await;
    assert!(st_blk.contains("200 OK"));

    // Re-registering blocked device must be rejected
    let mut blocked_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut blocked_sig,
        &ClientSignal::Register {
            device_id: "314159265".into(),
            host_name: "ManagedPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 41234,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok.clone()),
        },
    )
    .await;
    match recv_signal(&mut blocked_sig).await {
        ServerSignal::RegisterAck { ok, error, .. } => {
            assert!(!ok);
            assert!(error.unwrap_or_default().contains("封禁"));
        }
        other => panic!("Unexpected: {other:?}"),
    }

    // Unblock device and confirm registration works again
    let (st_unblk, _, _) = http_request(
        addr,
        "POST",
        "/api/admin/acl/unblock",
        None,
        Some(r#"{"kind":"device","value":"314159265"}"#),
    )
    .await;
    assert!(st_unblk.contains("200 OK"));

    let mut unblocked_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut unblocked_sig,
        &ClientSignal::Register {
            device_id: "314159265".into(),
            host_name: "ManagedPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 41234,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut unblocked_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    svc.shutdown().await;
}

#[tokio::test]
async fn test_admin_live_relay_kick_and_runtime_config_hot_reload() {
    let svc = start_service(test_config()).await.unwrap();
    let addr = svc.metrics_addr.unwrap();
    let tok_h = issue_member_client_token(&svc, "relay_host");
    let tok_c = issue_member_client_token(&svc, "relay_client");

    // 1. Hot-reload runtime config via PUT /api/admin/config
    let (st_put, _, body_put) = http_request(
        addr,
        "PUT",
        "/api/admin/config",
        None,
        Some(r#"{"max_relay_sessions":64,"relay_idle_timeout_secs":180,"punch_timeout_ms":4200}"#),
    )
    .await;
    assert!(st_put.contains("200 OK"));
    let cfg_json: serde_json::Value = serde_json::from_str(&body_put).unwrap();
    assert_eq!(cfg_json["max_relay_sessions"], 64);
    assert_eq!(cfg_json["relay_idle_timeout_secs"], 180);
    assert_eq!(cfg_json["punch_timeout_ms"], 4200);

    // 2. Establish an active relay bridge and force-kick it via Admin API
    let mut host_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut client_sig = TcpStream::connect(svc.signal_addr).await.unwrap();

    send_signal(
        &mut host_sig,
        &ClientSignal::Register {
            device_id: "222333444".into(),
            host_name: "RelayHost".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 43001,
            public_udp_addr: Some("127.0.0.1:43001".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok_h),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut host_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut client_sig,
        &ClientSignal::Register {
            device_id: "444333222".into(),
            host_name: "RelayClient".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 43002,
            public_udp_addr: Some("127.0.0.1:43002".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok_c),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut client_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut client_sig,
        &ClientSignal::ConnectRequest {
            target_device_id: "222333444".into(),
            client_name: "RelayClient".into(),
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 43002,
            public_udp_addr: Some("127.0.0.1:43002".into()),
            nat_type: NatType::Symmetric,
            prefer_p2p: false,
        },
    )
    .await;

    let token = match recv_signal(&mut host_sig).await {
        ServerSignal::RelayReady { session_token, .. } => session_token,
        other => panic!("Unexpected: {other:?}"),
    };
    let _ = recv_signal(&mut client_sig).await;

    let mut host_relay = TcpStream::connect(svc.relay_addr).await.unwrap();
    let mut client_relay = TcpStream::connect(svc.relay_addr).await.unwrap();
    host_relay
        .write_all(
            &RelayHandshake {
                role: RelayRole::Host,
                session_token: token.clone(),
            }
            .encode(),
        )
        .await
        .unwrap();
    client_relay
        .write_all(
            &RelayHandshake {
                role: RelayRole::Client,
                session_token: token.clone(),
            }
            .encode(),
        )
        .await
        .unwrap();

    let mut ack = [0u8; 4];
    host_relay.read_exact(&mut ack).await.unwrap();
    assert_eq!(ack, RELAY_RESPONSE_OK);
    client_relay.read_exact(&mut ack).await.unwrap();
    assert_eq!(ack, RELAY_RESPONSE_OK);

    // Send a small chunk so the relay is active and visible in /api/admin/relays
    client_relay.write_all(b"hello-relay-admin").await.unwrap();
    let mut echo_buf = [0u8; 17];
    host_relay.read_exact(&mut echo_buf).await.unwrap();
    assert_eq!(&echo_buf, b"hello-relay-admin");

    let (st_relays, _, body_relays) =
        http_request(addr, "GET", "/api/admin/relays", None, None).await;
    assert!(st_relays.contains("200 OK"));
    assert!(body_relays.contains(&token));
    assert!(body_relays.contains("RelayHost"));

    // Kick the active relay via Admin API
    let kick_path = format!("/api/admin/relays/{token}/kick");
    let (st_kick, _, body_kick) = http_request(addr, "POST", &kick_path, None, None).await;
    assert!(st_kick.contains("200 OK"));
    assert!(body_kick.contains("\"ok\":true"));

    // Both relay endpoints should observe EOF promptly
    let mut buf = [0u8; 8];
    let r = tokio::time::timeout(std::time::Duration::from_secs(2), host_relay.read(&mut buf))
        .await
        .unwrap();
    assert_eq!(r.unwrap(), 0, "kicked relay host socket should close");

    svc.shutdown().await;
}

#[tokio::test]
async fn test_ipv6_global_p2p_priority_even_under_symmetric_nat() {
    let svc = start_service(test_config()).await.unwrap();
    let tok_h = issue_member_client_token(&svc, "v6_host");
    let tok_c = issue_member_client_token(&svc, "v6_client");

    let mut host_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut client_sig = TcpStream::connect(svc.signal_addr).await.unwrap();

    // Both peers report Symmetric IPv4 NAT, BUT both have global unicast IPv6 (2000::/3)!
    send_signal(
        &mut host_sig,
        &ClientSignal::Register {
            device_id: "811111111".into(),
            host_name: "IPv6Host".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["192.168.1.10".into(), "240e:390:1234::10".into()],
            udp_local_port: 51001,
            public_udp_addr: Some("1.2.3.4:51001".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok_h),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut host_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut client_sig,
        &ClientSignal::Register {
            device_id: "822222222".into(),
            host_name: "IPv6Client".into(),
            host_enabled: false,
            tcp_listen_port: 0,
            local_ips: vec!["10.0.0.20".into(), "240e:390:5678::20".into()],
            udp_local_port: 51002,
            public_udp_addr: Some("5.6.7.8:51002".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok_c),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut client_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut client_sig,
        &ClientSignal::ConnectRequest {
            target_device_id: "811111111".into(),
            client_name: "IPv6Client".into(),
            local_ips: vec!["10.0.0.20".into(), "240e:390:5678::20".into()],
            udp_local_port: 51002,
            public_udp_addr: Some("5.6.7.8:51002".into()),
            nat_type: NatType::Symmetric,
            prefer_p2p: true,
        },
    )
    .await;

    // Must prioritize P2P PunchCoordinate with bracketed IPv6 FIRST!
    match recv_signal(&mut client_sig).await {
        ServerSignal::PunchCoordinate {
            peer_local_udp_addrs,
            ..
        } => {
            assert_eq!(
                peer_local_udp_addrs.first().map(String::as_str),
                Some("[240e:390:1234::10]:51001")
            );
            assert!(peer_local_udp_addrs.contains(&"192.168.1.10:51001".to_string()));
        }
        other => panic!("Expected PunchCoordinate with IPv6 first, got {other:?}"),
    }

    match recv_signal(&mut host_sig).await {
        ServerSignal::PunchCoordinate {
            peer_local_udp_addrs,
            ..
        } => {
            assert_eq!(
                peer_local_udp_addrs.first().map(String::as_str),
                Some("[240e:390:5678::20]:51002")
            );
        }
        other => panic!("Expected PunchCoordinate for host, got {other:?}"),
    }

    svc.shutdown().await;
}

#[tokio::test]
async fn test_tls_self_signed_signaling_and_https_admin() {
    let mut cfg = test_config();
    cfg.tls_self_signed = true;
    let svc = start_service(cfg).await.unwrap();
    let tok = issue_member_client_token(&svc, "tls_member");
    assert!(svc.tls_fingerprint.as_ref().is_some_and(|s| s.len() > 20));
    let cert_der = svc.tls_cert_der.clone().expect("self-signed cert DER");

    let mut root_store = rustls::RootCertStore::empty();
    root_store
        .add(rustls::pki_types::CertificateDer::from(cert_der))
        .unwrap();
    let client_cfg = rustls::ClientConfig::builder()
        .with_root_certificates(root_store)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(std::sync::Arc::new(client_cfg));
    let server_name = rustls::pki_types::ServerName::try_from("localhost").unwrap();

    // 1. Signaling over TLS 1.3 (authenticated member)
    let raw_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut tls_sig = connector.connect(server_name.clone(), raw_sig).await.unwrap();
    let reg_body = serde_json::to_vec(&ClientSignal::Register {
        device_id: "901902903".into(),
        host_name: "TlsClient".into(),
        host_enabled: false,
        tcp_listen_port: 0,
        local_ips: vec!["127.0.0.1".into()],
        udp_local_port: 0,
        public_udp_addr: None,
        nat_type: NatType::Unknown,
        account_token: Some(tok),
    })
    .unwrap();
    tls_sig
        .write_all(&(reg_body.len() as u32).to_be_bytes())
        .await
        .unwrap();
    tls_sig.write_all(&reg_body).await.unwrap();
    tls_sig.flush().await.unwrap();

    let mut len_buf = [0u8; 4];
    tls_sig.read_exact(&mut len_buf).await.unwrap();
    let mut ack_buf = vec![0u8; u32::from_be_bytes(len_buf) as usize];
    tls_sig.read_exact(&mut ack_buf).await.unwrap();
    let ack: ServerSignal = serde_json::from_slice(&ack_buf).unwrap();
    assert!(matches!(ack, ServerSignal::RegisterAck { ok: true, .. }));

    // 2. Admin Console HTTPS /api/admin/overview
    let raw_admin = TcpStream::connect(svc.metrics_addr.unwrap()).await.unwrap();
    let mut tls_admin = connector.connect(server_name, raw_admin).await.unwrap();
    tls_admin
        .write_all(b"GET /api/admin/overview HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    tls_admin.flush().await.unwrap();
    let mut raw_resp = Vec::new();
    tls_admin.read_to_end(&mut raw_resp).await.unwrap();
    let resp_str = String::from_utf8_lossy(&raw_resp);
    assert!(resp_str.contains("200 OK"), "resp={resp_str}");
    assert!(resp_str.contains("\"tls_enabled\":true"));

    svc.shutdown().await;
}

#[tokio::test]
async fn test_accounts_roles_client_login_and_rbac_isolation() {
    let temp_db = std::env::temp_dir().join(format!(
        "nyan_test_accounts_{}.db",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut cfg = test_config();
    cfg.database_path = temp_db.to_string_lossy().into_owned();
    let svc = start_service(cfg.clone()).await.unwrap();
    let addr = svc.metrics_addr.unwrap();

    // 1. Before setup: setup_required = true
    let (st, _, body) = http_request(addr, "GET", "/api/admin/auth/status", None, None).await;
    assert!(st.contains("200 OK"));
    let status_json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(status_json["setup_required"], true);

    // 2. Setup initial admin account
    let (st_setup, _, body_setup) = http_request(
        addr,
        "POST",
        "/api/admin/auth/setup",
        None,
        Some(r#"{"username":"rootadmin","display_name":"主管理员","password":"AdminPass123"}"#),
    )
    .await;
    assert!(st_setup.contains("200 OK"), "setup={st_setup} {body_setup}");
    let setup_json: serde_json::Value = serde_json::from_str(&body_setup).unwrap();
    let admin_web_token = setup_json["token"].as_str().unwrap().to_string();
    assert_eq!(setup_json["user"]["role"], "admin");

    // Second setup attempt must be rejected (409)
    let (st_dup, _, _) = http_request(
        addr,
        "POST",
        "/api/admin/auth/setup",
        None,
        Some(r#"{"username":"other","password":"Password123"}"#),
    )
    .await;
    assert!(st_dup.contains("409"), "expected 409, got {st_dup}");

    // Unauthenticated overview must now return 401
    let (st_401, _, _) = http_request(addr, "GET", "/api/admin/overview", None, None).await;
    assert!(st_401.contains("401"));

    // 3. Admin creates two normal member accounts: alice and bob
    let (st_c1, _, body_c1) = http_request(
        addr,
        "POST",
        "/api/admin/accounts",
        Some(&admin_web_token),
        Some(r#"{"username":"alice","display_name":"爱丽丝","password":"AlicePass123","enabled":true}"#),
    )
    .await;
    assert!(st_c1.contains("201"), "create alice={st_c1} {body_c1}");
    let alice_id = serde_json::from_str::<serde_json::Value>(&body_c1).unwrap()["account"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (st_c2, _, body_c2) = http_request(
        addr,
        "POST",
        "/api/admin/accounts",
        Some(&admin_web_token),
        Some(r#"{"username":"bob","display_name":"鲍勃","password":"BobPass123","enabled":true}"#),
    )
    .await;
    assert!(st_c2.contains("201"), "create bob={st_c2} {body_c2}");

    // 4. Admin tries to log in to Client via Signaling -> MUST BE REJECTED!
    let mut admin_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut admin_sig,
        &ClientSignal::AccountLogin {
            username: "rootadmin".into(),
            password: "AdminPass123".into(),
        },
    )
    .await;
    match recv_signal(&mut admin_sig).await {
        ServerSignal::AccountLoginAck { ok, error, .. } => {
            assert!(!ok);
            assert!(error.unwrap_or_default().contains("管理员"));
        }
        other => panic!("Expected rejected AccountLoginAck for admin, got {other:?}"),
    }

    // 5. Anonymous registration is ALWAYS rejected (login is mandatory for relay)
    let mut anon_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut anon_sig,
        &ClientSignal::Register {
            device_id: "100200300".into(),
            host_name: "AnonPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 40100,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: None,
        },
    )
    .await;
    match recv_signal(&mut anon_sig).await {
        ServerSignal::RegisterAck { ok, error, .. } => {
            assert!(!ok);
            assert!(error.unwrap_or_default().contains("登录"));
        }
        other => panic!("Expected RegisterAck failure for anon, got {other:?}"),
    }

    // 6. Member alice logs in to client -> succeeds, then registers device
    let mut alice_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut alice_sig,
        &ClientSignal::AccountLogin {
            username: "alice".into(),
            password: "AlicePass123".into(),
        },
    )
    .await;
    let alice_client_token = match recv_signal(&mut alice_sig).await {
        ServerSignal::AccountLoginAck {
            ok,
            session_token,
            username,
            ..
        } => {
            assert!(ok);
            assert_eq!(username.as_deref(), Some("alice"));
            session_token.unwrap()
        }
        other => panic!("Expected ok AccountLoginAck for alice, got {other:?}"),
    };

    // Client session token MUST NOT work on Web Admin API
    let (st_scope, _, _) = http_request(
        addr,
        "GET",
        "/api/admin/overview",
        Some(&alice_client_token),
        None,
    )
    .await;
    assert!(st_scope.contains("401"), "client token should not access web api");

    send_signal(
        &mut alice_sig,
        &ClientSignal::Register {
            device_id: "200300400".into(),
            host_name: "Alice-Laptop".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 40200,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(alice_client_token.clone()),
        },
    )
    .await;
    match recv_signal(&mut alice_sig).await {
        ServerSignal::RegisterAck {
            ok,
            account_username,
            ..
        } => {
            assert!(ok);
            assert_eq!(account_username.as_deref(), Some("alice"));
        }
        other => panic!("Expected ok RegisterAck for alice, got {other:?}"),
    }

    // Member bob logs in and registers his device
    let mut bob_sig = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut bob_sig,
        &ClientSignal::AccountLogin {
            username: "bob".into(),
            password: "BobPass123".into(),
        },
    )
    .await;
    let bob_client_token = match recv_signal(&mut bob_sig).await {
        ServerSignal::AccountLoginAck {
            ok, session_token, ..
        } => {
            assert!(ok);
            session_token.unwrap()
        }
        other => panic!("Unexpected: {other:?}"),
    };
    send_signal(
        &mut bob_sig,
        &ClientSignal::Register {
            device_id: "300400500".into(),
            host_name: "Bob-Desktop".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 40300,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(bob_client_token),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut bob_sig).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    // 7. Member alice logs in to Web Management Page -> gets Member workbench isolation
    let (st_ml, _, body_ml) = http_request(
        addr,
        "POST",
        "/api/admin/auth/login",
        None,
        Some(r#"{"username":"alice","password":"AlicePass123"}"#),
    )
    .await;
    assert!(st_ml.contains("200 OK"));
    let ml_json: serde_json::Value = serde_json::from_str(&body_ml).unwrap();
    assert_eq!(ml_json["user"]["role"], "member");
    let alice_web_token = ml_json["token"].as_str().unwrap().to_string();

    // Alice's overview only contains Alice-Laptop, NEVER Bob-Desktop
    let (st_aov, _, body_aov) = http_request(
        addr,
        "GET",
        "/api/admin/overview",
        Some(&alice_web_token),
        None,
    )
    .await;
    assert!(st_aov.contains("200 OK"));
    assert!(body_aov.contains("Alice-Laptop"));
    assert!(!body_aov.contains("Bob-Desktop"));

    // Alice cannot access admin-only endpoints (accounts, config, ACL) -> 403
    let (st_f1, _, _) = http_request(addr, "GET", "/api/admin/accounts", Some(&alice_web_token), None).await;
    let (st_f2, _, _) = http_request(addr, "GET", "/api/admin/config", Some(&alice_web_token), None).await;
    let (st_f3, _, _) = http_request(
        addr,
        "POST",
        "/api/admin/acl/block",
        Some(&alice_web_token),
        Some(r#"{"kind":"device","value":"300400500"}"#),
    )
    .await;
    let (st_f4, _, _) = http_request(
        addr,
        "POST",
        "/api/admin/peers/300400500/kick",
        Some(&alice_web_token),
        None,
    )
    .await;
    assert!(st_f1.contains("403"), "st_f1={st_f1}");
    assert!(st_f2.contains("403"), "st_f2={st_f2}");
    assert!(st_f3.contains("403"), "st_f3={st_f3}");
    assert!(st_f4.contains("403"), "st_f4={st_f4}");

    // 8. Admin disables alice -> immediately kicks Alice-Laptop & invalidates alice_web_token
    let (st_dis, _, _) = http_request(
        addr,
        "PUT",
        &format!("/api/admin/accounts/{alice_id}"),
        Some(&admin_web_token),
        Some(r#"{"enabled":false}"#),
    )
    .await;
    assert!(st_dis.contains("200 OK"), "disable={st_dis}");

    let mut eof_buf = [0u8; 8];
    let kicked_res = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        alice_sig.read(&mut eof_buf),
    )
    .await
    .unwrap();
    assert_eq!(kicked_res.unwrap(), 0, "disabled member client must be disconnected");

    let (st_revoked, _, _) = http_request(
        addr,
        "GET",
        "/api/admin/overview",
        Some(&alice_web_token),
        None,
    )
    .await;
    assert!(st_revoked.contains("401"));

    svc.shutdown().await;

    // 9. Restart service from the same SQLite database -> verify account & session persistence!
    let svc2 = start_service(cfg).await.unwrap();
    let addr2 = svc2.metrics_addr.unwrap();
    let (_, _, body_st2) = http_request(addr2, "GET", "/api/admin/auth/status", None, None).await;
    let st2_json: serde_json::Value = serde_json::from_str(&body_st2).unwrap();
    assert_eq!(st2_json["setup_required"], false);
    assert_eq!(st2_json["account_count"], 3);

    // Admin web session issued before restart MUST still be valid via SQLite!
    let (st_sess_survive, _, _) = http_request(
        addr2,
        "GET",
        "/api/admin/overview",
        Some(&admin_web_token),
        None,
    )
    .await;
    assert!(st_sess_survive.contains("200 OK"));

    let (st_login2, _, _) = http_request(
        addr2,
        "POST",
        "/api/admin/auth/login",
        None,
        Some(r#"{"username":"bob","password":"BobPass123"}"#),
    )
    .await;
    assert!(st_login2.contains("200 OK"));

    svc2.shutdown().await;
    let _ = std::fs::remove_file(&temp_db);
    let _ = std::fs::remove_file(format!("{}-wal", temp_db.display()));
    let _ = std::fs::remove_file(format!("{}-shm", temp_db.display()));
}

#[tokio::test]
async fn test_account_peer_discovery_live_updates_and_isolation() {
    let svc = start_service(test_config()).await.unwrap();
    let tok_alice = issue_member_client_token(&svc, "peer_alice");
    let tok_bob = issue_member_client_token(&svc, "peer_bob");

    // 1. Alice Device A registers (host_enabled = true) -> account_peers is initially empty
    let mut alice_a = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut alice_a,
        &ClientSignal::Register {
            device_id: "601000001".into(),
            host_name: "Alice-Desktop".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 51001,
            public_udp_addr: Some("127.0.0.1:51001".into()),
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok_alice.clone()),
        },
    )
    .await;
    match recv_signal(&mut alice_a).await {
        ServerSignal::RegisterAck {
            ok, account_peers, ..
        } => {
            assert!(ok);
            assert!(account_peers.is_empty());
        }
        other => panic!("Unexpected: {other:?}"),
    }

    // 2. Alice Device B registers (host_enabled = false, e.g., Android controller)
    let mut alice_b = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut alice_b,
        &ClientSignal::Register {
            device_id: "601000002".into(),
            host_name: "Alice-Phone".into(),
            host_enabled: false,
            tcp_listen_port: 0,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 51002,
            public_udp_addr: None,
            nat_type: NatType::Symmetric,
            account_token: Some(tok_alice.clone()),
        },
    )
    .await;
    match recv_signal(&mut alice_b).await {
        ServerSignal::RegisterAck {
            ok, account_peers, ..
        } => {
            assert!(ok);
            assert_eq!(account_peers.len(), 1);
            assert_eq!(account_peers[0].device_id, "601000001");
            assert_eq!(account_peers[0].host_name, "Alice-Desktop");
            assert!(account_peers[0].host_enabled);
        }
        other => panic!("Unexpected: {other:?}"),
    }

    // Device A immediately receives live AccountPeersUpdated containing B (and never A itself)
    match recv_signal(&mut alice_a).await {
        ServerSignal::AccountPeersUpdated { peers } => {
            assert_eq!(peers.len(), 1);
            assert_eq!(peers[0].device_id, "601000002");
            assert!(!peers[0].host_enabled);
        }
        other => panic!("Expected AccountPeersUpdated for Alice A, got {other:?}"),
    }

    // 3. Bob registers Device C under a different account -> must NOT leak to Alice!
    let mut bob_c = TcpStream::connect(svc.signal_addr).await.unwrap();
    send_signal(
        &mut bob_c,
        &ClientSignal::Register {
            device_id: "602000001".into(),
            host_name: "Bob-PC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 51003,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok_bob),
        },
    )
    .await;
    match recv_signal(&mut bob_c).await {
        ServerSignal::RegisterAck {
            ok, account_peers, ..
        } => {
            assert!(ok);
            assert!(account_peers.is_empty(), "Bob must never see Alice's peers");
        }
        other => panic!("Unexpected: {other:?}"),
    }

    // Explicit ListAccountPeers by Alice B still only returns Alice A
    send_signal(&mut alice_b, &ClientSignal::ListAccountPeers).await;
    match recv_signal(&mut alice_b).await {
        ServerSignal::AccountPeersUpdated { peers } => {
            assert_eq!(peers.len(), 1);
            assert_eq!(peers[0].device_id, "601000001");
        }
        other => panic!("Expected AccountPeersUpdated for ListAccountPeers, got {other:?}"),
    }

    // 4. Alice A toggles host_enabled=false via Heartbeat -> Alice B gets live push update
    send_signal(
        &mut alice_a,
        &ClientSignal::Heartbeat {
            host_enabled: false,
            udp_local_port: 51001,
            public_udp_addr: Some("127.0.0.1:51001".into()),
            nat_type: NatType::OpenOrCone,
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut alice_a).await,
        ServerSignal::HeartbeatAck { .. }
    ));
    match recv_signal(&mut alice_b).await {
        ServerSignal::AccountPeersUpdated { peers } => {
            assert_eq!(peers.len(), 1);
            assert_eq!(peers[0].device_id, "601000001");
            assert!(!peers[0].host_enabled);
        }
        other => panic!("Expected live host_enabled push to Alice B, got {other:?}"),
    }

    // 5. Alice A disconnects -> Alice B gets empty peer list update
    drop(alice_a);
    match recv_signal(&mut alice_b).await {
        ServerSignal::AccountPeersUpdated { peers } => {
            assert!(peers.is_empty());
        }
        other => panic!("Expected empty AccountPeersUpdated on disconnect, got {other:?}"),
    }

    svc.shutdown().await;
}

#[tokio::test]
async fn test_same_account_connect_issues_auth_token_across_p2p_and_relay_fallback() {
    let svc = start_service(test_config()).await.unwrap();
    let tok_alice = issue_member_client_token(&svc, "direct_alice");
    let tok_bob = issue_member_client_token(&svc, "direct_bob");

    let mut alice_host = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut alice_client = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut bob_client = TcpStream::connect(svc.signal_addr).await.unwrap();

    send_signal(
        &mut alice_host,
        &ClientSignal::Register {
            device_id: "701000001".into(),
            host_name: "Alice-Host".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 52001,
            public_udp_addr: Some("127.0.0.1:52001".into()),
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok_alice.clone()),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut alice_host).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut alice_client,
        &ClientSignal::Register {
            device_id: "701000002".into(),
            host_name: "Alice-Client".into(),
            host_enabled: false,
            tcp_listen_port: 0,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 52002,
            public_udp_addr: Some("127.0.0.1:52002".into()),
            nat_type: NatType::OpenOrCone,
            account_token: Some(tok_alice),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut alice_client).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));
    // Drain Alice Host's AccountPeersUpdated push
    assert!(matches!(
        recv_signal(&mut alice_host).await,
        ServerSignal::AccountPeersUpdated { .. }
    ));

    // 1. Same-account P2P connect -> both sides receive identical 64-hex account_auth_token
    send_signal(
        &mut alice_client,
        &ClientSignal::ConnectRequest {
            target_device_id: "701000001".into(),
            client_name: "Alice-Client".into(),
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 52002,
            public_udp_addr: Some("127.0.0.1:52002".into()),
            nat_type: NatType::OpenOrCone,
            prefer_p2p: true,
        },
    )
    .await;

    let (sess_tok, host_auth_tok) = match recv_signal(&mut alice_host).await {
        ServerSignal::PunchCoordinate {
            session_token,
            same_account,
            account_auth_token,
            ..
        } => {
            assert!(same_account);
            let tok = account_auth_token.expect("host should receive same-account auth token");
            assert_eq!(tok.len(), 64);
            (session_token, tok)
        }
        other => panic!("Expected PunchCoordinate for host, got {other:?}"),
    };

    match recv_signal(&mut alice_client).await {
        ServerSignal::PunchCoordinate {
            session_token,
            same_account,
            account_auth_token,
            ..
        } => {
            assert_eq!(session_token, sess_tok);
            assert!(same_account);
            assert_eq!(account_auth_token.as_deref(), Some(host_auth_tok.as_str()));
        }
        other => panic!("Expected PunchCoordinate for client, got {other:?}"),
    }

    // 2. Relay fallback MUST preserve same_account & account_auth_token on both sides
    send_signal(
        &mut alice_client,
        &ClientSignal::FallbackToRelay {
            session_token: sess_tok.clone(),
        },
    )
    .await;

    match recv_signal(&mut alice_host).await {
        ServerSignal::RelayReady {
            session_token,
            same_account,
            account_auth_token,
            ..
        } => {
            assert_eq!(session_token, sess_tok);
            assert!(same_account);
            assert_eq!(account_auth_token.as_deref(), Some(host_auth_tok.as_str()));
        }
        other => panic!("Expected RelayReady fallback for host, got {other:?}"),
    }
    match recv_signal(&mut alice_client).await {
        ServerSignal::RelayReady {
            session_token,
            same_account,
            account_auth_token,
            ..
        } => {
            assert_eq!(session_token, sess_tok);
            assert!(same_account);
            assert_eq!(account_auth_token.as_deref(), Some(host_auth_tok.as_str()));
        }
        other => panic!("Expected RelayReady fallback for client, got {other:?}"),
    }

    // 3. Cross-account connect (Bob -> Alice Host) MUST NOT receive same_account or auth token
    send_signal(
        &mut bob_client,
        &ClientSignal::Register {
            device_id: "702000001".into(),
            host_name: "Bob-Client".into(),
            host_enabled: false,
            tcp_listen_port: 0,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 52003,
            public_udp_addr: Some("127.0.0.1:52003".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok_bob),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut bob_client).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut bob_client,
        &ClientSignal::ConnectRequest {
            target_device_id: "701000001".into(),
            client_name: "Bob-Client".into(),
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 52003,
            public_udp_addr: Some("127.0.0.1:52003".into()),
            nat_type: NatType::Symmetric,
            prefer_p2p: false,
        },
    )
    .await;

    match recv_signal(&mut alice_host).await {
        ServerSignal::RelayReady {
            same_account,
            account_auth_token,
            ..
        } => {
            assert!(!same_account);
            assert!(account_auth_token.is_none());
        }
        other => panic!("Expected RelayReady for cross-account host, got {other:?}"),
    }
    match recv_signal(&mut bob_client).await {
        ServerSignal::RelayReady {
            same_account,
            account_auth_token,
            ..
        } => {
            assert!(!same_account);
            assert!(account_auth_token.is_none());
        }
        other => panic!("Expected RelayReady for cross-account client, got {other:?}"),
    }

    svc.shutdown().await;
}

#[tokio::test]
async fn test_toml_config_loading_and_hot_reload_persistence() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let test_dir = std::env::temp_dir().join(format!("nyan_toml_cfg_test_{unique}"));
    std::fs::create_dir_all(&test_dir).unwrap();
    let cfg_path = test_dir.join("config.toml");

    // 1. Write default annotated TOML config template & verify parsing + relative DB resolution
    ServerConfig::write_default_toml(&cfg_path).unwrap();
    let mut cfg = ServerConfig::from_toml_file(&cfg_path).unwrap();
    assert_eq!(cfg.signal_port, 19528);
    assert_eq!(cfg.relay_port, 19530);
    assert_eq!(cfg.max_relay_sessions, 256);
    assert!(cfg.database_path.ends_with("nyan-desk.db"));
    assert!(cfg.config_file_path.is_some());

    // Bind ephemeral ports for testing while keeping config_file_path and SQLite DB in test_dir
    cfg.bind_addr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    cfg.signal_port = 0;
    cfg.stun_primary_port = 0;
    cfg.stun_secondary_port = 0;
    cfg.relay_port = 0;
    cfg.metrics_bind = "127.0.0.1:0".to_string();

    let svc = start_service(cfg).await.unwrap();
    let addr = svc.metrics_addr.unwrap();

    // 2. GET /api/admin/config exposes TOML config path & SQLite engine metadata
    let (st_get, _, body_get) = http_request(addr, "GET", "/api/admin/config", None, None).await;
    assert!(st_get.contains("200 OK"), "get={st_get}");
    let get_json: serde_json::Value = serde_json::from_str(&body_get).unwrap();
    assert!(get_json["config_file_path"]
        .as_str()
        .unwrap_or("")
        .ends_with("config.toml"));
    assert!(get_json["database_engine"]
        .as_str()
        .unwrap_or("")
        .contains("SQLite"));

    // 3. PUT /api/admin/config hot-reloads & persists values back into config.toml
    let (st_put, _, body_put) = http_request(
        addr,
        "PUT",
        "/api/admin/config",
        None,
        Some(r#"{"max_relay_sessions":512,"relay_idle_timeout_secs":240,"peer_ttl_secs":60,"punch_timeout_ms":3600}"#),
    )
    .await;
    assert!(st_put.contains("200 OK"), "put={st_put}");
    let put_json: serde_json::Value = serde_json::from_str(&body_put).unwrap();
    assert_eq!(put_json["persisted_to_config"], true);
    assert_eq!(put_json["max_relay_sessions"], 512);
    assert_eq!(put_json["relay_idle_timeout_secs"], 240);

    svc.shutdown().await;

    // 4. Reload TOML file and verify new values were persisted while comments remain intact
    let raw_toml = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(raw_toml.contains("# Nyan-Desk-Service 配置文件"));
    let reloaded = ServerConfig::from_toml_file(&cfg_path).unwrap();
    assert_eq!(reloaded.max_relay_sessions, 512);
    assert_eq!(reloaded.relay_idle_timeout_secs, 240);
    assert_eq!(reloaded.peer_ttl_secs, 60);
    assert_eq!(reloaded.punch_timeout_ms, 3600);

    // 5. Legacy flat TOML format (including removed relay_max_mbps_per_session) still parses cleanly
    let legacy = ServerConfig::from_toml_str(
        r#"
        bind_addr = "127.0.0.1"
        signal_port = 29528
        relay_port = 29530
        database_path = "legacy.db"
        max_relay_sessions = 128
        relay_max_mbps_per_session = 50
        "#,
    )
    .unwrap();
    assert_eq!(legacy.signal_port, 29528);
    assert_eq!(legacy.relay_port, 29530);
    assert_eq!(legacy.database_path, "legacy.db");
    assert_eq!(legacy.max_relay_sessions, 128);

    let _ = std::fs::remove_dir_all(&test_dir);
}

#[tokio::test]
async fn test_sqlite_persists_sessions_acl_audit_and_migrates_legacy_json() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let test_dir = std::env::temp_dir().join(format!("nyan_sqlite_persist_{unique}"));
    std::fs::create_dir_all(&test_dir).unwrap();
    let db_path = test_dir.join("nyan-desk.db");
    let legacy_json_path = test_dir.join("nyan-accounts.json");

    // 1. Seed a legacy JSON file with one admin and one member
    let salt = "0123456789abcdef0123456789abcdef";
    let admin_dk = hex::encode(nyan_desk_service::accounts::pbkdf2_hmac_sha256(
        b"AdminLegacy123",
        salt.as_bytes(),
        20_000,
    ));
    let member_dk = hex::encode(nyan_desk_service::accounts::pbkdf2_hmac_sha256(
        b"MemberLegacy123",
        salt.as_bytes(),
        20_000,
    ));
    let legacy_json = serde_json::json!({
        "version": 1,
        "accounts": [
            {
                "id": "acc_legacy_admin",
                "username": "legacyadmin",
                "display_name": "迁移管理员",
                "role": "admin",
                "password_salt": salt,
                "password_hash": admin_dk,
                "password_iterations": 20000,
                "enabled": true,
                "created_at_ms": 1700000000000i64,
                "updated_at_ms": 1700000000000i64,
                "last_login_at_ms": null
            },
            {
                "id": "acc_legacy_member",
                "username": "legacymember",
                "display_name": "迁移成员",
                "role": "member",
                "password_salt": salt,
                "password_hash": member_dk,
                "password_iterations": 20000,
                "enabled": true,
                "created_at_ms": 1700000000001i64,
                "updated_at_ms": 1700000000001i64,
                "last_login_at_ms": null
            }
        ]
    });
    std::fs::write(
        &legacy_json_path,
        serde_json::to_string_pretty(&legacy_json).unwrap(),
    )
    .unwrap();

    let mut cfg = test_config();
    cfg.database_path = db_path.to_string_lossy().into_owned();
    cfg.accounts_file = legacy_json_path.to_string_lossy().into_owned();

    // 2. First startup migrates JSON accounts into SQLite
    let svc1 = start_service(cfg.clone()).await.unwrap();
    let addr1 = svc1.metrics_addr.unwrap();

    // Admin logs in via Web API -> obtains persisted Web session token
    let (st_al, _, body_al) = http_request(
        addr1,
        "POST",
        "/api/admin/auth/login",
        None,
        Some(r#"{"username":"legacyadmin","password":"AdminLegacy123"}"#),
    )
    .await;
    assert!(st_al.contains("200 OK"), "admin login={st_al} {body_al}");
    let admin_token = serde_json::from_str::<serde_json::Value>(&body_al).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    // Member logs in via Signaling -> obtains persisted Client session token
    let mut mem_sig = TcpStream::connect(svc1.signal_addr).await.unwrap();
    send_signal(
        &mut mem_sig,
        &ClientSignal::AccountLogin {
            username: "legacymember".into(),
            password: "MemberLegacy123".into(),
        },
    )
    .await;
    let member_client_token = match recv_signal(&mut mem_sig).await {
        ServerSignal::AccountLoginAck {
            ok, session_token, ..
        } => {
            assert!(ok);
            session_token.unwrap()
        }
        other => panic!("Unexpected: {other:?}"),
    };

    // Admin blocks a device & an IP (persisted in SQLite acl_blocks + audit_events)
    let (st_b1, _, _) = http_request(
        addr1,
        "POST",
        "/api/admin/acl/block",
        Some(&admin_token),
        Some(r#"{"kind":"device","value":"987654321"}"#),
    )
    .await;
    assert!(st_b1.contains("200 OK"));
    let (st_b2, _, _) = http_request(
        addr1,
        "POST",
        "/api/admin/acl/block",
        Some(&admin_token),
        Some(r#"{"kind":"ip","value":"203.0.113.9"}"#),
    )
    .await;
    assert!(st_b2.contains("200 OK"));

    svc1.shutdown().await;

    // Remove the legacy JSON completely so restart relies strictly on SQLite
    let _ = std::fs::remove_file(&legacy_json_path);
    cfg.accounts_file.clear();

    // 3. Restart service using only SQLite database
    let svc2 = start_service(cfg).await.unwrap();
    let addr2 = svc2.metrics_addr.unwrap();

    // Persisted admin web token still works without logging in again
    let (st_ov, _, body_ov) = http_request(
        addr2,
        "GET",
        "/api/admin/overview",
        Some(&admin_token),
        None,
    )
    .await;
    assert!(st_ov.contains("200 OK"), "ov={st_ov}");
    let ov: serde_json::Value = serde_json::from_str(&body_ov).unwrap();
    assert_eq!(ov["blocked_devices"], serde_json::json!(["987654321"]));
    assert_eq!(ov["blocked_ips"], serde_json::json!(["203.0.113.9"]));
    let events_str = ov["recent_events"].to_string();
    assert!(
        events_str.contains("987654321") && events_str.contains("203.0.113.9"),
        "expected persisted audit events after restart, got: {events_str}"
    );

    // Persisted client session token still works on signaling, while blocked device is still rejected
    let mut mem_sig2 = TcpStream::connect(svc2.signal_addr).await.unwrap();
    send_signal(
        &mut mem_sig2,
        &ClientSignal::Register {
            device_id: "987654321".into(),
            host_name: "BlockedPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 44001,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(member_client_token.clone()),
        },
    )
    .await;
    match recv_signal(&mut mem_sig2).await {
        ServerSignal::RegisterAck { ok, error, .. } => {
            assert!(!ok);
            assert!(error.unwrap_or_default().contains("封禁"));
        }
        other => panic!("Expected blocked RegisterAck, got {other:?}"),
    }

    // Unblocked device with the persisted client token succeeds immediately without re-login!
    send_signal(
        &mut mem_sig2,
        &ClientSignal::Register {
            device_id: "112233445".into(),
            host_name: "AllowedPC".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 44002,
            public_udp_addr: None,
            nat_type: NatType::OpenOrCone,
            account_token: Some(member_client_token),
        },
    )
    .await;
    match recv_signal(&mut mem_sig2).await {
        ServerSignal::RegisterAck {
            ok,
            account_username,
            ..
        } => {
            assert!(ok);
            assert_eq!(account_username.as_deref(), Some("legacymember"));
        }
        other => panic!("Expected persisted client token RegisterAck, got {other:?}"),
    }

    svc2.shutdown().await;
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[tokio::test]
async fn test_standalone_login_and_setup_spa_routes() {
    let svc = start_service(test_config()).await.unwrap();
    let addr = svc.metrics_addr.unwrap();

    for route in ["/login", "/setup", "/accounts", "/settings"] {
        let (status, headers, body) = http_request(addr, "GET", route, None, None).await;
        assert!(status.contains("200 OK"), "route={route} status={status}");
        assert!(headers.to_lowercase().contains("text/html"));
        assert!(body.contains("<!doctype html>") || body.contains("<!DOCTYPE html>"));
    }

    let (st_auth, _, body_auth) =
        http_request(addr, "GET", "/api/admin/auth/status", None, None).await;
    assert!(st_auth.contains("200 OK"));
    let auth_json: serde_json::Value = serde_json::from_str(&body_auth).unwrap();
    assert_eq!(auth_json["setup_required"], true);
    assert!(auth_json["version"].as_str().is_some_and(|v| !v.is_empty()));

    svc.shutdown().await;
}

#[tokio::test]
async fn test_tri_port_stun_smart_nat_punch_plan_and_trickle_candidates() {
    use nyan_desk_service::protocol::PunchStrategy;

    let svc = start_service(test_config()).await.unwrap();
    let tok = issue_member_client_token(&svc, "natplan_member");

    // 1. Verify 3-port STUN returns 3 distinct server ports
    let stun_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let r1 = stun_probe(&stun_sock, svc.stun_primary_addr, 3001).await;
    let r2 = stun_probe(&stun_sock, svc.stun_secondary_addr.unwrap(), 3002).await;
    let r3 = stun_probe(&stun_sock, svc.stun_tertiary_addr.unwrap(), 3003).await;
    assert_ne!(r1.server_port, r2.server_port);
    assert_ne!(r2.server_port, r3.server_port);
    assert_ne!(r1.server_port, r3.server_port);

    // 2. Register Host (Linear Symmetric +2, RTT=80ms) and Client (Linear Symmetric +4, RTT=20ms)
    let mut host_s = TcpStream::connect(svc.signal_addr).await.unwrap();
    let mut client_s = TcpStream::connect(svc.signal_addr).await.unwrap();

    send_signal(
        &mut host_s,
        &ClientSignal::Register {
            device_id: "555111222".into(),
            host_name: "SymHost".into(),
            host_enabled: true,
            tcp_listen_port: 19527,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 51001,
            public_udp_addr: Some("198.51.100.10:40000".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok.clone()),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut host_s).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));

    send_signal(
        &mut host_s,
        &ClientSignal::NatCapabilities {
            nat_port_delta: Some(2),
            nat_port_random: false,
            upnp_mapped_addr: None,
            public_udp_v6_addr: None,
            public_tcp_addr: Some("198.51.100.10:41000".into()),
            rtt_ms: 80,
            supports_parallel_relay: true,
            supports_birthday_spray: true,
            supports_tcp_punch: true,
        },
    )
    .await;
    match recv_signal(&mut host_s).await {
        ServerSignal::StunEndpoints {
            stun_tertiary_port,
            observed_tcp_port,
            ..
        } => {
            assert_eq!(stun_tertiary_port, svc.stun_tertiary_addr.unwrap().port());
            assert!(observed_tcp_port > 0);
        }
        other => panic!("Expected StunEndpoints for Host, got {other:?}"),
    }

    send_signal(
        &mut client_s,
        &ClientSignal::Register {
            device_id: "555333444".into(),
            host_name: "SymClient".into(),
            host_enabled: false,
            tcp_listen_port: 0,
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 51002,
            public_udp_addr: Some("203.0.113.20:50000".into()),
            nat_type: NatType::Symmetric,
            account_token: Some(tok),
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut client_s).await,
        ServerSignal::RegisterAck { ok: true, .. }
    ));
    // Drain AccountPeersUpdated broadcast on Host
    let _ = recv_signal(&mut host_s).await;

    send_signal(
        &mut client_s,
        &ClientSignal::NatCapabilities {
            nat_port_delta: Some(4),
            nat_port_random: false,
            upnp_mapped_addr: None,
            public_udp_v6_addr: None,
            public_tcp_addr: Some("203.0.113.20:51000".into()),
            rtt_ms: 20,
            supports_parallel_relay: true,
            supports_birthday_spray: true,
            supports_tcp_punch: true,
        },
    )
    .await;
    assert!(matches!(
        recv_signal(&mut client_s).await,
        ServerSignal::StunEndpoints { .. }
    ));

    // 3. ConnectRequest: Dual Linear Symmetric MUST get NatPunchPlan(PortPredict) + parallel_relay_ready + RTT delay!
    send_signal(
        &mut client_s,
        &ClientSignal::ConnectRequest {
            target_device_id: "555111222".into(),
            client_name: "SymClient".into(),
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 51002,
            public_udp_addr: Some("203.0.113.20:50000".into()),
            nat_type: NatType::Symmetric,
            prefer_p2p: true,
        },
    )
    .await;

    let session_token = match recv_signal(&mut host_s).await {
        ServerSignal::NatPunchPlan {
            session_token,
            strategy,
            punch_delay_ms,
            parallel_relay_ready,
            peer_nat_port_delta,
            ..
        } => {
            assert_eq!(strategy, PunchStrategy::PortPredict);
            assert_eq!(punch_delay_ms, 0); // Host RTT=80 is slower -> launches immediately
            assert!(parallel_relay_ready);
            assert_eq!(peer_nat_port_delta, Some(4));
            session_token
        }
        other => panic!("Expected NatPunchPlan for Host, got {other:?}"),
    };

    match recv_signal(&mut client_s).await {
        ServerSignal::NatPunchPlan {
            strategy,
            punch_delay_ms,
            parallel_relay_ready,
            peer_nat_port_delta,
            ..
        } => {
            assert_eq!(strategy, PunchStrategy::PortPredict);
            assert_eq!(punch_delay_ms, 30); // (80 - 20) / 2 = 30ms RTT sync!
            assert!(parallel_relay_ready);
            assert_eq!(peer_nat_port_delta, Some(2));
        }
        other => panic!("Expected NatPunchPlan for Client, got {other:?}"),
    }

    // 4. Verify FreshCandidates trickle forwarding between paired peers
    send_signal(
        &mut client_s,
        &ClientSignal::FreshCandidates {
            session_token: session_token.clone(),
            public_udp_addr: Some("203.0.113.20:50004".into()),
            public_udp_v6_addr: None,
            public_tcp_addr: None,
            nat_port_delta: Some(4),
            nat_port_random: false,
            local_udp_addrs: vec![],
        },
    )
    .await;
    match recv_signal(&mut host_s).await {
        ServerSignal::PeerFreshCandidates {
            session_token: tok_rx,
            public_udp_addr,
            nat_port_delta,
            ..
        } => {
            assert_eq!(tok_rx, session_token);
            assert_eq!(public_udp_addr.as_deref(), Some("203.0.113.20:50004"));
            assert_eq!(nat_port_delta, Some(4));
        }
        other => panic!("Expected PeerFreshCandidates on Host, got {other:?}"),
    }

    // 5. Switch Client to Random Symmetric and verify BirthdaySpray strategy selection!
    send_signal(
        &mut client_s,
        &ClientSignal::NatCapabilities {
            nat_port_delta: None,
            nat_port_random: true,
            upnp_mapped_addr: None,
            public_udp_v6_addr: None,
            public_tcp_addr: None,
            rtt_ms: 20,
            supports_parallel_relay: true,
            supports_birthday_spray: true,
            supports_tcp_punch: true,
        },
    )
    .await;
    let _ = recv_signal(&mut client_s).await; // StunEndpoints

    send_signal(
        &mut client_s,
        &ClientSignal::ConnectRequest {
            target_device_id: "555111222".into(),
            client_name: "SymClient".into(),
            local_ips: vec!["127.0.0.1".into()],
            udp_local_port: 51002,
            public_udp_addr: Some("203.0.113.20:59123".into()),
            nat_type: NatType::Symmetric,
            prefer_p2p: true,
        },
    )
    .await;
    match recv_signal(&mut host_s).await {
        ServerSignal::NatPunchPlan {
            strategy,
            peer_nat_port_random,
            ..
        } => {
            assert_eq!(strategy, PunchStrategy::BirthdaySpray);
            assert!(peer_nat_port_random);
        }
        other => panic!("Expected BirthdaySpray NatPunchPlan for Host, got {other:?}"),
    }
    assert!(matches!(
        recv_signal(&mut client_s).await,
        ServerSignal::NatPunchPlan {
            strategy: PunchStrategy::BirthdaySpray,
            ..
        }
    ));

    svc.shutdown().await;
}
