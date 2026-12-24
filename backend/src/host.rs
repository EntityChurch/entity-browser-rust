//! **B's lifecycle, and the host services around it** — the part of the desktop
//! that owns the native peer, with no idea a window exists.
//!
//! # The one type that matters
//!
//! [`Backend`] is the host's own state, held behind an `Arc`. It replaces a
//! `tauri::State` registration, and the difference is not cosmetic
//! (`DESIGN-2026-11-26-i` F1.5 seam 2): `tauri::State` is reachable **from a
//! command and nowhere else**, so a reconciler subscribed to B's store, a
//! handler body on B, or a windowless `main()` could not see the host's state at
//! all. `REVIEW-2026-11-26-h` §9 asked for this independently, for exactly those
//! first two callers.
//!
//! ⛔ **The closure the HTTP server holds takes a `Weak<Backend>`, not an
//! `Arc`.** `Backend` owns the `SpaServer`, and the server's per-request
//! node-hint closure reads `Backend` back — an `Arc` there is a cycle that
//! leaks the whole host. `files-handler`'s body takes a `Weak` for the same
//! reason.
//!
//! # Two things this module will not decide
//!
//! 1. **Where the app's files are** — [`Backend::ensure_spa_server`] is handed
//!    an `Arc<dyn Assets>` by its caller. See [`crate::app_server::Assets`].
//! 2. ⛔ **How the process dies.** [`Backend::ensure_spa_server`] returns
//!    [`Fatal`]; it does not exit. That is `B-130`: a desktop that cannot bind
//!    the port it says it serves on must **refuse to run**, not log and carry
//!    on — but *refusing* is the shell's act, because only the shell knows
//!    whether that means `app.exit(1)`, a non-zero `main`, or a service
//!    restart. ⇒ **a caller that drops the `Err` re-opens `B-130`**, which is
//!    why it is `#[must_use]`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use entity_crypto::Keypair;
use entity_peer::transport::{Connector, Listener, WebSocketConnector, WebSocketListener};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use serde::Serialize;

use crate::{
    access_log, app_server, connectable_addr, ensure_share_root, local_lan_ip,
    manager_grant, map_fields, open_grants_requested, persistence, policy, port_mapping, signaling_node,
    SHARE_PREFIX, SYSTEM_BACKEND_LABEL,
};

/// ⛔ **A condition the backend will not recover from and will not act on.**
///
/// Returned rather than handled, per the module doc: the message is already
/// written for a person and names the port, and the **shell** decides what
/// dying looks like.
#[derive(Debug, Clone)]
pub struct Fatal {
    pub message: String,
}

/// Runtime state for a running backend peer.
#[allow(dead_code)]
struct BackendPeerRuntime {
    /// ⭐ **B as an SDK peer** (`B-124` / E1b): the thing E1a measured keeping a
    /// folder. `Arc`, because a duty loop and a handler body both want it and
    /// neither may own it — a `PeerContext` strong reference held *by* the
    /// peer's own handler would keep the peer alive through itself
    /// (`files-handler`'s body takes a `Weak` for that reason).
    ///
    /// ⛔ **Not a `Peer` and not an `Arc<PeerShared>`.** The kernel road is
    /// `kernel-access`, which this crate deliberately does not enable: every
    /// verb below is a named `PeerContext` method. See `Cargo.toml`'s
    /// `entity-sdk` entry.
    ctx: Arc<PeerContext>,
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
    /// ⭐ **This node's §9.3 reflector** (`B-411`), bound in the rendezvous
    /// decision and advertised by it (§11.1: a node that serves reflection
    /// says so). `None` when this peer is not a node. Held, never read:
    /// dropping it stops it, so a stop cannot leave it answering.
    _stun: Option<crate::stun_reflector::Reflector>,
    /// The live port-mapping lease, when the user asked for one. `None` means
    /// nobody is asking the router — which is a different state from "asked and
    /// got nothing", and the lease itself carries that second one.
    port_map: Option<(port_mapping::Lease, tokio::task::JoinHandle<()>)>,
    /// ⭐ **This peer's duty thread** (`DESIGN-2026-11-27-j` S1): where a
    /// `!Send` duty body written for the browser's one thread runs against
    /// `ctx`. Started with the peer and joined by [`BackendPeer::stop`], so a
    /// restart (every `set_backend_*` toggle) cannot leave the old one running
    /// beside the new. Named `b-duty-{first 8 of the peer id}`, 15 bytes,
    /// which is Linux's limit for a thread name.
    duty: entity_sdk_port::runtime::DutyThread,
    /// ⭐ **`app/files`, the convention's byte handler** (`DESIGN-2026-11-27-j`
    /// S2). Held, never read: dropping it unregisters, which is what a stop
    /// should do. A *killed* B leaves the registration in its SQLite tree, and
    /// the SDK reclaims its own previous registration on the next boot
    /// (`register_handler.rs`); `tests/app_files_on_b.rs` kills one to check.
    _files_handler: entity_sdk::register_handler::RegisteredHandler,
    /// `app/feed`: a long post's body, served on the post's own path (`B-364`).
    _feed_handler: entity_sdk::register_handler::RegisteredHandler,
    /// `app/repos`: a repository file's bytes, served on the file's own path (`B-374`).
    _repos_handler: entity_sdk::register_handler::RegisteredHandler,
    /// `app/folder-sync`, the join call (`entity_sdk_files::join_handler`). Held as
    /// `app/files` is, for the same reason.
    _join_handler: entity_sdk::register_handler::RegisteredHandler,
    /// `app/host-settings`: a caller with a grant changes one of B's settings (`host_settings`).
    _settings_handler: entity_sdk::register_handler::RegisteredHandler,
    /// `app/keep`, the one keep declaration (K-6, `B-408`): the call that has B keep another peer's
    /// repository here, as theirs. Held as `app/files` is, for the same reason.
    _keep_handler: entity_sdk::register_handler::RegisteredHandler,
    /// `host/process`, when the person turned the terminal on and this host has a shell
    /// (`crate::terminal`, `B-375`). Its processes are ended by [`BackendPeer::stop`].
    terminal: Option<crate::terminal::Served>,
    /// `host/workload`, when this peer's `config.toml` names a runner (`crate::builds`, arch `-15-q`).
    builds: Option<crate::builds::Served>,
    /// ⭐ **The data folder's lock** (`B-203`): one B per folder. Held, never
    /// read; released by [`BackendPeer::stop`] dropping the runtime, and by the
    /// OS on any death. `None` for an in-memory peer, which has no folder.
    _data_folder_lock: Option<std::fs::File>,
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
    /// the handler is mounted at BUILD time, so flipping this restarts the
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
    /// Persisted *run this peer* (`config.toml` `enabled`). For the system
    /// backend: started by Tauri at launch, and not started by the window's
    /// boot when the person switched it off.
    enabled: bool,
    /// Persisted *let the manager open a shell here* (`config.toml` `terminal`, off by default).
    /// Read at start, like `signaling_node`: the bridge is installed and the grant seeded when the
    /// peer is built, so flipping it restarts the peer.
    terminal: bool,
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
        if let Some(release) = self.stop_returning_release() {
            tokio::spawn(release);
        }
    }

    /// [`BackendPeer::stop`], handing back the router's delete when there is a
    /// door to close, for a caller that must see it sent ([`Backend::shutdown`]).
    fn stop_returning_release(&mut self) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        let mut rt = self.runtime.take()?;
        // The duty thread first, and joined: when this returns, nothing of
        // the peer's duty is still running against `ctx` (`entity_sdk_port::runtime`).
        rt.duty.stop();
        // Close the door BEFORE dropping the listener, and close it
        // explicitly: a mapping that outlives its listener forwards
        // strangers to a port nothing answers on. `close` marks the state
        // closed synchronously and returns the delete, so a router that has
        // stopped answering cannot wedge a stop: `stop` detaches it, a
        // shutdown bounds it.
        let release = rt.port_map.as_ref().map(|(lease, task)| {
            let release = lease.close();
            task.abort();
            release
        });
        rt.listener_handle.abort();
        // Every process a terminal started ends with the peer, recorded `bridge` (§5.4), not left
        // to be found `lost` at the next start.
        if let Some(served) = rt.terminal.take() {
            tokio::spawn(served.shutdown(rt.ctx.clone()));
        }
        log::info!("Stopped backend peer {}", &self.peer_id[..12.min(self.peer_id.len())]);
        release
    }
}

/// Shared state holding all managed backend peers.
struct BackendPeers {
    peers: Mutex<HashMap<String, BackendPeer>>,
    /// Serializes [`ensure_backend_peer`]. Tauri starts the system backend at
    /// launch and the window asks for it at boot; without this, two callers
    /// that both find it stopped both build it and the second loses the port.
    /// Held across the start, so the second caller finds it running.
    ensuring: tokio::sync::Mutex<()>,
    /// ⭐ **The host, for a running peer's `app/host-settings` body** (`B-376`): a setting a caller
    /// asks B for is applied by the host that started B. Weak because the host owns the peers.
    host: std::sync::Weak<Backend>,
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
    /// The bytes the server serves, as the shell last handed them over, so a setting asked for
    /// over the connection (`app/host-settings`) can start the server without the shell. `None`
    /// until the shell has, which a windowless host never does: such a host has no app to serve.
    assets: Mutex<Option<Arc<dyn app_server::Assets>>>,
}

/// ⭐⭐ **The host's own state — everything B needs, owned by nobody's window.**
///
/// This is seam 2 of `DESIGN-2026-11-26-i`, and the type that used to be two
/// separate `tauri::State` registrations. One value behind one `Arc`, because
/// three callers need it and only one of them is a command:
///
/// - a **command**, forwarding from the shell (the only one that worked before);
/// - a **reconciler** subscribed to B's own store, if `REVIEW-…-h`'s Option A is
///   ever built;
/// - a **handler body** on B, if Option B is;
/// - and a windowless `main()`, which is the point of the whole split.
///
/// ⛔ **Construct it once per process and share the `Arc`.** Two `Backend`s
/// would each load the persisted peer set and each try to bind 4041; the second
/// loses, and `BackendPeers::ensuring` — which exists precisely to serialize two
/// callers racing for that port — cannot see across two instances.
pub struct Backend {
    peers: BackendPeers,
    spa: SpaServer,
}

impl Backend {
    /// Read the persisted peer set off disk. **Every peer starts stopped**;
    /// nothing binds here.
    ///
    /// ⚠ **Do not log from inside the expression that calls this in a Tauri
    /// `.manage({ … })`** — that argument is evaluated while the builder is
    /// still being assembled, before `tauri-plugin-log` installs a logger, so
    /// every `log::` call in it is dropped. The line about unmanaged identities
    /// was invisible for exactly that reason; it lives in `setup` now. The note
    /// stays here because this function is the thing people will call from
    /// there.
    ///
    /// ⭐ **An `Arc`, built cyclic**, so each running peer can hold a weak handle back to the host
    /// that applies its settings (`host_settings`).
    pub fn load() -> Arc<Self> {
        // First-run after the layout migration: legacy
        // `~/.entity/backend-peers/` is migrated into `~/.entity/peers/{name}/`.
        let persisted = persistence::load_all_peers();
        let mut peers = HashMap::new();
        for entry in persisted {
            let seed = entry.keypair.secret_key_bytes();
            peers.insert(
                entry.peer_id.clone(),
                BackendPeer {
                    peer_id: entry.peer_id,
                    seed,
                    label: entry.label,
                    sqlite_path: entry.sqlite_path,
                    signaling_node: entry.signaling_node,
                    port_mapping: entry.port_mapping,
                    app_server: entry.app_server,
                    enabled: entry.enabled,
                    terminal: entry.terminal,
                    runtime: None,
                },
            );
        }
        Arc::new_cyclic(|host| Backend {
            peers: BackendPeers {
                peers: Mutex::new(peers),
                ensuring: tokio::sync::Mutex::new(()),
                host: host.clone(),
            },
            spa: SpaServer { running: Mutex::new(None), error: Mutex::new(None), assets: Mutex::new(None) },
        })
    }
}

/// Response sent back to the WASM frontend.
#[derive(Serialize, Clone)]
pub struct BackendPeerResponse {
    peer_id: String,
    label: Option<String>,
    status: String,
    /// The persisted *run this peer* setting (`persistence::DEFAULT_ENABLED`).
    /// Distinct from `status`: a peer can be enabled and stopped (it failed to
    /// bind, or another seat holds its port), and the toggle shows the setting.
    enabled: bool,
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


/// Native-store stats for the system backend, surfaced to the Storage window
/// (`system_backend_store_stats`). `entity_count`/`path_count` are `None` when
/// the peer is stopped (no live store to read); `sqlite_bytes` is the on-disk
/// file size, available regardless.
#[derive(Serialize, Clone)]
pub struct BackendStoreStats {
    peer_id: String,
    running: bool,
    sqlite_bytes: Option<u64>,
    entity_count: Option<usize>,
    path_count: Option<usize>,
}
/// Create a new backend peer. Persists keypair to disk.
/// Does NOT start the peer — call start_backend_peer to boot it.
fn create_backend_peer(
    state: &BackendPeers,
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
        enabled: persistence::DEFAULT_ENABLED,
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
        enabled: persistence::DEFAULT_ENABLED,
        terminal: persistence::DEFAULT_TERMINAL,
        runtime: None,
    });

    Ok(response)
}


/// An already-running peer told of a new manager: its context, the shell it serves, if any, and
/// whether it serves builds, so the re-seeded grant keeps both (`manager_grant::Bridges`).
type Reseed = Option<(Arc<PeerContext>, Option<String>, bool)>;

/// Start a stopped backend peer — build Peer, start WS listener.
async fn start_backend_peer(
    state: &BackendPeers,
    peer_id: String,
    // The system peer (S) that manages this backend — designated at start so B
    // can self-seed S's manager grant (DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3
    // Step 1). Empty when no frontend designates a manager (headless spawn).
    manager_peer_id: String,
) -> Result<BackendPeerResponse, String> {
    // Extract what we need under the lock, then release it for async work.
    // `Err(response)` is the already-running arm, carrying a manager to seed
    // when the caller named one this peer was not started with.
    let extracted: Result<_, (BackendPeerResponse, Reseed)> = {
        let mut peers = state.peers.lock().unwrap();
        let bp = peers.get_mut(&peer_id)
            .ok_or_else(|| format!("Backend peer {} not found", peer_id))?;
        if bp.is_running() {
            let (em, pm, pn) = map_fields(&bp.port_map_state());
            let response = BackendPeerResponse {
                peer_id: bp.peer_id.clone(),
                label: bp.label.clone(),
                status: "running".into(),
                enabled: bp.enabled,
                ws_addr: bp.ws_addr().map(String::from),
                signaling_node: bp.serves_signaling(),
                external_addr: em, port_mapping: pm, port_mapping_note: pn,
            };
            // **Already running is not already granted.** Tauri starts the
            // system backend at launch, before any window exists, so its first
            // start has no manager; and a WebView whose storage was cleared
            // comes back as a NEW S (`MODEL-DESKTOP-PEERS-…` §3.2). A caller
            // naming a manager the running peer was not started with gets its
            // grant seeded now, and the designation is kept for an internal
            // restart. The grant lands before this returns, so the caller's
            // dial that follows is already authorized.
            let runtime = bp.runtime.as_mut().expect("is_running");
            if manager_peer_id.is_empty() || runtime.manager_peer_id == manager_peer_id {
                Err((response, None))
            } else {
                runtime.manager_peer_id = manager_peer_id.clone();
                let shell = runtime.terminal.as_ref().map(|t| t.program.clone());
                Err((response, Some((runtime.ctx.clone(), shell, runtime.builds.is_some()))))
            }
        } else {
            Ok((
                bp.seed,
                bp.label.clone(),
                bp.sqlite_path.clone(),
                bp.signaling_node,
                bp.port_mapping,
                bp.enabled,
                bp.terminal,
            ))
        }
    };
    let (seed, label, sqlite_path, wants_signaling, wants_port_mapping, enabled, wants_terminal) = match extracted {
        Ok(fields) => fields,
        Err((response, reseed)) => {
            if let Some((ctx, shell, builds)) = reseed {
                let bridges = manager_grant::Bridges { terminal: shell.as_deref(), builds };
                manager_grant::seed_manager_grant(&ctx, &peer_id, &manager_peer_id, bridges).await;
            }
            return Ok(response);
        }
    };
    let serve_signaling = signaling_node::resolve_enabled(wants_signaling);

    // ⭐ **One B per data folder** (`B-203`), before anything binds or opens the
    // store. ⛔ Not the port: `ENTITY_BROWSER_PEER_PORT=0` lets a second B bind
    // anywhere, and a port-keyed guard is the one we already had.
    let data_folder_lock = match sqlite_path.as_deref() {
        Some(db) => Some(lock_data_folder(db)?),
        None => None,
    };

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
            "backend {} ENFORCES capabilities (default) — a connected peer holds nothing here \
             until it is shared with (Connections → Requests)",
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

    let mut builder = PeerContextBuilder::new()
        .keypair(keypair)
        .config(config)
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        // Inbound access log: correlate the caller (wire hook) with the target +
        // outcome (dispatch hook) so S can see "who reached into my share, and
        // did I allow it" — streamed to the WebView via `backend_access_log_tail`.
        .with_wire_hook("entity-browser/access-log", access_log::on_wire)
        .with_dispatch_hook("entity-browser/access-log", access_log::on_dispatch)
        // ⛔ L-10: undeclared, the kernel mounts no root at all (`persistence::own_state`).
        .own_state(persistence::own_state(sqlite_path.as_deref()));

    // Wire SQLite-backed tree storage when a path is configured for
    // this peer. Without this, the tree is in-memory only and resets
    // on every restart (the earlier behavior).
    if let Some(ref db_path) = sqlite_path {
        log::info!("Backend peer {} using SQLite store at {:?}",
            &peer_id[..12.min(peer_id.len())], db_path);
        // ⚠ `PeerContextBuilder::sqlite` takes the path and reports a bad one
        // from `build()`, where `PeerBuilder::sqlite` returned a `Result` here.
        // The refusal still names the path — see the `build()` arm below.
        builder = builder.sqlite(db_path);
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
    // What `default` gives beyond the doorbell; written after the build by `policy`, never seeded at it
    // (a seed only ever ADDS, so turning the rendezvous off left its grant standing).
    let mut default_grants = Vec::new();
    let mut stun = None;
    if serve_signaling {
        // The reflector is part of being a node (§9.1's second listener), so it
        // is bound here or not at all, and advertised by the same `mount`. A
        // bind that fails costs the reflector, never the rendezvous: the node
        // still serves `offer`/`collect`, and advertises nothing it does not run.
        let mut reflection = Vec::new();
        match crate::stun_reflector::Reflector::start(host).await {
            Ok(r) => match crate::stun_reflector::host_of_ws(&ws_addr) {
                Some(at) => {
                    let uri = r.endpoint_at(at);
                    log::info!(
                        "Backend peer {} SERVES §9.3 reflection on {} — advertised as {uri}",
                        &peer_id[..12.min(peer_id.len())],
                        r.bound()
                    );
                    reflection.push(uri);
                    stun = Some(r);
                }
                None => log::warn!("STUN reflector: no host in {ws_addr}; not serving reflection"),
            },
            Err(e) => log::warn!(
                "STUN reflector could not bind ({e}); the rendezvous runs without one and advertises none"
            ),
        }
        let mount = signaling_node::mount(&ws_addr, &peer_id, &reflection);
        log::info!(
            "Backend peer {} SERVES §6.5 rendezvous at {} — any peer reaching \
             this listener may offer/collect (system/signaling only; the file \
             share is not widened)",
            &peer_id[..12.min(peer_id.len())],
            mount.endpoint
        );
        default_grants.extend(mount.seed_policy.into_iter().flat_map(|(_, grants)| grants));
        builder = builder.handler(mount.handler);
    }

    let ctx = Arc::new(
        builder
            .build()
            .map_err(|e| match sqlite_path.as_ref() {
                // A SQLite path that cannot be opened surfaces here now rather
                // than at `.sqlite(...)`, so the message has to carry the path
                // or the person is told only that "a peer" failed.
                Some(db) => format!("Failed to build peer (SQLite store at {db:?}): {e}"),
                None => format!("Failed to build peer: {e}"),
            })?,
    );
    ctx.start_engines();

    // Before anything is served, so a peer that cannot get its duty thread
    // refuses to start rather than running without the loop it exists for.
    let duty = entity_sdk_port::runtime::DutyThread::start(&duty_thread_name(&peer_id))
        .map_err(|e| format!("Failed to start the backend duty thread: {e}"))?;

    // `app/files` BEFORE the listener serves: a peer that handshakes before a
    // runtime handler lands has that handler's grant dropped by the kernel's
    // advertisement filter until it re-handshakes (`files-handler`'s doc).
    // Refused, not logged: a B that cannot serve its files is a wrong one.
    let files_handler = entity_sdk_files_handler::install_on(&ctx, &peer_id)
        .await
        .map_err(|e| format!("Failed to install app/files on the backend peer: {e}"))?;
    // `app/feed` beside it, for the same reason: a post B holds serves its body to whoever may
    // read the post (`B-364`).
    let feed_handler = entity_sdk_feed_handler::install_on(&ctx, &peer_id)
        .await
        .map_err(|e| format!("Failed to install app/feed on the backend peer: {e}"))?;
    // `app/repos` beside them, for the same reason: a repository B holds serves a file's bytes to
    // whoever may read the file (`B-374`).
    let repos_handler = entity_sdk_repos::serve::install_on(&ctx, &peer_id)
        .await
        .map_err(|e| format!("Failed to install app/repos on the backend peer: {e}"))?;
    // `app/folder-sync`, for the same reason and in the same place: the call a
    // peer makes to ask B to join a folder (`entity_sdk_files::join_handler`).
    let join_handler = entity_sdk_files::join_handler::install_on(&ctx)
        .await
        .map_err(|e| format!("Failed to install app/folder-sync on the backend peer: {e}"))?;
    // `app/keep`, for the same reason and in the same place (`B-408`): the call that has B keep
    // another peer's repository, which B's duty then keeps current and B may build.
    // ⭐ Its marks (keep §9.4) beside B's store, outside the tree, so what B keeps survives a restart;
    // a B with no store on disk keeps them in memory, and keeps nothing after one until kept again.
    let marks = sqlite_path.as_deref().map(|db| {
        Arc::new(entity_sdk_keep::FileMarks { path: db.with_extension("keep-marks") }) as Arc<dyn entity_sdk_keep::MarkStore>
    });
    let keep_handler = entity_sdk_duties::install_keep(&ctx, marks)
        .await
        .map_err(|e| format!("Failed to install app/keep on the backend peer: {e}"))?;
    // `app/host-settings`, for the same reason and in the same place (`B-376`).
    let settings_handler = crate::host_settings::install_on(&ctx, state.host.clone())
        .await
        .map_err(|e| format!("Failed to install app/host-settings on the backend peer: {e}"))?;

    // `host/process` for the manager's terminal, only when the person turned it on (`B-375`).
    // Refused, not logged, as the other handlers are: a B asked for a terminal that silently has
    // none would tell its record one thing and do another.
    let terminal = if wants_terminal && !NO_TERMINAL_HERE {
        crate::terminal::install(&ctx)
            .await
            .map_err(|e| format!("Failed to install host/process on the backend peer: {e}"))?
    } else {
        None
    };

    // `host/workload` for builds, always (`B-406`): on rootless podman, offered once a no-op passes on
    // the image a build's first step names (`crate::builds`). A `config.toml` that names a
    // `workload_runner` adds a probe at start on that image. Without a peer folder there is no scratch.
    let peer_dir = sqlite_path.as_deref().and_then(|p| p.parent()).map(Path::to_path_buf);
    // ⛔ **Not on Windows** (operator 12-20 (f): *"turning off terminal and the process and the builder
    // on the windows back end"*): a build's steps run on rootless podman, which a Windows desktop does
    // not have, and nothing there has run. B serves no `host/workload`, so no screen offers a build.
    let builds = match peer_dir.as_deref().filter(|_| !NO_BUILDS_HERE) {
        Some(dir) => {
            let runner = persistence::workload_runner(dir);
            let served = crate::builds::install(&ctx, runner.as_deref(), dir.join("workload-runs"), dir.join("workload-images"))
                .await
                .map_err(|e| format!("Failed to install host/workload on the backend peer: {e}"))?;
            crate::builds::spawn_probe(&served);
            Some(served)
        }
        None => None,
    };

    // ⭐ **`default` first, every start** (AUDIT-2026-12-17-a): what any peer reaching B gets beyond
    // the kernel's floor — the grants doorbell, and the rendezvous while B serves one. Written before
    // every other entry, since each of them includes it (`policy::write`).
    let mut default = policy::doorbell_grants(&peer_id);
    default.extend(default_grants);
    // ⭐ `B-441`: every peer that reaches B may read what B calls itself (one path, `get` only) —
    // and, since `policy::write` composes `default` into every entry B writes, so may every peer B
    // gave something.
    default.extend(entity_sdk_files::share::policy::standing_grants(&peer_id));
    if let Err(e) = policy::write(&ctx, &peer_id, policy::DEFAULT_KEY, &default).await {
        log::error!("⛔ {e}");
    }

    // Seed the manager grant for S on B's own tree, before the listener opens.
    // The only pre-authored grant in the locked-down posture, and since `B-107`
    // it is **load-bearing in every default build** rather than inert behind an
    // opt-in — if it is wrong, the person's own frontend loses its read of its
    // own backend. That it confers exactly the reads `app.rs` issues is proven
    // over the wire by `tests/manager_grant_under_enforcement.rs`, which calls
    // this same function rather than describing it.
    let bridges = manager_grant::Bridges { terminal: terminal.as_ref().map(|t| t.program.as_str()), builds: builds.is_some() };
    manager_grant::seed_manager_grant(&ctx, &peer_id, &manager_peer_id, bridges).await;

    // ⭐ **The invariant, every start**: every token B ever issued, against its key's entry as it now
    // stands; what exceeds it is revoked — a bridge turned off while B was down, an entry removed by
    // hand, or a crash between a write and its revokes (`policy::enforce_all`).
    policy::enforce_all(&ctx, &peer_id).await;


    // ⭐ The folder loop (S4.2), on the duty thread. Before the listener, like
    // `app/files`: the loop's first look is a boot pass over what the tree
    // already says, and nothing it does waits for an inbound peer. Refused, not
    // logged, as the duty thread's own start is: a B that does not keep its
    // folders is a wrong one.
    crate::folder_loop::start(&duty, ctx.clone())
        .map_err(|_| "Failed to start the backend folder loop: the duty thread is gone".to_string())?;

    // `B-374`: the directories this host was started to version (`ENTITY_BROWSER_REPOS`), kept in
    // step with B's repositories of the same names, on a task of their own. After the manager's
    // grant, so a window that opens meanwhile reads whatever has landed.
    // With builds on, B holds each head it versions, so a build may name it as an input.
    crate::repos_at_start::spawn(ctx.clone(), builds.is_some());

    // `B-373` half 2: the files of B's own folders stored before CONTENT v3.9 are placed again,
    // on the duty thread beside the folder loop, as any edit. **Every start-up, no marker:**
    // idempotent, and a converted B reads one blob entity per file from its own SQLite and
    // writes nothing (the page runs it once, behind a marker, to spare its boot). Logged, never
    // refused: what it cannot convert, the reader still answers.
    {
        let ctx = ctx.clone();
        duty.spawn(move || async move {
            let d = entity_sdk_dispatch::dispatch_handle::DispatchHandle::Direct(ctx);
            match entity_sdk_files::person_files::rechunk_pre_v3_9(&d).await {
                Ok(done) if done.converted == 0 && done.unreadable.is_empty() => {}
                Ok(done) => log::info!(
                    "Backend placed {} pre-v3.9 file(s) again; {} not readable here: {:?} (B-373)",
                    done.converted,
                    done.unreadable.len(),
                    done.unreadable
                ),
                Err(why) => log::warn!("Backend pre-v3.9 files not placed again yet; the next start-up tries again: {why} (B-373)"),
            }
        })
        .map_err(|_| "Failed to start the pre-v3.9 conversion: the duty thread is gone".to_string())?;
    }

    // Mount the demo share root so a paired phone can list/read files over
    // the connection (DESIGN-CROSS-DEVICE-FILE-TRANSFER §7, Slice 0). The
    // handler is built into every Peer; we only add a root mapping. Failure
    // here is non-fatal — the peer still runs, just with nothing to share.
    //
    // ⛔ **L-10** (arch `-13-e` `BR-13e-2`): no path of B's own state is served from any root —
    // the kernel refuses it per path, from the builder's `own_state` above.
    let share_dir = ensure_share_root();
    if let Some(share_dir) = share_dir {
        let cfg = entity_peer::local_files::RootConfigData {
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
        match ctx.add_local_root("shared", cfg).await {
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

    // `ctx.serve(listener)` is `entity_peer::server::run` with the context's
    // own `shared` — the future owns what it needs, so it spawns without
    // holding the `Arc<PeerContext>` across the task boundary.
    let serving = ctx.serve(listener);
    let pid_for_task = peer_id.clone();
    let listener_handle = tokio::spawn(async move {
        if let Err(e) = serving.await {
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
        enabled,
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

    // Update the peer with runtime state. Scoped: the guard may not live across the await below.
    {
    let mut peers = state.peers.lock().unwrap();
    if let Some(bp) = peers.get_mut(&peer_id) {
        bp.runtime = Some(BackendPeerRuntime {
            ctx,
            ws_addr,
            signaling_node: serve_signaling,
            manager_peer_id,
            listener_handle,
            _stun: stun,
            port_map,
            duty,
            _files_handler: files_handler,
            _feed_handler: feed_handler,
            _repos_handler: repos_handler,
            _join_handler: join_handler,
            _settings_handler: settings_handler,
            _keep_handler: keep_handler,
            terminal,
            builds,
            _data_folder_lock: data_folder_lock,
        });
    }
    }

    // B's record of its settings, now that what runs because of them is known (`host_settings`).
    // Logged, never refused: a peer that cannot write it still runs, and says less.
    if let Some(host) = state.host.upgrade() {
        host.refresh_host_settings_record(&peer_id).await;
        keep_host_settings_record(&host, &peer_id);
    }

    Ok(response)
}

/// How often a running B restates its settings record. What changes without anyone asking — a
/// router's answer to a lease, the app server failing or binding — reaches the record within this.
/// An unchanged record is an unchanged write, which the store treats as nothing (`B-153`).
const HOST_SETTINGS_RESTATE: std::time::Duration = std::time::Duration::from_secs(2);

/// Keep this run's settings record current for as long as THIS run lasts: the task ends when the
/// host is gone, the peer stops, or a restart replaced the run it was started for.
fn keep_host_settings_record(host: &Arc<Backend>, peer_id: &str) {
    let this_run = {
        let peers = host.peers.peers.lock().unwrap();
        peers.get(peer_id).and_then(|bp| bp.runtime.as_ref().map(|rt| Arc::downgrade(&rt.ctx)))
    };
    let Some(this_run) = this_run else { return };
    let (host, pid) = (Arc::downgrade(host), peer_id.to_string());
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(HOST_SETTINGS_RESTATE).await;
            let (Some(host), Some(run)) = (host.upgrade(), this_run.upgrade()) else { return };
            let current = {
                let peers = host.peers.peers.lock().unwrap();
                peers.get(&pid).and_then(|bp| bp.runtime.as_ref().map(|rt| Arc::ptr_eq(&rt.ctx, &run)))
            };
            if current != Some(true) {
                return;
            }
            drop(run);
            host.refresh_host_settings_record(&pid).await;
        }
    });
}

/// The lock file in a peer's data folder, beside `store.db`.
const DATA_FOLDER_LOCK: &str = "b.lock";

/// Take the data folder's lock, or refuse naming the folder (`B-203`).
///
/// The folder is `store.db`'s parent, `~/.entity/peers/{name}/`. ⭐ **The lock is
/// the OS's, on a named file** — the field's shape (`NetworkManager` holds a bus
/// name, `gpg-agent` a socket path), and the one that a SIGKILL cannot leave
/// held. ⚠ Advisory: it excludes every B, and nothing that does not take it.
fn lock_data_folder(db_path: &std::path::Path) -> Result<std::fs::File, String> {
    use std::io::Write;
    let folder = db_path.parent().unwrap_or(db_path);
    let path = folder.join(DATA_FOLDER_LOCK);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("Could not open the lock file {}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Err(format!(
                "Another process is already running the backend peer in {}. \
                 Stop it before starting this one; two would write one store.",
                folder.display()
            ));
        }
        Err(std::fs::TryLockError::Error(e)) => {
            return Err(format!("Could not lock {}: {e}", path.display()));
        }
    }
    // Who holds it, for a person reading the folder. Best effort: the lock is
    // the guard, never this text.
    let _ = file.set_len(0).and_then(|()| writeln!(file, "{}", std::process::id()));
    Ok(file)
}

/// `b-duty-` + the first 8 characters of the peer id: 15 bytes, Linux's
/// thread-name limit, and still enough to tell two peers' threads apart.
fn duty_thread_name(peer_id: &str) -> String {
    format!("b-duty-{}", peer_id.get(..8).unwrap_or(peer_id))
}

/// Stop a running backend peer. Keeps the persisted identity.
fn stop_backend_peer(
    state: &BackendPeers,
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
        enabled: bp.enabled,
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
/// shortcut — `system/signaling` is mounted at build time, so there is no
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
async fn set_backend_signaling_node(
    state: &BackendPeers,
    peer_id: String,
    enabled: bool,
) -> Result<BackendPeerResponse, String> {
    set_backend_flag(state, peer_id, enabled, Flag::SignalingNode).await
}

/// Which persisted per-peer capability a toggle is flipping.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flag {
    SignalingNode,
    PortMapping,
    Terminal,
}

/// The body both toggles share: persist, land it in memory, restart if running.
///
/// Parameterized rather than copied, and the reason is the restart sequence
/// below — reading the manager peer-id *before* `stop()` takes the runtime that
/// holds it. A second hand-written copy of that ordering is where the
/// designation gets lost silently on one of the two toggles.
async fn set_backend_flag(
    state: &BackendPeers,
    peer_id: String,
    enabled: bool,
    flag: Flag,
) -> Result<BackendPeerResponse, String> {
    let persisted = match flag {
        Flag::SignalingNode => persistence::set_signaling_node(&peer_id, enabled),
        Flag::PortMapping => persistence::set_port_mapping(&peer_id, enabled),
        Flag::Terminal => persistence::set_terminal(&peer_id, enabled),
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
            Flag::Terminal => bp.terminal = enabled,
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
            enabled: bp.enabled,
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
fn delete_backend_peer(
    state: &BackendPeers,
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



/// The backend's shared-files directory on disk — the real filesystem location
/// behind the `host/filesystem/shared/` tree prefix a paired device browses. Shown
/// in the System Backend window so the operator knows *where* shared files land
/// (answers "what is host/filesystem/shared"). System-level, not per-peer.
pub fn system_backend_share_path() -> Option<String> {
    ensure_share_root().map(|p| p.to_string_lossy().into_owned())
}



/// Storage stats for the canonical system backend's **native** store, so the
/// Storage window can surface it (it otherwise sees only the frontend arms —
/// B is a remote peer over the connection pool, its SQLite store lives in this
/// process and is reachable only over IPC). On-disk size comes from the SQLite
/// file (present even when B is stopped); live entity/path counts come from the
/// running peer's store (`None` when stopped). System-level, not per-peer.
fn system_backend_store_stats(state: &BackendPeers) -> Option<BackendStoreStats> {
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
            Some(rt.ctx.entity_count()),
            Some(rt.ctx.path_count()),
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
fn list_backend_peers(state: &BackendPeers) -> Vec<BackendPeerResponse> {
    let peers = state.peers.lock().unwrap();
    peers.values().map(|bp| {
        let (external_addr, port_mapping, port_mapping_note) = map_fields(&bp.port_map_state());
        BackendPeerResponse {
            peer_id: bp.peer_id.clone(),
            label: bp.label.clone(),
            status: bp.status().into(),
            enabled: bp.enabled,
            ws_addr: bp.ws_addr().map(String::from),
            signaling_node: bp.serves_signaling(),
            external_addr, port_mapping, port_mapping_note,
        }
    }).collect()
}

/// What the SPA server is doing, for the System Overview row.
#[derive(serde::Serialize, Clone)]
pub(crate) struct AppServerStatus {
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
impl Backend {
pub(crate) fn set_backend_app_server(
    self: &Arc<Self>,
    assets: Arc<dyn app_server::Assets>,
    peer_id: String,
    enabled: bool,
) -> Result<AppServerStatus, String> {
    let (peers, spa) = (&self.peers, &self.spa);
    *spa.assets.lock().unwrap() = Some(assets.clone());
    persistence::set_app_server(&peer_id, enabled);
    // The in-memory flag too: `ensure_spa_server` and B's settings record read it, and a toggle
    // that only reached the file left both saying the old value until the next launch.
    if let Some(bp) = peers.peers.lock().unwrap().get_mut(&peer_id) {
        bp.app_server = enabled;
    }
    let mut running = spa.running.lock().unwrap();
    let mut error = spa.error.lock().unwrap();
    if enabled {
        if running.is_none() {
            // **Report the failure in the row rather than returning `Err`.** An
            // `Err` here surfaces as a toggle that snapped back with a console
            // line nobody sees; the whole point of this change is that a port
            // clash is visible on screen, in the row it concerns.
            match self.start_spa_server(assets) {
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
    Ok(spa_status(&running, &error, peers))
}
}

fn app_server_status(
    peers: &BackendPeers,
    spa: &SpaServer,
) -> AppServerStatus {
    spa_status(&spa.running.lock().unwrap(), &spa.error.lock().unwrap(), peers)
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
/// ⛔⛔ **The `Err` IS `B-130` and a caller may not drop it** — hence
/// `#[must_use]`. See the module doc: the backend states the fatal condition,
/// the shell decides what dying looks like.
impl Backend {
    #[must_use = "an unbindable app-server port must REFUSE THE RUN (B-130), not be ignored"]
    pub fn ensure_spa_server(
        self: &Arc<Self>,
        assets: Arc<dyn app_server::Assets>,
    ) -> Result<(), Fatal> {
        *self.spa.assets.lock().unwrap() = Some(assets.clone());
        if !self.peers.peers.lock().unwrap().values().any(|bp| bp.app_server) {
            return Ok(());
        }
        let mut running = self.spa.running.lock().unwrap();
        if running.is_some() {
            return Ok(());
        }
        match self.start_spa_server(assets) {
            Ok(server) => {
                log::info!("app-server: serving at {}", server.url());
                *running = Some(server);
                *self.spa.error.lock().unwrap() = None;
                Ok(())
            }
            // **At launch, a port we cannot bind STOPS the application (2026-11-11, `B-130`).**
            // This used to record the error for one System Overview row and carry on; the
            // operator's two browsers then loaded a six-day-old build from the process that
            // held the port, and nothing on screen said so. A desktop that is not serving
            // what it says it serves is not a degraded desktop, it is a wrong one.
            //
            // ⛔ The *refusal* moved to the shell (seam 3) and the **error stays
            // recorded here** — it is also the System Overview row's sentence,
            // so it must not travel only in the return value.
            Err(e) => {
                log::error!("app-server: {e}");
                *self.spa.error.lock().unwrap() = Some(e.clone());
                Err(Fatal { message: e })
            }
        }
    }

    /// Bind the server, giving it a per-request view of the current rendezvous.
    ///
    /// The hint is a **closure, not a captured value**: the user can flip the
    /// rendezvous after the server is up, and a visitor arriving afterwards must
    /// get the node that exists then, not the one that existed at bind time.
    ///
    /// ⛔ **`Weak`, not `Arc`.** `Backend` owns the `SpaServer` that owns this
    /// closure, so an `Arc<Backend>` here is a reference cycle that leaks the
    /// host — and with it every running peer, its SQLite handle and its
    /// listener task. A dead upgrade means the host is gone, in which case
    /// there is no node to advertise and `None` is the honest answer.
    fn start_spa_server(
        self: &Arc<Self>,
        assets: Arc<dyn app_server::Assets>,
    ) -> Result<app_server::AppServer, String> {
        let me: Weak<Self> = Arc::downgrade(self);
        let port = configured_port(APP_PORT_VAR, app_server::DEFAULT_PORT)?;
        app_server::start(assets, port, move || {
            current_node_hint(&me.upgrade()?.peers)
        })
    }
}

/// The peer listener's port when nothing overrides it.
/// ⭐ **What this host cannot serve, by its OS** (operator 12-20 (f)): a peer offers what it serves, and
/// a screen follows its record. Windows has no pseudo-terminal (PROCESS 15.6: a terminal there is `403
/// os_refused`), so B installs no `host/process` and its record says `terminal_unavailable`.
pub(crate) const NO_TERMINAL_HERE: bool = cfg!(windows);
/// Windows: no `host/workload`, so no builds (rootless podman is the only runner B has).
pub(crate) const NO_BUILDS_HERE: bool = cfg!(windows);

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
pub fn preflight_peer_port() -> Result<(), String> {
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
pub struct UnmanagedIdentityResponse {
    /// The directory name its owning tool chose — the only label we have.
    name: String,
    peer_id: String,
}

/// List the identities in `~/.entity/peers/` that Tori did **not** create.
///
/// They are real peer identities on this computer and saying so is honest; what
/// would not be honest is listing them beside the managed peers as though the
/// app could start them. It cannot, and must not — ownership is the folder's marker,
/// read by `entity_sdk::peer_folders` (`Owner::Marked`).
///
/// **On demand.** A developer box accumulates these in the thousands (measured:
/// 1511 against 3 managed), and the startup path has no reason to parse a
/// keypair for each one.
pub fn list_unmanaged_identities() -> Vec<UnmanagedIdentityResponse> {
    persistence::list_unmanaged_identities()
        .into_iter()
        .map(|i| UnmanagedIdentityResponse { name: i.name, peer_id: i.peer_id })
        .collect()
}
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
    state: &BackendPeers,
    label: &str,
    manager_peer_id: String,
) -> Result<BackendPeerResponse, String> {
    let _ensuring = state.ensuring.lock().await;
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
                    enabled: persistence::DEFAULT_ENABLED,
                    terminal: persistence::DEFAULT_TERMINAL,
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
/// ⚠ **The app server is NOT brought up here, and the caller must do it**
/// (`DESIGN-2026-11-26-i` seam 3): `ensure_spa_server` can fail fatally, and
/// refusing the run is the shell's act. ⛔ **Only the production callers pair
/// the two.** `autostart` shares [`ensure_backend_peer`] and must NOT bind a
/// second port because the production path wanted one — which is why the pairing
/// is at the call site rather than in here.
async fn ensure_system_backend(
    state: &BackendPeers,
    manager_peer_id: String,
) -> Result<BackendPeerResponse, String> {
    if system_backend_switched_off(state) {
        return Err(SYSTEM_BACKEND_OFF.into());
    }
    ensure_backend_peer(state, SYSTEM_BACKEND_LABEL, manager_peer_id).await
}

/// The sentence a window gets when the person switched the native peer off.
/// Names where to turn it back on, because *"didn't start"* alone sends the
/// reader looking for a fault that is not there.
const SYSTEM_BACKEND_OFF: &str =
    "the native peer is switched off (System → Native peer → Turn on)";

/// Has the person switched the system backend off? **Absent is not off**: a
/// first launch has no `system-backend` record yet, and the default is on.
fn system_backend_switched_off(state: &BackendPeers) -> bool {
    let peers = state.peers.lock().unwrap();
    peers
        .values()
        .find(|bp| bp.label.as_deref() == Some(SYSTEM_BACKEND_LABEL))
        .is_some_and(|bp| !bp.enabled)
}

/// **The desktop is its native peer** (operator, 2026-11-12 and 2026-11-26):
/// Tauri starts the system backend at launch, before any window exists, so the
/// peer does not wait on — or depend on — the WebView booting. The window's
/// `ensure_system_backend` then finds it running and has its manager grant
/// seeded (`start_backend_peer`'s running arm). With no manager at this point,
/// a returning install keeps the grant it already has in `store.db`; a first
/// launch gets it from the window's call.
async fn start_system_backend_at_launch(state: &BackendPeers) {
    if system_backend_switched_off(state) {
        log::info!("native peer: switched off — not starting it at launch");
        return;
    }
    match ensure_backend_peer(state, SYSTEM_BACKEND_LABEL, String::new()).await {
        Ok(resp) => log::info!(
            "native peer: started at launch, {} on {}",
            &resp.peer_id[..12.min(resp.peer_id.len())],
            resp.ws_addr.as_deref().unwrap_or("?"),
        ),
        Err(e) => log::error!("native peer: did not start at launch: {e}"),
    }
}

/// Switch the system backend (the desktop's native peer) on or off,
/// persistently, and make it so now: on starts it (seeding `manager_peer_id`,
/// the caller's S), off stops it. Returns the state after the change.
/// ⚠ As [`ensure_system_backend`]: the caller pairs this with
/// `Backend::ensure_spa_server`.
async fn set_system_backend_enabled(
    state: &BackendPeers,
    enabled: bool,
    manager_peer_id: String,
) -> Result<BackendPeerResponse, String> {
    let peer_id = {
        let peers = state.peers.lock().unwrap();
        peers
            .values()
            .find(|bp| bp.label.as_deref() == Some(SYSTEM_BACKEND_LABEL))
            .map(|bp| bp.peer_id.clone())
    };
    let Some(peer_id) = peer_id else {
        // No record yet means it was never switched off: on is the default,
        // and switching on is the provisioning call.
        if !enabled {
            return Err("there is no native peer to switch off yet".into());
        }
        return ensure_backend_peer(state, SYSTEM_BACKEND_LABEL, manager_peer_id).await;
    };
    if !persistence::set_enabled(&peer_id, enabled) {
        return Err(format!(
            "Could not persist the setting for the native peer {}",
            &peer_id[..12.min(peer_id.len())]
        ));
    }
    state.peers.lock().unwrap().get_mut(&peer_id).expect("found above").enabled = enabled;
    if enabled {
        start_backend_peer(state, peer_id, manager_peer_id).await
    } else {
        stop_backend_peer(state, peer_id)
    }
}

// ---------------------------------------------------------------------------
// ⭐ The public surface — what a FRONT END may ask the host to do
//
// Deliberately gathered in one block rather than spread as `pub` on each
// function above, because this list *is* the shell↔backend contract and the
// useful question about it is "what can a front end do", not "where is the
// code". A windowless `main()` and the Tauri shell see exactly this.
//
// ⛔ Note what is NOT here: nothing takes a window, a tray, an `AppHandle` or
// an asset path. The two things a caller must supply — the app bundle, and the
// decision to die — are an `Arc<dyn Assets>` argument and a returned [`Fatal`].
// ---------------------------------------------------------------------------

impl Backend {
    pub fn create_backend_peer(&self, label: Option<String>) -> Result<BackendPeerResponse, String> {
        create_backend_peer(&self.peers, label)
    }

    pub async fn start_backend_peer(
        &self,
        peer_id: String,
        manager_peer_id: String,
    ) -> Result<BackendPeerResponse, String> {
        start_backend_peer(&self.peers, peer_id, manager_peer_id).await
    }

    pub fn stop_backend_peer(&self, peer_id: String) -> Result<BackendPeerResponse, String> {
        stop_backend_peer(&self.peers, peer_id)
    }

    /// ⭐ **Stop every running backend peer, and wait — at most `bound` — for
    /// what a stop sends** (`B-202`). The front end calls this on its way out:
    /// a quit, a refusal, a SIGTERM.
    ///
    /// What it waits for is the router's delete of an open port mapping, which
    /// [`Backend::stop_backend_peer`] sends detached and an exiting process would
    /// never send. ⛔ **Not the store:** SQLite has kept every write by the time
    /// its put answered, and `tests/a_terminated_b_keeps_what_it_reported.rs`
    /// measures that a SIGTERM loses none of them — so there is nothing to drain.
    ///
    /// `true` when everything finished inside `bound`; `false` is a stop that
    /// left a door open, and the caller's exit code should say so.
    pub async fn shutdown(&self, bound: std::time::Duration) -> bool {
        let releases: Vec<_> = {
            let mut peers = self.peers.peers.lock().unwrap();
            peers.values_mut().filter_map(|bp| bp.stop_returning_release()).collect()
        };
        if releases.is_empty() {
            return true;
        }
        let n = releases.len();
        let mut sent = tokio::task::JoinSet::new();
        for release in releases {
            sent.spawn(release);
        }
        let in_time = tokio::time::timeout(bound, async { while sent.join_next().await.is_some() {} })
            .await
            .is_ok();
        if in_time {
            log::info!("shutdown: {n} port mapping(s) released");
        } else {
            log::warn!("shutdown: {n} port mapping(s) not released within {bound:?}; the router keeps the door until its lease ends");
        }
        in_time
    }

    pub fn delete_backend_peer(&self, peer_id: String) -> Result<(), String> {
        delete_backend_peer(&self.peers, peer_id)
    }

    pub fn list_backend_peers(&self) -> Vec<BackendPeerResponse> {
        list_backend_peers(&self.peers)
    }

    pub async fn set_backend_signaling_node(
        &self,
        peer_id: String,
        enabled: bool,
    ) -> Result<BackendPeerResponse, String> {
        set_backend_signaling_node(&self.peers, peer_id, enabled).await
    }

    pub(crate) fn app_server_status(&self) -> AppServerStatus {
        app_server_status(&self.peers, &self.spa)
    }

    /// The port the app server is bound to **right now**, for a front end that
    /// wants to send somebody there. `None` when nothing is serving — and a
    /// caller must say so rather than guessing [`app_server::DEFAULT_PORT`],
    /// which is how a person gets sent to a URL that refuses the connection.
    pub fn app_server_port(&self) -> Option<u16> {
        self.spa.running.lock().unwrap().as_ref().map(|s| s.port())
    }

    pub fn system_backend_store_stats(&self) -> Option<BackendStoreStats> {
        system_backend_store_stats(&self.peers)
    }

    /// ⛔ **A gate's road into a running B's own tree — never the product's.**
    /// A test plays a person's part at B (writing B's own records) through this. `test-rig` is enabled by this
    /// crate's own dev-dependency and by nothing else (`dispatch/`'s precedent).
    #[cfg(feature = "test-rig")]
    pub fn peer_context_for_test(&self, peer_id: &str) -> Option<Arc<PeerContext>> {
        let peers = self.peers.peers.lock().unwrap();
        peers.get(peer_id)?.runtime.as_ref().map(|rt| rt.ctx.clone())
    }

    /// ⚠ **Pair this with [`Backend::ensure_spa_server`]** — see that function's
    /// doc for why the two are not one call.
    pub async fn ensure_system_backend(
        &self,
        manager_peer_id: String,
    ) -> Result<BackendPeerResponse, String> {
        ensure_system_backend(&self.peers, manager_peer_id).await
    }

    /// ⚠ **Pair this with [`Backend::ensure_spa_server`].**
    pub async fn set_system_backend_enabled(
        &self,
        enabled: bool,
        manager_peer_id: String,
    ) -> Result<BackendPeerResponse, String> {
        set_system_backend_enabled(&self.peers, enabled, manager_peer_id).await
    }

    /// **The native peer comes up with the PROCESS, not with a window**
    /// (operator, 2026-11-12 and 2026-11-26; `B-124` step 0). Logs its own
    /// outcome and returns nothing, because there is no caller to report to —
    /// at launch there is not yet a window to tell.
    ///
    /// ⚠ **Pair this with [`Backend::ensure_spa_server`].**
    pub async fn start_at_launch(&self) {
        start_system_backend_at_launch(&self.peers).await
    }

    /// Test-only autostart entry point (`ENTITY_BROWSER_AUTOSTART_LISTENER=1`).
    /// Drives the same production listener-start path as a real user click,
    /// without a click, under its own `autostart` label so its identity is
    /// distinct from the `system-backend` peer's. No manager peer in this
    /// headless context (empty manager ⇒ the grant seed is skipped).
    ///
    /// ⛔ **Deliberately does NOT touch the app server** — it holds the
    /// well-known peer port and must not also take 8081 because the production
    /// path wanted it.
    pub async fn ensure_autostart_peer(&self) -> Result<(String, String), String> {
        let response = ensure_backend_peer(&self.peers, "autostart", String::new()).await?;
        let ws_addr = response
            .ws_addr
            .ok_or_else(|| "start_backend_peer returned no ws_addr".to_string())?;
        Ok((response.peer_id, ws_addr))
    }
}

// ---------------------------------------------------------------------------
// `app/host-settings` — a caller with a grant changes B's settings (`B-376`)
// ---------------------------------------------------------------------------

impl Backend {
    /// B's settings as configured, and what is running because of them. `None` for a peer this
    /// host does not know.
    pub(crate) fn host_settings_record(&self, peer_id: &str) -> Option<crate::host_settings::HostSettingsRecord> {
        let status = self.app_server_status();
        let peers = self.peers.peers.lock().unwrap();
        let bp = peers.get(peer_id)?;
        let (external_addr, port_mapping_asked, port_mapping_note) = map_fields(&bp.port_map_state());
        let terminal_program = bp.runtime.as_ref().and_then(|r| r.terminal.as_ref()).map(|t| t.program.clone());
        Some(crate::host_settings::HostSettingsRecord {
            signaling_node: bp.signaling_node,
            signaling_serving: bp.serves_signaling(),
            // Made connectable: a remote front end cannot dial the wildcard.
            ws_addr: bp.ws_addr().map(connectable_addr),
            port_mapping: bp.port_mapping,
            port_mapping_asked,
            external_addr,
            port_mapping_note,
            app_server: bp.app_server,
            app_server_url: status.url,
            app_server_error: status.error,
            app_server_node: status.node_peer_id,
            log_level: crate::backend_log::current_level(),
            terminal: bp.terminal,
            terminal_serving: terminal_program.is_some(),
            terminal_program,
            terminal_unavailable: NO_TERMINAL_HERE,
            // `B-441`: the record says what B's own alias for itself says (L0, B reading its own tree).
            name: bp.runtime.as_ref().and_then(|rt| {
                rt.ctx.store().get(&entity_sdk_convention::peer::self_alias_path(peer_id)).as_ref().and_then(|e| entity_sdk_feed::profile::self_name(e, peer_id))
            }),
        })
    }

    /// Rewrite a running peer's record in its own tree. Logged, never returned: the record follows
    /// the state, and a failed write leaves the last one, which the next change rewrites.
    pub(crate) async fn refresh_host_settings_record(&self, peer_id: &str) {
        let ctx = {
            let peers = self.peers.peers.lock().unwrap();
            peers.get(peer_id).and_then(|bp| bp.runtime.as_ref().map(|rt| rt.ctx.clone()))
        };
        let (Some(ctx), Some(record)) = (ctx, self.host_settings_record(peer_id)) else {
            return;
        };
        if let Err(e) = crate::host_settings::write_record(&ctx, peer_id, &record).await {
            log::warn!("{e}");
        }
    }

    /// Every running peer's record: for a change that is the whole host's (the app server, the log
    /// level), which every running peer reports.
    pub(crate) async fn refresh_host_settings_records(&self) {
        let running: Vec<String> = {
            let peers = self.peers.peers.lock().unwrap();
            peers.values().filter(|bp| bp.is_running()).map(|bp| bp.peer_id.clone()).collect()
        };
        for pid in running {
            self.refresh_host_settings_record(&pid).await;
        }
    }

    /// Give `peer` full access on `peer_id` (`host_settings`, `B-380`): the manager grant of this
    /// start, kept current by every later seed (`manager_grant::reseed_full_access`).
    pub(crate) async fn give_full_access(&self, peer_id: &str, peer: &str) -> Result<(), String> {
        let (ctx, shell, builds) = {
            let peers = self.peers.peers.lock().unwrap();
            let runtime = peers.get(peer_id).and_then(|bp| bp.runtime.as_ref()).ok_or("this native peer is not running")?;
            (runtime.ctx.clone(), runtime.terminal.as_ref().map(|t| t.program.clone()), runtime.builds.is_some())
        };
        let bridges = manager_grant::Bridges { terminal: shell.as_deref(), builds };
        manager_grant::give_full_access(&ctx, peer_id, peer, bridges).await
    }

    /// Take full access back from `peer` on `peer_id` (`host_settings`, AUDIT-2026-12-17-a):
    /// `true` when B removed an entry it had written.
    pub(crate) async fn take_full_access(&self, peer_id: &str, peer: &str) -> Result<bool, String> {
        let ctx = {
            let peers = self.peers.peers.lock().unwrap();
            peers.get(peer_id).and_then(|bp| bp.runtime.as_ref()).ok_or("this native peer is not running")?.ctx.clone()
        };
        manager_grant::take_full_access(&ctx, peer_id, peer).await
    }

    /// Apply one setting a caller asked `peer_id` for (`host_settings`). Live ones are applied and
    /// recorded before this returns; one that restarts the peer is persisted now and the restart
    /// begins [`crate::host_settings::RESTART_AFTER`] later, so the caller's answer leaves first.
    pub(crate) async fn apply_host_setting(
        self: &Arc<Self>,
        peer_id: &str,
        setting: crate::host_settings::Setting,
    ) -> Result<crate::host_settings::Outcome, String> {
        use crate::host_settings::{Outcome, Setting};
        match setting {
            // `B-441`: B names itself — its own feed profile, written by B (`profile::name_self`). The
            // caller asks; nobody but B writes in B's namespace (`manager_grant` §7b).
            Setting::Name(name) => {
                let ctx = {
                    let peers = self.peers.peers.lock().unwrap();
                    peers.get(peer_id).and_then(|bp| bp.runtime.as_ref()).ok_or("this native peer is not running")?.ctx.clone()
                };
                let name = name.trim();
                // `profile::self_name`'s rule: what is left without control characters, trimmed.
                if name.chars().filter(|c| !c.is_control()).collect::<String>().trim().is_empty() {
                    return Err("a name needs at least one letter or digit".into());
                }
                let d = entity_sdk_dispatch::dispatch_handle::DispatchHandle::Direct(ctx);
                use entity_sdk_port::write::Rewrite;
                match entity_sdk_feed::profile::name_self(d, peer_id, name, entity_sdk_files::share::now_epoch_ms()).await {
                    Rewrite::Wrote | Rewrite::Left | Rewrite::Sent => {}
                    other => return Err(format!("this computer's name was not written ({other:?})")),
                }
                self.refresh_host_settings_record(peer_id).await;
                Ok(Outcome::Applied)
            }
            Setting::LogLevel(level) => {
                crate::backend_log::set_level(&level)?;
                self.refresh_host_settings_records().await;
                Ok(Outcome::Applied)
            }
            Setting::AppServer(enabled) => {
                let assets = self.spa.assets.lock().unwrap().clone().ok_or(
                    "this native peer's host has no app to serve (it was started without one)",
                )?;
                self.set_backend_app_server(assets, peer_id.to_string(), enabled)?;
                self.refresh_host_settings_records().await;
                Ok(Outcome::Applied)
            }
            Setting::Terminal(true) if NO_TERMINAL_HERE => {
                Err("this computer has no terminal to offer (no pseudo-terminal on Windows)".into())
            }
            Setting::SignalingNode(enabled) | Setting::PortMapping(enabled) | Setting::Terminal(enabled) => {
                let flag = match setting {
                    Setting::SignalingNode(_) => Flag::SignalingNode,
                    Setting::PortMapping(_) => Flag::PortMapping,
                    _ => Flag::Terminal,
                };
                // ⛔ **Asking for what is already set restarts nothing.** A row that had not caught up
                // offered *Turn off* again, and the second press dropped every connection for a change
                // that was already made (operator's desktop, 12-13: two restarts eight seconds apart).
                let current = self.peers.peers.lock().unwrap().get(peer_id).map(|bp| match flag {
                    Flag::SignalingNode => bp.signaling_node,
                    Flag::PortMapping => bp.port_mapping,
                    Flag::Terminal => bp.terminal,
                });
                if current == Some(enabled) {
                    self.refresh_host_settings_records().await;
                    return Ok(Outcome::Applied);
                }
                let host = Arc::downgrade(self);
                let pid = peer_id.to_string();
                tokio::spawn(async move {
                    tokio::time::sleep(crate::host_settings::RESTART_AFTER).await;
                    let Some(host) = host.upgrade() else { return };
                    if let Err(e) = set_backend_flag(&host.peers, pid, enabled, flag).await {
                        log::warn!("host-settings: the restart for a changed setting failed: {e}");
                    }
                });
                Ok(Outcome::Restarting)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔⛔ **`B-130`'s INPUT, gated for the first time.**
    ///
    /// A desktop that cannot bind the port it says it serves on must refuse to
    /// run. The *refusing* is the shell's (it needs an `AppHandle`, which is why
    /// it has never had a gate), but the fact the shell acts on is this `Err`,
    /// and until the split there was nothing to assert on — `ensure_spa_server`
    /// returned `()` and called `app.exit(1)` itself.
    ///
    /// So this is the half that became testable **because** the behaviour
    /// crossed a crate boundary: hold the port, ask the host to serve, and
    /// require a `Fatal` whose message names the port.
    #[test]
    fn an_unbindable_app_server_port_is_fatal_and_names_the_port() {
        let blocker = std::net::TcpListener::bind(("0.0.0.0", 0)).expect("bind a port to hold");
        let taken = blocker.local_addr().unwrap().port();
        // The host only tries to serve when a peer asks it to, so this gate
        // needs one that does — otherwise it would pass on the early return and
        // measure nothing.
        let backend = Arc::new(Backend::load());
        backend.peers.peers.lock().unwrap().insert(
            "gate".into(),
            BackendPeer {
                peer_id: "gate".into(),
                seed: [7u8; 32],
                label: Some("gate".into()),
                sqlite_path: None,
                signaling_node: false,
                port_mapping: false,
                app_server: true,
                enabled: true,
                terminal: false,
                runtime: None,
            },
        );

        struct NoAssets;
        impl app_server::Assets for NoAssets {
            fn get(&self, _: &str) -> Option<(Vec<u8>, String)> {
                None
            }
        }

        // `configured_port` reads the env, which is how the port is pointed at
        // the one being held.
        std::env::set_var(APP_PORT_VAR, taken.to_string());
        let outcome = backend.ensure_spa_server(Arc::new(NoAssets));
        std::env::remove_var(APP_PORT_VAR);

        let fatal = outcome.expect_err(
            "a port we cannot bind must be FATAL — carrying on is the B-130 bug \
             (a desktop serving something other than what it says it serves)",
        );
        assert!(
            fatal.message.contains(&taken.to_string()),
            "the fatal message must name the port, so the reader knows what to stop: {}",
            fatal.message,
        );
        // ⭐ And the row's sentence must survive too: the status surface reads
        // the recorded error, not the return value.
        assert_eq!(
            backend.app_server_status().error.as_deref(),
            Some(fatal.message.as_str()),
            "the System Overview row must be able to say why it is not serving",
        );
        drop(blocker);
    }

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
}
