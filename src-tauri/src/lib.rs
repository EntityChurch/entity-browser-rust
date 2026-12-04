use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use entity_crypto::Keypair;
use entity_peer::{Peer, PeerBuilder, PeerConfig, PeerShared};
use entity_peer::transport::{Connector, WebSocketConnector, WebSocketListener, Listener};
use serde::Serialize;
use tauri::Manager;

mod access_log;
pub mod app_server;
mod backend_log;
// `pub` for `tests/manager_grant_under_enforcement.rs`, which must call the
// SEED THE PRODUCT CALLS rather than a copy of it — see that file's header for
// the drift this closes (`AP89`).
pub mod manager_grant;
mod persistence;
// Public for the same reason `signaling_node` is: `tests/port_mapping.rs` drives
// the real entry points against a fixture router rather than a copy of them.
pub mod port_mapping;
// Public so `tests/signaling_node.rs` can build a node the way
// `start_backend_peer` does. An integration test that hand-rolled its own mount
// would prove the extension works and say nothing about what we ship.
pub mod signaling_node;

/// Best-effort detection of this host's primary LAN IP — the address
/// another device on the same network (e.g. a phone being paired) uses
/// to reach this machine.
///
/// Uses the standard "connect a UDP socket toward a public address and
/// read back the local interface the OS picked" trick: UDP `connect`
/// only sets the socket's default route, so **nothing is transmitted**,
/// and it needs no external crate (supply-chain conscious). Loopback /
/// unspecified results are rejected so we never advertise an
/// unreachable address. Returns `None` when the host is offline.
fn local_lan_ip() -> Option<std::net::IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    // 8.8.8.8 is only a routing hint; no packet leaves the machine.
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip)
    }
}

/// Convert a listener-bound address (which may use the wildcard
/// `0.0.0.0` / `[::]` for "all interfaces") into one that's actually
/// connectable from a client — wildcards are valid to listen on but a
/// browser rejects them as a connect target.
///
/// We substitute the host's **LAN IP** so the reported address is
/// reachable both from the local WebView and from another device on the
/// network (phone pairing). Only when LAN detection fails (host offline)
/// do we fall back to loopback, which still works for the same-machine
/// WebView.
fn connectable_addr(listen_addr: &str) -> String {
    let sub = local_lan_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    listen_addr
        .replace("ws://0.0.0.0:", &format!("ws://{sub}:"))
        .replace("ws://[::]:", &format!("ws://{sub}:"))
        .replace("tcp://0.0.0.0:", &format!("tcp://{sub}:"))
        .replace("tcp://[::]:", &format!("tcp://{sub}:"))
}

/// Render a bound socket address as something a person can type on another
/// device. A wildcard bind (`0.0.0.0`) is not an address anyone can reach; the
/// listener-side twin of [`connectable_addr`], for a `SocketAddr` rather than a
/// URL string.
fn connectable_host(addr: std::net::SocketAddr) -> String {
    if addr.ip().is_unspecified() {
        let host = local_lan_ip().map(|ip| ip.to_string()).unwrap_or_else(|| "127.0.0.1".into());
        format!("{host}:{}", addr.port())
    } else {
        addr.to_string()
    }
}

/// Tree prefix the backend peer exposes its shared filesystem root at.
/// A connected peer (e.g. a paired phone) lists/reads under
/// `entity://{backend}/local/files/shared/…`. See
/// `docs/architecture/reviews/DESIGN-CROSS-DEVICE-FILE-TRANSFER.md` §7.
///
/// ⭐ **THIS ONE IS AUTHORITATIVE** — it is the path actually mounted. Two other
/// declarations have to follow it and no compiler can make them: the browser's
/// `src/domain/files/local_files.rs::SHARE_PREFIX` (this crate is workspace-excluded, so the
/// bin crate cannot import it), and the `local/files/shared/*` resource scope in
/// `manager_grant.rs`, which is the capability that *authorizes* the read.
/// `tools/share-prefix-check.py` in `make lint` compares all three (`B-89`).
/// **If you move this, move those in the same commit.**
const SHARE_PREFIX: &str = "local/files/shared/";

/// Label of the canonical, auto-provisioned system backend peer (B). Exactly
/// one exists per install; it is created idempotently at boot, is un-deletable
/// (mirrors the frontend system peer — S can minimize away but B stays), and is
/// the deterministic File Transfer / pairing target. Additional backend peers
/// created via `create_backend_peer` are advanced and carry other labels.
/// See `docs/architecture/reviews/DESIGN-SYSTEM-BACKEND-PEER.md` §10.
const SYSTEM_BACKEND_LABEL: &str = "system-backend";

/// Ensure the demo share directory exists and always has at least one
/// file to pull, then return its filesystem path.
///
/// **Slice 0 (design §7):** a single hardcoded, writable root over
/// `~/.entity/tori-share`, seeded with `welcome.txt` so a freshly paired
/// phone always sees something to pull. Writable so the phone can also
/// push (upload). Folder-picking + per-peer grants are Phase 1 — this is
/// the narrowest "prove the pipe" surface.
fn ensure_share_root() -> Option<PathBuf> {
    let dir = dirs::home_dir()?.join(".entity").join("tori-share");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::warn!("share root: create {:?} failed: {}", dir, e);
        return None;
    }
    let welcome = dir.join("welcome.txt");
    if !welcome.exists() {
        let body = "Hello from Tori-native! This file crossed the network as \
                    entities — a local/files entity + a content blob/chunks — \
                    with no USB and no cloud.\n";
        if let Err(e) = std::fs::write(&welcome, body) {
            log::warn!("share root: seed welcome.txt failed: {}", e);
        }
    }
    Some(dir)
}

// ---------------------------------------------------------------------------
// Backend peer state
//
// Persistence I/O lives in `persistence.rs` (spec layout per
// GUIDE-PERSISTENCE.md §1: `~/.entity/peers/{name}/{keypair,
// config.toml, store.db}`). The legacy `~/.entity/backend-peers/{peer_id}`
// layout is migrated on startup.
// ---------------------------------------------------------------------------

/// Runtime state for a running backend peer.
#[allow(dead_code)]
struct BackendPeerRuntime {
    peer: Peer,
    shared: Arc<PeerShared>,
    ws_addr: String,
    /// Whether `system/signaling` was mounted on THIS running peer. Recorded at
    /// build time rather than re-read from config, so a toggle flipped after
    /// start cannot make the UI claim a rendezvous nobody mounted.
    signaling_node: bool,
    /// The system peer designated as this backend's manager at start.
    ///
    /// Kept so an **internal** restart (`set_backend_signaling_node`) re-seeds
    /// the same manager grant the original start did. Passing an empty string
    /// there would not error — `seed_manager_grant` logs a warning and returns
    /// — so the designation would be lost quietly, and on an in-memory peer
    /// (no SQLite path) the grant would be gone with it.
    manager_peer_id: String,
    listener_handle: tokio::task::JoinHandle<()>,
    /// The live port-mapping lease, when the user asked for one. `None` means
    /// nobody is asking the router — which is a different state from "asked and
    /// got nothing", and the lease itself carries that second one.
    port_map: Option<(port_mapping::Lease, tokio::task::JoinHandle<()>)>,
}

/// A backend peer managed by the Tauri process.
/// May be stopped (persisted identity only) or running (full peer + listener).
struct BackendPeer {
    peer_id: String,
    /// Seed bytes for reconstructing the keypair (Keypair is not Clone).
    seed: [u8; 32],
    label: Option<String>,
    /// SQLite database file backing this peer's tree, if any. Set when
    /// the peer was loaded from disk with storage_backend = "sqlite".
    /// `None` means in-memory tree (legacy fallback).
    sqlite_path: Option<PathBuf>,
    /// Persisted "serve §6.5 rendezvous" setting for this peer
    /// (`config.toml`). Read at start and resolvable from the environment;
    /// see `signaling_node::resolve_enabled`. **Only meaningful at start** —
    /// the handler is mounted on `PeerBuilder`, so flipping this restarts the
    /// peer rather than taking effect live.
    signaling_node: bool,
    /// Persisted "ask the router to forward my port" setting (`config.toml`).
    /// Read at start like `signaling_node`, and for the same reason: the lease
    /// is bound to the port this run actually got, so flipping it restarts the
    /// peer rather than taking effect live.
    port_mapping: bool,
    /// Persisted "serve the SPA over HTTP" preference (`config.toml`).
    ///
    /// Read **only at startup**, to decide whether to restore the server. The
    /// live toggle drives `SpaServer` directly, so unlike its two neighbours
    /// this field is not consulted when the peer starts — the server is not the
    /// peer's, it just borrows the peer's config file to remember a preference.
    app_server: bool,
    runtime: Option<BackendPeerRuntime>,
}

impl BackendPeer {
    fn is_running(&self) -> bool {
        self.runtime.is_some()
    }

    fn status(&self) -> &'static str {
        if self.is_running() { "running" } else { "stopped" }
    }

    fn ws_addr(&self) -> Option<&str> {
        self.runtime.as_ref().map(|r| r.ws_addr.as_str())
    }

    /// Is this peer serving rendezvous *now*? A stopped peer serves nothing,
    /// whatever its persisted setting says.
    fn serves_signaling(&self) -> bool {
        self.runtime.as_ref().is_some_and(|r| r.signaling_node)
    }

    /// What the router is currently forwarding, if anything. `Disabled` when
    /// nobody asked and when the peer is stopped — a stopped peer's door, if it
    /// still existed, would forward to nothing.
    fn port_map_state(&self) -> port_mapping::MapState {
        self.runtime
            .as_ref()
            .and_then(|r| r.port_map.as_ref())
            .map(|(l, _)| l.state())
            .unwrap_or(port_mapping::MapState::Disabled)
    }

    fn stop(&mut self) {
        if let Some(rt) = self.runtime.take() {
            // Close the door BEFORE dropping the listener, and close it
            // explicitly: a mapping that outlives its listener forwards
            // strangers to a port nothing answers on. `release` marks the state
            // closed synchronously and sends the delete detached, so a router
            // that has stopped answering cannot wedge a stop.
            if let Some((lease, task)) = &rt.port_map {
                lease.release();
                task.abort();
            }
            rt.listener_handle.abort();
            log::info!("Stopped backend peer {}", &self.peer_id[..12.min(self.peer_id.len())]);
        }
    }
}

/// Shared state holding all managed backend peers.
struct BackendPeers {
    peers: Mutex<HashMap<String, BackendPeer>>,
}

/// The SPA server, if the user turned it on.
///
/// **App-scoped, not per-peer**, because only one process can hold the port —
/// putting it on `BackendPeer` would let two peers each claim to be serving and
/// leave the loser silently unbound. The *preference* is persisted on the system
/// backend's `config.toml` (that peer is the singleton, and serving the app and
/// serving the rendezvous are the two halves of "this desktop is the thing the
/// other device connects to"); the *server* lives here.
struct SpaServer {
    running: Mutex<Option<app_server::AppServer>>,
    /// Why the last start attempt failed, when one did.
    ///
    /// Held because *"off"* and *"could not start"* are different facts and the
    /// row had no way to say the second — a failed bind rendered as a plain off
    /// switch, so the operator saw a service they had not disabled with no
    /// reason given. Cleared on a successful start, so a recovered retry cannot
    /// leave the row stuck reporting a fault that is over.
    error: Mutex<Option<String>>,
}

/// Response sent back to the WASM frontend.
#[derive(Serialize, Clone)]
struct BackendPeerResponse {
    peer_id: String,
    label: Option<String>,
    status: String,
    ws_addr: Option<String>,
    /// Whether this peer is serving `system/signaling` **right now**, which is
    /// not the same as the persisted setting: the handler is mounted at build
    /// time, so a peer started before the toggle was flipped is still not a
    /// node. Reported from the running peer so the UI cannot claim a rendezvous
    /// that is not actually mounted.
    signaling_node: bool,
    /// The internet-reachable `ws://` address the router is forwarding to this
    /// peer, when one is actually open.
    ///
    /// **`None` covers four different situations and the UI must not read it as
    /// one** — not asked for, still probing, refused, and behind CGNAT. Which
    /// one it is lives in `port_mapping_note`; this field is only ever an
    /// address that currently works.
    external_addr: Option<String>,
    /// Whether a lease is being maintained at all, i.e. whether the user turned
    /// this on and we found a gateway to ask. Distinct from `external_addr`
    /// being `Some`: asking and getting nothing is the ordinary outcome.
    port_mapping: bool,
    /// Why there is no external address, in a sentence already written for a
    /// person. `None` when there is one, or when nobody asked.
    port_mapping_note: Option<String>,
}

/// The three port-mapping fields, derived from **one** state.
///
/// One function rather than three expressions at six construction sites: the
/// invariant that matters is that they cannot disagree — an address beside a
/// note, or a note beside a working door — and six hand-written copies is
/// exactly where that starts happening.
fn map_fields(s: &port_mapping::MapState) -> (Option<String>, bool, Option<String>) {
    use port_mapping::MapState as M;
    match s {
        M::Disabled => (None, false, None),
        // Probing is "asked, no answer yet", and it carries NO note: a reason
        // shown before there is one would read as a failure that has not
        // happened. The UI's own "checking…" belongs to the `true` here.
        M::Probing => (None, true, None),
        M::Open { external, protocol } => (
            Some(format!("ws://{external}")),
            true,
            Some(format!("forwarded by your router via {protocol}")),
        ),
        M::Closed(why) => (None, true, Some(why.clone())),
    }
}

/// Native-store stats for the system backend, surfaced to the Storage window
/// (`system_backend_store_stats`). `entity_count`/`path_count` are `None` when
/// the peer is stopped (no live store to read); `sqlite_bytes` is the on-disk
/// file size, available regardless.
#[derive(Serialize, Clone)]
struct BackendStoreStats {
    peer_id: String,
    running: bool,
    sqlite_bytes: Option<u64>,
    entity_count: Option<usize>,
    path_count: Option<usize>,
}

// ---------------------------------------------------------------------------
// Tauri IPC commands
// ---------------------------------------------------------------------------

/// Tauri command: receive log messages from the WebView and print to stdout.
#[tauri::command]
fn webview_log(level: String, message: String) {
    match level.as_str() {
        "error" => log::error!("[webview] {}", message),
        "warn" => log::warn!("[webview] {}", message),
        "debug" => log::debug!("[webview] {}", message),
        "trace" => log::trace!("[webview] {}", message),
        _ => log::info!("[webview] {}", message),
    }
}

/// Create a new backend peer. Persists keypair to disk.
/// Does NOT start the peer — call start_backend_peer to boot it.
#[tauri::command]
fn create_backend_peer(
    state: tauri::State<'_, BackendPeers>,
    label: Option<String>,
) -> Result<BackendPeerResponse, String> {
    let keypair = Keypair::generate();
    let seed = keypair.secret_key_bytes();
    let peer_id = keypair.peer_id().to_string();
    log::info!("Creating backend peer: {}", &peer_id[..12.min(peer_id.len())]);

    let sqlite_path = persistence::save_peer(&keypair, label.as_deref());

    let response = BackendPeerResponse {
        peer_id: peer_id.clone(),
        label: label.clone(),
        status: "stopped".into(),
        ws_addr: None,
        signaling_node: false,
        external_addr: None,
        port_mapping: false,
        port_mapping_note: None,
    };

    state.peers.lock().unwrap().insert(peer_id.clone(), BackendPeer {
        peer_id,
        seed,
        label,
        sqlite_path,
        // The same constants `read_config` applies to the `config.toml`
        // `save_peer` just wrote (which names none of these keys), so this
        // session and every later launch agree by construction rather than by
        // two literals someone has to keep in step.
        signaling_node: persistence::DEFAULT_SIGNALING_NODE,
        port_mapping: persistence::DEFAULT_PORT_MAPPING,
        app_server: persistence::DEFAULT_APP_SERVER,
        runtime: None,
    });

    Ok(response)
}

/// Does this environment ask for the **open** (`debug_open_grants`) posture?
/// `B-107`: the answer is NO unless somebody said so, and there are two
/// spellings of saying so because there were two spellings before the flip.
///
/// - `ENTITY_BROWSER_OPEN_GRANTS=1` — the post-flip name. Says what it does.
/// - `ENTITY_BROWSER_ENFORCE=0` — the pre-flip name, read in the only direction
///   that still carries information. **It is not dropped**: it is named in
///   twenty documents and in other repos' runbooks, and a knob that silently
///   stops meaning anything is worse than one that was removed loudly. After
///   the flip `ENFORCE=1` is simply the default restated, so it is accepted and
///   does nothing — which is the truthful behaviour, not a special case.
///
/// Anything else — unset, empty, `0`, a typo — enforces. ⭐ **A typo must land
/// on the SAFE side**, which is the whole reason this is a function with tests
/// rather than two inline `unwrap_or`s: the pre-flip code read
/// `unwrap_or(false)` on a var whose *absence* meant open, so a misspelled
/// opt-in was indistinguishable from not asking, and silently stayed wide.
fn open_grants_requested(open_var: Option<&str>, enforce_var: Option<&str>) -> bool {
    let truthy = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");
    let falsey = |v: &str| v == "0" || v.eq_ignore_ascii_case("false");
    if open_var.is_some_and(truthy) {
        return true;
    }
    // Only the explicit falsehood is honoured here. An unset `ENFORCE` is not a
    // request for anything, and `ENFORCE=1` is the default said out loud.
    enforce_var.is_some_and(falsey)
}

/// Start a stopped backend peer — build Peer, start WS listener.
#[tauri::command]
async fn start_backend_peer(
    state: tauri::State<'_, BackendPeers>,
    peer_id: String,
    // The system peer (S) that manages this backend — designated at start so B
    // can self-seed S's manager grant (DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3
    // Step 1). Empty when no frontend designates a manager (headless spawn).
    manager_peer_id: String,
) -> Result<BackendPeerResponse, String> {
    // Extract what we need under the lock, then release it for async work.
    let (seed, label, sqlite_path, wants_signaling, wants_port_mapping) = {
        let peers = state.peers.lock().unwrap();
        let bp = peers.get(&peer_id)
            .ok_or_else(|| format!("Backend peer {} not found", peer_id))?;
        if bp.is_running() {
            let (em, pm, pn) = map_fields(&bp.port_map_state());
            return Ok(BackendPeerResponse {
                peer_id: bp.peer_id.clone(),
                label: bp.label.clone(),
                status: "running".into(),
                ws_addr: bp.ws_addr().map(String::from),
                signaling_node: bp.serves_signaling(),
                external_addr: em, port_mapping: pm, port_mapping_note: pn,
            });
        }
        (
            bp.seed,
            bp.label.clone(),
            bp.sqlite_path.clone(),
            bp.signaling_node,
            bp.port_mapping,
        )
    };
    let serve_signaling = signaling_node::resolve_enabled(wants_signaling);

    log::info!("Starting backend peer: {}", &peer_id[..12.min(peer_id.len())]);

    let keypair = Keypair::from_seed(seed);
    // ⭐⭐ ENFORCEMENT CUTOVER — **DONE 2026-11-10 (`B-107`).** Enforcement is the
    // default; the open posture is the opt-in. What stood here until this commit
    // was the inverse, and it had outlived its own stated condition:
    //
    //   > *"the enforced flow isn't solid end-to-end in the UI — File Transfer's
    //   > browse path doesn't auto-heal, and the authorize step isn't
    //   > discoverable … flip the default back to enforced once B1 + the
    //   > authorize UX land."* (`BUGLOG-2026-07-14` B1/B2)
    //
    // Both landed, and the sentence did not move — `AP89`, in the file that
    // decides the posture:
    //   · **B1 is fixed.** `src/adapters/entity/ops/execute.rs::execute` is the app's one
    //     dispatch chokepoint and heals a remote 403 by evict + reconnect +
    //     retry-once, citing `BUGLOG-2026-07-14` B1 by name. Every caller heals;
    //     the browse path is not special-cased because it does not have to be.
    //   · **The authorize UX landed.** `app.rs::handle_authorize_peer` authors a
    //     device's grant over the wire via `system/capability:configure`, and
    //     System Overview's Authorizations card is the surface for it.
    //   · **And it is proven under enforcement**, which is the part that was
    //     never true before: `tests/authorize_gate.rs` drives the whole gate with
    //     `debug_open_grants` OFF (including the *is the manager locked out*
    //     risk), and `tests/manager_grant_under_enforcement.rs` proves THIS
    //     FILE'S OWN SEED confers the two reads `app.rs` actually issues.
    //
    // What the old default meant, measured rather than inferred: every shipped
    // desktop build gave `handlers:["*"] resources:["/*/*"] operations:["*"]` to
    // every peer completing a handshake, while mounting the person's share root
    // writable on a `0.0.0.0` listener. One arm of a two-arm product enforcing
    // and the other not is also the widest-blast-radius shape of *"it works when
    // I try it"* we have (`I-1` made the browser arms enforce).
    //
    // ⚠ **The consequence is real and intended:** an already-paired device is
    // refused until it is authorized, and it must re-handshake to pick the grant
    // up (`handle_authorize_peer`'s own note; `B-104`). That is the correct
    // behaviour and it is why `B-109`'s first run has to explain it.
    //
    // ⛔ **Still open, and NOT fixed by this flip** (`B-107` step 3): a refused
    // peer is only visible in System Overview's Authorizations card, which is not
    // in the default cold-boot window set and polls only while it is open —
    // measured on a fresh enforced desktop, which opens Apps / Entity Native Apps
    // / Apps and says nothing about who may reach this machine.
    //
    // (`debug_open_grants` is upstream-deprecated; migrates to `with_seed_policy`
    // when it's cut — tracked in DESIGN-ENFORCEMENT-CUTOVER.)
    let open_grants = open_grants_requested(
        std::env::var("ENTITY_BROWSER_OPEN_GRANTS").ok().as_deref(),
        std::env::var("ENTITY_BROWSER_ENFORCE").ok().as_deref(),
    );
    if open_grants {
        // WARN, not INFO: this is the posture that hands every connecting peer
        // everything, and a person who turned it on deserves to find it in the
        // log without knowing what to grep for.
        log::warn!(
            "⚠ OPEN GRANTS — backend {} grants EVERY connecting peer full access to its \
             tree and its share root, and the listener is on the LAN. Development posture \
             only; unset ENTITY_BROWSER_OPEN_GRANTS to enforce.",
            &peer_id[..12.min(peer_id.len())]
        );
    } else {
        log::info!(
            "backend {} ENFORCES capabilities (default) — an unauthorized peer is refused; \
             authorize devices in System Overview",
            &peer_id[..12.min(peer_id.len())]
        );
    }
    let config = PeerConfig {
        debug_open_grants: open_grants,
        ..PeerConfig::default()
    };

    // --- Bind the listener BEFORE building the peer ---------------------------
    //
    // The order is load-bearing when this peer serves rendezvous: `advertise`
    // publishes the node's endpoint verbatim for other peers to dial, and the
    // only dialable form of it is `connectable_addr(bound_addr)` — which does
    // not exist until the bind has chosen a port. Building the peer first would
    // leave the node advertising either a guess or `0.0.0.0`.
    //
    // Binding is not accepting: `server::run` below is what starts serving, and
    // it still happens after the manager grant and the share root are seeded.
    // A side benefit — a port conflict now fails before we build a peer and open
    // its SQLite store, instead of after.
    //
    // Bind ALL interfaces (`0.0.0.0`) by default so the listener is
    // reachable from other devices on the LAN — the reported address is
    // the host's real LAN IP (connectable_addr), which is what QR pairing
    // a phone needs. The first backend peer takes the well-known port
    // 4041, subsequent peers get dynamic ports.
    //
    // Security (C3): a `0.0.0.0` bind exposes the peer to the local
    // network. That is the intended desktop posture here (pairing). Lock
    // it back down to loopback-only with ENTITY_BROWSER_LOOPBACK_ONLY=1
    // (the e2e sets this to keep its same-host expectations). See
    // STANDARDS-RELEASE-ACCEPTANCE §6.D.
    let has_running_peer = {
        let peers = state.peers.lock().unwrap();
        peers.values().any(|bp| bp.peer_id != peer_id && bp.is_running())
    };
    let loopback_only = std::env::var("ENTITY_BROWSER_LOOPBACK_ONLY")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let host = if loopback_only { "127.0.0.1" } else { "0.0.0.0" };
    // **The first backend peer gets its port or does not start (2026-11-12).** It
    // used to slide to a random port when 4041 was taken, logged at info, so the
    // address a person paired against was sometimes 4041 and sometimes not —
    // the same silent move the app server stopped making on 2026-09-07. Moving
    // is now something a caller asks for (`ENTITY_BROWSER_PEER_PORT=0`), never
    // something a bind decides. Second and later peers still take any port.
    let port = if has_running_peer { 0 } else { peer_port()? };
    let bind_addr = format!("{host}:{port}");
    let listener = WebSocketListener::bind(&bind_addr)
        .await
        .map_err(|e| port_refusal("peer listener", port, PEER_PORT_VAR, &e.to_string()))?;
    let bound_addr = listener.local_addr();
    // Reported / connect address: listener.local_addr() returns the
    // bound address, which uses 0.0.0.0 when binding to all
    // interfaces. Browsers can't connect to 0.0.0.0, so we
    // substitute the loopback address for the reported value.
    let ws_addr = connectable_addr(&bound_addr);
    // The port the router is asked to forward. Parsed from the BOUND address,
    // never from the requested one: a second peer, or `ENTITY_BROWSER_PEER_PORT=0`,
    // asks for any port, and mapping the port we wanted rather than the one we
    // got would forward strangers to somebody else's listener.
    //
    // `Option`, not `unwrap_or(0)`: port 0 means "any port" to a bind and
    // nothing at all to a router, so a parse failure must skip the mapping
    // rather than ask for a door onto nowhere.
    let bound_port: Option<u16> =
        bound_addr.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p != 0);

    let mut builder = PeerBuilder::new()
        .keypair(keypair)
        .config(config)
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        // Inbound access log: correlate the caller (wire hook) with the target +
        // outcome (dispatch hook) so S can see "who reached into my share, and
        // did I allow it" — streamed to the WebView via `backend_access_log_tail`.
        .with_wire_hook("entity-browser/access-log", access_log::on_wire)
        .with_dispatch_hook("entity-browser/access-log", access_log::on_dispatch);

    // Wire SQLite-backed tree storage when a path is configured for
    // this peer. Without this, the tree is in-memory only and resets
    // on every restart (the earlier behavior).
    if let Some(ref db_path) = sqlite_path {
        log::info!("Backend peer {} using SQLite store at {:?}",
            &peer_id[..12.min(peer_id.len())], db_path);
        builder = builder
            .sqlite(db_path)
            .map_err(|e| format!("Failed to open SQLite store at {:?}: {}", db_path, e))?;
    } else {
        log::warn!("Backend peer {} has no SQLite path; tree state will not persist",
            &peer_id[..12.min(peer_id.len())]);
    }

    // --- The rendezvous decision: BOTH halves, or neither ---------------------
    //
    // `mount` returns the handler and its admission grant together precisely so
    // this call site cannot install one without the other [AP22]. The failure it
    // prevents — a handler mounted with no seed policy, which works for everyone
    // until capabilities are enforced and then 403s — **used to be invisible in a
    // default build.** Since `B-107` the default enforces, so a missing seed
    // policy now breaks in the ordinary run rather than in somebody's opt-in.
    if serve_signaling {
        let mount = signaling_node::mount(&ws_addr, &peer_id);
        log::info!(
            "Backend peer {} SERVES §6.5 rendezvous at {} — any peer reaching \
             this listener may offer/collect (system/signaling only; the file \
             share is not widened)",
            &peer_id[..12.min(peer_id.len())],
            mount.endpoint
        );
        builder = builder
            .with_seed_policy(mount.seed_policy)
            .handler(mount.handler);
    }

    let peer = builder
        .build()
        .map_err(|e| format!("Failed to build peer: {}", e))?;

    let shared = peer.shared();
    peer.start_engines(&shared);

    // Seed the manager grant for S on B's own tree, before the listener opens.
    // The only pre-authored grant in the locked-down posture, and since `B-107`
    // it is **load-bearing in every default build** rather than inert behind an
    // opt-in — if it is wrong, the person's own frontend loses its read of its
    // own backend. That it confers exactly the reads `app.rs` issues is proven
    // over the wire by `tests/manager_grant_under_enforcement.rs`, which calls
    // this same function rather than describing it.
    manager_grant::seed_manager_grant(&shared, &peer_id, &manager_peer_id).await;

    // Mount the demo share root so a paired phone can list/read files over
    // the connection (DESIGN-CROSS-DEVICE-FILE-TRANSFER §7, Slice 0). The
    // handler is built into every Peer; we only add a root mapping. Failure
    // here is non-fatal — the peer still runs, just with nothing to share.
    if let Some(share_dir) = ensure_share_root() {
        let cfg = entity_peer::local_files::RootConfigData {
            prefix: SHARE_PREFIX.to_string(),
            filesystem_root: share_dir.to_string_lossy().into_owned(),
            // The root is writable at the handler level so a paired peer CAN
            // pull (read) and push (write). **Which of those a given device may
            // actually do is gated by its authored grant** — `FileTransfer` =
            // list+read, `FileTransferRw` adds write+delete (`backend_auth.rs`),
            // an ungranted peer denied outright — and since `B-107` that gate is
            // on by default. ⚠ `read_only: false` is therefore NOT the
            // permission; it is the ceiling the grant is drawn from. In the
            // opt-out open posture (`ENTITY_BROWSER_OPEN_GRANTS=1`) there is no
            // grant between a connected peer and this ceiling, which is exactly
            // why that posture is development-only.
            read_only: false,
            ..Default::default()
        };
        match peer.local_files_handler().add_root_async("shared", cfg).await {
            Ok(()) => log::info!(
                "Backend peer {} sharing {:?} at {}",
                &peer_id[..12.min(peer_id.len())],
                share_dir,
                SHARE_PREFIX
            ),
            Err(e) => log::warn!("Failed to mount share root: {}", e),
        }
    }

    log::info!(
        "Backend peer {} listening on {} (reported as {})",
        &peer_id[..12.min(peer_id.len())],
        bound_addr,
        ws_addr
    );

    let shared_for_run = shared.clone();
    let pid_for_task = peer_id.clone();
    let listener_handle = tokio::spawn(async move {
        if let Err(e) = entity_peer::server::run(listener, shared_for_run).await {
            log::error!("Backend peer {} listener error: {}", &pid_for_task[..12.min(pid_for_task.len())], e);
        }
    });

    // --- Ask the router for a door, if the user asked us to -------------------
    //
    // Runs AFTER the listener is serving and never blocks it: the probe is a
    // few UDP packets to the gateway and its expected outcome on most routers
    // is silence (they speak only UPnP IGD). A peer whose start depended on
    // this would take seconds longer to boot for a feature that usually
    // reports "no". The bound port is what gets mapped, so this necessarily
    // follows the bind.
    let port_map: Option<(port_mapping::Lease, tokio::task::JoinHandle<()>)> =
        if port_mapping::resolve_enabled(wants_port_mapping) {
            match (port_mapping::default_gateway_v4(), local_lan_ip(), bound_port) {
                (Ok(gw), Some(std::net::IpAddr::V4(me)), Some(port)) => {
                    let (lease, task) = port_mapping::Lease::spawn(gw, me, port);
                    Some((lease, task))
                }
                (Err(e), _, _) => {
                    log::info!("port mapping: not asking — {e}");
                    None
                }
                (_, _, None) => {
                    log::warn!("port mapping: not asking — could not read a port out of {bound_addr}");
                    None
                }
                (_, me, _) => {
                    // A v6-only or absent LAN address: PCP wants this host's v4
                    // address on the link to the gateway, and guessing one would
                    // earn ADDRESS_MISMATCH from the server.
                    log::info!("port mapping: not asking — no IPv4 LAN address ({me:?})");
                    None
                }
            }
        } else {
            None
        };

    let response = BackendPeerResponse {
        peer_id: peer_id.clone(),
        label: label.clone(),
        status: "running".into(),
        ws_addr: Some(ws_addr.clone()),
        signaling_node: serve_signaling,
        // Deliberately NOT the lease's state: the probe has only just started,
        // so anything but "asked" here would be a guess. The UI learns the
        // answer from the next status poll, which is where a lease that takes a
        // second to answer belongs.
        external_addr: None,
        port_mapping: port_map.is_some(),
        port_mapping_note: None,
    };

    // Update the peer with runtime state.
    let mut peers = state.peers.lock().unwrap();
    if let Some(bp) = peers.get_mut(&peer_id) {
        bp.runtime = Some(BackendPeerRuntime {
            peer,
            shared,
            ws_addr,
            signaling_node: serve_signaling,
            manager_peer_id,
            listener_handle,
            port_map,
        });
    }

    Ok(response)
}

/// Stop a running backend peer. Keeps the persisted identity.
#[tauri::command]
fn stop_backend_peer(
    state: tauri::State<'_, BackendPeers>,
    peer_id: String,
) -> Result<BackendPeerResponse, String> {
    let mut peers = state.peers.lock().unwrap();
    let bp = peers.get_mut(&peer_id)
        .ok_or_else(|| format!("Backend peer {} not found", peer_id))?;
    bp.stop();
    Ok(BackendPeerResponse {
        peer_id: bp.peer_id.clone(),
        label: bp.label.clone(),
        status: "stopped".into(),
        ws_addr: None,
        // A stopped peer serves nothing, whatever it is configured to serve —
        // and `stop()` has just released its port mapping, so reporting an
        // external address here would name a door that was closed a line ago.
        signaling_node: false,
        external_addr: None,
        port_mapping: false,
        port_mapping_note: None,
    })
}

/// Turn this backend's §6.5 rendezvous on or off, persistently.
///
/// **Restarts the peer when it is running**, and that is not an implementation
/// shortcut — `system/signaling` is mounted on `PeerBuilder`, so there is no
/// way to add or remove a handler on a live peer. Doing the restart here rather
/// than asking the user to stop and start means the toggle's observable effect
/// matches its label; the alternative is a control that silently does nothing
/// until the next launch.
///
/// The restart drops in-flight connections. That is honest for this operation
/// (§1.3: a node holds nothing durable, and losing one drops in-flight
/// handshakes and nothing that mattered) and it is why the UI says so.
///
/// Returns the peer's state **after** the change, so a caller never has to
/// assume the flip took: `signaling_node` in the response is read from the
/// running peer, not from the setting we just wrote.
#[tauri::command]
async fn set_backend_signaling_node(
    state: tauri::State<'_, BackendPeers>,
    peer_id: String,
    enabled: bool,
) -> Result<BackendPeerResponse, String> {
    set_backend_flag(state, peer_id, enabled, Flag::SignalingNode).await
}

/// Ask the router to forward this backend's port, or stop asking. Persistent.
///
/// **Restarts the peer for the same reason the rendezvous toggle does**, and
/// one more: the lease is bound to the port this run actually bound, so a
/// toggle that took effect live would have to reason about a listener that may
/// since have moved. Restarting means the lease is always for the port that is
/// serving right now.
///
/// Turning it **off** releases the mapping — `stop()` does that on the way
/// through, so the door is closed before the peer comes back up without one.
#[tauri::command]
async fn set_backend_port_mapping(
    state: tauri::State<'_, BackendPeers>,
    peer_id: String,
    enabled: bool,
) -> Result<BackendPeerResponse, String> {
    set_backend_flag(state, peer_id, enabled, Flag::PortMapping).await
}

/// Which persisted per-peer capability a toggle is flipping.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flag {
    SignalingNode,
    PortMapping,
}

/// The body both toggles share: persist, land it in memory, restart if running.
///
/// Parameterized rather than copied, and the reason is the restart sequence
/// below — reading the manager peer-id *before* `stop()` takes the runtime that
/// holds it. A second hand-written copy of that ordering is where the
/// designation gets lost silently on one of the two toggles.
async fn set_backend_flag(
    state: tauri::State<'_, BackendPeers>,
    peer_id: String,
    enabled: bool,
    flag: Flag,
) -> Result<BackendPeerResponse, String> {
    let persisted = match flag {
        Flag::SignalingNode => persistence::set_signaling_node(&peer_id, enabled),
        Flag::PortMapping => persistence::set_port_mapping(&peer_id, enabled),
    };
    if !persisted {
        return Err(format!(
            "Could not persist the setting for backend peer {}",
            &peer_id[..12.min(peer_id.len())]
        ));
    }

    // Land the new value on the in-memory record, and find out whether we have
    // to restart. Both under one lock acquisition, released before the await.
    let (was_running, manager) = {
        let mut peers = state.peers.lock().unwrap();
        let bp = peers
            .get_mut(&peer_id)
            .ok_or_else(|| format!("Backend peer {} not found", peer_id))?;
        match flag {
            Flag::SignalingNode => bp.signaling_node = enabled,
            Flag::PortMapping => bp.port_mapping = enabled,
        }
        // Read the manager BEFORE stopping — `stop()` takes the runtime that
        // holds it, and restarting with an empty manager loses the designation
        // silently rather than failing.
        let manager = bp
            .runtime
            .as_ref()
            .map(|r| r.manager_peer_id.clone())
            .unwrap_or_default();
        let running = bp.is_running();
        if running {
            bp.stop();
        }
        (running, manager)
    };

    if !was_running {
        // Nothing to restart: the setting applies at the next start, and the
        // response says `signaling_node: false` because a stopped peer is not
        // serving anything yet.
        let peers = state.peers.lock().unwrap();
        let bp = peers
            .get(&peer_id)
            .ok_or_else(|| format!("Backend peer {} not found", peer_id))?;
        let (em, pm, pn) = map_fields(&bp.port_map_state());
        return Ok(BackendPeerResponse {
            peer_id: bp.peer_id.clone(),
            label: bp.label.clone(),
            status: bp.status().into(),
            ws_addr: bp.ws_addr().map(String::from),
            signaling_node: bp.serves_signaling(),
            external_addr: em, port_mapping: pm, port_mapping_note: pn,
        });
    }

    // Restart so the mount decision is re-made. The manager designation is
    // re-seeded by `start_backend_peer` from the same argument the original
    // start used; an empty string is the headless case it already handles.
    start_backend_peer(state, peer_id, manager).await
}

/// Delete a backend peer entirely — stop if running, remove from disk.
#[tauri::command]
fn delete_backend_peer(
    state: tauri::State<'_, BackendPeers>,
    peer_id: String,
) -> Result<(), String> {
    let mut peers = state.peers.lock().unwrap();
    // The canonical system backend is un-deletable — it is auto-provisioned at
    // every boot (mirrors the frontend system peer). Refuse loudly rather than
    // let a delete succeed only to have B reappear on the next launch, which
    // would read as a broken control. Additional backends delete normally.
    if peers.get(&peer_id).and_then(|bp| bp.label.as_deref()) == Some(SYSTEM_BACKEND_LABEL) {
        return Err("The system backend peer cannot be deleted".to_string());
    }
    if let Some(mut bp) = peers.remove(&peer_id) {
        bp.stop();
        persistence::delete_peer(&peer_id);
        Ok(())
    } else {
        Err(format!("Backend peer {} not found", peer_id))
    }
}

/// Set the backend's `tracing` level at runtime (`off`/`error`/…/`trace`), from
/// the System Backend window's level control. Swaps the reload filter.
#[tauri::command]
fn set_backend_log_level(level: String) -> Result<(), String> {
    backend_log::set_level(&level)
}

/// The backend's current `tracing` level, for the window to pre-select its
/// level control on open.
#[tauri::command]
fn get_backend_log_level() -> String {
    backend_log::current_level()
}

/// The backend's shared-files directory on disk — the real filesystem location
/// behind the `local/files/shared/` tree prefix a paired device browses. Shown
/// in the System Backend window so the operator knows *where* shared files land
/// (answers "what is local/files/shared"). System-level, not per-peer.
#[tauri::command]
fn system_backend_share_path() -> Option<String> {
    ensure_share_root().map(|p| p.to_string_lossy().into_owned())
}

/// Tail the backend peer's captured `tracing` output for the System Backend
/// window's live log stream (DESIGN §4). Returns every buffered line after the
/// caller's `after` cursor plus the new cursor to poll with next. In-memory ring
/// (`backend_log`), so this is process-lifetime only — no durable history.
#[tauri::command]
fn backend_log_tail(after: u64) -> backend_log::LogTail {
    backend_log::tail(after)
}

/// Tail the backend peer's **inbound access log** — who reached into this
/// device's share, what they hit, and whether it was allowed or denied. Wire +
/// dispatch hooks are stitched by `request_id` in `access_log`; the WebView
/// folds these into the app-tier Access Log (direction = Inbound). Same in-memory
/// ring + cursor contract as `backend_log_tail`.
#[tauri::command]
fn backend_access_log_tail(after: u64) -> access_log::AccessTail {
    access_log::tail(after)
}

/// Storage stats for the canonical system backend's **native** store, so the
/// Storage window can surface it (it otherwise sees only the frontend arms —
/// B is a remote peer over the connection pool, its SQLite store lives in this
/// process and is reachable only over IPC). On-disk size comes from the SQLite
/// file (present even when B is stopped); live entity/path counts come from the
/// running peer's store (`None` when stopped). System-level, not per-peer.
#[tauri::command]
fn system_backend_store_stats(state: tauri::State<'_, BackendPeers>) -> Option<BackendStoreStats> {
    let peers = state.peers.lock().unwrap();
    let bp = peers
        .values()
        .find(|bp| bp.label.as_deref() == Some(SYSTEM_BACKEND_LABEL))?;
    let sqlite_bytes = bp
        .sqlite_path
        .as_ref()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len());
    let (entity_count, path_count) = match &bp.runtime {
        Some(rt) => (
            Some(rt.peer.content_store().len()),
            Some(rt.peer.location_index().len_prefix("")),
        ),
        None => (None, None),
    };
    Some(BackendStoreStats {
        peer_id: bp.peer_id.clone(),
        running: bp.is_running(),
        sqlite_bytes,
        entity_count,
        path_count,
    })
}

/// List all managed backend peers (running and stopped).
#[tauri::command]
fn list_backend_peers(state: tauri::State<'_, BackendPeers>) -> Vec<BackendPeerResponse> {
    let peers = state.peers.lock().unwrap();
    peers.values().map(|bp| {
        let (external_addr, port_mapping, port_mapping_note) = map_fields(&bp.port_map_state());
        BackendPeerResponse {
            peer_id: bp.peer_id.clone(),
            label: bp.label.clone(),
            status: bp.status().into(),
            ws_addr: bp.ws_addr().map(String::from),
            signaling_node: bp.serves_signaling(),
            external_addr, port_mapping, port_mapping_note,
        }
    }).collect()
}

/// What the SPA server is doing, for the System Overview row.
#[derive(serde::Serialize, Clone)]
struct AppServerStatus {
    /// Is a server bound right now.
    serving: bool,
    /// The URL to type on the other device. `None` when not serving.
    url: Option<String>,
    /// The rendezvous a fresh visitor will be provisioned with, if any.
    ///
    /// Reported separately from `serving` because the two are independent and
    /// the difference is exactly what a person needs to know: serving with a
    /// node means the other device types a URL and is done; serving without one
    /// means it still has to add a connector by hand.
    node_peer_id: Option<String>,
    /// Why it is not serving, when it was asked to and could not. Carries the
    /// backend's own sentence (which names the port), because a generic
    /// "failed" sends the reader nowhere.
    error: Option<String>,
}

/// The rendezvous a freshly-loaded browser should be pointed at: this desktop's
/// own, when a managed peer is actually serving one *right now*.
///
/// Reads `serves_signaling()` (the running peer) rather than the persisted flag,
/// for the reason that field's own doc gives: a peer started before the toggle
/// was flipped is not a node, and provisioning a browser with a rendezvous
/// nobody mounted is worse than provisioning it with none — it fails as "nobody
/// is at the bucket", which reads as the *other* person's fault.
fn current_node_hint(state: &BackendPeers) -> Option<app_server::NodeHint> {
    let peers = state.peers.lock().unwrap();
    peers.values().find(|bp| bp.serves_signaling()).map(|bp| app_server::NodeHint {
        peer_id: bp.peer_id.clone(),
        // `ws_addr` is the bound address, which may be the wildcard; a remote
        // browser cannot dial `0.0.0.0`.
        ws_addr: connectable_addr(bp.ws_addr().unwrap_or_default()),
    })
}

/// Turn the SPA server on or off. Takes effect **immediately** — no peer
/// restart, no dropped connections, because this is an independent listener.
#[tauri::command]
fn set_backend_app_server(
    peers: tauri::State<'_, BackendPeers>,
    spa: tauri::State<'_, SpaServer>,
    app: tauri::AppHandle,
    peer_id: String,
    enabled: bool,
) -> Result<AppServerStatus, String> {
    persistence::set_app_server(&peer_id, enabled);
    let mut running = spa.running.lock().unwrap();
    let mut error = spa.error.lock().unwrap();
    if enabled {
        if running.is_none() {
            // **Report the failure in the row rather than returning `Err`.** An
            // `Err` here surfaces as a toggle that snapped back with a console
            // line nobody sees; the whole point of this change is that a port
            // clash is visible on screen, in the row it concerns.
            match start_spa_server(&app) {
                Ok(server) => {
                    log::info!("app-server: serving at {}", server.url());
                    *running = Some(server);
                    *error = None;
                }
                Err(e) => {
                    log::error!("app-server: {e}");
                    *error = Some(e);
                }
            }
        }
    } else {
        // Dropping the handle stops the accept loop. Switching off deliberately
        // is not a fault, so it clears any recorded one.
        *running = None;
        *error = None;
    }
    Ok(spa_status(&running, &error, &peers))
}

#[tauri::command]
fn app_server_status(
    peers: tauri::State<'_, BackendPeers>,
    spa: tauri::State<'_, SpaServer>,
) -> AppServerStatus {
    spa_status(&spa.running.lock().unwrap(), &spa.error.lock().unwrap(), &peers)
}

fn spa_status(
    running: &Option<app_server::AppServer>,
    error: &Option<String>,
    peers: &BackendPeers,
) -> AppServerStatus {
    AppServerStatus {
        serving: running.is_some(),
        url: running.as_ref().map(|s| s.url()),
        node_peer_id: current_node_hint(peers).map(|n| n.peer_id),
        // Only when nothing is bound. A stale failure beside a live socket
        // would report a fault the retry already cleared.
        error: if running.is_some() { None } else { error.clone() },
    }
}

/// Bind the server, giving it a per-request view of the current rendezvous.
///
/// The hint is a **closure, not a captured value**: the user can flip the
/// rendezvous after the server is up, and a visitor arriving afterwards must get
/// the node that exists then, not the one that existed at bind time.
/// Bring the SPA server up if any peer is configured to serve it and it is not
/// already running. Idempotent; safe to call from more than one place.
///
/// **One expression, two callers, and the second caller is the whole reason it
/// exists.** The setup hook runs before any peer has been auto-provisioned, so
/// on a genuinely first launch the persisted set is *empty* and there is
/// nothing to restore — the peer that wants the server is created moments later
/// by the WebView's `ensure_system_backend` call. With the restore living only
/// at setup, the on-by-default app server did not serve until the **second**
/// launch, which is precisely the launch nobody verifying a fresh install
/// performs. Found by asking what the new default reaches, not by a failing
/// test: the native tests cover the flag's value and cannot see who reads it.
fn ensure_spa_server(app: &tauri::AppHandle, spa: &SpaServer, peers: &BackendPeers) {
    if !peers.peers.lock().unwrap().values().any(|bp| bp.app_server) {
        return;
    }
    let mut running = spa.running.lock().unwrap();
    if running.is_some() {
        return;
    }
    match start_spa_server(app) {
        Ok(server) => {
            log::info!("app-server: serving at {}", server.url());
            *running = Some(server);
            *spa.error.lock().unwrap() = None;
        }
        // **At launch, a port we cannot bind STOPS the application (2026-11-11, `B-130`).**
        // This used to record the error for one System Overview row and carry on; the
        // operator's two browsers then loaded a six-day-old build from the process that
        // held the port, and nothing on screen said so. A desktop that is not serving
        // what it says it serves is not a degraded desktop, it is a wrong one.
        Err(e) => {
            log::error!("app-server: {e}");
            eprintln!("\n!! entity-browser-tauri: refusing to run. {e}\n");
            app.exit(1);
        }
    }
}

fn start_spa_server(app: &tauri::AppHandle) -> Result<app_server::AppServer, String> {
    let handle = app.clone();
    let port = configured_port(APP_PORT_VAR, app_server::DEFAULT_PORT)?;
    app_server::start(app.clone(), port, move || {
        current_node_hint(&handle.state::<BackendPeers>())
    })
}

/// The peer listener's port when nothing overrides it.
const DEFAULT_PEER_PORT: u16 = 4041;
/// Overrides for the two fixed ports. `0` means "any free port" — a caller
/// asking to move, which is the only way either port moves.
const APP_PORT_VAR: &str = "ENTITY_BROWSER_APP_PORT";
const PEER_PORT_VAR: &str = "ENTITY_BROWSER_PEER_PORT";

fn peer_port() -> Result<u16, String> {
    configured_port(PEER_PORT_VAR, DEFAULT_PEER_PORT)
}

fn configured_port(var: &str, default: u16) -> Result<u16, String> {
    parse_port(var, std::env::var(var).ok().as_deref(), default)
}

/// An unset variable is the default; anything set must be a port. A typo must
/// not quietly become the default, or the person who set it tests one port and
/// believes another.
fn parse_port(var: &str, raw: Option<&str>, default: u16) -> Result<u16, String> {
    match raw.map(str::trim) {
        None | Some("") => Ok(default),
        Some(v) => v.parse::<u16>().map_err(|_| format!("{var}={v:?} is not a port number")),
    }
}

/// The sentence a held port produces. It names the port and the knob, because
/// *"could not bind"* alone sends a person to the log to find out which.
fn port_refusal(what: &str, port: u16, var: &str, cause: &str) -> String {
    format!(
        "the {what} could not take port {port} ({cause}). Something else is holding it — \
         find it with `ss -ltnp 'sport = :{port}'` and stop it, or set {var} to another port \
         (0 = any free port)."
    )
}

/// Refuse at launch when the peer listener's port is already taken.
///
/// The listener itself binds later — the WebView's `ensure_system_backend`
/// creates the peer after boot — so without this the refusal would arrive as a
/// failed call inside the app rather than as a desktop that did not start.
fn preflight_peer_port() -> Result<(), String> {
    let port = peer_port()?;
    if port == 0 {
        return Ok(());
    }
    std::net::TcpListener::bind(("0.0.0.0", port))
        .map(drop)
        .map_err(|e| port_refusal("peer listener", port, PEER_PORT_VAR, &e.to_string()))
}

/// One identity present in the machine-wide store that Tori does not manage.
#[derive(serde::Serialize, Clone)]
struct UnmanagedIdentityResponse {
    /// The directory name its owning tool chose — the only label we have.
    name: String,
    peer_id: String,
}

/// List the identities in `~/.entity/peers/` that Tori did **not** create.
///
/// They are real peer identities on this computer and saying so is honest; what
/// would not be honest is listing them beside the managed peers as though the
/// app could start them. It cannot, and must not — see
/// `persistence::is_tauri_managed`.
///
/// **On demand.** A developer box accumulates these in the thousands (measured:
/// 1511 against 3 managed), and the startup path has no reason to parse a
/// keypair for each one.
#[tauri::command]
fn list_unmanaged_identities() -> Vec<UnmanagedIdentityResponse> {
    persistence::list_unmanaged_identities()
        .into_iter()
        .map(|i| UnmanagedIdentityResponse { name: i.name, peer_id: i.peer_id })
        .collect()
}

/// JavaScript that intercepts console.log/warn/error and forwards
/// to the Tauri backend via invoke("webview_log").
/// Also installs a global error handler to catch WASM crashes.
const CONSOLE_BRIDGE_JS: &str = r#"
(function() {
    if (window.__ENTITY_CONSOLE_BRIDGE__) return;
    window.__ENTITY_CONSOLE_BRIDGE__ = true;
    const T = window.__TAURI__;
    if (!T || !T.core || !T.core.invoke) return;
    const orig = { log: console.log.bind(console), warn: console.warn.bind(console), error: console.error.bind(console), debug: console.debug.bind(console) };
    function forward(level, args) {
        try {
            const msg = Array.from(args).map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ');
            T.core.invoke('webview_log', { level: level, message: msg });
        } catch(e) {}
    }
    console.log = function() { orig.log.apply(null, arguments); forward('info', arguments); };
    console.warn = function() { orig.warn.apply(null, arguments); forward('warn', arguments); };
    console.error = function() { orig.error.apply(null, arguments); forward('error', arguments); };
    console.debug = function() { orig.debug.apply(null, arguments); forward('debug', arguments); };

    // Catch uncaught errors (including WASM RuntimeError).
    window.addEventListener('error', function(e) {
        forward('error', ['[UNCAUGHT] ' + e.message + ' at ' + (e.filename || '?') + ':' + (e.lineno || '?')]);
        if (e.error && e.error.stack) {
            forward('error', ['[STACK] ' + e.error.stack]);
        }
    });
    window.addEventListener('unhandledrejection', function(e) {
        forward('error', ['[UNHANDLED PROMISE] ' + (e.reason || e)]);
    });

    // Monitor WASM memory usage — log periodically and on errors.
    function logWasmMemory(label) {
        try {
            // wasm-bindgen exposes the memory object on the WASM instance
            var mem = null;
            if (typeof wasm_bindgen !== 'undefined' && wasm_bindgen.memory) {
                mem = wasm_bindgen.memory();
            }
            if (mem && mem.buffer) {
                var mb = (mem.buffer.byteLength / 1048576).toFixed(1);
                forward('info', ['[WASM memory] ' + label + ': ' + mb + 'MB']);
            }
        } catch(e) {}
    }
    // Log memory after init settles.
    setTimeout(function() { logWasmMemory('after-init'); }, 2000);
    setTimeout(function() { logWasmMemory('steady-state'); }, 10000);

    orig.log('[console bridge] attached');
    forward('info', ['[console bridge] attached and forwarding to stdout']);
})();
"#;

/// Reuse-or-create the persisted backend peer labelled `label`, then start it
/// (build → seed the manager grant for `manager_peer_id` → mount the share →
/// bind the listener). Idempotent: a second call with the same label returns
/// the already-running peer (via `start_backend_peer`'s running short-circuit).
/// Reusing by a stable label keeps one identity across restarts and avoids
/// accumulating junk peers in `~/.entity/peers`.
///
/// The shared core behind `ensure_system_backend` (production auto-provision,
/// label `system-backend`, manager = S) and `autostart_listener` (the E2E hook,
/// label `autostart`, empty manager).
async fn ensure_backend_peer(
    state: tauri::State<'_, BackendPeers>,
    label: &str,
    manager_peer_id: String,
) -> Result<BackendPeerResponse, String> {
    let peer_id = {
        let mut peers = state.peers.lock().unwrap();
        if let Some(existing) =
            peers.values().find(|bp| bp.label.as_deref() == Some(label))
        {
            existing.peer_id.clone()
        } else {
            let kp = Keypair::generate();
            let seed = kp.secret_key_bytes();
            let pid = kp.peer_id().to_string();
            let lbl = Some(label.to_string());
            let sqlite_path = persistence::save_peer(&kp, lbl.as_deref());
            peers.insert(
                pid.clone(),
                BackendPeer {
                    peer_id: pid.clone(),
                    seed,
                    label: lbl,
                    sqlite_path,
                    // Same constants as `create_backend_peer` and
                    // `read_config` — see the note there.
                    signaling_node: persistence::DEFAULT_SIGNALING_NODE,
                    port_mapping: persistence::DEFAULT_PORT_MAPPING,
                    app_server: persistence::DEFAULT_APP_SERVER,
                    runtime: None,
                },
            );
            pid
        }
    };

    // Reuse the production command implementation so every entry point exercises
    // the exact same listener-build path as a real user click.
    start_backend_peer(state, peer_id, manager_peer_id).await
}

/// Auto-provision the canonical **system backend peer** (B) and return its id +
/// WS address. Idempotent across restarts and reloads (stable `system-backend`
/// identity + `start_backend_peer`'s running short-circuit). `manager_peer_id`
/// is the frontend system peer (S), which B self-seeds as its manager grant so
/// the authorize gate has an authority. ⭐ Since `B-107` that is not a
/// preparation for a future cutover: capabilities are enforced by default, so
/// **this call is what gives the person's own frontend its read of its own
/// backend**, and a boot that skips it leaves the device surface blank.
///
/// Driven by the WebView (S) at boot — `src-tauri` setup does not know S's
/// peer-id, and the manager grant is load-bearing, so S makes the call. This is
/// the production replacement for the manual create → start dance.
/// See `DESIGN-SYSTEM-BACKEND-PEER.md` §10.2.
///
/// **It also brings the app server up on a first launch.** The setup hook's
/// restore ran before this peer existed, so without this a fresh install
/// serves the SPA only from its second launch. Scoped to the production
/// auto-provision deliberately — `autostart_listener` shares
/// `ensure_backend_peer` and is the E2E hook, which should not start binding a
/// second port because the production path wanted one.
#[tauri::command]
async fn ensure_system_backend(
    state: tauri::State<'_, BackendPeers>,
    spa: tauri::State<'_, SpaServer>,
    app: tauri::AppHandle,
    manager_peer_id: String,
) -> Result<BackendPeerResponse, String> {
    let resp = ensure_backend_peer(state.clone(), SYSTEM_BACKEND_LABEL, manager_peer_id).await?;
    ensure_spa_server(&app, &spa, &state);
    Ok(resp)
}

/// Test-only autostart entry point. Drives the same production listener-start
/// path as a real user click, without a click. No manager peer in this headless
/// context (empty manager → grant seed skipped); its own `autostart` label
/// keeps a stable per-test identity distinct from the `system-backend` peer.
async fn autostart_listener(
    app_handle: &tauri::AppHandle,
) -> Result<(String, String), String> {
    let state = app_handle.state::<BackendPeers>();
    let response = ensure_backend_peer(state, "autostart", String::new()).await?;
    let ws_addr = response
        .ws_addr
        .ok_or_else(|| "start_backend_peer returned no ws_addr".to_string())?;
    Ok((response.peer_id, ws_addr))
}

/// **Ask the WebView for WebRTC.** Necessary on any WebKit that has it — and
/// **measured inert on every Linux WebKitGTK we can currently get**, which is
/// the finding this function exists to carry.
///
/// # What is actually true, measured rather than reasoned
///
/// `WebKitSettings:enable-webrtc` is **default FALSE** and `wry` sets neither it
/// nor `enable-media-stream` (`webrtc` has **zero occurrences** in
/// `wry-0.55.1/src`). That is real, and it is *not* the whole story: turning it
/// on changes nothing, because the distro builds do not compile the bindings in
/// at all. Probed with PyGObject against a real `WebKitWebView` on a **secure**
/// origin, three ways of setting the property (off / after construction / at
/// construction):
///
/// | build | `enable-webrtc` | `RTCPeerConnection` | `MediaStream` | `navigator.mediaDevices` |
/// |---|---|---|---|---|
/// | Debian 2.50.6 (our image) | False → True | **undefined** | function | object |
/// | Fedora 43 2.50.5 (this host) | False → True | **undefined** | function | object |
///
/// `MediaStream` and `mediaDevices` being present is what makes this diagnosable
/// rather than confusing: media-stream IS compiled in, WebRTC is not. (An
/// earlier probe on an `http://` origin showed `mediaDevices` undefined too and
/// nearly sent this the wrong way — WebKit gates it on a secure context, and the
/// Tauri WebView's origin *is* secure. Measure on the origin the app uses.)
///
/// So this call is kept because it is required the moment a WebKit build with
/// WebRTC appears, and because Tauri's macOS/Windows WebViews are a different
/// engine entirely — but **it does not, today, give a Linux desktop WebRTC.**
/// What the user gets instead is the truth: `readiness::warn_if_no_webrtc_api`
/// puts a red banner on the screen at boot.
///
/// # Why this took three sessions to find
///
/// **Nothing fails loudly, and the half that keeps working is the half you look
/// at.** `meet` is an ordinary WebSocket call to the rendezvous node, so two
/// devices find each other, exchange peer-ids and *appear* paired; then every
/// establishment fails, in both directions, for a reason no surface mentioned.
/// Reported as three separate bugs — *"that device didn't answer"* in the
/// browser's chat, *"no transport profile for peer"* from the desktop's file
/// transfer, and a File Transfer window that never lists anything. One cause.
/// Every WebRTC gate we own is browser↔browser, so none of them could see it.
///
/// The app's own preflight was right all along: `readiness`'s `webrtc-api` row
/// reads `RTCPeerConnection` and reports `FAIL` when it is absent. Nobody ran
/// `net` on the desktop — the standing lesson about a diagnostic nobody is
/// pointed at, arriving from the other side.
///
/// # The GStreamer half, also necessary and also not sufficient
///
/// WebKit's WebRTC backend is GStreamer and needs `webrtcbin` / `nice` / `dtls`
/// / `srtp`. The image shipped `-plugins-base` and `-plugins-good` only
/// (measured: `libgstrtpmanager.so` and none of the rest), so the `Dockerfile`
/// grew `-plugins-bad` + `-nice` in the same commit. Inert until the bindings
/// exist, and listed here so nobody has to rediscover which half was missing.
#[cfg(target_os = "linux")]
fn enable_webview_webrtc(app: &tauri::App) {
    use webkit2gtk::{SettingsExt, WebViewExt};

    let Some(window) = app.webview_windows().values().next().cloned() else {
        log::warn!("webrtc: no webview window to configure");
        return;
    };
    // `with_webview` runs on the UI thread; the closure must be `Send`, so it
    // carries nothing but the setting it flips.
    let result = window.with_webview(|platform| {
        let webview = platform.inner();
        let settings = WebViewExt::settings(&webview);
        match settings {
            Some(s) => {
                let before = s.enables_webrtc();
                s.set_enable_webrtc(true);
                // Implied by `enable-webrtc` per the property docs, set anyway:
                // relying on an implication we do not control is how this
                // regresses silently on a WebKit that changes its mind.
                s.set_enable_media_stream(true);
                log::info!(
                    "webrtc: WebView enable-webrtc {} -> {} (was off by default; \
                     without it RTCPeerConnection does not exist and no peer can \
                     ever connect to this desktop)",
                    before,
                    s.enables_webrtc(),
                );
            }
            None => log::error!("webrtc: the WebView exposed no settings object"),
        }
    });
    if let Err(e) = result {
        // Loud: everything peer-to-peer on this device depends on it, and the
        // failure is otherwise indistinguishable from a NAT problem.
        log::error!("webrtc: could not reach the WebView to enable it: {e}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Capture the backend peer's `tracing` output → stdout. Without this the
    // entity-peer runtime (handshake, dispatch, write handling, errors) is
    // dropped — the backend runs dark (DESIGN-SYSTEM-BACKEND-PEER §2). Default
    // `info`; override with RUST_LOG (e.g. `RUST_LOG=info,entity_peer=debug`).
    // Independent of tauri-plugin-log, which handles the `log` crate (the
    // webview console bridge). `try_init` so a double-init never panics.
    // Install the backend's `tracing` subscriber: a reload-able level filter
    // (the System Backend window changes it live) feeding an ANSI-colored fmt
    // layer that tees into the ring buffer (window's log stream, DESIGN §4) and
    // stdout. ANSI is kept on — the window converts the escapes to colored HTML
    // (`crate::ansi`), the terminal shows them natively.
    backend_log::init_tracing();

    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                ])
                .level(log::LevelFilter::Info)
                .build(),
        )
        .manage({
            // Load persisted backend peers from disk (all start as stopped).
            // First-run after this migration: legacy `~/.entity/backend-peers/`
            // is migrated into the spec layout `~/.entity/peers/{name}/`.
            let persisted = persistence::load_all_peers();
            let mut peers = HashMap::new();
            for entry in persisted {
                let seed = entry.keypair.secret_key_bytes();
                peers.insert(entry.peer_id.clone(), BackendPeer {
                    peer_id: entry.peer_id,
                    seed,
                    label: entry.label,
                    sqlite_path: entry.sqlite_path,
                    signaling_node: entry.signaling_node,
                    port_mapping: entry.port_mapping,
                    app_server: entry.app_server,
                    runtime: None,
                });
            }
            BackendPeers { peers: Mutex::new(peers) }
        })
        .manage(SpaServer { running: Mutex::new(None), error: Mutex::new(None) })
        .invoke_handler(tauri::generate_handler![
            webview_log,
            create_backend_peer,
            start_backend_peer,
            stop_backend_peer,
            delete_backend_peer,
            list_backend_peers,
            list_unmanaged_identities,
            set_backend_app_server,
            app_server_status,
            set_backend_signaling_node,
            set_backend_port_mapping,
            ensure_system_backend,
            backend_log_tail,
            backend_access_log_tail,
            system_backend_share_path,
            system_backend_store_stats,
            set_backend_log_level,
            get_backend_log_level,
        ])
        .setup(|app| {
            log::info!("Tauri backend starting");

            // Report the shared store from HERE, not from `load_all_peers`.
            //
            // `.manage({ … })` is an argument expression evaluated while the
            // builder is still being assembled — `tauri_plugin_log` installs its
            // logger at run time, so every `log::` call inside that block is
            // DROPPED. The one line explaining why a box with 1500 identities in
            // `~/.entity/peers` shows three was therefore invisible, which is the
            // precise failure this file warns about: a diagnostic that does not
            // reach the person who needs it is not a diagnostic. (Found by
            // grepping a real boot log for it and getting nothing.)
            let unmanaged = persistence::count_unmanaged_identities();
            if unmanaged > 0 {
                log::info!(
                    "{} identit{} in the shared peer store are not managed by Tori and were \
                     not adopted (~/.entity/peers is shared with the CLI, the conformance \
                     harness and sibling fixtures; ours carry managed_by = \"tauri\")",
                    unmanaged,
                    if unmanaged == 1 { "y" } else { "ies" },
                );
            }

            // Restore the persisted "serve the SPA" preference. Bound here
            // rather than lazily on first request: the whole point is that a
            // person can walk to another device and type a URL, and a server
            // that starts when the app is next asked about it would not be
            // listening when they got there.
            // Covers a RETURNING install, whose peers are already on disk. A
            // first launch has none yet and is covered by
            // `ensure_system_backend` — see `ensure_spa_server`.
            // Both fixed ports are checked before anything binds: a desktop
            // that cannot listen where it says it listens refuses to run.
            if let Err(e) = preflight_peer_port() {
                log::error!("{e}");
                eprintln!("\n!! entity-browser-tauri: refusing to run. {e}\n");
                app.handle().exit(1);
                return Ok(());
            }
            ensure_spa_server(
                app.handle(),
                &app.state::<SpaServer>(),
                &app.state::<BackendPeers>(),
            );
            // **Ask the WebView for WebRTC, and log what we get.** The
            // property is off by default and nothing in our stack turned it on
            // — but see `enable_webview_webrtc`: on the Linux WebKit builds
            // that exist today the bindings are not compiled in either way, so
            // this is the necessary half of a fix whose other half is not ours.
            // The user-visible half is the boot banner in `readiness`.
            #[cfg(target_os = "linux")]
            enable_webview_webrtc(app);

            // Inject console bridge as early as possible, retrying until the
            // Tauri JS API is available. The bridge also installs global error
            // handlers to catch WASM crashes.
            if let Some(window) = app.webview_windows().values().next().cloned() {
                std::thread::spawn(move || {
                    // Try multiple times with short delays — the WebView needs
                    // a moment to load the page and Tauri JS API.
                    for attempt in 1..=20 {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        match window.eval(CONSOLE_BRIDGE_JS) {
                            Ok(_) => {
                                log::info!("Console bridge injected (attempt {})", attempt);
                                break;
                            }
                            Err(e) => {
                                if attempt == 20 {
                                    log::error!("Console bridge injection failed after 20 attempts: {}", e);
                                }
                            }
                        }
                    }
                });
            }

            // E2E hook: when ENTITY_BROWSER_AUTOSTART_LISTENER=1 is set,
            // immediately bring up a backend peer + WS listener and print
            // a single parseable line to stdout. The Phase 14 E2E test
            // (tests/e2e_worker.rs) spawns this binary, scrapes the
            // line, and uses ws_addr as the ConnectPeer target.
            // Outside of tests this env var is never set, so production
            // behavior is unchanged.
            if std::env::var("ENTITY_BROWSER_AUTOSTART_LISTENER").is_ok() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    match autostart_listener(&handle).await {
                        Ok((pid, ws_addr)) => {
                            // Newline-terminated, stable prefix so the
                            // test can grep for it deterministically.
                            println!(
                                "ENTITY_BACKEND_LISTENER_READY peer_id={} ws_addr={}",
                                pid, ws_addr
                            );
                        }
                        Err(e) => {
                            eprintln!("ENTITY_BACKEND_LISTENER_FAILED {}", e);
                        }
                    }
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two fixed ports move only when asked: unset is the default, `0` is
    /// "any port", and a typo is a refusal rather than a quiet default.
    #[test]
    fn a_port_override_is_a_port_or_a_refusal() {
        assert_eq!(parse_port("V", None, 4041), Ok(4041));
        assert_eq!(parse_port("V", Some(""), 4041), Ok(4041));
        assert_eq!(parse_port("V", Some("0"), 4041), Ok(0));
        assert_eq!(parse_port("V", Some(" 9000 "), 8081), Ok(9000));
        let e = parse_port("ENTITY_BROWSER_PEER_PORT", Some("404l"), 4041).unwrap_err();
        assert!(e.contains("ENTITY_BROWSER_PEER_PORT") && e.contains("404l"), "{e}");
        assert!(parse_port("V", Some("70000"), 4041).is_err());
    }

    #[test]
    fn a_held_port_names_the_port_and_the_knob() {
        let m = port_refusal("peer listener", 4041, PEER_PORT_VAR, "Address in use");
        assert!(m.contains("4041") && m.contains(PEER_PORT_VAR), "{m}");
    }

    /// ⭐⭐ **`B-107`: the default is ENFORCE, and nothing ambiguous reaches the
    /// open posture.**
    ///
    /// The row this closes is *"every shipped desktop build grants every
    /// connecting peer everything"*, so the assertion that matters most is the
    /// first one — an environment that says nothing gets capabilities enforced.
    /// The rest exist because the pre-flip code read a single `unwrap_or(false)`
    /// where **absence meant open**: under that shape a misspelled variable, an
    /// empty value and a deliberate `0` all landed on wide-open and all looked
    /// identical in the log. Each of those is now an arm.
    #[test]
    fn an_unspoken_environment_enforces_and_only_an_explicit_word_opens() {
        // The one that ships.
        assert!(!open_grants_requested(None, None), "a default desktop build MUST enforce");

        // The post-flip opt-in, and its only truthy spellings.
        assert!(open_grants_requested(Some("1"), None));
        assert!(open_grants_requested(Some("true"), None));
        assert!(open_grants_requested(Some("TRUE"), None));

        // The pre-flip spelling, read in the only direction that still says
        // something. `ENFORCE=1` is now the default restated — accepted, inert.
        assert!(open_grants_requested(None, Some("0")), "ENTITY_BROWSER_ENFORCE=0 still opens");
        assert!(open_grants_requested(None, Some("false")));
        assert!(
            !open_grants_requested(None, Some("1")),
            "ENTITY_BROWSER_ENFORCE=1 is the default said out loud, not a request to open"
        );

        // ⛔ Everything ambiguous enforces. A typo in the opt-in must not read
        // as the opt-in, and must not read as absence-means-open either.
        for junk in ["", "0", "yes", "on", "enabled", "TRU", " 1"] {
            assert!(
                !open_grants_requested(Some(junk), None),
                "ENTITY_BROWSER_OPEN_GRANTS={junk:?} is not an opt-in and must enforce"
            );
        }
        // On the legacy variable the same holds, minus the two spellings that
        // genuinely mean "not enforcing" (covered above).
        for junk in ["", "yes", "on", "enabled", "FALS", " 0"] {
            assert!(
                !open_grants_requested(None, Some(junk)),
                "ENTITY_BROWSER_ENFORCE={junk:?} is not an explicit falsehood and must enforce"
            );
        }
    }

    /// **The reporting invariant: an address and a reason are never both
    /// present as a failure, and `None` is never one thing.**
    ///
    /// `external_addr: None` covers four different situations — nobody asked,
    /// still probing, refused, behind CGNAT — and the UI decides what to say
    /// from the *pair* of `port_mapping` and `port_mapping_note`. Deriving all
    /// three from one `MapState` in one function is what stops a surface
    /// showing an address beside "your router refused".
    #[test]
    fn the_three_reported_fields_cannot_disagree() {
        use port_mapping::MapState as M;

        // Nobody asked: not a failure, and must not read like one.
        assert_eq!(map_fields(&M::Disabled), (None, false, None));

        // Asked, no answer yet: "we are trying" WITHOUT a reason — a reason
        // here would report a failure that has not happened.
        let (addr, on, note) = map_fields(&M::Probing);
        assert_eq!((addr, on), (None, true));
        assert!(note.is_none(), "probing must not carry a failure reason");

        // Open: an address, and no failure note.
        let (addr, on, note) = map_fields(&M::Open {
            external: std::net::SocketAddrV4::new(std::net::Ipv4Addr::new(81, 2, 69, 142), 50000),
            protocol: "PCP",
        });
        assert_eq!(addr.as_deref(), Some("ws://81.2.69.142:50000"));
        assert!(on);
        assert!(note.is_some_and(|n| n.contains("PCP")), "say how it was opened");

        // Closed: the reason, and NO address — including after a mapping that
        // used to work, which is the staleness rule this whole path exists for.
        let (addr, on, note) = map_fields(&M::Closed("the router refused".into()));
        assert_eq!(addr, None, "a closed door has no address, even a remembered one");
        assert!(on, "we are still asking — that is different from not asking");
        assert_eq!(note.as_deref(), Some("the router refused"));
    }

    /// The env override is three-way, exactly like the rendezvous toggle's.
    /// Two capability toggles that resolve differently is how one of them ends
    /// up meaning something nobody expects.
    #[test]
    fn the_port_mapping_override_matches_the_rendezvous_one() {
        std::env::remove_var(port_mapping::ENV_ENABLE);
        assert!(port_mapping::resolve_enabled(true));
        assert!(!port_mapping::resolve_enabled(false));

        std::env::set_var(port_mapping::ENV_ENABLE, "1");
        assert!(port_mapping::resolve_enabled(false), "env forces on");
        std::env::set_var(port_mapping::ENV_ENABLE, "0");
        assert!(!port_mapping::resolve_enabled(true), "env forces off");

        // A typo is not a vote — it must not silently mean "off", which would
        // turn a misspelled override into a door nobody opened and nobody
        // noticed was shut.
        std::env::set_var(port_mapping::ENV_ENABLE, "please");
        assert!(port_mapping::resolve_enabled(true), "unrecognised defers to persisted");
        std::env::remove_var(port_mapping::ENV_ENABLE);
    }
}
