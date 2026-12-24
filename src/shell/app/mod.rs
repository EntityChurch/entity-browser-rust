//! EntityApp — application state and action dispatch.
//!
//! Active deployments: WASM browser (DOM via rAF) and Tauri desktop
//! (DOM in WebView + native backend peer in `src-tauri/`). `EntityApp`
//! is wasm-only; the native binary is a deprecation stub (the legacy
//! native renderer was removed).

#[cfg(target_arch = "wasm32")]

use crate::shell::action::Action;
use crate::adapters::storage::event_log_writer::EventLogWriter;
use crate::adapters::storage::peer_registry::PeerRegistry;
use crate::adapters::entity::peers::{PeerHost, Peers};
// The window-type roster (the `…Window` factories) is now owned by
// `crate::shell::windowing::window_registry` — the single source both the registrar and the
// settings startup-surface control read.
use crate::shell::windowing::window::WindowManager;

// The owner groups `app.rs` is being cut into (P6), each an `impl EntityApp`
// block in a child module, so the struct's fields stay private.
mod status;
mod site;
mod windows;
mod peer_hosting;
mod boot;
mod connectivity;
mod files;
mod authorization;
mod actions;
mod writers;
mod palette;
mod lobby_room;
mod peer_network;
// The notification centre's producers and the person's acts on its records (toolset model §6b).
pub mod notices;
// `start()`, the browser's boot entry, out of main.rs (plan §3b Q4).
#[cfg(target_arch = "wasm32")]
pub(crate) mod start;
#[cfg(target_arch = "wasm32")]
use writers::{Attempts, Writers};

/// True when the page URL carries `?remote_fixture` — the e2e/showcase
/// switch that wires a same-origin static fixture site (see the boot hook
/// in [`EntityApp::boot_load`]). Never set in production.
///
/// The fixture's foreign peer-id. A **real 46-char Base58 peer-id** (not a
/// readable label): tree paths validate the peer-segment, so the write-through
/// site cache can durably land this foreign site at `/{REMOTE_FIXTURE_PEER}/
/// sites/labs/...`. A readable id renders fine over the in-memory fetch cache
/// (reads don't validate) but `tree.put` rejects it — which silently defeated
/// durable caching. The boot-hook origin/overlay + the fixture emit
/// ([`crate::domain::content_site::publish_writer`]) all key off this one constant.
pub const REMOTE_FIXTURE_PEER: &str = "2KFAQwKL6XzdwLkoHkxZ9WE7kvBtS59piFA2AkdBBiQUt5";

#[cfg(target_arch = "wasm32")]
fn remote_fixture_requested() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|s| s.contains("remote_fixture"))
        .unwrap_or(false)
}

/// `?boot_window=[{peer}:]{type}` — the e2e/showcase switch that boots straight
/// into a maximized window of the named type, on an optional target peer (bare
/// `{type}` ⇒ the system peer), exercising the `BootSurface::Window` path
/// directly (no persisted config needed). Mirrors [`remote_fixture_requested`];
/// never set in production. Returns the raw `[{peer}:]{type}` string when
/// present (boot_load splits the peer prefix).
#[cfg(target_arch = "wasm32")]
fn boot_window_override() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    search
        .trim_start_matches('?')
        .split('&')
        .find_map(|part| part.strip_prefix("boot_window="))
        .filter(|v| !v.is_empty())
        .map(|v| v.to_string())
}

/// `?site={peer}/{site}[/{page}]` — the static→live deep link ([F3]). A
/// static page's "open in live peer" banner ([F2]) links here; at boot the
/// live SPA reads it and drops straight into the site overlay at that page.
/// `peer` may be the `self` sentinel ([`paths::SELF_PEER`]) → the system
/// peer. Returns `(peer, site, page)`. Ephemeral like
/// [`boot_window_override`] — navigate-only, never persisted.
#[cfg(target_arch = "wasm32")]
fn site_deeplink_override() -> Option<(String, String, String)> {
    let search = web_sys::window()?.location().search().ok()?;
    let value = search
        .trim_start_matches('?')
        .split('&')
        .find_map(|part| part.strip_prefix("site="))?;
    crate::domain::content_site::paths::parse_site_query(value)
}

/// Auto-connect bookkeeping for the canonical system backend peer (Phase 1c,
/// `DESIGN-SYSTEM-BACKEND-PEER.md` §10). The boot IPC fills `target` with the
/// ensured backend's id + WS address; `drain_system_backend_connect` (each
/// frame) EXECUTEs `maintain-peer` from S to establish it — and hands the
/// reconnect lifecycle to the EXTENSION-NETWORK driver. Once the first
/// `maintain-peer` returns 200 the extension owns connect-on-drop (its §4.1
/// reconnect continuation graph + the `system/peer/status` writes our read-model
/// subscribes), so the app **disarms** (`target = None`) and never re-fires. The
/// app's only remaining job is landing that first establish through the boot
/// provision→listener-bind readiness race (the retry loop below).
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct SystemBackendConnect {
    /// The ensured backend (id + ws addr). `None` until the boot IPC returns;
    /// armed until the first `maintain-peer` succeeds, then cleared (the
    /// extension maintains from there — the app does not re-dial).
    target: Option<crate::adapters::desktop::tauri_ipc::BackendPeerInfo>,
    /// First-establish attempts issued so far — the cap guards a backend that
    /// never comes up (D13: give up loudly, don't spin forever) and surfaces the
    /// honest Offline marker, then slow-retries.
    attempts: u32,
    /// Frames to wait before the next attempt. Backoff covers the establish
    /// racing the (async) listener bind or a transient failure.
    cooldown: u32,
    /// A `maintain-peer` execute is in flight this frame — don't fire a second
    /// (the execute is async; without this the frame loop would spam it).
    establishing: bool,
    /// B's peer id, remembered for the life of the session — **deliberately not
    /// cleared when `target` disarms**.
    ///
    /// The network extension keys its sessions by remote peer id, so on the
    /// shipped single-local-peer desktop a chat bound to B shares B's session
    /// with this drain. Releasing that pair when the chat window closes would
    /// tear down the *backend's* reconnect graph — silently undoing Piece C.
    /// `sync_maintained_peers` needs to recognise B to refuse that, long after
    /// `target` is gone.
    identity: Option<String>,
}

/// Per-(local, remote) state for the window-bound `maintain-peer` sweep
/// ([`EntityApp::sync_maintained_peers`]) — the same hand-off the system backend
/// gets, for a conversation the user deliberately bound: one EXECUTE, then the
/// EXTENSION-NETWORK driver owns connect-on-drop for that pair.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct MaintainEntry {
    /// `maintain-peer` returned 200 — the extension maintains this pair now.
    /// Settled: never fire again for it.
    done: bool,
    /// An execute is in flight — don't fire a second from the next frame.
    in_flight: bool,
    /// Attempts issued in the current burst. Exhausting it drops to a slow
    /// retry — never a per-frame execute, and never a permanent stop.
    attempts: u32,
    /// Frames to wait before the next attempt.
    cooldown: u32,
    /// Whether the user has already been told this pair is unreachable. Keeps
    /// the slow retry from writing an event-log line every burst.
    warned: bool,
}

/// Main application state. Only instantiated by the WASM frontend
/// (browser / Tauri WebView); the native binary is a deprecation stub.
#[cfg(target_arch = "wasm32")]
pub struct EntityApp {
    peer_manager: PeerHost,
    window_manager: WindowManager,
    /// The app-tier writers (`writers.rs`): event log, connections, backend auth.
    writers: Writers,
    /// What the person's last press of each verb did, and the dial transients
    /// (`writers.rs`), read at render so an action reports itself.
    attempts: Attempts,
    /// Tree-backed hosted-peer roster. Reconciled from the live
    /// `Peers` once per frame and at boot; every peer-aware window
    /// subscribes to its prefix via the in-tree peer registry. This is
    /// the single peer-membership reactivity mechanism — there is no separate
    /// signal or manual dirty-mark.
    peer_registry: PeerRegistry,
    /// User-theme registry sync: app-lifetime watch on the themes prefix;
    /// `sync()` per frame is one atomic check unless the prefix changed
    /// (then it reconciles the runtime theme registry from the tree).
    user_themes: crate::shell::user_themes::UserThemes,
    /// ⭐⭐ **What this peer keeps doing whatever is drawn** — the share-policy reconcile (which
    /// finishes a withdrawal), the app-file take-back and the kept-folder sync
    /// (`crate::domain::peer_duties`). Ticked by the frame AND by its own clock
    /// (`start.rs`, [`run_peer_duties`](Self::run_peer_duties)), because `frame()` runs on
    /// `requestAnimationFrame` and a hidden tab runs none.
    duties: crate::domain::peer_duties::PeerDuties,
    /// ⭐ The person's files serve their own bytes to whoever may read their path
    /// (`B-189`, `crate::domain::files::person_files::handler`): registered at boot for the peer whose
    /// shares this app publishes, and held for the app's life — dropping it
    /// unregisters. `None` until the registration lands, and on the Worker arm.
    _files_handler: std::rc::Rc<std::cell::RefCell<Option<entity_sdk::register_handler::RegisteredHandler>>>,
    /// `app/feed`, beside it: a long post's body on the post's own path (`B-364`).
    _feed_handler: std::rc::Rc<std::cell::RefCell<Option<entity_sdk::register_handler::RegisteredHandler>>>,
    /// ⭐⭐ **Is a device waiting to be authorized** (`B-107` step 3).
    ///
    /// App-lifetime, because the question has to be asked whatever window is
    /// open: the cadence used to live in System Overview's `render_dom`, so with
    /// the enforced desktop default a refused device was invisible until
    /// somebody happened to open a window the cold boot does not open. Holds its
    /// own watch on the backend-auth prefix (`D27`).
    device_auth: crate::adapters::desktop::device_authorizations::PendingDevices,
    /// ⭐⭐ **The lobby room, by default** (`B-415`, CHAT §6a.4): joined, granted to the person's
    /// connections and followed from each, whatever window is open. Its own watch (`D27`).
    lobby_room: lobby_room::LobbyRoomDefault,
    /// ⭐ **Every connected peer asked what it serves** (`REFERENCE-CONNECTIONS-UI` §3b): the Peer Network's
    /// Capability lens, read app-wide on a link opening. Its own watch (`D27`).
    peer_network: peer_network::PeerNetwork,
    /// ⭐⭐ **The notification centre's records, app-wide** (toolset model §6b): its subscription (`D27`), the
    /// producers that raise the person's events (a chat message to them first), the drop-down's redraw.
    notices: notices::Notices,
    /// ⭐ Follows every connected peer's grants doorbell and renews on a ring (AUDIT-2026-12-17-a).
    grant_follower: crate::adapters::connectivity::grant_follower::GrantFollower,
    /// The command palette's runner (§4b of the toolset model): made on the first line the palette runs.
    palette: Option<palette::PaletteRunner>,
    /// `B-223`: has B stopped answering? Asked app-wide, shown as a live
    /// banner with a Retry. Holds its own watch on the system peer's liveness
    /// prefix (`D27`).
    backend_silence: crate::adapters::desktop::backend_silence::BackendSilence,
    /// `B-153`: is saving working? Asked app-wide, shown as a live banner.
    save_watch: crate::adapters::storage::storage_durability::SaveWatch,
    /// Connector-registry sync: app-lifetime watch on the connectors prefix +
    /// the selection. `sync()` per frame is one atomic check unless either
    /// changed (then it refreshes the pre-peer localStorage mirror the next
    /// boot provisions from). The watch is also what feeds the Worker-arm cache
    /// mirror for this prefix — without it `read_connectors` is silently empty.
    connectors: crate::adapters::connectivity::connectors::ConnectorRegistry,
    /// Session-lived inspect sink on the system peer feeding the app-tier
    /// access log (`crate::adapters::storage::access_log_store`) with local dispatches. Installed
    /// once at boot — app-global, not per-window — so the Access Log window is a
    /// pure reader and multiple windows can't double-record. `Drop` detaches it
    /// at app teardown. (The outbound-remote half is captured in `ops::execute`.)
    #[cfg(target_arch = "wasm32")]
    #[allow(dead_code)]
    access_log_sink: Option<crate::adapters::entity::inspect_router::PeersInspectSinkHandle>,
    #[cfg(target_arch = "wasm32")]
    dom: Option<crate::shell::dom::DomRenderer>,
    /// Connectivity: the WebRTC slot and what armed it, the system backend's
    /// auto-connect, and `maintain-peer` pacing (`app/connectivity.rs`).
    #[cfg(target_arch = "wasm32")]
    connectivity: connectivity::Connectivity,
    /// Peer hosting: the spawned-task inboxes, the engine sweep's memory and
    /// the cross-Worker transport (`app/peer_hosting.rs`).
    #[cfg(target_arch = "wasm32")]
    hosting: peer_hosting::PeerHosting,
    /// The Site Mode surface: the overlay, what the DOM shows, the two
    /// session-only overrides and the toggle's keep-alive (`app/site.rs`).
    #[cfg(target_arch = "wasm32")]
    site: site::SiteSurface,
    /// The currently maximized window, if any (reframe §4-B Surfaces).
    /// Runtime, one-deep: at most one window is maximized at a time; the
    /// renderer promotes its `section.window` to the full-screen surface.
    /// `None` = the base layer shows (chrome windows, or the site overlay
    /// when `session_config.active`). Set at boot from the durable
    /// `BootSurface::Window { peer, type }` (boot_load spawns + maximizes the
    /// window on its target peer); a runtime maximize sets it live. **Recorded
    /// in the window layout** (`workspace/window-layout`, `maximized`, B-37) by
    /// window id — which since `B-259` names the same window across a reload —
    /// and adopted at boot unless a configured startup surface maximized
    /// something first.
    maximized_window: Option<crate::shell::windowing::window::WindowId>,
    /// Last bytes persisted to the window index, as the **witness** the
    /// per-frame writer compares against (AP44: prefer a witness over a
    /// notification — a "tell me when a window opens" hook is one call site
    /// away from being wrong, and the first such counter in this tree read zero
    /// in the test written to exercise it).
    ///
    /// `None` until the first write, so the first frame always persists once
    /// and a profile that opens nothing still gets a correct (retained-only)
    /// index written down.
    window_index_witness: Option<Vec<u8>>,
    /// Last bytes persisted to the **window layout** — the same witness, for
    /// *where* the windows are (`crate::shell::windowing::window_layout`, B-37).
    window_layout_witness: Option<Vec<u8>>,
    /// May this session write its layout? **`false` until boot has adopted the
    /// recorded one**, and that is what keeps the frames that run before the
    /// restore from writing a one-desk default over the person's layout. Then
    /// `window_layout::writable`: restore on, and a read that answered.
    window_layout_writable: bool,
    /// The last [`crate::shell::windowing::shell_choices`] written (B-265) —
    /// the layout's witness, for the shell's own choices.
    shell_choices_witness: Option<Vec<u8>>,
    /// May this session write them? `false` until boot has read the record,
    /// and for the whole session when that read did not answer.
    shell_choices_writable: bool,
    /// Standing subscription on the global settings entity (`settings/ui`,
    /// system peer) — **held for the data mirror, not for a dirty flag.**
    ///
    /// ⚠⚠ Five app-tier surfaces read that entity with the SYNCHRONOUS
    /// `get_entity` ([`Self::windowing_mode`], [`Self::tile_preset`],
    /// [`Self::new_window_at`], [`Self::singleton_windows_enabled`],
    /// [`status::Status::gauges_enabled`]), and on the Worker arm a sync read is a
    /// read of the **cache mirror**, which holds only prefixes some
    /// `watch_prefix` has primed. Nothing subscribed this one: the only
    /// subscriber was the Settings *window's* own watch, and no Settings window
    /// is open at boot. So every one of those five read its DEFAULT on a Worker
    /// boot, and a stored windowing mode silently reverted on every reload.
    /// **Measured in Firefox, both arms, 2026-10-29** — see
    /// `docs/plans/AUDIT-2026-10-29-b-WINDOWING-STATE-OWNERSHIP-…` §6.
    ///
    /// Its dirty flag is deliberately read by nobody: those five surfaces are
    /// re-read every frame anyway, so the subscription's whole job here is to
    /// keep the mirror populated. **The field IS the keep-alive** — dropping the
    /// watch cancels the subscription, which is why it is stored rather than
    /// discarded at the call site.
    ///
    /// ⚠ This is the `settings/ui` half of a pair that reads identically at a
    /// glance: `settings/session` is subscribed by `SiteOverlay` at boot, and
    /// the two differ by one string constant (`session_config::SETTINGS_STEM`
    /// vs `views::settings::model::SETTINGS_PATH`).
    app_settings_watch: crate::adapters::entity::window_watch::WindowWatch,
    /// Whether THIS tab's primary tree is durable — `true` only on the two
    /// durable `BootStorageStatus` arms (`DurableDirectIdb` / `DurableWorker`),
    /// `false` on the three ephemeral ones (ephemeral Direct, Worker→Direct
    /// downgrade, multi-tab secondary). Set once in [`EntityApp::boot_load`]
    /// from the `durable_substrate` bit the constructor already computes
    /// (`idb_active` on Direct, `true` on Worker) — no separate plumbing from
    /// `main.rs`. The 1a durability gate (MAP §10): peer creation is refused
    /// when this is `false`, so a create can't write the shared localStorage
    /// vault while its tree evaporates on reload (S-1 / L-2). Defaults to the
    /// **safe** `false` at construction; a path that never reaches `boot_load`
    /// refuses creation rather than silently losing it.
    can_persist: bool,
    /// The status bar's state (`app/status.rs`).
    #[cfg(target_arch = "wasm32")]
    status: status::Status,
}

/// Wall-clock milliseconds since navigation start (the page-load
/// origin) via `Window.performance.now()`. Returns `None` when the
/// performance API isn't reachable (vanishingly rare in real
/// browsers; covers headless environments where we'd rather log
/// `None` than panic). Used for ad-hoc spawn-duration instrumentation.
#[cfg(target_arch = "wasm32")]
fn now_ms() -> Option<f64> {
    web_sys::window().and_then(|w| w.performance()).map(|p| p.now())
}

/// Build the worker loader URL with `?log=...` forwarded from the
/// main-thread URL if present. Without this propagation
/// the worker's `init_worker_tracing` (`worker/src/main.rs`) falls back to its default
/// (DEBUG/INFO by build profile), making worker-side `tracing::*`
/// inherit the user's chosen verbosity transparently.
#[cfg(target_arch = "wasm32")]
fn worker_loader_url() -> String {
    const BASE: &str = "/entity-worker-loader.js";
    let Some(level) = main_thread_log_param() else {
        return BASE.to_string();
    };
    format!("{BASE}?log={level}")
}

#[cfg(target_arch = "wasm32")]
fn main_thread_log_param() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let q = search.trim_start_matches('?');
    for pair in q.split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("log") {
            return parts.next().map(|s| s.to_string());
        }
    }
    None
}

/// Partition persisted-peer entries by mode into the three boot cohorts.
/// Stage 2C boot helper — `Frontend` peers load in-memory into the boot SDK
/// (Direct or Worker); `FrontendIdb` peers are main-thread durable and get
/// replayed into their own IndexedDB store (Direct posture — see
/// `DESIGN-PERSISTENT-THIS-TAB-PEER.md`); `Backend*` peers each get respawned
/// into their own worker. Persisted order is preserved within each cohort so
/// the "primary" (`frontend[0]`) stays stable across reloads.
#[cfg(target_arch = "wasm32")]
fn partition_entries(
    entries: Vec<crate::adapters::storage::persistence::PersistedPeerEntry>,
) -> (
    Vec<crate::adapters::storage::persistence::PersistedPeerEntry>,
    Vec<crate::adapters::storage::persistence::PersistedPeerEntry>,
    Vec<crate::adapters::storage::persistence::PersistedPeerEntry>,
) {
    use crate::base::peer_mode::PeerMode;
    let mut frontend = Vec::new();
    let mut frontend_idb = Vec::new();
    let mut backend = Vec::new();
    for e in entries {
        match e.mode {
            PeerMode::Frontend => frontend.push(e),
            PeerMode::FrontendIdb => frontend_idb.push(e),
            PeerMode::BackendMemory | PeerMode::BackendOpfs => backend.push(e),
        }
    }
    (frontend, frontend_idb, backend)
}

/// Convert the app-side native [`WebRtcProvisioning`] shadow to the worker
/// protocol's wasm-only `WireWebRtcConfig` at the `InitParams` boundary (v11).
/// The native type is testable; this thin, branch-free mapping is the only
/// place the wire type is named on the app side.
///
/// [`WebRtcProvisioning`]: crate::shell::session_config::WebRtcProvisioning
#[cfg(target_arch = "wasm32")]
fn provisioning_to_wire(
    p: &crate::shell::session_config::WebRtcProvisioning,
) -> entity_wasm_worker_protocol::WireWebRtcConfig {
    use entity_wasm_worker_protocol::{WireIceServer, WireWebRtcConfig};
    WireWebRtcConfig {
        node_peer_id: p.node_peer_id.clone(),
        node_addr: p.node_addr.clone(),
        ice_servers: p
            .ice_servers
            .iter()
            .map(|s| WireIceServer {
                urls: s.urls.clone(),
                username: s.username.clone(),
                credential: s.credential.clone(),
            })
            .collect(),
        poll_interval_ms: p.poll_interval_ms,
        max_deadline_ms: p.max_deadline_ms,
    }
}

/// The build-time WebRTC establisher config (the *capability*), as the wasm
/// wire type, or `None` on a default build (v10). Shared by both worker-spawn
/// sites so provisioning is sourced identically. Logs when present — the only
/// D13 surface for "we asked for WebRTC" (whether it actually installed is the
/// worker's `Response::Ready.actual_capabilities`, a proxy-tier follow-up).
#[cfg(target_arch = "wasm32")]
pub use crate::base::webrtc::webrtc_url_query;

#[cfg(target_arch = "wasm32")]
fn webrtc_init_config() -> Option<entity_wasm_worker_protocol::WireWebRtcConfig> {
    // Precedence lives in ONE place — `connectors::resolve_provisioning`:
    // URL param (dev/showcase, dynamic, never persisted) > the user's durable
    // connector selection > the build knob (deployment default). Both
    // provisioning sites call it, because the two arms sourcing the node
    // differently is exactly how one ends up rendezvousing somewhere the other
    // never looks.
    let p = crate::adapters::connectivity::connectors::resolve_provisioning(&webrtc_url_query())?;
    tracing::info!(
        node_peer_id = %p.node_peer_id,
        node_addr = %p.node_addr,
        ice_servers = p.ice_servers.len(),
        // The URL count, not just the entry count: `parse_ice_urls` packs every
        // reflector into ONE IceServer, so `ice_servers` is 0-or-1 and cannot
        // show whether §4.5.1's merge (typed ∪ node-advertised, byte-exact
        // dedup) actually happened. This is the number that can.
        ice_urls = p.ice_servers.iter().map(|s| s.urls.len()).sum::<usize>(),
        "webrtc: provisioning §6.5 establisher capability on this worker"
    );
    Some(provisioning_to_wire(&p))
}

/// Guard a per-peer `webrtc_enabled` against the provisioned capability.
/// Enabling with no `InitParams.webrtc` present is a misconfiguration the
/// worker-host **rejects** (co-design ruling: `create_peer(webrtc_enabled=true)`
/// "requires the Worker to have been initialized with `InitParams.webrtc`") — so
/// a lone enable knob would turn a trivial deployment typo into a failed worker
/// Init and a degraded boot. Fail **closed** (disabled) and say so **loudly**
/// (D3/D13) instead. `capability` is the same `webrtc_init_config()` the
/// InitParams carries.
#[cfg(target_arch = "wasm32")]
fn webrtc_enable_guarded(
    requested: bool,
    capability: &Option<entity_wasm_worker_protocol::WireWebRtcConfig>,
    context: &str,
) -> bool {
    if requested && capability.is_none() {
        tracing::warn!(
            context,
            "webrtc: enable requested but no signaling node is provisioned \
             (no connector selected, no ?webrtc_node, no ENTITY_WEBRTC_NODE_*) \
             — disabling, fail closed"
        );
        return false;
    }
    requested
}

/// §6.5 negotiation tunables when provisioning leaves them unset — the same
/// defaults the Worker arm's `wasm-worker-host` uses, so the two arms negotiate
/// on identical timing.
#[cfg(target_arch = "wasm32")]
const DEFAULT_WEBRTC_POLL_INTERVAL_MS: u64 = 250;
#[cfg(target_arch = "wasm32")]
const DEFAULT_WEBRTC_MAX_DEADLINE_MS: u64 = 15_000;

/// Build the **Direct-arm** §6.5 WebRTC establisher for the primary peer, or
/// `None` when it should not be installed.
///
/// This is the main-thread analog of `wasm-worker-host::build_webrtc_establisher`
/// (`bindings/wasm-worker-host/src/lib.rs`): same carrier, same choreography,
/// but it drives `RTCPeerConnection` in-thread via
/// [`MainThreadWebRtcEstablisher`] instead of through the worker broker, so it
/// needs no control port. Installed on the shipped Direct/IDB arm — the whole
/// point of the A-series — where WebRTC was previously unreachable.
///
/// **Fails closed**: no provisioned signaling node, no establisher. The install
/// decision itself is [`crate::shell::session_config::webrtc_install_primary`] — a
/// resolved node *is* the decision, so this installs on any build that knows a
/// connector (the user's durable selection included), not only on one compiled
/// with an enable knob. `seed` re-derives the carrier identity (the peer's own
/// keypair was moved into the builder), the same "rebuilt from the same seed"
/// the worker host documents.
#[cfg(target_arch = "wasm32")]
fn build_direct_webrtc_establisher(
    seed: [u8; 32],
    self_peer_id: &str,
) -> Option<(String, std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish>)> {
    use entity_wasm_worker_proxy::{MainThreadWebRtcEstablisher, VerificationPolicy};

    // Resolve FIRST, then decide — the decision is a function of what resolved.
    // (The old order asked a separate enable knob before looking, which is how a
    // build with a perfectly good connector selected installed nothing.)
    let resolved = crate::adapters::connectivity::connectors::resolve_provisioning(&webrtc_url_query());
    let url_override = crate::shell::session_config::webrtc_enable_from_query(&webrtc_url_query());
    let install = crate::shell::session_config::webrtc_install_primary(resolved.is_some(), url_override);
    // The two ways not to install, told apart, because they are different
    // situations for whoever reads the log (D13): nothing to rendezvous through,
    // versus a node we were explicitly told to ignore.
    let p = match (install, resolved) {
        (true, Some(p)) => p,
        (false, Some(_)) => {
            tracing::info!(
                "webrtc: ?webrtc_enable=0 refused the provisioned node — no Direct-arm \
                 establisher"
            );
            return None;
        }
        (_, None) => {
            tracing::info!(
                "webrtc: no signaling node provisioned (no connector selected, no \
                 ?webrtc_node, no build knob) — no Direct-arm establisher"
            );
            return None;
        }
    };
    tracing::info!(
        node_peer_id = %p.node_peer_id,
        node_addr = %p.node_addr,
        ice_servers = p.ice_servers.len(),
        // See the worker site above — this is the count that shows the merge.
        ice_urls = p.ice_servers.iter().map(|s| s.urls.len()).sum::<usize>(),
        "webrtc: installing the Direct-arm §6.5 establisher on the primary"
    );

    let carrier = entity_peer::carrier::PeerCarrier::new(
        p.node_peer_id.clone(),
        p.node_addr.clone(),
        // Rebuilt from the seed — the original keypair is moved into the peer
        // builder. Identical to the worker host's `Keypair::from_seed(..).into()`.
        entity_crypto::Keypair::from_seed(seed).into(),
        std::sync::Arc::new(entity_peer::transport::BrowserWebSocketConnector),
        entity_peer::PeerConfig::default().home_hash_format,
    );
    // Annotated: the element type used to be inferred from `new`'s parameter,
    // and reading `is_empty()` before the move takes that inference away.
    let ice_servers: Vec<entity_peer::transport::WireIceServer> = p
        .ice_servers
        .iter()
        .map(|s| entity_peer::transport::WireIceServer {
            urls: s.urls.clone(),
            username: s.username.clone(),
            credential: s.credential.clone(),
        })
        .collect();

    // Whether a **reflector** is provisioned. This is the input `reachability`
    // cannot get from the candidates: it separates "we asked a reflector and
    // learned nothing" from "we never asked", which are different sentences with
    // different fixes.
    //
    // **Not `!ice_servers.is_empty()`, which is what this said until the relay
    // field landed and made the list mixed.** A relay-only session has one entry
    // and no reflector, and the old reading told that user their reflector had
    // not answered — sending them to fix something they never configured.
    let reflectors_configured = p.has_reflector();

    // ⛔ Behind `reach_window`'s gate: a negotiation runs only inside a
    // two-minute window a person opened (B-272). Wrapped HERE so both install
    // sites (boot and the late arm) get it from the one builder.
    let establisher = std::sync::Arc::new(
        MainThreadWebRtcEstablisher::new(
            carrier,
            self_peer_id.to_string(),
            p.poll_interval_ms.unwrap_or(DEFAULT_WEBRTC_POLL_INTERVAL_MS),
            p.max_deadline_ms.unwrap_or(DEFAULT_WEBRTC_MAX_DEADLINE_MS),
            // `Require`: a §6.5 counterpart is always another peer running this
            // crate, so the only thing this refuses is a build older than the
            // sealed-deposit flip — the mixed-build case worth refusing loudly.
            // Same posture as the worker host.
            VerificationPolicy::Require,
            ice_servers,
        )
        // Observation only — it can neither change nor delay the seam result.
        // Without it every reachability failure reaches the user as the one
        // sentence "that peer is not connected", which is why rows 2 and 5–8 of
        // the NAT analysis are all indistinguishable from a closed laptop.
        .with_ice_observer(std::sync::Arc::new(
            crate::adapters::connectivity::reachability::EstablisherObserver::new(reflectors_configured),
        ))
        // The other side ended a link: check it now, so this side's kernel
        // records the drop instead of reading *connected* until it next sends.
        .with_transport_over({
            let vantage = self_peer_id.to_string();
            std::sync::Arc::new(move |remote: &str| {
                crate::adapters::connectivity::link_guard::note_transport_over(&vantage, remote)
            })
        }),
    );
    // B-277: a link this peer gives up on is closed through this establisher, so
    // the other side learns it (`link_guard`). Held weakly: a rebuilt
    // establisher unregisters the old closer.
    struct CloseThrough(std::sync::Weak<MainThreadWebRtcEstablisher>);
    impl crate::adapters::connectivity::link_guard::LinkCloser for CloseThrough {
        fn close_peer(&self, remote: &str, before_ms: Option<u64>) -> Option<usize> {
            self.0.upgrade().map(|e| e.close_peer_opened_before(remote, before_ms.map(|b| b as f64)))
        }
    }
    crate::adapters::connectivity::link_guard::register_closer(
        self_peer_id,
        Box::new(CloseThrough(std::sync::Arc::downgrade(&establisher))),
    );
    let inner: std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish> = establisher;
    Some((
        p.node_peer_id.clone(),
        std::sync::Arc::new(crate::adapters::connectivity::reach_window::GatedEstablisher::new(inner))
            as std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish>,
    ))
}

/// Free-function spawn dispatcher used by both fresh-create and reload
/// flows, in either the pre-`EntityApp`-construction context (boot path)
/// or the post-construction context (user clicks `+ Backend ...`).
///
/// `event_log` is optional because during boot the `EventLogWriter`
/// doesn't exist yet — failures during pre-boot respawn just trace and
/// the user sees a missing SDK rather than a tree-logged error.
///
/// `webrtc_enabled` is the explicit per-peer §6.5 opt-in (v11) — defaults to
/// `false` at the callers (backend/hosted peers do not join the WebRTC mesh
/// unless a deployment says so); the *capability* comes from
/// [`webrtc_init_config`] deployment-wide.
#[cfg(target_arch = "wasm32")]
fn spawn_worker_sdk_for_peer_into(
    pending: crate::base::inbox::Inbox<PendingSdkAttachment>,
    event_log: Option<EventLogWriter>,
    peer_id: String,
    keypair_seed: Vec<u8>,
    label: Option<String>,
    mode: crate::base::peer_mode::PeerMode,
    webrtc_enabled: bool,
) {
    use entity_wasm_worker_protocol::{InitParams, PersistedPeer as WirePersistedPeer};

    // PROTOCOL_VERSION=7: per-worker OPFS subdirectory derived from
    // the peer_id of the peer this worker hosts. Backend-OPFS peers
    // need a unique root or `createSyncAccessHandle` collides with
    // the boot worker's handles (U7). Memory mode leaves it None.
    let opfs_root = if mode.wants_opfs() {
        Some(format!("workers/{peer_id}"))
    } else {
        None
    };

    // v11: the WebRTC establisher *capability* — deployment-wide, from the build
    // knob; `None` on a default build (v10). The per-peer enable (the *decision*)
    // is guarded against it — enabling with no capability fails closed, loudly.
    let webrtc = webrtc_init_config();
    let webrtc_enabled = webrtc_enable_guarded(webrtc_enabled, &webrtc, "additional-peer");
    let init = InitParams {
        primary_peer: WirePersistedPeer {
            peer_id: peer_id.clone(),
            keypair_seed,
            label: label.clone(),
            webrtc_enabled,
        },
        additional_peers: vec![],
        // No app handler: the Direct arm installs the files handler on the
        // system peer only, and so does the Worker arm.
        handlers: vec![],
        opfs_root,
        webrtc,
    };

    let peer_mirror = vec![crate::adapters::entity::peers_worker::PeerInfo {
        peer_id: peer_id.clone(),
        metadata: entity_sdk::PeerMetadata {
            label: label.clone(),
            // `persisted` is the opfs-vs-memory display discriminator
            // (see peer_display::role_name). Memory backends are not
            // persisted; only OPFS is. Was hardcoded `true`, which
            // mislabelled Memory peers as "backend (opfs)".
            persisted: mode.wants_opfs(),
            ..entity_sdk::PeerMetadata::default()
        },
        local: true,
    }];

    let mode_label = mode.label();
    let peer_id_for_log = peer_id.clone();
    let label_for_pending = label.clone();
    let opfs_root_for_log = init.opfs_root.clone();

    wasm_bindgen_futures::spawn_local(async move {
        tracing::info!(
            peer_id = %peer_id_for_log,
            opfs_root = ?opfs_root_for_log,
            mode = %mode_label,
            "spawning worker for new peer"
        );
        let spawn_t0 = now_ms();
        // Build the Worker + cross-Worker control channel manually
        // (rather than `WorkerProxy::spawn`) so we can transfer the
        // control port via the Init postMessage. The broker-side end
        // (`port1`) stays here and gets registered with the
        // EntityApp's `MessagePortBroker` at drain time.
        let spawn_result: Result<
            (
                entity_wasm_worker_proxy::WorkerProxy<entity_wasm_worker_proxy::WebTransport>,
                web_sys::MessagePort,
            ),
            entity_wasm_worker_proxy::ProxyError,
        > = async {
            let worker = web_sys::Worker::new(&worker_loader_url())
                .map_err(|e| entity_wasm_worker_proxy::ProxyError::WorkerSpawn(format!("{e:?}")))?;
            let mc = web_sys::MessageChannel::new()
                .map_err(|e| entity_wasm_worker_proxy::ProxyError::WorkerSpawn(format!(
                    "MessageChannel::new failed: {e:?}"
                )))?;
            let port_main = mc.port1();
            let port_worker = mc.port2();
            let transport = entity_wasm_worker_proxy::WebTransport::with_control_port(
                worker, port_worker,
            );
            let proxy = entity_wasm_worker_proxy::WorkerProxy::new(transport, init).await?;
            Ok((proxy, port_main))
        }.await;

        match spawn_result {
            Ok((proxy, control_port_main_side)) => {
                let spawn_ms = spawn_t0.map(|t| now_ms().unwrap_or(t) - t);
                tracing::info!(
                    peer_id = %peer_id_for_log,
                    spawn_ms = ?spawn_ms,
                    "worker spawn ok — queuing attachment"
                );
                pending.push(PendingSdkAttachment {
                    proxy,
                    primary_in_sdk: peer_id_for_log,
                    peer_mirror,
                    label: label_for_pending,
                    mode,
                    control_port_main_side: Some(control_port_main_side),
                });
            }
            Err(err) => {
                tracing::warn!(error = ?err, "worker spawn failed");
                // Detect the WebKitGTK OPFS gap and surface a clean
                // explanation instead of the raw `Reflect.get` stack
                // trace. Tauri Linux runs WebKitGTK ≤ 2.52 which
                // doesn't expose `navigator.storage.getDirectory` to
                // workers — see memory `project_tauri_webview_strategy`.
                // The persisted keypair is orphaned (the worker can't
                // boot it on reload either), so clean it up.
                let err_str = format!("{:?}", err);
                let is_opfs_gap = err_str.contains("OPFS unavailable") // i18n-ignore — Debug-format match key
                    || err_str.contains("storage.getDirectory");
                if is_opfs_gap {
                    crate::adapters::storage::persistence::delete_peer(&peer_id_for_log);
                    if let Some(log) = event_log {
                        log.log(format!(
                            "Cannot create backend (opfs) peer: this runtime \
                             (Tauri/WebKitGTK) doesn't support OPFS in workers. \
                             Try backend (memory) or frontend instead."
                        ));
                    }
                } else if let Some(log) = event_log {
                    log.log(format!("Spawn failed for {}: {:?}", mode_label, err));
                }
            }
        }
    });
}

/// Boot-path helper: queue a worker respawn for a persisted Backend*
/// entry. Called from `new_wasm` / `new_wasm_worker` BEFORE the boot
/// worker spawn so backend workers start in parallel with boot.
#[cfg(target_arch = "wasm32")]
fn respawn_persisted_backend_peer_into(
    pending: crate::base::inbox::Inbox<PendingSdkAttachment>,
    entry: crate::adapters::storage::persistence::PersistedPeerEntry,
) {
    let peer_id = entry.persisted.keypair.peer_id().to_string();
    let seed = entry.persisted.keypair.secret_key_bytes().to_vec();
    tracing::info!(
        peer_id = %peer_id,
        mode = %entry.mode.label(),
        "Stage 2C: respawning persisted backend peer"
    );
    spawn_worker_sdk_for_peer_into(
        pending,
        None,
        peer_id,
        seed,
        entry.persisted.label,
        entry.mode,
        // v11: a respawned backend peer does not opt into WebRTC (explicit).
        false,
    );
}

/// Async-spawn handoff for a new Worker SDK. Action handlers
/// (`spawn_local`) push into the queue when `WorkerProxy::spawn` ok's;
/// `EntityApp::frame()` drains each tick.
#[cfg(target_arch = "wasm32")]
struct PendingSdkAttachment {
    proxy: entity_wasm_worker_proxy::WorkerProxy<entity_wasm_worker_proxy::WebTransport>,
    primary_in_sdk: String,
    peer_mirror: Vec<crate::adapters::entity::peers_worker::PeerInfo>,
    label: Option<String>,
    mode: crate::base::peer_mode::PeerMode,
    /// Main-thread end of the cross-Worker control channel. `Some` for
    /// Workers spawned via `with_control_port` — the drain registers
    /// this with `EntityApp::xworker_broker` once the Worker SDK is
    /// attached, enabling `xworker://<peer-id>` connects from sibling
    /// Workers to this peer.
    control_port_main_side: Option<web_sys::MessagePort>,
}

/// A durable `frontend-idb` peer whose async `PeerContext` build finished and is
/// queued for synchronous insertion into the primary Direct SDK (drained each
/// frame). `seed` + `label` are carried so the drain can persist the peer
/// app-side (vault + roster) exactly as the in-memory create path does.
#[cfg(target_arch = "wasm32")]
struct PendingIdbPeer {
    ctx: entity_sdk::PeerContext,
    seed: [u8; 32],
    label: Option<String>,
}

/// What [`EntityApp::boot_load`] (phase 1) hands to [`EntityApp::boot_phase2`].
///
/// Deliberately **only the values phase 2 reads**, not a snapshot of the app: the
/// two phases run on the same `EntityApp`, and anything phase 2 wants from it it
/// reads through `self`. What cannot survive the split is the set of *locals*
/// phase 1 computed — the resolved config and the two facts that decide what the
/// document is allowed to do with it.
///
/// `config_was_absent` is the one that carries the most weight: it is the honest
/// "is there persisted browse state to preserve?" signal (and, on a durable
/// substrate, what `BootClass` is classified from), and it gates both the cold
/// document read and the overlay re-point.
#[cfg(target_arch = "wasm32")]
pub struct BootPlan {
    /// The system peer — where the global session config and the origin
    /// registry live.
    system_pid: String,
    /// The primary peer — the remote-fixture hook's origin seed is scoped to
    /// it, not to the system peer. The two are the same id today; carrying both
    /// keeps the future split a pure change rather than a bug.
    primary_pid: String,
    /// `session_config::state_path(&system_pid)`, computed once.
    cfg_path: String,
    /// The config as phase 1 resolved it: the persisted one, or the build
    /// default. Phase 2 applies the deployment document over this.
    cfg: crate::shell::session_config::SessionConfig,
    /// Whether NO durable session config pre-existed this boot.
    config_was_absent: bool,
    /// The previous session's windows, as the durable index listed them —
    /// carried from phase 1 (which *reads* the index) to phase 2 (which may
    /// *spawn* from it).
    ///
    /// ⚠⚠ **Why it travels instead of being used where it is read.** Phase 1's
    /// own comment says a window spawn may not happen there: a window hydrates
    /// its persisted location, and on a re-key that location names the RETIRED
    /// publisher until phase 2 writes this boot's A→B supersession record. The
    /// §4-B surface spawn was moved out of phase 1 for exactly that reason and
    /// `rekeyed_domain_heals_on_next_boot_window_surface` reds when it goes
    /// back. **A restored window is the same kind of spawn and inherits the
    /// same constraint** — so the entries ride across the phase boundary rather
    /// than the spawn moving back to meet them.
    ///
    /// **Empty** when the index could not be vouched for (AP30 corollary (a)) —
    /// a boot that did not get an answer does not act on one.
    restorable: Vec<crate::shell::windowing::window_index::WindowIndexEntry>,
    /// The previous session's **window layout** and how its read resolved —
    /// read in phase 1 beside the index, adopted in phase 2 right after the
    /// restore re-opens the windows it names (`window_layout` module docs).
    window_layout: (
        Option<crate::shell::windowing::window_layout::WindowLayout>,
        crate::shell::windowing::window_layout::LayoutLoad,
    ),
    /// The shell's own choices (`shell_choices`, B-265) — read in phase 1,
    /// adopted in phase 2 beside the layout.
    shell_choices: crate::shell::windowing::shell_choices::BootRead,
}

/// `setTimeout`-backed async sleep for the inbound access-log poll loop (no
/// timer-crate dep). Mirrors the System Backend window's poll cadence helper.
#[cfg(target_arch = "wasm32")]
async fn access_log_poll_sleep_ms(ms: i32) {
    use wasm_bindgen::JsCast;
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        if let Some(win) = web_sys::window() {
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                resolve.unchecked_ref(),
                ms,
            );
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// The **ephemeral primary** — a per-session identity, minted here so the
/// session can say it holds it.
///
/// ⭐⭐ **THE THREE EPHEMERAL ARMS RAN AS AN IDENTITY NOBODY HELD, AND THE
/// COMPOSER SAID SO IN THOSE WORDS (fixed 2026-09-17).** `Peers::new_direct()`
/// generates the primary keypair **inside the SDK constructor** and hands it
/// back to nobody, so a multi-tab secondary, an IDB-unavailable profile and a
/// Worker→Direct downgrade each ran as a real, signing peer whose key was in
/// neither durable drawer. Every storage-shaped lookup answered *"we do not hold
/// this peer's key"* — correctly, about the peer the tab is definitionally
/// running as — and the Feed composer rendered *"this profile does not hold its
/// key"* to anyone who opened a **second tab**. Measured in a browser: tab 1
/// offers the composer, tab 2 refuses it.
///
/// **A witness, not a notification (AP44).** Both ephemeral construction sites
/// go through this one expression, so the recording cannot be forgotten by a
/// third; the alternative was a `remember_…` line beside each `new_direct()`,
/// which is the shape that decays on the first site added by somebody who did
/// not have the set in their head. Same move `persistence::system_seed` already
/// makes for the durable half, and this is its missing sibling.
///
/// ⛔ **It is recorded, NOT persisted, and that is the whole point.** These arms
/// must not write an identity — a secondary tab persisting a peer is the shared
/// vault clobber the 1a durability gate exists to refuse. What changes is only
/// that the session can *name* what it is running as, so a surface can tell
/// *"that peer is not yours"* from *"this identity is temporary"*.
#[cfg(target_arch = "wasm32")]
fn ephemeral_primary() -> Peers {
    let keypair = entity_crypto::Keypair::generate();
    crate::adapters::storage::persistence::remember_ephemeral_identity(&keypair);
    tracing::info!(
        peer_id = %keypair.peer_id(),
        "ephemeral primary: this session runs on a temporary identity that is \
         held in memory and saved nowhere"
    );
    Peers::new_direct_with_keypair(keypair)
}

#[cfg(target_arch = "wasm32")]
impl EntityApp {

    /// WASM constructor — Direct-mode path (peers run in this wasm
    /// context). DOM-only. Worker mode uses
    /// [`new_wasm_worker`]. Stage 1A made the body unconditional on
    /// wasm32 (was previously gated by `feature = "worker"`); kept
    /// `async` for boot-path symmetry with `new_wasm_worker`.
    ///
    /// Stage 2C: Frontend-mode persisted peers load into
    /// the Direct SDK; each Backend* peer is respawned in its own
    /// worker SDK with a stable `opfs_root` so OPFS trees survive
    /// reload.
    /// Returns `(app, idb_active)`. When `use_idb` is set, the primary peer
    /// is backed by a durable **main-thread IndexedDB** store keyed on the
    /// stable system seed (`persistence::system_seed`), so the primary tree
    /// — settings, window state, content — survives reload independent of
    /// any worker. `idb_active` reports whether that succeeded (it falls
    /// back to the ephemeral in-memory primary if IDB is unavailable); the
    /// caller uses it to pick the honest durability banner. `use_idb` is
    /// `false` on the multi-tab-secondary / worker-downgrade paths, which
    /// must not open the shared IDB database (see design §9 multi-tab).
    #[cfg(target_arch = "wasm32")]
    pub async fn new_wasm(use_idb: bool) -> (Self, bool, BootPlan) {
        // Drain any pending OPFS tombstones before any worker spawn —
        // post-spawn the sync access handles would block removeEntry.
        crate::adapters::storage::opfs_cleanup::run_at_boot().await;
        // Drop any deleted frontend-idb peer's IndexedDB database now, before it
        // could be reopened (it won't be — it's off the roster), so the delete
        // is race-free.
        crate::adapters::storage::idb_cleanup::run_at_boot().await;

        // Set A (`entity_peers`) is now the **key VAULT** (id → keypair) +
        // the cold-boot / pre-migration spawn fallback. The authoritative
        // spawn set is the ROSTER on the always-available main-thread system
        // peer (read after construction below).
        let a_entries = crate::adapters::storage::persistence::load_all_peer_entries();
        // The keypair fact `boot_load` classifies from off a durable substrate
        // is "did set A hold a Frontend" — NEVER the roster (an empty-but-warm
        // roster would misclassify as cold → clobber). On a durable substrate
        // `boot_load` classifies from the session-config read instead.
        let a_has_frontend = a_entries
            .iter()
            .any(|e| matches!(e.mode, crate::base::peer_mode::PeerMode::Frontend));

        // Build the primary = the persistent **system peer**. With `use_idb`,
        // it is IDB-durable on the stable system seed (main thread, always
        // available — this is what makes the roster readable BEFORE any data
        // peer spawns); otherwise (or on IDB failure) it is the ephemeral
        // in-memory primary, preserving today's Direct behavior.
        // The §6.5 slot and the seed that can refill it, carried out of the
        // branch below so the frame loop can arm the establisher when a
        // rendezvous node is chosen mid-session. The seed is kept rather than
        // re-read: `system_seed()` generates one when nothing is persisted, so a
        // second call on an ephemeral profile would hand back a *different*
        // identity and the carrier would sign as a peer nobody has met.
        let mut late_slot: Option<std::sync::Arc<crate::adapters::connectivity::late_establish::LateEstablisher>> = None;
        let mut webrtc_seed: Option<[u8; 32]> = None;
        let (mut peer_manager, idb_active) = if use_idb {
            let (seed, _was_persisted) = crate::adapters::storage::persistence::system_seed();
            let keypair = entity_crypto::Keypair::from_seed(seed);
            // MIGRATION INVARIANT (MAP §8, danger site #1 — the scariest one):
            // the seed→peer-id derivation names the IndexedDB database below.
            // Changing how `Keypair::from_seed(..).peer_id()` derives the id
            // renames `entity-peer-{id}` and ORPHANS every user's durable tree
            // (the BUG-A class). Never change identity derivation without a
            // data migration that re-keys the old database.
            let db_name = crate::adapters::entity::peers::idb_name(&keypair.peer_id().to_string());
            // Direct-arm §6.5. The seam must be captured before the peer's
            // `PeerShared` clones, so it is a constructor argument — and that
            // used to mean the establisher was decided entirely at boot, from a
            // node that a fresh profile does not have. A private window, a first
            // visit or a freshly launched desktop therefore spent its whole
            // first session unreachable: discovery worked and every connect-back
            // was structurally impossible, so peers met and no message moved.
            //
            // We now always install a `LateEstablisher` — an empty slot that
            // satisfies the capture-before-clone constraint and can be filled
            // the moment a rendezvous node appears. Unarmed it answers
            // `NotAttempted`, which §10.3 documents as equivalent to no seam at
            // all, so an unprovisioned boot is unchanged. See the module docs.
            let self_peer_id = keypair.peer_id().to_string();
            let late = std::sync::Arc::new(crate::adapters::connectivity::late_establish::LateEstablisher::new());
            if let Some((node, inner)) = build_direct_webrtc_establisher(seed, &self_peer_id) {
                late.arm(&node, inner);
            }
            let armed_at_boot = late.is_armed();
            let seam: std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish> =
                late.clone();
            match Peers::new_direct_idb_with_establish(keypair, &db_name, Some(seam)).await {
                Ok(pm) => {
                    let mut pm = PeerHost::new(pm);
                    // **Reachability follows the ARM, not the slot existing.**
                    // The constructor no longer infers it: with a late slot
                    // always present, "a seam is installed" and "a node is
                    // configured" are different facts, and letting the first
                    // stand for the second would make `peer_has_webrtc`
                    // permanently true and every meet warning permanently
                    // silent (AP40).
                    pm.set_webrtc_peer(&self_peer_id, armed_at_boot);
                    late_slot = Some(late);
                    webrtc_seed = Some(seed);
                    (pm, true)
                }
                Err(e) => {
                    tracing::warn!(
                        error = ?e,
                        "IDB-backed primary unavailable; falling back to ephemeral \
                         in-memory primary"
                    );
                    (PeerHost::new(ephemeral_primary()), false)
                }
            }
        } else {
            (PeerHost::new(ephemeral_primary()), false)
        };


        // THE FLIP (Brick 4): spawn the data peers from the system peer's
        // ROSTER (the authority for *which* peers exist), joining each id to
        // its keypair in the vault (set A). On a durable IDB arm the roster is
        // read awaited (its bodies are on disk after a boot). Fall back to
        // set A directly when the roster isn't usable (ephemeral arm, or a
        // cold / not-yet-migrated profile whose roster is still empty — the
        // backfill in `boot_load` populates it for next boot). A roster entry
        // with no vault key is a failed/orphan identity: skipped + logged loud
        // (surfaced as a "stopped" row by the Peers window), never spawned.
        let spawn_entries: Vec<crate::adapters::storage::persistence::PersistedPeerEntry> = {
            // ⛔ Awaited (B-161): since core step 5 (e) the roster bodies are on
            // disk after a boot, and a synchronous read skipped every one not
            // read yet — each then looked vault-only and was re-shadowed below
            // with the VAULT's mode over the roster's.
            let roster = if idb_active {
                crate::shell::windowing::roster::read_roster_async(&peer_manager).await
            } else {
                Vec::new()
            };
            if roster.is_empty() {
                a_entries
            } else {
                let sys = peer_manager.system_peer_id().to_string();
                let mut vault: std::collections::HashMap<String, crate::adapters::storage::persistence::PersistedPeerEntry> =
                    a_entries
                        .into_iter()
                        .map(|e| (e.persisted.keypair.peer_id().to_string(), e))
                        .collect();
                let mut out = Vec::new();
                for r in &roster {
                    if r.peer_id == sys {
                        continue; // the system peer is already the hosted primary
                    }
                    match vault.remove(&r.peer_id) {
                        Some(mut entry) => {
                            entry.mode = r.mode; // roster mode is authoritative
                            out.push(entry);
                        }
                        None => tracing::warn!(
                            peer_id = %r.peer_id,
                            "roster entry has no vault key — failed/orphan identity, not spawned"
                        ),
                    }
                }
                // SELF-HEAL (audit HIGH-1/2): vault keys with NO roster entry are
                // NOT deletions. Set A is mutated SYNCHRONOUSLY (localStorage) while
                // the roster rides ASYNC IDB write-behind — so a create-then-fast-
                // reload (roster put not yet flushed) or any out-of-band set-A write
                // leaves a live vault key absent from the roster. The roster is
                // authority for *removal intent*, but it must NEVER silently subtract
                // a peer the synchronous vault still holds (that would ghost a freshly
                // created peer). Spawn every leftover vault peer AND re-shadow it into
                // the roster so the two converge. A genuine delete removed the vault
                // line synchronously, so it is correctly absent here.
                if !vault.is_empty() {
                    let handle = peer_manager.primary_dispatch_handle();
                    for (_id, entry) in vault {
                        let pid = entry.persisted.keypair.peer_id().to_string();
                        if let Some(h) = handle.as_ref() {
                            crate::shell::windowing::roster::put_entry(
                                h,
                                &sys,
                                &crate::shell::windowing::roster::RosterEntry {
                                    peer_id: pid.clone(),
                                    mode: entry.mode,
                                    label: entry.persisted.label.clone(),
                                },
                            );
                        }
                        tracing::warn!(
                            peer_id = %pid,
                            "set-A peer missing from roster — spawned + re-shadowed \
                             (create/delete async-window or out-of-band write); roster converges"
                        );
                        out.push(entry);
                    }
                }
                out
            }
        };
        let (frontend, frontend_idb, backend) = partition_entries(spawn_entries);

        // Queue backend-peer worker spawns (each gets its own OPFS worker —
        // heavy data stays on OPFS by design; only the system peer is IDB).
        let pending: crate::base::inbox::Inbox<PendingSdkAttachment> = crate::base::inbox::Inbox::new();
        for entry in backend {
            respawn_persisted_backend_peer_into(pending.clone(), entry);
        }

        peer_manager.load_persisted_primary(
            frontend.into_iter().map(|e| e.persisted).collect()
        );

        // Durable this-tab (frontend-idb) peers: reopen each one's own
        // IndexedDB store from its saved seed, so its tree rehydrates instead
        // of coming back empty. Only meaningful when the primary is IDB-durable
        // (`idb_active`); on the ephemeral fallback there is no durable arm to
        // host them, so we skip loudly rather than silently masquerade as saved.
        if idb_active {
            for entry in frontend_idb {
                let label = entry.persisted.label.clone();
                let keypair = entry.persisted.keypair;
                let pid = keypair.peer_id().to_string();
                if let Err(e) = peer_manager
                    .replay_persisted_idb_peer(keypair, label)
                    .await
                {
                    tracing::warn!(
                        peer_id = %pid,
                        error = %e,
                        "failed to rehydrate persistent this-tab (idb) peer; its \
                         tree is unavailable this session"
                    );
                }
            }
        } else if !frontend_idb.is_empty() {
            tracing::warn!(
                count = frontend_idb.len(),
                "persistent this-tab (idb) peers present but the primary is on the \
                 ephemeral in-memory fallback (no durable arm) — not rehydrated \
                 this session"
            );
        }
        let mut app = Self::build_wasm_app(peer_manager, pending);
        // Hand the app the §6.5 slot and the seed that can refill it. Both are
        // `None` on the ephemeral fallback (no IDB), which `decide_late_arm`
        // reports as `NoSlot` rather than pretending a node could be armed.
        app.connectivity.install_slot(late_slot, webrtc_seed);
        // Direct arm: the system-peer tree is durable iff the IDB store came up.
        let plan = app.boot_load(a_has_frontend, idb_active).await;
        (app, idb_active, plan)
    }

    /// Worker-mode WASM constructor. Spawns the worker, awaits Ready,
    /// wraps as `Peers::Worker`, hands off to the common builder.
    /// Skips Direct-only init (ingest, event bridges); writers/signal
    /// become no-op stubs in Worker mode.
    #[cfg(target_arch = "wasm32")]
    pub async fn new_wasm_worker() -> Result<(Self, BootPlan), wasm_bindgen::JsValue> {
        use entity_wasm_worker_protocol::{HandlerSpec as WireHandlerSpec, InitParams, PersistedPeer as WirePersistedPeer};
        use entity_wasm_worker_proxy::WorkerProxy;

        // Drain any pending OPFS tombstones before any worker spawn —
        // post-spawn the sync access handles would block removeEntry.
        crate::adapters::storage::opfs_cleanup::run_at_boot().await;
        // Drop any deleted frontend-idb peer's IndexedDB database now, before it
        // could be reopened (it won't be — it's off the roster), so the delete
        // is race-free.
        crate::adapters::storage::idb_cleanup::run_at_boot().await;

        // Stage 2C: load all entries, partition by mode. Frontend-mode
        // peers go into the boot worker's SDK (primary + additional).
        // Backend* peers each get their own worker, spawned post-build.
        let entries = crate::adapters::storage::persistence::load_all_peer_entries();
        let (mut frontend, frontend_idb, backend) = partition_entries(entries);
        // NAMED DEFERRED HOLE (design arm-matrix): a durable this-tab (idb) peer
        // is a main-thread Direct/IDB construct; the Worker-primary posture has
        // no main-thread SDK to host it. Rather than drop the peer, fold it into
        // the worker cohort so its IDENTITY survives — but its IndexedDB tree is
        // inaccessible this session. Worker-primary is opt-in + de-emphasized;
        // building the cross-arm hosting is deferred until it returns (if ever).
        if !frontend_idb.is_empty() {
            tracing::warn!(
                count = frontend_idb.len(),
                "worker-primary boot: durable this-tab (idb) peers cannot be \
                 main-thread-durable under the Worker arm — loading identity-only, \
                 their IndexedDB trees are inaccessible this session (deferred hole)"
            );
            frontend.extend(frontend_idb);
        }
        // The keypair fact, taken BEFORE the cold-boot generate below. The
        // Worker arm is a durable substrate, so `boot_load` classifies from
        // its session-config read and this is logged, not decisive.
        let had_persisted_keypair = !frontend.is_empty();
        if frontend.is_empty() {
            // First launch on a fresh profile (no localStorage). Direct
            // mode's `PeerManager::new()` auto-generates a primary
            // keypair; mirror that here so worker mode boots cleanly on
            // first run instead of failing.
            let keypair = entity_crypto::Keypair::generate();
            let peer_id = keypair.peer_id().to_string();
            crate::adapters::storage::persistence::save_peer_with_mode(
                &peer_id,
                &keypair,
                None,
                crate::base::peer_mode::PeerMode::Frontend,
            );
            tracing::info!(peer_id = %peer_id, "worker bootstrap: generated and persisted fresh primary peer");
            frontend.push(crate::adapters::storage::persistence::PersistedPeerEntry {
                persisted: entity_sdk::PersistedPeer {
                    keypair,
                    label: None,
                    sqlite_path: None,
                },
                mode: crate::base::peer_mode::PeerMode::Frontend,
            });
        }
        let mut persisted: Vec<entity_sdk::PersistedPeer> =
            frontend.into_iter().map(|e| e.persisted).collect();
        let primary = persisted.remove(0);
        let primary_peer_id = primary.keypair.peer_id().to_string();

        // Stage 2C performance: fire backend-peer worker
        // spawns IN PARALLEL with the boot worker's `WorkerProxy::spawn`
        // below. Each is `wasm_bindgen_futures::spawn_local`, so they
        // start now and progress while the main task awaits the boot
        // worker's Ready handshake. The pending queue lives across
        // `build_wasm_app` and gets drained on each frame after the app
        // is constructed.
        let pending: crate::base::inbox::Inbox<PendingSdkAttachment> = crate::base::inbox::Inbox::new();
        for entry in backend {
            respawn_persisted_backend_peer_into(pending.clone(), entry);
        }

        // Build the peer-info mirror used by main-thread palette /
        // peer-selector reads. Mirrors what the worker's SDK will hold
        // after Init.
        let mut peer_mirror = vec![crate::adapters::entity::peers_worker::PeerInfo {
            peer_id: primary.keypair.peer_id().to_string(),
            metadata: entity_sdk::PeerMetadata {
                label: primary.label.clone(),
                persisted: true,
                ..entity_sdk::PeerMetadata::default()
            },
            local: true,
        }];
        for p in &persisted {
            peer_mirror.push(crate::adapters::entity::peers_worker::PeerInfo {
                peer_id: p.keypair.peer_id().to_string(),
                metadata: entity_sdk::PeerMetadata {
                    label: p.label.clone(),
                    persisted: true,
                    ..entity_sdk::PeerMetadata::default()
                },
                local: true,
            });
        }

        let to_wire = |p: entity_sdk::PersistedPeer, webrtc_enabled: bool| WirePersistedPeer {
            peer_id: p.keypair.peer_id().to_string(),
            keypair_seed: p.keypair.secret_key_bytes().to_vec(),
            label: p.label,
            // v11: the explicit per-peer §6.5 opt-in (the *decision*).
            webrtc_enabled,
        };
        // The WebRTC establisher *capability* — the resolved signaling node
        // (the user's durable connector selection > URL > build knob), shared by
        // every peer this worker hosts.
        let webrtc = webrtc_init_config();
        // Only the PRIMARY peer installs it. That restraint is the part of the v6
        // lesson that still holds — a returning backend peer must not silently
        // acquire an establisher it never asked for — but *whether* the primary
        // installs is no longer a second knob: a provisioned node is the decision
        // (`webrtc_install_primary`). Same expression as the Direct arm, so the
        // two arms cannot disagree about whether this session speaks WebRTC.
        let primary_webrtc_enabled = crate::shell::session_config::webrtc_install_primary(
            webrtc.is_some(),
            crate::shell::session_config::webrtc_enable_from_query(&webrtc_url_query()),
        );

        // PROTOCOL_VERSION=7: `opfs_root: Option<String>`
        // replaced `enable_opfs: bool`. The boot worker hosts the
        // primary session's persisted peers; we pick a per-session root
        // derived from the primary peer's id so multiple OPFS-backed
        // workers in the same origin don't collide on
        // `createSyncAccessHandle` (upstream U7 fix). Subdirectory is
        // chosen on a per-worker basis, not per-peer, because all peers
        // hosted by one worker share that worker's SDK + store.
        let init = InitParams {
            primary_peer: to_wire(primary, primary_webrtc_enabled),
            // Restored peers: explicit `false` — enable is never inherited.
            additional_peers: persisted.into_iter().map(|p| to_wire(p, false)).collect(),
            // The app's one handler (`B-189`): the Worker registers it on this
            // primary before `Ready`, as the Direct arm does at boot below.
            handlers: vec![
                WireHandlerSpec { pattern: crate::domain::files::person_files::handler::PATTERN.to_string() },
                WireHandlerSpec { pattern: entity_sdk_feed_handler::PATTERN.to_string() },
            ],
            opfs_root: Some(format!("workers/{}", primary_peer_id)),
            // v11: the establisher capability hoisted above (a single
            // `webrtc_init_config()` — reused here so it logs once). `None` on a
            // default build (v10); enable is the separate per-peer decision.
            webrtc,
        };

        tracing::info!("worker bootstrap: spawning entity-worker-loader.js");
        // Loader file imports entity-worker.js and calls wasm_bindgen()
        // with the explicit wasm URL (worker context has no
        // `document.currentScript`, so the auto-discovery in the
        // wasm-bindgen output can't find the .wasm).
        let spawn_t0 = now_ms();
        // Manual Worker + MessageChannel construction so we can
        // transfer a cross-Worker control port to the boot worker via
        // the Init postMessage. The broker-side end (`port_main`) goes
        // to `build_wasm_app`, which registers every boot peer
        // (primary + persisted Frontends) against it once the broker
        // exists. Without this wiring, the boot worker's peers stay
        // invisible as `xworker://` targets from sibling Workers
        // (the upstream multi-peer reachability fix is the
        // kernel-side prereq).
        let worker = web_sys::Worker::new(&worker_loader_url()).map_err(|e| {
            wasm_bindgen::JsValue::from_str(&format!(
                "boot worker spawn (Worker::new) failed: {e:?}"
            ))
        })?;
        let mc = web_sys::MessageChannel::new().map_err(|e| {
            wasm_bindgen::JsValue::from_str(&format!(
                "boot worker spawn (MessageChannel::new) failed: {e:?}"
            ))
        })?;
        let port_main = mc.port1();
        let port_worker = mc.port2();
        let transport =
            entity_wasm_worker_proxy::WebTransport::with_control_port(worker, port_worker);
        let proxy = WorkerProxy::new(transport, init)
            .await
            .map_err(|e| wasm_bindgen::JsValue::from_str(&format!("worker spawn: {e:?}")))?;
        let spawn_ms = spawn_t0.map(|t| now_ms().unwrap_or(t) - t);
        tracing::info!(
            spawn_ms = ?spawn_ms,
            "worker bootstrap: Ready handshake complete"
        );

        // v12 (Ask 2): the establisher-install report, diffed against what we
        // enabled. The primary is the only peer this worker can enable via the
        // build knob; a primary we flagged but the worker's report omits got NO
        // establisher. The host refuses Init rather than install nothing, so this
        // shortfall is always empty today — checking keeps it a *verified*
        // property, not a remembered one (D13). Never silent either way.
        if primary_webrtc_enabled {
            let installed = proxy.capabilities().map(|c| c.webrtc_peers).unwrap_or_default();
            let missing = crate::shell::session_config::webrtc_install_shortfall(
                std::slice::from_ref(&primary_peer_id),
                &installed,
            );
            if missing.is_empty() {
                tracing::info!(peer = %primary_peer_id, "webrtc: §6.5 establisher confirmed on the primary");
            } else {
                tracing::error!(
                    ?missing,
                    ?installed,
                    "webrtc: the primary was enabled but the worker installed NO establisher \
                     (install shortfall — D13)"
                );
            }
        }

        let store = crate::adapters::entity::peers_worker::WorkerPeerStore::new(proxy, primary_peer_id, peer_mirror);
        let peers = PeerHost::new(Peers::new_worker(store));
        let mut app = Self::build_wasm_app_with_boot_control(peers, pending, Some(port_main));
        // Worker arm: the OPFS journal is flush-on-write durable, always.
        let plan = app.boot_load(had_persisted_keypair, true).await;
        Ok((app, plan))
    }

    /// Common WASM bootstrap — runs in both Direct and Worker modes.
    /// Direct-only initialization (embedded-doc ingest, event bridges)
    /// is gated on `peer_manager.primary_as_direct().is_some()`.
    ///
    /// `pending_sdk_attachments` is passed in (not constructed here) so
    /// the boot path can fire backend-peer respawns *before* awaiting
    /// the boot worker; those respawns push into the same queue and
    /// drain on the next frame.
    #[cfg(target_arch = "wasm32")]
    fn build_wasm_app(
        peer_manager: PeerHost,
        pending_sdk_attachments: crate::base::inbox::Inbox<PendingSdkAttachment>,
    ) -> Self {
        Self::build_wasm_app_with_boot_control(peer_manager, pending_sdk_attachments, None)
    }

    /// Same as `build_wasm_app` but with an optional boot-worker
    /// control port. When `Some`, every peer hosted by the primary
    /// SDK (the boot worker in Worker mode) is registered against
    /// the broker so they become reachable as `xworker://` targets
    /// from sibling Workers. `None` is the legacy / Direct path.
    #[cfg(target_arch = "wasm32")]
    fn build_wasm_app_with_boot_control(
        peer_manager: PeerHost,
        pending_sdk_attachments: crate::base::inbox::Inbox<PendingSdkAttachment>,
        boot_control_port: Option<web_sys::MessagePort>,
    ) -> Self {
        // Seed the system peer's knowledge base with the embedded docs.
        // Mode-aware: Direct does sync in-process L0 puts; Worker does
        // fingerprint-gated fire-and-forget dispatch_write. Runs in
        // both modes so the browser/mobile (Worker) build shows docs,
        // not just Tauri (Direct).
        crate::shell::views::knowledge_base::ingest::ingest_embedded_docs(&peer_manager);

        let mut window_manager = WindowManager::new();
        // Single source of the roster (drift-guarded) — the settings
        // startup-surface control reads the same list via
        // `window_registry::standard_window_type_meta`.
        for window_type in crate::shell::windowing::window_registry::standard_window_types() {
            window_manager.register_type(window_type);
        }

        // No default window spawn. A Chrome/Full boot opens ZERO windows so
        // the first thing a new user sees is the empty-state tutorial
        // (`dom::build_empty_state`), not a bare Entity Tree. Other postures
        // open their own surface from `boot_load`: `BootSurface::Window`
        // spawns + maximizes its named window, `BootSurface::Site` shows the
        // site overlay. (Previously Direct mode unconditionally spawned Entity
        // Tree here — which also double-spawned alongside a `Window` boot.)

        // Repaint is a no-op — the rAF loop runs every frame.
        // DOM event handlers still call this to signal "something changed"
        // which could be used for smart skipping in the future.
        let repaint_fn: crate::shell::windowing::window::RepaintFn = std::rc::Rc::new(|| {});

        let dom = crate::shell::dom::DomRenderer::new(repaint_fn);
        if dom.is_none() {
            tracing::error!("DomRenderer failed to initialize — DOM panels will be empty");
        }

        // Direct-mode only: spawn event bridges for local PeerContexts.
        // Worker mode receives Change events directly via the proxy's
        // subscription pipe — no main-thread bridges needed.
        if let Some(direct) = peer_manager.primary_as_direct() {
            let all_pids: Vec<String> =
                direct.sdk().peer_ids().iter().map(|s| s.to_string()).collect();
            tracing::info!(peer_count = all_pids.len(), "spawning event bridges");
            for pid in &all_pids {
                if let Some(ctx) = direct.peer_context(pid) {
                    let bridge = ctx.event_bridge();
                    wasm_bindgen_futures::spawn_local(bridge);
                }
            }
        } else {
            tracing::info!("worker mode: no main-thread event bridges (worker handles delivery)");
        }

        tracing::info!("EntityApp initialized (WASM, DOM-only)");

        let pending_backend_peers = crate::base::inbox::Inbox::new();
        let system_backend_connect =
            std::rc::Rc::new(std::cell::RefCell::new(SystemBackendConnect::default()));
        let writers = Writers::new(&peer_manager);
        let attempts = Attempts::new();
        let mut peer_registry = PeerRegistry::new(&peer_manager);
        // Seed the roster from boot peers (primary + any persisted)
        // so the registry is populated before the first frame.
        peer_registry.sync(&peer_manager);
        // User-theme registry: subscribe the themes prefix now (Worker arm:
        // the observe is what feeds the cache mirror) — the watch starts
        // dirty, so the first frame's sync performs the boot load.
        let user_themes = crate::shell::user_themes::UserThemes::new(&peer_manager);
        let duties = {
            let pid = peer_manager.system_peer_id().to_string();
            crate::domain::peer_duties::PeerDuties::new(&peer_manager, &pid)
        };
        let files_handler = std::rc::Rc::new(std::cell::RefCell::new(None));
        let feed_handler = std::rc::Rc::new(std::cell::RefCell::new(None));
        if let Some(crate::adapters::entity::dispatch_handle::DispatchHandle::Direct(ctx)) =
            peer_manager.dispatch_handle(peer_manager.system_peer_id())
        {
            let (slot, pid) = (files_handler.clone(), peer_manager.system_peer_id().to_string());
            let (feed_slot, feed_ctx) = (feed_handler.clone(), ctx.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match crate::domain::files::person_files::handler::install_on(&ctx, &pid).await {
                    Ok(handle) => *slot.borrow_mut() = Some(handle),
                    Err(e) => tracing::warn!(error = %e, "files: the handler did not register — shared folders serve no bytes"),
                }
                match entity_sdk_feed_handler::install_on(&feed_ctx, &pid).await {
                    Ok(handle) => *feed_slot.borrow_mut() = Some(handle),
                    Err(e) => tracing::warn!(error = %e, "feed: the handler did not register — a long post serves no body"),
                }
            });
        } else {
            // The Worker registers it itself, on Init (`InitParams.handlers`).
            tracing::info!("files: the system peer is Worker-hosted — the Worker registers the files handler");
        }
        // Subscribe the backend-auth prefix at boot, so the pending count is
        // readable before any window asks for it (`B-107` step 3, `D27`).
        let device_auth = crate::adapters::desktop::device_authorizations::PendingDevices::new(&peer_manager);
        let grant_follower = crate::adapters::connectivity::grant_follower::GrantFollower::new(&peer_manager);
        let notices = notices::Notices::new(&peer_manager);
        let lobby_room = lobby_room::LobbyRoomDefault::new(&peer_manager);
        let peer_network = peer_network::PeerNetwork::new(&peer_manager);
        let backend_silence = crate::adapters::desktop::backend_silence::BackendSilence::new(&peer_manager);
        let connectors = crate::adapters::connectivity::connectors::ConnectorRegistry::new(&peer_manager);
        // Capture what this session booted with, BEFORE any frame can run —
        // `ConnectorRegistry::sync` rewrites the mirror from the tree on its
        // first dirty frame, so asking later would read the live selection and
        // the two sides of the comparison would be the same value by
        // construction (a notice that can never fire).
        #[cfg(target_arch = "wasm32")]
        // One call that both returns and records — `readiness::collect` reads
        // the recorded half, and a second resolve taken later would be "what a
        // reload would use", not "what we booted with".
        let webrtc_booted = crate::adapters::connectivity::connectors::capture_booted(&webrtc_url_query());

        // If running in Tauri, fetch persisted backend peers so they
        // appear in the Peers window on startup (as stopped).
        if crate::adapters::desktop::tauri_ipc::is_tauri() {
            let pending = pending_backend_peers.clone();
            let log = writers.event_log.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::adapters::desktop::tauri_ipc::list_backend_peers().await {
                    Ok(peers) => {
                        tracing::info!(count = peers.len(), "loaded persisted backend peers");
                        pending.extend(peers);
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "failed to list backend peers");
                        log.log(format!("Failed to list backend peers: {}", e));
                    }
                }
            });

            // Auto-provision the canonical system backend peer (B) and arm the
            // S→B auto-connect (Phase 1c). `ensure_system_backend` is idempotent
            // server-side (stable `system-backend` identity), so a reload just
            // re-dials the persisted backend. S is passed as the manager so B
            // self-seeds S's manager grant. This replaces the manual
            // create → start → connect dance. DESIGN-SYSTEM-BACKEND-PEER §10.
            let pending = pending_backend_peers.clone();
            let connect = system_backend_connect.clone();
            let log = writers.event_log.clone();
            let manager_pid = peer_manager.system_peer_id().to_string();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::adapters::desktop::tauri_ipc::ensure_system_backend(&manager_pid).await {
                    Ok(info) => {
                        tracing::info!(
                            peer_id = %info.peer_id,
                            ws_addr = ?info.ws_addr,
                            "system backend ensured"
                        );
                        log.log(format!(
                            "System backend up: {}",
                            info.ws_addr.as_deref().unwrap_or("?")
                        ));
                        // Register its (running) metadata so it shows in Peers,
                        // then arm the auto-connect (dialed from the frame loop).
                        pending.push(info.clone());
                        {
                            let mut c = connect.borrow_mut();
                            // `identity` outlives `target` (which clears on
                            // disarm) — it is how the maintain sweep knows never
                            // to release B out from under this drain.
                            c.identity = Some(info.peer_id.clone());
                            c.target = Some(info);
                        }
                    }
                    Err(e) => {
                        // D13 — surface loudly; never a silent "no target".
                        tracing::error!(error = %e, "system backend failed to start");
                        log.log(format!("System backend didn't start: {}", e));
                    }
                }
            });
        }

        let xworker_broker = std::rc::Rc::new(
            entity_wasm_worker_proxy::MessagePortBroker::new(),
        );

        // Boot-worker cross-Worker wiring: when `new_wasm_worker`
        // spawned the boot worker with a control port, register every
        // peer the boot worker hosts (primary + persisted Frontends)
        // against the broker, all pointing at the same control port.
        // Sibling Workers can then resolve `xworker://<any-boot-peer-id>`
        // and the boot worker's `ControlPortClient` dispatches by
        // `to_peer` to the matching local listener.
        //
        // Stash the port (clone is cheap — JsValue handle to the same
        // JS MessagePort) so `create_frontend_peer` can register
        // dynamically-created Frontends against the same control port
        // when their `Request::CreatePeer` round-trip completes. Without
        // this, runtime-added Frontends are silently unreachable via
        // `xworker://` (the boot worker's host binds a listener for
        // them per the multi-peer reachability fix, but the broker has no route).
        let stashed_boot_port = boot_control_port.clone();
        if let Some(port) = boot_control_port {
            let boot_pids = peer_manager.peer_ids();
            for pid in &boot_pids {
                xworker_broker.register_peer(pid.clone(), port.clone());
            }
            tracing::info!(
                peer_count = boot_pids.len(),
                "registered boot-worker peers with xworker broker"
            );
        }

        // Site Mode: wire the always-on status-bar toggle into the
        // renderer's shared action sink and construct the overlay. The
        // overlay's constructor registers the Worker-arm cache
        // subscriptions its render reads (site-mode state, site content,
        // site-origins) — that registration must happen here, synchronously,
        // so the awaited boot-load step's durable get yields into already-
        // queued `observe` tasks (reframe §2.4 ordering note).
        //
        // The mode entity and any remote-fixture origin are NOT seeded here.
        // Those fire-and-forget Stage-4 writes were the Phase-21 ordering
        // race; they now live in the owned, awaited `boot_load` step that
        // runs before the rAF loop arms.
        // The overlay subscribes the session-config prefix, which is
        // system-owned (F-SYS-1) — bind it to the system peer so its
        // subscription covers boot_load's config write even after the
        // future system/primary split.
        let system_pid = peer_manager.system_peer_id().to_string();
        let toggle_closures = crate::shell::windowing::window::new_closure_vec();
        let mut site_overlay = None;
        if let Some(ref dom) = dom {
            crate::shell::dom::util::wire_site_toggle(
                dom.action_sink(),
                dom.repaint_handle(),
                &toggle_closures,
            );
            site_overlay = Some(crate::shell::dom::site_overlay::SiteOverlay::new(
                &system_pid,
                &peer_manager,
            ));
        }

        // App-tier access log: install ONE inspect sink on the system peer,
        // session-lived, so local dispatches (queries/counts/local executes)
        // land in the shared `access_log_store` with `actor` = system peer.
        // App-global (not per-window) so the Access Log window is a pure reader
        // and multiple windows can't double-record. The outbound-remote half
        // (file transfers etc.) is captured separately in `ops::execute`.
        let access_log_sink = {
            let actor = peer_manager.system_peer_id().to_string();
            let actor_for_cb = actor.clone();
            match peer_manager.install_inspect_sink(&actor, move |fact| {
                if let Some(entry) = crate::adapters::storage::access_log_store::dispatch_to_entry(&actor_for_cb, fact) {
                    crate::adapters::storage::access_log_store::global().record(entry);
                }
            }) {
                Ok(handle) => Some(handle),
                Err(e) => {
                    tracing::warn!(error = %e, "access log: system-peer inspect sink failed to install");
                    None
                }
            }
        };

        // Inbound half of the access log: under Tauri, poll the native backend's
        // `backend_access_log_tail` (who reached into this device's share) and
        // fold each row into the same app-global store, tagged Inbound. Session-
        // lived, cursor-persistent (no dupes across window opens); store.record
        // wakes the Access Log window. No-op in the browser (no native backend).
        if crate::adapters::desktop::tauri_ipc::is_tauri() {
            wasm_bindgen_futures::spawn_local(async move {
                let mut cursor = 0u64;
                loop {
                    if let Ok(tail) = crate::adapters::desktop::tauri_ipc::backend_access_log_tail(cursor).await {
                        cursor = tail.cursor;
                        for r in tail.records {
                            let (target_peer, handler) =
                                crate::adapters::storage::access_log_store::parse_target(&r.target_uri);
                            crate::adapters::storage::access_log_store::global().record(
                                crate::adapters::storage::access_log_store::AccessEntry {
                                    direction: crate::adapters::storage::access_log_store::AccessDirection::Inbound,
                                    actor: r.caller,
                                    target_peer,
                                    handler,
                                    operation: r.operation,
                                    resource: None,
                                    outcome: crate::adapters::storage::access_log_store::classify(r.status),
                                    detail: format!("status {}", r.status),
                                },
                            );
                        }
                    }
                    access_log_poll_sleep_ms(1000).await;
                }
            });
        }

        Self {
            peer_manager,
            window_manager,
            writers,
            attempts,
            peer_registry,
            user_themes,
            duties,
            _files_handler: files_handler,
            _feed_handler: feed_handler,
            device_auth,
            lobby_room,
            peer_network,
            notices,
            grant_follower,
            palette: None,
            backend_silence,
            save_watch: Default::default(),
            connectors,
            // The slot and seed are filled by `new_wasm` right after this returns
            // (`Connectivity::install_slot`) — the slot is built in the same
            // breath as the peer it is installed on, and threading it through two
            // builder signatures that no other caller needs would buy nothing.
            // The Worker arm leaves both `None`: there the worker host installs
            // the establisher from `InitParams`, so there is no main-thread slot
            // to arm and `decide_late_arm` answers `NoSlot`.
            connectivity: connectivity::Connectivity::new(webrtc_booted, system_backend_connect),
            access_log_sink,
            dom,
            hosting: peer_hosting::PeerHosting::new(
                pending_backend_peers,
                pending_sdk_attachments,
                xworker_broker,
                stashed_boot_port,
            ),
            site: site::SiteSurface::new(toggle_closures, site_overlay),
            maximized_window: None,
            window_index_witness: None,
            window_layout_witness: None,
            window_layout_writable: false,
            shell_choices_witness: None,
            shell_choices_writable: false,
            app_settings_watch: crate::adapters::entity::window_watch::WindowWatch::new(),
            // Safe default: refuse creation until boot_load proves durability.
            // The window between construction and boot_load (no rAF frame runs
            // yet, so no create action can fire) makes this purely defensive.
            can_persist: false,
            status: status::Status::new(),
        }
    }

    /// ⭐ **The peer's duties, run off the frame** (`crate::domain::peer_duties`). Called by
    /// [`frame`](Self::frame) and by `start.rs`'s duty clock, which keeps running in a hidden tab
    /// where `requestAnimationFrame` does not. Cheap when nothing is due.
    pub fn run_peer_duties(&mut self) {
        self.duties.tick(&self.peer_manager);
        // A hidden tab draws no frames; the side that stayed must still close
        // a link it gave up on (B-277).
        crate::adapters::connectivity::link_guard::pump(&self.peer_manager);
    }

    /// Run one frame — drain actions, render DOM. Called from rAF loop.
    #[cfg(target_arch = "wasm32")]
    pub fn frame(&mut self) {
        // FIRST: did wall-clock time jump since the previous frame? rAF does not
        // advance while the device is suspended or the tab is backgrounded, so a
        // large gap here IS the resume event — and on a resume every connection
        // we believe in is a belief formed before the sleep. Probing them is what
        // gets the §A1 seam to observe a dead channel now rather than ~130 s from
        // now (`wake_probe`). Cheap on every ordinary frame: one clock read and
        // an integer compare.
        #[cfg(target_arch = "wasm32")]
        crate::adapters::connectivity::wake_probe::note_frame(&self.peer_manager);
        // Start kernel extension engines for any local peer that doesn't have
        // them yet. FIRST in the frame: `drain_system_backend_connect` below
        // EXECUTEs `maintain-peer` on S's own `system/network`, which 500s
        // "network handler not bound" until S's engines run.
        self.sync_peer_engines();
        // Register any backend peers that were created via async Tauri IPC.
        self.drain_pending_backend_peers();
        // Dial the auto-provisioned system backend from S (Phase 1c) — once B
        // is registered above, connect to it with backoff, iff not already
        // connected. Zero user action; replaces the manual Connect click.
        self.drain_system_backend_connect();
        // Attach any new Worker SDKs spawned for backend-mode peer creation.
        self.drain_pending_sdk_attachments();
        // Insert any durable this-tab (frontend-idb) peers whose async build
        // finished since last frame.
        self.drain_pending_idb_peers();
        // Hand any window-bound conversation to the network extension, so a
        // deliberately-bound peer survives a drop like the backend does. After
        // the peer drains (its local peer must exist) and after
        // `sync_peer_engines` (that peer's network handler must be bound).
        self.sync_maintained_peers();
        // Keep the durable window index in step with the window set. Placed on
        // the per-frame path deliberately: the trigger is a byte-comparison
        // against what we last wrote, so no spawn or close path has to remember
        // to announce itself, and a future one is covered the day it lands.
        self.sync_window_index();
        // Keep a path warm toward peers we intend to talk to — the OTHER half of
        // §6.5 establishment. `establish_live` runs only when this peer consults
        // the ladder itself, so a peer that merely *serves* (a standing file
        // offer) never negotiates and is unreachable no matter how hard the
        // counterpart tries: measured at 52 offers deposited against 0 collects.
        // Chat hides this because both sides poll each other; nothing else does.
        // Costs one enum comparison per intent once the peer is connected.
        crate::adapters::connectivity::reach_keeper::global().pump(&self.peer_manager);
        // ⛔ …and only while a person's two-minute window is open
        // (`reach_window`, B-272): the first frame applies *Auto-connect on
        // startup*, and a working link that drops is re-armed once.
        if crate::adapters::connectivity::reach_window::take_startup() {
            self.auto_connect_on_startup();
        }
        // A link this side gave up on is closed, so the other side knows (B-277).
        crate::adapters::connectivity::link_guard::pump(&self.peer_manager);
        crate::adapters::connectivity::reach_window::pump(&self.peer_manager);

        // Per-frame window tick — lets a window make progress every frame,
        // independent of the dirty-gated render (e.g. Chat draining its delivery
        // pipeline). Disjoint field borrows: windows mutable, peer_manager
        // shared. Cheap no-op for every window that doesn't override it.
        for win in &mut self.window_manager.windows {
            if win.open {
                win.view.tick(&self.peer_manager);
            }
        }
        // The command palette's runner, which is no window: an async result lands, a `meet` moves.
        self.palette_tick();

        // Reconcile the user-theme registry from the tree — BEFORE the render
        // that reads it. One atomic check when the themes prefix hasn't
        // changed (frame-path rule: cheap probe in front of any
        // storage-derived work).
        //
        // The order is load-bearing, not stylistic. The registry is a
        // projection of the themes prefix and the Settings theme dropdown is a
        // pure read of it, but the two are driven by *separate* watches on that
        // one prefix — and the render CONSUMES its dirty flag
        // (`dom/mod.rs`, `take_dirty`). Reconciling afterwards meant the render
        // painted the pre-reconcile registry and the correction had no signal
        // left to repaint with: `register_user_theme` / `unregister_user_theme`
        // mutate a thread-local and dirty nothing. The surface stayed stale
        // permanently — not briefly — which is why polling it never helped.
        //
        // e2e Phase 26.9 is the gate: it deletes a theme straight from the tree
        // (Shell `rm`), so no optimistic local unregister can mask the path.
        // With this call below the render it fails deterministically.
        // AUDIT-THEME-DELETE-STALE-DROPDOWN-2026-08-13 §8 F1.
        self.user_themes.sync(&self.peer_manager);
        // The peer's duties (`domain::peer_duties`): share policy and any
        // withdrawal, the take-back, kept-folder sync. Its position is NOT
        // load-bearing — each spawns a pass that reads by dispatch and touches
        // no render input (`B-164`). The duty clock in `start.rs` calls the
        // same method while no frame runs.
        self.run_peer_duties();
        // ⭐⭐ **`B-107` step 3 — ask whether a device is waiting, whatever window
        // is open.** This used to be a push from System Overview's `render_dom`,
        // which made the one surface that could tell a person about a refused
        // device correct only while they were looking at it. The read writes the
        // subscribed mirror (so the card repaints) and dedupes, so this is quiet
        // when nothing changed — and it is still the real S↔B liveness probe: a
        // stale link surfaces as the read failing, then self-heals on reconnect.
        // ⭐ What this page may do on each connected peer, followed (AUDIT-2026-12-17-a): its doorbell,
        // a renew on a ring, the held token recorded in our tree for every reader to watch.
        self.grant_follower.tick(&self.peer_manager, crate::base::clock::now_ms());
        // ⭐ The notification centre's producers, whatever window is open (toolset model §6b). What the person is
        // LOOKING AT is raised already seen: a window does not notify about what it shows. ⛔ Looking at, not open
        // (operator 12-19 (f)): a Chat window open behind another one, in a hidden tab or a browser in the
        // background swallowed every message — none reached the bell. The window holding focus in a visible,
        // focused page (`notice_bell::looking_at`); on native nothing is looked at.
        {
            #[cfg(target_arch = "wasm32")]
            let looking_at = crate::shell::dom::notice_bell::looking_at();
            #[cfg(not(target_arch = "wasm32"))]
            let looking_at: Option<crate::base::ids::WindowId> = None;
            let on_screen = notices::OnScreen(
                self.window_manager
                    .windows
                    .iter()
                    .filter(|w| w.open && Some(w.id) == looking_at)
                    .map(|w| (w.view.type_name(), w.view.maintained_remotes()))
                    .collect(),
            );
            let _due = self.notices.tick(&self.peer_manager, crate::base::clock::now_ms(), &on_screen);
            self.lobby_room.tick(&self.peer_manager, crate::base::clock::now_ms());
            self.peer_network.tick(&self.peer_manager, crate::base::clock::now_ms());
            #[cfg(target_arch = "wasm32")]
            if _due {
                self.notices.draw(&self.peer_manager);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            for (local, backend) in self.device_auth.due(&self.peer_manager) {
                self.handle_refresh_backend_auth(local, backend);
            }
            // …and say so where somebody who is not looking for it will see it.
            // No renderer yet (pre-first-frame) means no layout to put it in.
            if let Some(dom) = self.dom.as_ref() {
                // `sink` and `repaint` are `DomRenderer::action_sink` /
                // `repaint_handle` — the pair that exists for exactly this,
                // *light-DOM controls outside the shadow root* pushing through
                // the normal frame-loop dispatch.
                let (sink, repaint) = (dom.action_sink(), dom.repaint_handle());
                let on_review: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(move || {
                    // Review opens Connections, where the Requests are
                    // (`REFERENCE-CONNECTIONS-UI` §3): the banner counts them.
                    sink.push(crate::shell::action::Action::OpenWindow {
                        type_name: crate::shell::views::peer_connections::TYPE_NAME,
                    });
                    repaint();
                });
                self.device_auth.show_banner(&self.peer_manager, on_review);
                // `B-223` — and when B stops answering, since when, with a
                // Retry. Off the desktop there is no B and nothing is drawn.
                let backend = self.connectivity.system_backend_identity();
                let dial = backend
                    .as_deref()
                    .map(|b| self.attempts.dial_markers.hint(b))
                    .unwrap_or_default();
                let on_retry = self.system_backend_retry();
                self.backend_silence.show_banner(
                    &self.peer_manager,
                    backend.as_deref(),
                    dial,
                    crate::shell::dom::util::local_when,
                    on_retry,
                );
            }
            // `B-153` P0.5 — a full disk, or saving failing for long, is said at
            // the top of the layout whatever window is open, and is gone again
            // once the writes reach the disk.
            if self.dom.is_some() {
                self.save_watch.due(js_sys::Date::now(), &self.peer_manager);
            }
        }
        // The reload notice below reads the mirror this reconciles. Since `B-192` the reconcile is a
        // dispatched read and writes the mirror a round-trip LATER, so this call's position no longer
        // makes the notice current: `connectors::mirror_generation` does, by forcing a rebuild when
        // the mirror changes (`dom::update_window_sections`). Kept above the render anyway, beside
        // `user_themes.sync`, so a mirror already written is read this frame.
        self.connectors.sync(&self.peer_manager);

        // **The node this page was served by becomes a row the user can see.**
        // Above the arm, so the first arm of a fresh profile already resolves
        // through the selection this writes rather than through the URL —
        // one source, from the first frame.
        #[cfg(target_arch = "wasm32")]
        self.adopt_url_rendezvous();

        // **Arm the §6.5 seam if a rendezvous node has appeared since boot.**
        // This is what makes the ordinary flow — open the app, add a connector,
        // meet someone — work without a reload. See `crate::adapters::connectivity::late_establish`.
        //
        // Resolved ONCE per frame, here, and handed to both the arm and the
        // reload notice below: neither writes a resolver input, so a second
        // resolve could only repeat the first (`B-193` item 3).
        #[cfg(target_arch = "wasm32")]
        let provisioning = crate::adapters::connectivity::connectors::resolve_provisioning_quietly(&webrtc_url_query());
        #[cfg(target_arch = "wasm32")]
        let _ = self.arm_webrtc_if_provisioned(provisioning.clone());

        // Would a reload change what this session is rendezvousing through?
        // Computed here, where the app owns the boot-time value, and handed to
        // the render as a plain fact. Both sides go through the same resolver,
        // so URL precedence is self-handling (see `provisioning_drifted`).
        //
        // **Compared against what is APPLIED, not what booted.** On the Direct
        // arm late arming applies a new node — and its reflectors and relay,
        // since the establisher is rebuilt from the whole provisioning — so a
        // comparison against boot told people to reload for something already
        // live. `webrtc_applied` only moves where there is a slot to arm, so on
        // the Worker arm (`InitParams.webrtc` is Init-only upstream) this is
        // still boot, and the notice still appears where a reload is genuinely
        // required. It also still appears when a selection is REMOVED: the slot
        // is never disarmed mid-session, so that change really does wait.
        #[cfg(target_arch = "wasm32")]
        let provisioning_drifted = crate::adapters::connectivity::connectors::provisioning_drifted(
            self.connectivity.applied(),
            provisioning.map(|(p, _)| p).as_ref(),
        );

        let mut actions = Vec::new();
        // Read before taking `&mut self.dom` — this reads the settings entity
        // through `self`, so it cannot happen inside the borrow.
        let mode = self.windowing_mode();
        let preset = self.tile_preset();
        let new_window_at = self.new_window_at();
        if let Some(ref mut dom) = self.dom {
            dom.render(&self.peer_manager, &self.window_manager, &mut actions, self.maximized_window, mode, preset, new_window_at, &self.attempts.dial_markers, &self.attempts.connect, &self.attempts.offer, &self.attempts.pull, provisioning_drifted);
        }
        if !actions.is_empty() {
            self.process_actions(actions);
        }
        // Keep the durable window LAYOUT in step with the desks — the index's
        // pattern for *where* rather than *which*: derived from the renderer
        // every frame, written on a byte change (B-37). After the render and the
        // actions, so a split, a desk switch or a reset made this frame is in it.
        self.sync_window_layout();
        self.sync_shell_choices();

        // Reconcile the tree-backed peer roster against the live
        // `Peers`. Derived + idempotent: only rewrites a record when
        // its content changed, so this is a cheap read+compare when
        // nothing moved and self-heals after any lifecycle path
        // (sync create, async worker create/delete landing on a later
        // frame, backend registration). This is the *only*
        // peer-membership reactivity mechanism.
        // This sits after the render and that is CORRECT — it is not the shape
        // the user-theme registry was just moved out of, despite looking like
        // it. Checked deliberately (AUDIT-THEME-DELETE-STALE-DROPDOWN §9 C2).
        //
        // The theme bug needed an in-memory structure that the render reads
        // directly and that carries no dirty signal of its own, so correcting
        // it after the render stranded the correction. This sync has no such
        // structure: it is a *writer*. It derives records from the live `Peers`
        // and `handle.put`s them into the TREE, and every consumer reads them
        // back through a subscription — which dirties on the write. `written`
        // is only a content-hash cache to skip redundant writes, never a render
        // input. So running after the render costs at most one frame before the
        // write lands, and the subscription paints it. Ordering is not
        // load-bearing here; don't "fix" it for symmetry.
        self.peer_registry.sync(&self.peer_manager);

        // Reflect Site Mode (overlay vs chrome) into the DOM. The mode
        // class / toggle apply only on change; the overlay content
        // re-renders every active frame (its own guard skips no-op
        // rebuilds). So a `ToggleSiteMode` processed above (or a
        // `boot_surface: site` config on the first frame) flips the container
        // class and paints the overlay this same frame.
        self.site.apply(&self.peer_manager);
        if self.site.showing_site() {
            self.render_site_overlay();
        }

        self.update_status_bar();
    }

}

