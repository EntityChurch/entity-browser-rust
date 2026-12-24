//! ⭐ **A B that is a rendezvous is also a reflector, and says so** — `B-411`,
//! `EXTENSION-SIGNALING` §9.3 / §4.5.1 / §11.1.
//!
//! Two machines on the operator's Wi-Fi met through B and formed a WebRTC pair one
//! negotiation in eight: with no reflector, each browser's only address was an
//! mDNS `.local` name. A STUN answer from B hands each an `srflx` candidate with
//! its real LAN address. This pins the product road end to end, through
//! `start_backend_peer` and over the wire:
//! 1. a peer that has never met B asks `advertise` and is told a `stun:` URI;
//! 2. that URI answers an RFC 5389 Binding Request with the asker's address;
//! 3. a B that is NOT a rendezvous advertises nothing and serves nothing (§4.5.1:
//!    the field is the node's own listener) — checked by the same `advertise`.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::Backend;
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn stranger(seed: u8) -> PeerContext {
    let p = PeerContextBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("a peer builds");
    p.start_engines();
    p
}

/// `advertise`, exactly as the browser's connector asks it (`connectors::advertise`).
async fn advertise(asker: &PeerContext, node: &str) -> entity_signaling::Advertisement {
    let params = entity_entity::Entity::new(
        "system/signaling/empty",
        entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![])),
    )
    .expect("params");
    let r = asker
        .execute(
            format!("entity://{node}/{}", entity_signaling::PATTERN),
            entity_signaling::OP_ADVERTISE,
            params,
            entity_handler::ExecuteOptions::default(),
        )
        .await
        .expect("advertise dispatches");
    assert_eq!(r.status, entity_handler::STATUS_OK, "a stranger may advertise at a node");
    entity_signaling::data::advertisement_from_params(&r.result.data).expect("decodes")
}

/// One RFC 5389 Binding Request to `stun:host:port`; the XOR-MAPPED-ADDRESS back.
async fn bind_at(uri: &str) -> std::net::SocketAddr {
    let target = uri.strip_prefix("stun:").expect("a stun: URI");
    let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let txid = *b"b-reflection";
    let mut req = vec![0x00, 0x01, 0x00, 0x00, 0x21, 0x12, 0xA4, 0x42];
    req.extend_from_slice(&txid);
    sock.send_to(&req, target).await.expect("sent");
    let mut buf = [0u8; 256];
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), sock.recv_from(&mut buf))
        .await
        .expect("B's reflector answered within 3 s")
        .unwrap();
    let msg = &buf[..n];
    assert_eq!(&msg[..2], &[0x01, 0x01], "a Binding Success Response");
    assert_eq!(&msg[8..20], &txid);
    let mut i = 20;
    while i + 4 <= msg.len() {
        let t = u16::from_be_bytes([msg[i], msg[i + 1]]);
        let l = u16::from_be_bytes([msg[i + 2], msg[i + 3]]) as usize;
        if t == 0x0020 {
            let v = &msg[i + 4..i + 4 + l];
            let port = u16::from_be_bytes([v[2], v[3]]) ^ 0x2112;
            let ip = std::net::Ipv4Addr::new(v[4] ^ 0x21, v[5] ^ 0x12, v[6] ^ 0xA4, v[7] ^ 0x42);
            let got = std::net::SocketAddr::new(ip.into(), port);
            assert_eq!(got, sock.local_addr().unwrap(), "XOR-MAPPED-ADDRESS names the asker");
            return got;
        }
        i += 4 + l + (4 - l % 4) % 4;
    }
    panic!("no XOR-MAPPED-ADDRESS in B's answer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rendezvous_b_advertises_its_own_reflector_and_it_answers() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = stranger(81);
    let asker = stranger(82);
    let backend = Backend::load();

    // ── A rendezvous B ───────────────────────────────────────────────────────
    std::env::set_var("ENTITY_BROWSER_SIGNALING_NODE", "1");
    let node = field(&backend.create_backend_peer(Some("node".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(node.clone(), manager.peer_id().to_string()).await.expect("start");
    let ws = field(&started, "ws_addr");
    asker.connect_to(&ws).await.expect("reaches B");

    let ad = advertise(&asker, &node).await;
    eprintln!("[stun] {node} advertises {:?}", ad.reflection_endpoints);
    assert_eq!(ad.reflection_endpoints.len(), 1, "a node advertises exactly its own reflector");
    let uri = &ad.reflection_endpoints[0];
    assert!(entity_signaling::validate_reflection_endpoint(uri).is_ok(), "the §4.5.1 form: {uri}");
    let host = ws.trim_start_matches("ws://").rsplit_once(':').unwrap().0;
    assert!(uri.starts_with(&format!("stun:{host}:")), "the reflector names the rendezvous's own host: {uri} vs {ws}");
    bind_at(uri).await;

    // ── A B that is not a rendezvous ─────────────────────────────────────────
    // ⛔ Not a second rendezvous: the env var is process-wide and read at start,
    // so this B starts after it is flipped off.
    std::env::set_var("ENTITY_BROWSER_SIGNALING_NODE", "0");
    let plain = field(&backend.create_backend_peer(Some("plain".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(plain.clone(), manager.peer_id().to_string()).await.expect("start");
    asker.connect_to(&field(&started, "ws_addr")).await.expect("reaches the second B");
    let params = entity_entity::Entity::new("system/signaling/empty", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
    let r = asker
        .execute(
            format!("entity://{plain}/{}", entity_signaling::PATTERN),
            entity_signaling::OP_ADVERTISE,
            params,
            entity_handler::ExecuteOptions::default(),
        )
        .await;
    assert!(
        r.map(|r| r.status != entity_handler::STATUS_OK).unwrap_or(true),
        "a B that is not a rendezvous serves no signaling, so it advertises no reflector"
    );

    // ── Stopping the node stops its reflector ────────────────────────────────
    assert!(backend.shutdown(Duration::from_secs(5)).await);
    let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut req = vec![0x00, 0x01, 0x00, 0x00, 0x21, 0x12, 0xA4, 0x42];
    req.extend_from_slice(b"after-a-stop");
    sock.send_to(&req, uri.strip_prefix("stun:").unwrap()).await.unwrap();
    let mut buf = [0u8; 64];
    let late = tokio::time::timeout(Duration::from_millis(500), sock.recv_from(&mut buf)).await;
    assert!(late.is_err() || late.unwrap().is_err(), "a stopped B's reflector answers nothing");
}
