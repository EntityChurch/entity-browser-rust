//! B's **§9.3 reflection listener** — `EXTENSION-SIGNALING` §9.3: *"RFC 5389 STUN,
//! unmodified"*. A Binding Request is answered with a Binding Success Response
//! carrying `XOR-MAPPED-ADDRESS`; that is the whole of it.
//!
//! # Why B runs one (`B-411`)
//!
//! Without a reflector a browser's only candidate is its **mDNS-obfuscated host
//! address** (`<uuid>.local`), and a pair only forms if each side resolves the
//! other's name over multicast. On the operator's Wi-Fi (Firefox ↔ a Chromebook,
//! 2026-12-19) that resolved one negotiation in eight: six ended `ice=Failed`
//! with the remote candidate fed. With a reflector on the LAN each browser
//! learns an `srflx` candidate carrying its **real LAN address**, so no pair
//! depends on a `.local` lookup — measured the same evening against a stand-in:
//! `gathered = [Host, ServerReflexive]`, open on the first attempt.
//! `make e2e-webrtc-lan` was green throughout: its browsers share a container
//! network where multicast never drops, so it cannot show this.
//!
//! # What the spec binds, and where it is held
//!
//! - **No authentication** (§9.3 MUST NOT) — there is no credential path here.
//! - **`XOR-MAPPED-ADDRESS`** (clients MUST read it); the legacy `MAPPED-ADDRESS`
//!   is also sent (§9.3 MAY), and `FINGERPRINT` closes the message.
//! - **A node that serves reflection advertises it** (§11.1, v1.1) — the listener
//!   is bound only inside the rendezvous decision (`host.rs`), and its URI is
//!   handed to [`crate::signaling_node::mount`], which publishes it in
//!   `advertise`'s `reflection_endpoints` (§4.5.1). There is no road that binds
//!   one without advertising it.
//!
//! ⛔ **This is a host listener, not entity machinery.** §9 is explicit that the
//! unwrapped service is *"outside the entity system entirely"*, and *"anyone's
//! STUN server works"*. It holds no state, reads no tree and knows no peer.
//!
//! # The port
//!
//! [`DEFAULT_PORT`] (3478, the IANA STUN port) when free, otherwise any port.
//! Unlike the peer listener's port this one is never typed by a person: it
//! reaches a browser only through `advertise`, which publishes the port that
//! was actually bound — so sliding costs nothing and refusing to start would
//! cost the rendezvous.

use std::net::{IpAddr, SocketAddr};

/// The IANA-assigned STUN port (RFC 5389 §18.4).
pub const DEFAULT_PORT: u16 = 3478;

const MAGIC_COOKIE: u32 = 0x2112_A442;
const BINDING_REQUEST: u16 = 0x0001;
const BINDING_SUCCESS: u16 = 0x0101;
const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
const ATTR_FINGERPRINT: u16 = 0x8028;
const FINGERPRINT_XOR: u32 = 0x5354_554E;
const HEADER_LEN: usize = 20;

/// The answer to one datagram, or `None` when it is not a Binding Request
/// (RFC 5389 §7.3: anything else is silently discarded — a reflector that
/// answered garbage would be a reflection amplifier for whatever it was sent).
fn respond(request: &[u8], from: SocketAddr) -> Option<Vec<u8>> {
    if request.len() < HEADER_LEN {
        return None;
    }
    // The two top bits of every STUN message are zero (§6); checking them and
    // the cookie is what tells STUN apart from anything else on the port.
    let msg_type = u16::from_be_bytes([request[0], request[1]]);
    let msg_len = u16::from_be_bytes([request[2], request[3]]) as usize;
    let cookie = u32::from_be_bytes([request[4], request[5], request[6], request[7]]);
    if msg_type != BINDING_REQUEST || cookie != MAGIC_COOKIE || !msg_len.is_multiple_of(4) {
        return None;
    }
    if HEADER_LEN + msg_len != request.len() {
        return None;
    }
    let txid = &request[8..HEADER_LEN];

    let mut body = Vec::with_capacity(64);
    push_attr(&mut body, ATTR_XOR_MAPPED_ADDRESS, &xor_address(from, txid));
    push_attr(&mut body, ATTR_MAPPED_ADDRESS, &plain_address(from));

    // FINGERPRINT is computed over the message up to it, with the header's
    // length already counting the FINGERPRINT attribute (§15.5).
    let len_with_fingerprint = body.len() + 8;
    let mut msg = Vec::with_capacity(HEADER_LEN + len_with_fingerprint);
    msg.extend_from_slice(&BINDING_SUCCESS.to_be_bytes());
    msg.extend_from_slice(&(len_with_fingerprint as u16).to_be_bytes());
    msg.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
    msg.extend_from_slice(txid);
    msg.extend_from_slice(&body);
    let crc = crc32(&msg) ^ FINGERPRINT_XOR;
    push_attr(&mut msg, ATTR_FINGERPRINT, &crc.to_be_bytes());
    Some(msg)
}

fn push_attr(buf: &mut Vec<u8>, kind: u16, value: &[u8]) {
    buf.extend_from_slice(&kind.to_be_bytes());
    buf.extend_from_slice(&(value.len() as u16).to_be_bytes());
    buf.extend_from_slice(value);
    buf.resize(buf.len() + (4 - value.len() % 4) % 4, 0);
}

fn plain_address(addr: SocketAddr) -> Vec<u8> {
    let mut v = vec![0u8];
    match addr.ip() {
        IpAddr::V4(ip) => {
            v.push(0x01);
            v.extend_from_slice(&addr.port().to_be_bytes());
            v.extend_from_slice(&ip.octets());
        }
        IpAddr::V6(ip) => {
            v.push(0x02);
            v.extend_from_slice(&addr.port().to_be_bytes());
            v.extend_from_slice(&ip.octets());
        }
    }
    v
}

/// §15.2: the port is XORed with the cookie's top half; an IPv4 address with
/// the cookie, an IPv6 one with the cookie followed by the transaction id.
fn xor_address(addr: SocketAddr, txid: &[u8]) -> Vec<u8> {
    let mut key = MAGIC_COOKIE.to_be_bytes().to_vec();
    key.extend_from_slice(txid);
    let mut v = vec![0u8];
    let port = addr.port() ^ (MAGIC_COOKIE >> 16) as u16;
    match addr.ip() {
        IpAddr::V4(ip) => {
            v.push(0x01);
            v.extend_from_slice(&port.to_be_bytes());
            v.extend(ip.octets().iter().zip(&key).map(|(a, k)| a ^ k));
        }
        IpAddr::V6(ip) => {
            v.push(0x02);
            v.extend_from_slice(&port.to_be_bytes());
            v.extend(ip.octets().iter().zip(&key).map(|(a, k)| a ^ k));
        }
    }
    v
}

/// CRC-32 (IEEE 802.3, the polynomial RFC 5389 §15.5 names) — bitwise, because
/// it runs once per answer over ~40 bytes and is not worth a dependency.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A running reflection listener. **Dropping it stops it**, so a peer's
/// runtime that holds one cannot outlive it with the socket still answering.
pub struct Reflector {
    task: tokio::task::JoinHandle<()>,
    bound: SocketAddr,
}

impl Reflector {
    /// Bind on `host` ([`DEFAULT_PORT`], else any port) and start answering.
    ///
    /// `host` is the peer listener's bind host — `0.0.0.0`, or `127.0.0.1`
    /// under `ENTITY_BROWSER_LOOPBACK_ONLY` — so the reflector is reachable
    /// exactly where the rendezvous is.
    pub async fn start(host: &str) -> std::io::Result<Self> {
        let socket = match tokio::net::UdpSocket::bind((host, DEFAULT_PORT)).await {
            Ok(s) => s,
            Err(e) => {
                log::info!("STUN reflector: port {DEFAULT_PORT} unavailable ({e}); taking any port");
                tokio::net::UdpSocket::bind((host, 0)).await?
            }
        };
        let bound = socket.local_addr()?;
        let task = tokio::spawn(async move {
            let mut buf = [0u8; 1500];
            loop {
                match socket.recv_from(&mut buf).await {
                    Ok((n, from)) => {
                        if let Some(answer) = respond(&buf[..n], from) {
                            if let Err(e) = socket.send_to(&answer, from).await {
                                log::debug!("STUN reflector: answer to {from} not sent: {e}");
                            }
                        }
                    }
                    // A UDP receive error is about one datagram (an ICMP
                    // unreachable surfacing on some platforms), never the socket.
                    Err(e) => log::debug!("STUN reflector: receive failed: {e}"),
                }
            }
        });
        Ok(Self { task, bound })
    }

    /// The address actually bound.
    pub fn bound(&self) -> SocketAddr {
        self.bound
    }

    /// The §4.5.1 URI for this listener at `host` — the **connectable** host
    /// (the LAN address peers dial), never the bind wildcard.
    pub fn endpoint_at(&self, host: &str) -> String {
        format!("stun:{host}:{}", self.bound.port())
    }
}

impl Drop for Reflector {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The host of a `ws://host:port` address, for building the reflector's URI
/// from the rendezvous endpoint so the two always name the same machine.
pub fn host_of_ws(ws_addr: &str) -> Option<&str> {
    let rest = ws_addr.strip_prefix("ws://").or_else(|| ws_addr.strip_prefix("wss://"))?;
    let authority = rest.split('/').next()?;
    let (host, _port) = authority.rsplit_once(':')?;
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(txid: [u8; 12]) -> Vec<u8> {
        let mut r = Vec::new();
        r.extend_from_slice(&BINDING_REQUEST.to_be_bytes());
        r.extend_from_slice(&0u16.to_be_bytes());
        r.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        r.extend_from_slice(&txid);
        r
    }

    /// Walk a response's attributes into `(type, value)` pairs.
    fn attrs(msg: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let mut out = Vec::new();
        let mut i = HEADER_LEN;
        while i + 4 <= msg.len() {
            let t = u16::from_be_bytes([msg[i], msg[i + 1]]);
            let l = u16::from_be_bytes([msg[i + 2], msg[i + 3]]) as usize;
            out.push((t, msg[i + 4..i + 4 + l].to_vec()));
            i += 4 + l + (4 - l % 4) % 4;
        }
        out
    }

    fn decode_xor(v: &[u8], txid: &[u8]) -> SocketAddr {
        let port = u16::from_be_bytes([v[2], v[3]]) ^ (MAGIC_COOKIE >> 16) as u16;
        let mut key = MAGIC_COOKIE.to_be_bytes().to_vec();
        key.extend_from_slice(txid);
        let raw: Vec<u8> = v[4..].iter().zip(&key).map(|(a, k)| a ^ k).collect();
        let ip: IpAddr = match v[1] {
            0x01 => <[u8; 4]>::try_from(raw.as_slice()).unwrap().into(),
            _ => <[u8; 16]>::try_from(raw.as_slice()).unwrap().into(),
        };
        SocketAddr::new(ip, port)
    }

    /// The one thing a browser's ICE agent reads: `XOR-MAPPED-ADDRESS` names
    /// the address the request came from, under the request's transaction id.
    #[test]
    fn a_binding_request_is_answered_with_the_senders_address() {
        let txid = *b"abcdefghijkl";
        for from in ["192.168.68.73:46089", "[fe80::1229:31e6:ca5f:107a]:5000"] {
            let from: SocketAddr = from.parse().unwrap();
            let msg = respond(&request(txid), from).expect("a Binding Request is answered");
            assert_eq!(u16::from_be_bytes([msg[0], msg[1]]), BINDING_SUCCESS);
            assert_eq!(&msg[4..8], &MAGIC_COOKIE.to_be_bytes());
            assert_eq!(&msg[8..20], &txid, "the answer carries the request's transaction id");
            assert_eq!(u16::from_be_bytes([msg[2], msg[3]]) as usize, msg.len() - HEADER_LEN);
            let a = attrs(&msg);
            let xor = &a.iter().find(|(t, _)| *t == ATTR_XOR_MAPPED_ADDRESS).expect("XOR-MAPPED-ADDRESS").1;
            assert_eq!(decode_xor(xor, &txid), from);
        }
    }

    /// `FINGERPRINT` is last and checks out; an agent that verifies it
    /// discards a response whose CRC is wrong.
    #[test]
    fn the_fingerprint_is_last_and_valid() {
        let msg = respond(&request(*b"012345678901"), "10.0.0.2:9".parse().unwrap()).unwrap();
        let (t, v) = attrs(&msg).pop().unwrap();
        assert_eq!(t, ATTR_FINGERPRINT);
        let want = crc32(&msg[..msg.len() - 8]) ^ FINGERPRINT_XOR;
        assert_eq!(u32::from_be_bytes(v.try_into().unwrap()), want);
        // The standard check value of CRC-32/ISO-HDLC, so the table-free
        // implementation is the polynomial §15.5 names and not a near miss.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    /// RFC 5389 §7.3: anything that is not a well-formed Binding Request gets
    /// nothing back — a reflector that answered arbitrary datagrams would amplify them.
    #[test]
    fn anything_else_is_ignored() {
        let from: SocketAddr = "10.0.0.2:9".parse().unwrap();
        assert!(respond(b"", from).is_none());
        assert!(respond(&[0u8; 19], from).is_none());
        let mut wrong_cookie = request([0; 12]);
        wrong_cookie[4] ^= 1;
        assert!(respond(&wrong_cookie, from).is_none());
        let mut a_response = request([0; 12]);
        a_response[1] = 0x01;
        a_response[0] = 0x01;
        assert!(respond(&a_response, from).is_none());
        let mut lying_length = request([0; 12]);
        lying_length[3] = 8;
        assert!(respond(&lying_length, from).is_none());
    }

    #[test]
    fn the_host_comes_from_the_rendezvous_address() {
        assert_eq!(host_of_ws("ws://192.168.68.55:4041"), Some("192.168.68.55"));
        assert_eq!(host_of_ws("ws://127.0.0.1:4041/"), Some("127.0.0.1"));
        assert_eq!(host_of_ws("tcp://1.2.3.4:5"), None);
        assert_eq!(host_of_ws("ws://:4041"), None);
    }

    /// Over a real socket: bound, answering, and stopped by a drop.
    #[tokio::test]
    async fn it_answers_over_udp_and_stops_when_dropped() {
        let r = Reflector::start("127.0.0.1").await.expect("binds");
        let to = r.bound();
        assert!(entity_signaling::reflection::validate_reflection_endpoint(&r.endpoint_at("127.0.0.1")).is_ok());
        let client = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let txid = *b"live-request";
        client.send_to(&request(txid), to).await.unwrap();
        let mut buf = [0u8; 256];
        let (n, _) = tokio::time::timeout(std::time::Duration::from_secs(2), client.recv_from(&mut buf))
            .await
            .expect("answered within 2 s")
            .unwrap();
        let a = attrs(&buf[..n]);
        let xor = &a.iter().find(|(t, _)| *t == ATTR_XOR_MAPPED_ADDRESS).unwrap().1;
        assert_eq!(decode_xor(xor, &txid), client.local_addr().unwrap());

        drop(r);
        tokio::task::yield_now().await;
        client.send_to(&request(txid), to).await.unwrap();
        let silent = tokio::time::timeout(std::time::Duration::from_millis(300), client.recv_from(&mut buf)).await;
        assert!(silent.is_err() || silent.unwrap().is_err(), "a dropped reflector answers nothing");
    }
}
