//! Derive per-peer authorization state for the backend-peer observability
//! surface (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §2, §2.0, §3 Step 3`).
//!
//! **Pending is derived, not stored** — the protocol has no request→approve→grant
//! flow (§2.0), so a peer "wants access" state is composed from two spec-defined
//! inputs rather than authored as a new entity:
//! - the kernel's **session** records (`/{B}/system/peer/session/{A}`), written
//!   on every inbound connect — "who is connected";
//! - the **authorization set** — "who holds a file-transfer grant".
//!
//! Nothing here authors an entity or touches the wire. It is pure set logic over
//! peer-id keys, unit-testable on its own; the wiring that feeds it the two
//! inputs (a remote read of B's tree) lives in the window layer.
//!
//! ## Keying contract (load-bearing — read before wiring)
//!
//! The kernel keys the session entity by the connecting peer's **identity-hash
//! hex** (`PeerSession::relative_path(remote_identity_hash)`,
//! `core/peer/src/remote.rs`), and the capability policy table self-heals its
//! grantee key to that same hex at the handshake. So `connected` and
//! `authorized` here — both sourced from B's own tree — share ONE key space
//! (identity-hash hex). Do **not** mix in the app's base58 `remote_pid` or the
//! `connections`/`authz` mirror keys (a different space): a cross-space lookup
//! silently never matches. The caller normalizes; this module treats keys as
//! opaque strings and only compares like against like.
//!
//! Its caller is `app.rs`'s backend-auth refresh, which reads B's `session/*` and `policy/*` remotely
//! (`backend_auth::parse_listing_keys`) and hands the keys to [`classify`].

use std::collections::BTreeSet;

/// Tree prefix (relative to the backend peer) under which the kernel records
/// one entity per peer that has **ever** handshaken with it, keyed by the
/// connected peer's identity-hash hex.
///
/// ⛔ **Durable, not live.** The kernel's own words: *"the durable per-peer AUTH
/// record … NOT the reachability/liveness/lifecycle record"* (`PeerSession`,
/// `core/peer/src/session_entity.rs`). A listing of it is everyone who ever
/// connected; who is connected NOW is [`STATUS_PREFIX`]'s. Reading this as
/// *live* put eight past connections into the desktop's Requests (11-30 (i)).
pub const SESSION_PREFIX: &str = "system/peer/session/";

/// Tree prefix of the kernel's liveness record, one per remote, keyed by the
/// same identity-hash hex as [`SESSION_PREFIX`] (`PeerStatusData`,
/// `core/peer/src/peer_status.rs`; ENTITY-CORE-PROTOCOL §3.13). Written on a
/// transition only — `connected` at the handshake on both ends, `suspect` on a
/// send error, `disconnected` on a keepalive miss, which both ends run
/// (EXTENSION-NETWORK §5.0) — so a listing's per-entry hash changes exactly when
/// the status does, and a record is read again only then ([`carry_liveness`]).
pub const STATUS_PREFIX: &str = "system/peer/status/";

/// Normalize an app-layer **Base58** peer id to the kernel's canonical
/// **identity-hash hex** — the one key space of `session/*`, `policy/*`, and
/// the `authz` mirror the authorize action writes (module keying contract).
///
/// The Base58 form is an identity-multihash (`bs58(key_type ‖ hash_type ‖
/// digest)`); for canonical Ed25519 ids (`HASH_TYPE_IDENTITY`) the digest **is**
/// the raw public key, so we recover it and re-derive `peer_identity_hash` — the
/// same content-hash the kernel keys sessions by. This is the ONLY computable
/// direction: hex is a one-way hash of the peer entity, so hex→Base58 is
/// impossible. Callers that hold a Base58 id (e.g. the connections registry)
/// normalize to hex to join against the hex-keyed `authz` mirror.
///
/// Returns `None` when the id is malformed, or a legacy SHA-256-form id (whose
/// digest hides the public key — not recoverable); callers fall back to the raw
/// key (self-consistent legacy/test entries written under the same string).
pub fn identity_hash_hex(peer_id_base58: &str) -> Option<String> {
    let decoded = entity_crypto::PeerId::from(peer_id_base58).decode().ok()?;
    if decoded.hash_type != entity_crypto::HASH_TYPE_IDENTITY {
        return None;
    }
    let public_key: [u8; 32] = decoded.digest.try_into().ok()?;
    Some(entity_crypto::peer_identity_hash(&public_key).ok()?.to_hex())
}

/// Authorization state of a peer connected to the backend.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AuthState {
    /// Holds a file-transfer grant on the backend.
    Authorized,
    /// Connected but not yet authorized — the actionable "wants in" state.
    #[default]
    Pending,
}

/// A connected peer and whether it is authorized. `peer_id` is in the key space
/// of the inputs to [`classify`] (identity-hash hex when sourced from B's tree).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PeerAuthRow {
    pub peer_id: String,
    pub state: AuthState,
    /// The connected peer's **Base58 peer id**, once it is known — read from the
    /// session record's own `remote_peer_id` field ([`peer_id_from_session`]),
    /// because the key above is a one-way hash and cannot be turned back into
    /// one. `None` until that read has come back.
    ///
    /// ⭐ This is what lets a Requests row be named and shared with
    /// (`REFERENCE-CONNECTIONS-UI` §5, Q7): a name, a saved row and a share are
    /// all keyed by the peer id, and the hex key reaches none of them.
    pub remote_pid: Option<String>,
    /// Is the backend connected to this peer **now**, by the kernel's liveness
    /// record ([`STATUS_PREFIX`])? `false` when there is no record, or it says
    /// `disconnected`. A Requests row is a live one; the rest were connected
    /// before.
    pub live: bool,
    /// The liveness record's hash in the last listing, `None` when it had none.
    pub status_seen: Option<String>,
    /// The hash of the liveness record [`live`](Self::live) was read from. When
    /// it differs from [`status_seen`](Self::status_seen) the record changed and
    /// is read again.
    pub status_read: Option<String>,
}

/// Classify connected peers into pending vs authorized.
///
/// - `connected` — connected peer keys (`backend_auth::parse_listing_keys` over B's `session/*`).
/// - `authorized` — keys holding a file-transfer grant, **same key space** as
///   `connected` (see the module keying contract).
/// - `exclude` — keys never shown as authorizable: the manager (S) itself, in
///   every form it might appear (base58 and hex), plus the backend's own id.
///
/// Pending = `connected − authorized − exclude`. Output is in `connected`'s
/// order (the listing parser sorts).
pub fn classify(
    connected: &[String],
    authorized: &BTreeSet<String>,
    exclude: &BTreeSet<String>,
) -> Vec<PeerAuthRow> {
    connected
        .iter()
        .filter(|pid| !exclude.contains(pid.as_str()))
        .map(|pid| {
            let state = if authorized.contains(pid.as_str()) {
                AuthState::Authorized
            } else {
                AuthState::Pending
            };
            PeerAuthRow {
                peer_id: pid.clone(),
                state,
                remote_pid: None,
                live: false,
                status_seen: None,
                status_read: None,
            }
        })
        .collect()
}

/// **Who a session record says connected**, checked against the key it is
/// filed under.
///
/// The kernel files `system/peer/session/{hex}` by the remote's identity-hash
/// hex and writes the remote's Base58 id into the body (`remote_peer_id`,
/// `PeerSession`, `core/peer/src/session_entity.rs`). The hex is a one-way hash,
/// so the body is the only place the peer id can come from.
///
/// ⛔ **Accepted only when it hashes back to the key.** A body that names a
/// different peer than the one the record is filed under is not believed. The
/// id this returns is what a person names and shares with, so a mismatch is
/// refused rather than shown. A legacy id whose public key is not recoverable
/// (no hex can be derived from it) is refused for the same reason.
pub fn peer_id_from_session(session: &entity_entity::Entity, hex_key: &str) -> Option<String> {
    let value: ciborium::Value = ciborium::from_reader(session.data.as_slice()).ok()?;
    let pid = value.as_map()?.iter().find_map(|(k, v)| match (k.as_text(), v) {
        (Some("remote_peer_id"), ciborium::Value::Text(s)) => Some(s.trim().to_string()),
        _ => None,
    })?;
    (identity_hash_hex(&pid).as_deref() == Some(hex_key)).then_some(pid)
}

/// Carry each row's peer id over from the last observation, so a session
/// record is read **once per peer**, not on every refresh.
///
/// Returns the hex keys still without a peer id, which are the ones the next
/// refresh reads. Bounded by `max`, so a burst of connections cannot turn one
/// refresh into an unbounded fan-out of remote reads; the rest wait a refresh.
pub fn carry_peer_ids(rows: &mut [PeerAuthRow], prev: &[PeerAuthRow], learned: &[(String, String)], max: usize) -> Vec<String> {
    for row in rows.iter_mut() {
        if row.remote_pid.is_some() {
            continue;
        }
        row.remote_pid = learned
            .iter()
            .find(|(hex, _)| *hex == row.peer_id)
            .map(|(_, pid)| pid.clone())
            .or_else(|| prev.iter().find(|p| p.peer_id == row.peer_id).and_then(|p| p.remote_pid.clone()));
    }
    rows.iter().filter(|r| r.remote_pid.is_none()).map(|r| r.peer_id.clone()).take(max).collect()
}

/// **Is a peer connected now**, from the kernel's liveness record
/// (`PeerStatusData`'s `status`). `connected` and `suspect` are live: *suspect*
/// is one transport error on a connection still believed up (Amendment 12 §A1),
/// which the keepalive escalates to `disconnected` if it is real. An unknown
/// value is not live (MUST-ignore), and so is an unreadable record: the
/// direction that never tells a person somebody is waiting when nobody is.
pub fn live_from_status(status: &entity_entity::Entity) -> bool {
    let Ok(value) = ciborium::from_reader::<ciborium::Value, _>(status.data.as_slice()) else {
        return false;
    };
    value
        .as_map()
        .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("status")))
        .and_then(|(_, v)| v.as_text())
        .is_some_and(|s| s == "connected" || s == "suspect")
}

/// Carry each row's liveness from the last observation and from the records
/// read this refresh, against this refresh's listing of [`STATUS_PREFIX`].
///
/// - `listed` — `(hex, hash)` for each liveness record the listing shows.
/// - `learned` — `(hex, hash it was read at, live)` for the records read.
///
/// A row with no record is not live. A row whose record has not changed since
/// it was read keeps what was read. A row whose record changed keeps its last
/// answer until the re-read lands (one refresh), which is what
/// [`to_reread`] asks for next.
pub fn carry_liveness(rows: &mut [PeerAuthRow], prev: &[PeerAuthRow], listed: &[(String, String)], learned: &[(String, String, bool)]) {
    for row in rows.iter_mut() {
        let seen = listed.iter().find(|(hex, _)| *hex == row.peer_id).map(|(_, h)| h.clone());
        row.status_seen = seen.clone();
        if seen.is_none() {
            row.live = false;
            row.status_read = None;
            continue;
        }
        if let Some((_, at, live)) = learned.iter().find(|(hex, _, _)| *hex == row.peer_id) {
            row.live = *live;
            row.status_read = Some(at.clone());
        } else if let Some(p) = prev.iter().find(|p| p.peer_id == row.peer_id) {
            row.live = p.live;
            row.status_read = p.status_read.clone();
        }
    }
}

/// The liveness records to read next refresh, as `(hex, hash seen)`: those that
/// changed since they were read, at most `max`, so a burst of connections is
/// read over a few refreshes instead of in one fan-out.
pub fn to_reread(rows: &[PeerAuthRow], max: usize) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|r| match &r.status_seen {
            Some(seen) if r.status_read.as_ref() != Some(seen) => Some((r.peer_id.clone(), seen.clone())),
            _ => None,
        })
        .take(max)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn base58_identity_id_maps_to_kernel_hex() {
        // A canonical identity-multihash Base58 id embeds the raw public key;
        // normalizing it must reproduce the kernel's session/policy hex key
        // (`peer_identity_hash(pubkey).to_hex()`) exactly — the join contract.
        let public_key = [7u8; 32];
        let base58 = entity_crypto::PeerId::from_public_key(&public_key)
            .as_str()
            .to_string();
        let expected = entity_crypto::peer_identity_hash(&public_key)
            .unwrap()
            .to_hex();
        assert_eq!(identity_hash_hex(&base58).as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn non_base58_id_yields_none_for_raw_fallback() {
        // Malformed / non-multihash strings (e.g. legacy or test fixtures)
        // don't convert — the caller falls back to the raw key.
        assert_eq!(identity_hash_hex("REMOTE_A"), None);
        assert_eq!(identity_hash_hex(""), None);
    }

    #[test]
    fn unauthorized_connected_peer_is_pending() {
        let rows = classify(&["AAAA".into()], &set(&[]), &set(&[]));
        assert_eq!(
            rows,
            vec![PeerAuthRow {
                peer_id: "AAAA".into(),
                state: AuthState::Pending,
                remote_pid: None,
                live: false,
                status_seen: None,
                status_read: None
            }]
        );
    }

    #[test]
    fn authorized_peer_is_not_pending() {
        let rows = classify(&["AAAA".into()], &set(&["AAAA"]), &set(&[]));
        assert_eq!(rows[0].state, AuthState::Authorized);
    }

    #[test]
    fn manager_and_self_are_excluded() {
        // S (the manager) and B (self) have session-ish entries but must never
        // appear as authorizable peers.
        let connected = vec!["AAAA".to_string(), "SPID".to_string(), "BPID".to_string()];
        let rows = classify(&connected, &set(&[]), &set(&["SPID", "BPID"]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].peer_id, "AAAA");
    }

    fn session_naming(pid: &str) -> entity_entity::Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (entity_ecf::text("remote_peer_id"), entity_ecf::text(pid)),
            (entity_ecf::text("granted_at"), entity_ecf::integer(1)),
        ]));
        entity_entity::Entity::new("system/peer/session", data).unwrap()
    }

    /// ⭐⭐ **A Requests row learns WHO connected, and only from a record that
    /// agrees with its own key.** The hex key cannot be reversed; the body names
    /// the peer; and a body naming someone else is refused, because the id it
    /// yields is what a person names and shares with.
    #[test]
    fn a_session_record_yields_its_peer_id_only_when_it_hashes_to_its_key() {
        let pid = entity_crypto::PeerId::from_public_key(&[9u8; 32]).as_str().to_string();
        let other = entity_crypto::PeerId::from_public_key(&[3u8; 32]).as_str().to_string();
        let hex = identity_hash_hex(&pid).unwrap();
        assert_eq!(peer_id_from_session(&session_naming(&pid), &hex), Some(pid.clone()));
        assert_eq!(
            peer_id_from_session(&session_naming(&other), &hex),
            None,
            "a record filed under one peer's key and naming another was believed"
        );
        assert_eq!(peer_id_from_session(&session_naming("not-a-peer-id"), &hex), None);
        let empty = entity_entity::Entity::new("system/peer/session", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
        assert_eq!(peer_id_from_session(&empty, &hex), None);
    }

    /// A peer id is read once: carried from the last observation, taken from
    /// what this refresh learned, and only the rest are asked for, at most `max`.
    #[test]
    fn a_peer_id_is_read_once_and_the_reads_are_bounded() {
        let row = |hex: &str, pid: Option<&str>| PeerAuthRow {
            peer_id: hex.into(),
            state: AuthState::Pending,
            remote_pid: pid.map(String::from),
            live: false,
            status_seen: None,
            status_read: None,
        };
        let prev = vec![row("AA", Some("2KAna"))];
        let mut rows = vec![row("AA", None), row("BB", None), row("CC", None), row("DD", None)];
        let ask = carry_peer_ids(&mut rows, &prev, &[("BB".into(), "2KBo".into())], 1);
        assert_eq!(rows[0].remote_pid.as_deref(), Some("2KAna"), "a known peer id was read again");
        assert_eq!(rows[1].remote_pid.as_deref(), Some("2KBo"));
        assert_eq!(ask, vec!["CC".to_string()], "the reads were not bounded, or asked for a known peer");
    }

    fn status(value: &str) -> entity_entity::Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (entity_ecf::text("peer_id"), entity_ecf::text("2KAna")),
            (entity_ecf::text("status"), entity_ecf::text(value)),
        ]));
        entity_entity::Entity::new("system/peer/status", data).unwrap()
    }

    /// ⭐ **Connected now is the kernel's liveness record, never the session
    /// record** (11-30 (i): eight past connections read as eight requests).
    #[test]
    fn only_connected_and_suspect_are_live() {
        assert!(live_from_status(&status("connected")));
        assert!(live_from_status(&status("suspect")), "one send error is not a dead peer (§A1)");
        assert!(!live_from_status(&status("disconnected")));
        assert!(!live_from_status(&status("reconnecting")), "an unknown value read as live");
        let empty = entity_entity::Entity::new("system/peer/status", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
        assert!(!live_from_status(&empty));
    }

    /// ⭐⭐ **A liveness record is read once per change.** No record ⇒ not live;
    /// an unchanged record keeps what was read; a changed one keeps its last
    /// answer and is asked for again; a read tagged with an older hash than the
    /// listing now shows is used, and asked for again.
    #[test]
    fn liveness_is_read_once_per_change_and_a_peer_with_no_record_is_not_live() {
        let row = |hex: &str| PeerAuthRow {
            peer_id: hex.into(),
            state: AuthState::Pending,
            remote_pid: None,
            live: false,
            status_seen: None,
            status_read: None,
        };
        let was = |hex: &str, live: bool, h: &str| PeerAuthRow { live, status_seen: Some(h.into()), status_read: Some(h.into()), ..row(hex) };
        let prev = vec![was("AA", true, "h1"), was("BB", true, "h1"), was("CC", true, "h1")];
        let mut rows = vec![row("AA"), row("BB"), row("CC"), row("DD")];
        let listed = vec![("AA".to_string(), "h1".to_string()), ("BB".to_string(), "h2".to_string()), ("DD".to_string(), "h9".to_string())];
        carry_liveness(&mut rows, &prev, &listed, &[("DD".into(), "h8".into(), true)]);
        assert!(rows[0].live, "an unchanged record lost what was read");
        assert!(rows[1].live, "a changed record dropped its last answer before the re-read");
        assert!(!rows[2].live, "a peer with no liveness record read as live");
        assert!(rows[3].live, "a read that landed was not used");
        assert_eq!(
            to_reread(&rows, 4),
            vec![("BB".to_string(), "h2".to_string()), ("DD".to_string(), "h9".to_string())],
            "re-read the changed records and only those"
        );
        assert_eq!(to_reread(&rows, 1).len(), 1, "the re-reads were not bounded");
    }
}
