//! EntityApp — application state and action dispatch.
//!
//! Active deployments: WASM browser (DOM via rAF) and Tauri desktop
//! (DOM in WebView + native backend peer in `src-tauri/`). `EntityApp`
//! is wasm-only; the native binary is a deprecation stub (the legacy
//! native renderer was removed).

#[cfg(target_arch = "wasm32")]
use std::sync::Arc;

use crate::action::Action;
use crate::connections::ConnectionsWriter;
use crate::event_log_writer::EventLogWriter;
#[cfg(feature = "native-ws")]
use crate::listener_state::ListenerStateWriter;
use crate::peer_registry::PeerRegistry;
use crate::peers::Peers;
// The window-type roster (the `…Window` factories) is now owned by
// `crate::window_registry` — the single source both the registrar and the
// settings startup-surface control read.
use crate::window::WindowManager;

#[cfg(feature = "native-ws")]
use entity_peer::transport::Listener;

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
/// ([`crate::content_site::publish_fixture`]) all key off this one constant.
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
    crate::content_site::paths::parse_site_query(value)
}

/// `?chrome=1` — the **operator escape hatch** out of a locked (strict-site)
/// deployment. A kiosk lock (`site_mode.locked`, no toggle) is correct for a
/// shipped content site, but without an escape it's a one-way door: if the
/// home goes unreachable, or the author just wants to reach Settings, there is
/// no discoverable way back to chrome (the BUG-1 strand, inverted). This flag
/// forces the chrome surface + exposes the toggle + bypasses the lock guard for
/// **this session only** — never persisted (mirrors `?boot_window=` / `?site=`,
/// read at boot, never written durably). So a locked deployment is always
/// recoverable: append `?chrome=1` to the URL → land in chrome → fix the config.
#[cfg(target_arch = "wasm32")]
fn chrome_override() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|s| {
            s.trim_start_matches('?')
                .split('&')
                .any(|part| matches!(part, "chrome=1" | "chrome" | "unlock=1" | "unlock"))
        })
        .unwrap_or(false)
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
    target: Option<crate::tauri_ipc::BackendPeerInfo>,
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
    peer_manager: Peers,
    window_manager: WindowManager,
    /// Tree-backed event log writer. Cheap to clone into spawned tasks
    /// that produce log lines from background work.
    event_log_writer: EventLogWriter,
    /// Tree-backed registry of connected remote peers. Cheap to clone
    /// into spawned tasks (e.g. the connect handler).
    connections_writer: ConnectionsWriter,
    /// Tree-backed mirror of the backend-auth observability surface — derived
    /// pending/authorized rows per backend, written by the async remote read
    /// (`Action::RefreshBackendAuth`) so the Peer Connections window can render
    /// them synchronously (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3 Step 3`).
    backend_auth_writer: crate::backend_auth::BackendAuthWriter,
    /// App-owned in-memory dial transients (a dial in flight / a dial that gave
    /// up before ever connecting) — the kernel liveness surface deliberately
    /// does not model these (Amendment 12 ruling D: no `connecting` status), so
    /// they live in memory beside the `SystemBackendConnect` control state, not
    /// the tree. Cloned into the render context so the display models project
    /// them (`crate::dial_markers`). The kernel read-model stays authoritative.
    dial_markers: crate::dial_markers::DialMarkers,
    /// Outcome of the last manual Connect press (`crate::connect_attempt`).
    /// Read at render by the Peer Connections window so that action reports
    /// itself instead of completing in silence.
    connect_attempt: crate::connect_attempt::ConnectAttempt,
    /// Outcome of the last file offered (`crate::offer_attempt`). Read at
    /// render by the File Transfer window, and written from BOTH sides: the DOM
    /// picker owns the half before the action exists (choosing a file, reading
    /// its bytes), this owns the half after.
    offer_attempt: crate::offer_attempt::OfferAttempt,
    /// Outcome of the last Pull in File Transfer (`crate::pull_attempt`, B-13).
    pull_attempt: crate::pull_attempt::PullAttempt,
    /// Tree-backed publisher for the WS listener's bound address.
    /// Cloned into the listener-bind spawned task; only used on native.
    #[cfg(feature = "native-ws")]
    listener_state_writer: ListenerStateWriter,
    /// Tree-backed hosted-peer roster. Reconciled from the live
    /// `Peers` once per frame and at boot; every peer-aware window
    /// subscribes to its prefix via the in-tree peer registry. This is
    /// the single peer-membership reactivity mechanism — there is no separate
    /// signal or manual dirty-mark.
    peer_registry: PeerRegistry,
    /// User-theme registry sync: app-lifetime watch on the themes prefix;
    /// `sync()` per frame is one atomic check unless the prefix changed
    /// (then it reconciles the runtime theme registry from the tree).
    user_themes: crate::user_themes::UserThemes,
    /// Share-policy reconcile: app-lifetime watch on the shares prefix;
    /// `sync()` per frame is one atomic check unless the prefix changed (then
    /// it re-authors the `system/capability` policy entries the current share
    /// set implies). A reconcile rather than a write-at-publish because the
    /// union rule needs the COMPLETE set and the Worker mirror seeds
    /// asynchronously — see `share::ShareSync`.
    share_sync: crate::share::ShareSync,
    /// ⭐ The person's files serve their own bytes to whoever may read their path
    /// (`B-189`, `crate::person_files::handler`): registered at boot for the peer whose
    /// shares this app publishes, and held for the app's life — dropping it
    /// unregisters. `None` until the registration lands, and on the Worker arm.
    _files_handler: std::rc::Rc<std::cell::RefCell<Option<entity_sdk::register_handler::RegisteredHandler>>>,
    /// Takes back any offer an app's file became (an earlier build offered app
    /// files to peers; `crate::kept_files`). Per-frame, one atomic check.
    kept_take_back: crate::kept_files::TakeBack,
    /// ⭐⭐ Syncs every folder this peer keeps from another, on a timer, whatever
    /// window is open (`B-122`, `crate::folder_sync`). System peer only: a
    /// folder kept by another local peer syncs on keep and on *Sync now*.
    kept_sync: crate::folder_sync::KeptSync,
    /// ⭐⭐ **Is a device waiting to be authorized** (`B-107` step 3).
    ///
    /// App-lifetime, because the question has to be asked whatever window is
    /// open: the cadence used to live in System Overview's `render_dom`, so with
    /// the enforced desktop default a refused device was invisible until
    /// somebody happened to open a window the cold boot does not open. Holds its
    /// own watch on the backend-auth prefix (`D27`).
    device_auth: crate::device_authorizations::PendingDevices,
    /// `B-153`: is saving working? Asked app-wide, shown as a live banner.
    save_watch: crate::storage_durability::SaveWatch,
    /// Connector-registry sync: app-lifetime watch on the connectors prefix +
    /// the selection. `sync()` per frame is one atomic check unless either
    /// changed (then it refreshes the pre-peer localStorage mirror the next
    /// boot provisions from). The watch is also what feeds the Worker-arm cache
    /// mirror for this prefix — without it `read_connectors` is silently empty.
    connectors: crate::connectors::ConnectorRegistry,
    /// **What this session is actually running on** — the provisioning the §6.5
    /// slot was last armed from (or deliberately refused, `?webrtc_enable=0`).
    ///
    /// Starts equal to what the session booted with
    /// (`connectors::capture_booted`) and moves only when
    /// [`Self::arm_webrtc_if_provisioned`] acts, so on a profile with no slot
    /// (the Worker arm, the ephemeral fallback) it never moves and the reload
    /// notice keeps comparing against boot, which is still the truth there.
    ///
    /// The notice used to compare against the boot capture on every arm, so
    /// adding a rendezvous node told the user *"takes effect on reload"* on the
    /// Direct arm, where late arming had already applied it — the reload people
    /// were then told to do was the one this whole mechanism exists to remove.
    #[cfg(target_arch = "wasm32")]
    webrtc_applied: Option<crate::session_config::WebRtcProvisioning>,
    /// The §6.5 seam slot installed at boot, kept so a rendezvous node chosen
    /// **during** this session can be armed into the running peer.
    ///
    /// This is the field that removes the reload. See `crate::late_establish`.
    #[cfg(target_arch = "wasm32")]
    late_establisher: Option<std::sync::Arc<crate::late_establish::LateEstablisher>>,
    /// The system seed, kept so [`Self::arm_webrtc_if_provisioned`] can rebuild
    /// the carrier identity. Kept rather than re-read: `system_seed()` mints one
    /// when nothing is persisted, so a second call on an ephemeral profile would
    /// return a different identity.
    #[cfg(target_arch = "wasm32")]
    webrtc_seed: Option<[u8; 32]>,
    /// Has [`Self::adopt_url_rendezvous`] already acted this session?
    ///
    /// The URL does not change under a running tab, so this is a once-per-load
    /// decision on a per-frame path. It is a flag rather than a re-read because
    /// the *registry* does change: without it, a user who removed the row would
    /// have it written back on the next frame, and `connector rm` would be a
    /// button that does nothing.
    #[cfg(target_arch = "wasm32")]
    url_rendezvous_adopted: bool,
    /// Session-lived inspect sink on the system peer feeding the app-tier
    /// access log (`crate::access_log_store`) with local dispatches. Installed
    /// once at boot — app-global, not per-window — so the Access Log window is a
    /// pure reader and multiple windows can't double-record. `Drop` detaches it
    /// at app teardown. (The outbound-remote half is captured in `ops::execute`.)
    #[cfg(target_arch = "wasm32")]
    #[allow(dead_code)]
    access_log_sink: Option<crate::inspect_router::PeersInspectSinkHandle>,
    #[cfg(target_arch = "wasm32")]
    dom: Option<crate::dom::DomRenderer>,
    /// Pending backend peer registrations from async Tauri IPC results.
    /// Drained each frame in WASM mode.
    #[cfg(target_arch = "wasm32")]
    pending_backend_peers: Arc<std::sync::Mutex<Vec<crate::tauri_ipc::BackendPeerInfo>>>,
    /// System backend auto-connect state (Phase 1c). Filled by the boot IPC
    /// (`ensure_system_backend`) from an async context, consumed by
    /// `drain_system_backend_connect` each frame. `Arc<Mutex>` for the
    /// async fill. `DESIGN-SYSTEM-BACKEND-PEER.md` §10.
    #[cfg(target_arch = "wasm32")]
    system_backend_connect: Arc<std::sync::Mutex<SystemBackendConnect>>,
    /// Pending Worker-SDK attachments from async `WorkerProxy::spawn`
    /// completions (Stage 2B). Drained each frame and integrated into
    /// `peer_manager` via `attach_worker_sdk`. Uses `Rc<RefCell<...>>`
    /// because `WorkerProxy` holds non-`Send` `Rc`s.
    #[cfg(target_arch = "wasm32")]
    pending_sdk_attachments: std::rc::Rc<std::cell::RefCell<Vec<PendingSdkAttachment>>>,
    /// Durable `frontend-idb` peers whose async `PeerContext` build has
    /// completed and are waiting to be inserted into the primary Direct SDK.
    /// The build (`Peers::build_idb_ctx`) runs in a `spawn_local` off the frame
    /// loop (can't hold `&mut peer_manager` across `build_async().await`); the
    /// completed ctx lands here and is drained under `&mut self` each frame by
    /// [`drain_pending_idb_peers`]. Same defer idiom as
    /// `pending_sdk_attachments`, main-thread flavour.
    #[cfg(target_arch = "wasm32")]
    pending_idb_peers: std::rc::Rc<std::cell::RefCell<Vec<PendingIdbPeer>>>,
    /// Local peers whose engine start is **settled**, and how it settled.
    /// Engines and the connection pool are **per-peer**, and local peers come
    /// and go (a durable `frontend-idb` peer lands frames after boot, a backend
    /// peer on IPC completion) — so the start is a per-frame lifecycle sweep
    /// ([`sync_peer_engines`]), not a boot one-off, and this map is what keeps
    /// the settled ones from being re-examined every frame.
    ///
    /// The *outcome* is kept, not just membership: `sync_maintained_peers` may
    /// only EXECUTE `maintain-peer` on a peer that actually got engines
    /// (`Started`) — on a Worker-arm peer (`NotApplicable`) the network handler
    /// is unbound and every call would 500.
    #[cfg(target_arch = "wasm32")]
    engine_state: std::collections::HashMap<String, crate::peers::EnginesStart>,
    /// `maintain-peer` state per window-bound `(local_pid, remote_pid)` pair —
    /// see [`sync_maintained_peers`](EntityApp::sync_maintained_peers).
    /// `Arc<Mutex<…>>` because the execute completes off the frame loop.
    #[cfg(target_arch = "wasm32")]
    maintained_peers:
        Arc<std::sync::Mutex<std::collections::HashMap<(String, String), MaintainEntry>>>,
    /// Cross-Worker MessagePort transport broker. Owns the main-side
    /// control ports for every backend Worker; routes inbound
    /// `xworker://<peer-id>` `OpenChannel` requests by transferring a
    /// fresh `MessageChannel` port pair between source and target
    /// Workers. Main is in the control path (one round-trip per
    /// connect) but not in the data path. Single instance per app.
    #[cfg(target_arch = "wasm32")]
    xworker_broker: std::rc::Rc<entity_wasm_worker_proxy::MessagePortBroker>,
    /// Main-side end of the boot worker's cross-Worker control port,
    /// kept so dynamically-created Frontend peers (`+ Frontend` button,
    /// `peer create frontend` verb) can be registered with the broker
    /// when their `Request::CreatePeer` round-trip completes. `Some`
    /// only in Worker mode after `new_wasm_worker` succeeds.
    #[cfg(target_arch = "wasm32")]
    boot_control_port: Option<web_sys::MessagePort>,
    /// Closures for the always-on status-bar Site Mode toggle (light DOM,
    /// outside the shadow root). Kept alive for the page lifetime —
    /// dropping the app drops these (D12). Wired once at boot; never read
    /// again (the field IS the keep-alive).
    #[cfg(target_arch = "wasm32")]
    #[allow(dead_code)]
    status_closures: crate::window::ClosureVec,
    /// Last session config applied to the DOM, so [`apply_site_mode`]
    /// only touches the container class / toggle when it actually
    /// changed (cheap idempotent guard against per-frame churn).
    #[cfg(target_arch = "wasm32")]
    last_site_state: Option<crate::session_config::SessionConfig>,
    /// The Site Mode overlay surface — renders the active content site
    /// into `#site-layer` while the overlay is active. `Some` whenever
    /// the DOM renderer initialized. Distinct from any Content Site
    /// *window*: app-level nav state, reuses the same renderer.
    #[cfg(target_arch = "wasm32")]
    site_overlay: Option<crate::dom::site_overlay::SiteOverlay>,
    /// The currently maximized window, if any (reframe §4-B Surfaces).
    /// Runtime, one-deep: at most one window is maximized at a time; the
    /// renderer promotes its `section.window` to the full-screen surface.
    /// `None` = the base layer shows (chrome windows, or the site overlay
    /// when `session_config.active`). Set at boot from the durable
    /// `BootSurface::Window { peer, type }` (boot_load spawns + maximizes the
    /// window on its target peer); a runtime maximize sets it live. The
    /// *(peer, type)* pair is the durable identifier — the ephemeral window id
    /// isn't persisted (re-spawned each boot).
    maximized_window: Option<crate::window::WindowId>,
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
    /// Standing subscription on the global settings entity (`settings/ui`,
    /// system peer) — **held for the data mirror, not for a dirty flag.**
    ///
    /// ⚠⚠ Five app-tier surfaces read that entity with the SYNCHRONOUS
    /// `get_entity` ([`Self::windowing_mode`], [`Self::tile_preset`],
    /// [`Self::new_window_at`], [`Self::singleton_windows_enabled`],
    /// [`Self::status_gauges_enabled`]), and on the Worker arm a sync read is a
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
    app_settings_watch: crate::window_watch::WindowWatch,
    /// Set when a `?site=` deep link booted us straight into the site overlay
    /// ([F3]). Forces the overlay on for THIS session without touching the
    /// durable config (ephemeral, like the `?boot_window=` maximize override) —
    /// `apply_site_mode` ORs this into the per-frame `active`, so a normal
    /// reload (no `?site=`) honors the persisted surface.
    site_deeplink_active: bool,
    /// Set when the URL carries `?chrome=1` ([`chrome_override`]) — the operator
    /// escape out of a locked (strict-site) deployment. Forces the chrome
    /// surface + exposes the toggle + bypasses the lock guard for this session
    /// only (never persisted), so a kiosk lock is never a one-way door. Read
    /// synchronously at construction so it's honored from the very first frame,
    /// even before `boot_load` resolves the durable config.
    chrome_override: bool,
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
    /// Last status string written to the status bar (`#mode-display`), so the
    /// per-frame status update only touches the DOM on a real change (cheap
    /// string compare vs a DOM write every frame).
    #[cfg(target_arch = "wasm32")]
    last_status_text: Option<String>,
    /// **The status bar's own sampling hold** (`DESIGN-2026-09-16` §2).
    ///
    /// The sampler is dormant unless something holds it, and the bar's gauges
    /// need it held for the life of the tab. It lives here as an `Option` and
    /// **not** as an unconditional `monitor::sampler::hold()` at construction,
    /// because a hold nothing can release makes the planned on/off setting a
    /// lie that still costs ~377 ns a frame. Dropping this field is the whole
    /// of turning the gauges off.
    ///
    /// Consequence, stated: while this is held, closing the System Monitor no
    /// longer resets sampler history (the last-drop reset never fires). That is
    /// deliberate — the monitor now opens with history instead of a blank ring —
    /// and `a_held_status_bar_keeps_history_when_the_monitor_closes` names it.
    #[cfg(target_arch = "wasm32")]
    status_gauge_hold: Option<crate::monitor::sampler::MonitorHold>,
    /// **The previous frame's app ranking, by window id** — the state half of
    /// the status bar's hysteresis (`status_bar::rank_apps`, which is pure and
    /// takes this as an argument rather than hiding it in a `thread_local`).
    ///
    /// The whole ranking is carried, not only the slots the bar shows, so an
    /// app sitting just outside the visible slots keeps its incumbency instead
    /// of re-entering as a newcomer every second.
    #[cfg(target_arch = "wasm32")]
    status_app_order: Vec<crate::window::WindowId>,
    /// When the status-gauge preference was last read, in `Date::now()` ms.
    /// **Our own clock** — see [`settings_recheck_due`] and the note at the
    /// call site for why it cannot be the sampler's.
    #[cfg(target_arch = "wasm32")]
    status_settings_checked_ms: f64,
}

/// Is a settings re-read due? Once a second, and **on the very first frame**
/// (`last == 0.0`), so a profile that switched the gauges off does not spend a
/// whole second sampling before anybody asks.
///
/// Pure, so the interval is a `make test` case: its caller is a `cfg(wasm32)`
/// frame path that no native test can reach.
pub(crate) fn settings_recheck_due(last_ms: f64, now_ms: f64) -> bool {
    !last_ms.is_finite() || last_ms <= 0.0 || now_ms - last_ms >= 1_000.0 || now_ms < last_ms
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
/// `entity-worker.rs::init_worker_tracing` falls back to its default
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
    entries: Vec<crate::persistence::PersistedPeerEntry>,
) -> (
    Vec<crate::persistence::PersistedPeerEntry>,
    Vec<crate::persistence::PersistedPeerEntry>,
    Vec<crate::persistence::PersistedPeerEntry>,
) {
    use crate::peer_mode::PeerMode;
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
/// [`WebRtcProvisioning`]: crate::session_config::WebRtcProvisioning
#[cfg(target_arch = "wasm32")]
fn provisioning_to_wire(
    p: &crate::session_config::WebRtcProvisioning,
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
    let p = crate::connectors::resolve_provisioning(&webrtc_url_query())?;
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
/// decision itself is [`crate::session_config::webrtc_install_primary`] — a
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
    let resolved = crate::connectors::resolve_provisioning(&webrtc_url_query());
    let url_override = crate::session_config::webrtc_enable_from_query(&webrtc_url_query());
    let install = crate::session_config::webrtc_install_primary(resolved.is_some(), url_override);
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

    Some((p.node_peer_id.clone(), std::sync::Arc::new(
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
            crate::reachability::EstablisherObserver::new(reflectors_configured),
        )),
    ) as std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish>))
}

/// **Which `arm_webrtc_if_provisioned` call did something.**
///
/// Four outcomes rather than a `bool`, for the reason everything else in this
/// area has them: *nothing to do because we are already pointed there* and
/// *nothing to do because there is nothing to point at* are different facts, and
/// only one of them means the user still has to act.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LateArm {
    /// No §6.5 slot on this profile at all — the ephemeral in-memory fallback
    /// (IDB unavailable), or the Worker arm, where the establisher is installed
    /// by the worker host from `InitParams`.
    NoSlot,
    /// A slot, and still nothing resolving. The user has not chosen a node.
    NoProvisioning,
    /// Already armed for exactly this node. **The steady state**, hit on every
    /// frame after the first, and deliberately silent.
    AlreadyArmed,
    /// Installed now — either the first arm of the session or a re-point onto a
    /// different node.
    Armed { node: String, replaced: Option<String> },
}

/// Decide what a late-arm pass should do, given the slot's current node and
/// what a resolve offers.
///
/// Pure, and split out for the reason `decide_home` and `ladder_step` are: the
/// only caller is behind `cfg(wasm32)` and reads the URL and localStorage, so
/// without this the branch could not be gated by `make test` on either arm.
///
/// **Compares the whole provisioning, not just the node.** A connector's
/// reflectors arrive from the node's own §4.5.1 advertisement a moment *after*
/// it is added, so a node-only comparison armed the first frame without them
/// and then answered `AlreadyArmed` forever — the one case left where a reload
/// still changed something. `replaced` names the node it replaces, which is the
/// same node in that case.
pub fn decide_late_arm(
    has_slot: bool,
    applied: Option<&crate::session_config::WebRtcProvisioning>,
    resolved: Option<&crate::session_config::WebRtcProvisioning>,
) -> LateArm {
    if !has_slot {
        return LateArm::NoSlot;
    }
    let Some(resolved) = resolved else {
        return LateArm::NoProvisioning;
    };
    match applied {
        Some(current) if current == resolved => LateArm::AlreadyArmed,
        Some(current) => LateArm::Armed {
            node: resolved.node_peer_id.clone(),
            replaced: Some(current.node_peer_id.clone()),
        },
        None => LateArm::Armed { node: resolved.node_peer_id.clone(), replaced: None },
    }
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
    pending: std::rc::Rc<std::cell::RefCell<Vec<PendingSdkAttachment>>>,
    event_log: Option<EventLogWriter>,
    peer_id: String,
    keypair_seed: Vec<u8>,
    label: Option<String>,
    mode: crate::peer_mode::PeerMode,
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
        handlers: vec![],
        opfs_root,
        webrtc,
    };

    let peer_mirror = vec![crate::peers_worker::PeerInfo {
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
                pending.borrow_mut().push(PendingSdkAttachment {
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
                    crate::persistence::delete_peer(&peer_id_for_log);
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
    pending: std::rc::Rc<std::cell::RefCell<Vec<PendingSdkAttachment>>>,
    entry: crate::persistence::PersistedPeerEntry,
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
    peer_mirror: Vec<crate::peers_worker::PeerInfo>,
    label: Option<String>,
    mode: crate::peer_mode::PeerMode,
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
/// "is there persisted browse state to preserve?" signal (deliberately **not**
/// `boot_class.tree_is_durable()`, which misclassifies a fresh IDB boot), and it
/// gates both the cold document read and the overlay re-point.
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
    cfg: crate::session_config::SessionConfig,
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
    restorable: Vec<crate::window_index::WindowIndexEntry>,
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
    crate::persistence::remember_ephemeral_identity(&keypair);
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
        crate::opfs_cleanup::run_at_boot().await;
        // Drop any deleted frontend-idb peer's IndexedDB database now, before it
        // could be reopened (it won't be — it's off the roster), so the delete
        // is race-free.
        crate::idb_cleanup::run_at_boot().await;

        // Set A (`entity_peers`) is now the **key VAULT** (id → keypair) +
        // the cold-boot / pre-migration spawn fallback. The authoritative
        // spawn set is the ROSTER on the always-available main-thread system
        // peer (read after construction below).
        let a_entries = crate::persistence::load_all_peer_entries();
        // BootClass stays keyed on the A/seed signal — NEVER the roster (an
        // empty-but-warm roster would misclassify as cold → clobber). On the
        // IDB arm `had_warm_identity` (system seed already present) decides;
        // on the ephemeral fallback, "did set A hold a Frontend".
        let a_has_frontend = a_entries
            .iter()
            .any(|e| matches!(e.mode, crate::peer_mode::PeerMode::Frontend));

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
        let mut late_slot: Option<std::sync::Arc<crate::late_establish::LateEstablisher>> = None;
        let mut webrtc_seed: Option<[u8; 32]> = None;
        let (mut peer_manager, idb_active, had_warm_identity) = if use_idb {
            let (seed, was_persisted) = crate::persistence::system_seed();
            let keypair = entity_crypto::Keypair::from_seed(seed);
            // MIGRATION INVARIANT (MAP §8, danger site #1 — the scariest one):
            // the seed→peer-id derivation names the IndexedDB database below.
            // Changing how `Keypair::from_seed(..).peer_id()` derives the id
            // renames `entity-peer-{id}` and ORPHANS every user's durable tree
            // (the BUG-A class). Never change identity derivation without a
            // data migration that re-keys the old database.
            let db_name = crate::peers::idb_name(&keypair.peer_id().to_string());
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
            let late = std::sync::Arc::new(crate::late_establish::LateEstablisher::new());
            if let Some((node, inner)) = build_direct_webrtc_establisher(seed, &self_peer_id) {
                late.arm(&node, inner);
            }
            let armed_at_boot = late.is_armed();
            let seam: std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish> =
                late.clone();
            match Peers::new_direct_idb_with_establish(keypair, &db_name, Some(seam)).await {
                Ok(mut pm) => {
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
                    (pm, true, was_persisted)
                }
                Err(e) => {
                    tracing::warn!(
                        error = ?e,
                        "IDB-backed primary unavailable; falling back to ephemeral \
                         in-memory primary"
                    );
                    (ephemeral_primary(), false, false)
                }
            }
        } else {
            (ephemeral_primary(), false, false)
        };

        let boot_class = crate::boot::BootClass::classify(
            if idb_active { had_warm_identity } else { a_has_frontend },
            idb_active,
        );

        // THE FLIP (Brick 4): spawn the data peers from the system peer's
        // ROSTER (the authority for *which* peers exist), joining each id to
        // its keypair in the vault (set A). On a durable IDB arm the roster is
        // read awaited (its bodies are on disk after a boot). Fall back to
        // set A directly when the roster isn't usable (ephemeral arm, or a
        // cold / not-yet-migrated profile whose roster is still empty — the
        // backfill in `boot_load` populates it for next boot). A roster entry
        // with no vault key is a failed/orphan identity: skipped + logged loud
        // (surfaced as a "stopped" row by the Peers window), never spawned.
        let spawn_entries: Vec<crate::persistence::PersistedPeerEntry> = {
            // ⛔ Awaited (B-161): since core step 5 (e) the roster bodies are on
            // disk after a boot, and a synchronous read skipped every one not
            // read yet — each then looked vault-only and was re-shadowed below
            // with the VAULT's mode over the roster's.
            let roster = if idb_active {
                crate::roster::read_roster_async(&peer_manager).await
            } else {
                Vec::new()
            };
            if roster.is_empty() {
                a_entries
            } else {
                let sys = peer_manager.system_peer_id().to_string();
                let mut vault: std::collections::HashMap<String, crate::persistence::PersistedPeerEntry> =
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
                    let handle = peer_manager.writer_handle();
                    for (_id, entry) in vault {
                        let pid = entry.persisted.keypair.peer_id().to_string();
                        if let Some(h) = handle.as_ref() {
                            crate::roster::put_entry(
                                h,
                                &sys,
                                &crate::roster::RosterEntry {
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
        let pending: std::rc::Rc<std::cell::RefCell<Vec<PendingSdkAttachment>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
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
        app.late_establisher = late_slot;
        app.webrtc_seed = webrtc_seed;
        // Direct arm: the system-peer tree is durable iff the IDB store came up.
        let plan = app.boot_load(boot_class, idb_active).await;
        (app, idb_active, plan)
    }

    /// Worker-mode WASM constructor. Spawns the worker, awaits Ready,
    /// wraps as `Peers::Worker`, hands off to the common builder.
    /// Skips Direct-only init (ingest, event bridges); writers/signal
    /// become no-op stubs in Worker mode.
    #[cfg(target_arch = "wasm32")]
    pub async fn new_wasm_worker() -> Result<(Self, BootPlan), wasm_bindgen::JsValue> {
        use entity_wasm_worker_protocol::{InitParams, PersistedPeer as WirePersistedPeer};
        use entity_wasm_worker_proxy::WorkerProxy;

        // Drain any pending OPFS tombstones before any worker spawn —
        // post-spawn the sync access handles would block removeEntry.
        crate::opfs_cleanup::run_at_boot().await;
        // Drop any deleted frontend-idb peer's IndexedDB database now, before it
        // could be reopened (it won't be — it's off the roster), so the delete
        // is race-free.
        crate::idb_cleanup::run_at_boot().await;

        // Stage 2C: load all entries, partition by mode. Frontend-mode
        // peers go into the boot worker's SDK (primary + additional).
        // Backend* peers each get their own worker, spawned post-build.
        let entries = crate::persistence::load_all_peer_entries();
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
        // BootClass computed ONCE, BEFORE the cold-boot keypair generate
        // below (reframe §2.2). Worker arm = durable tree (OPFS journal
        // replayed before Ready), so a returning identity is warm-durable
        // and its persisted state must never be clobbered.
        let boot_class = crate::boot::BootClass::classify(!frontend.is_empty(), true);
        if frontend.is_empty() {
            // First launch on a fresh profile (no localStorage). Direct
            // mode's `PeerManager::new()` auto-generates a primary
            // keypair; mirror that here so worker mode boots cleanly on
            // first run instead of failing.
            let keypair = entity_crypto::Keypair::generate();
            let peer_id = keypair.peer_id().to_string();
            crate::persistence::save_peer_with_mode(
                &peer_id,
                &keypair,
                None,
                crate::peer_mode::PeerMode::Frontend,
            );
            tracing::info!(peer_id = %peer_id, "worker bootstrap: generated and persisted fresh primary peer");
            frontend.push(crate::persistence::PersistedPeerEntry {
                persisted: entity_sdk::PersistedPeer {
                    keypair,
                    label: None,
                    sqlite_path: None,
                },
                mode: crate::peer_mode::PeerMode::Frontend,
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
        let pending: std::rc::Rc<std::cell::RefCell<Vec<PendingSdkAttachment>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        for entry in backend {
            respawn_persisted_backend_peer_into(pending.clone(), entry);
        }

        // Build the peer-info mirror used by main-thread palette /
        // peer-selector reads. Mirrors what the worker's SDK will hold
        // after Init.
        let mut peer_mirror = vec![crate::peers_worker::PeerInfo {
            peer_id: primary.keypair.peer_id().to_string(),
            metadata: entity_sdk::PeerMetadata {
                label: primary.label.clone(),
                persisted: true,
                ..entity_sdk::PeerMetadata::default()
            },
            local: true,
        }];
        for p in &persisted {
            peer_mirror.push(crate::peers_worker::PeerInfo {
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
        let primary_webrtc_enabled = crate::session_config::webrtc_install_primary(
            webrtc.is_some(),
            crate::session_config::webrtc_enable_from_query(&webrtc_url_query()),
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
            handlers: vec![],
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
            let missing = crate::session_config::webrtc_install_shortfall(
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

        let store = crate::peers_worker::WorkerPeerStore::new(proxy, primary_peer_id, peer_mirror);
        let peers = Peers::new_worker(store);
        let mut app = Self::build_wasm_app_with_boot_control(peers, pending, Some(port_main));
        // Worker arm: the OPFS journal is flush-on-write durable, always.
        let plan = app.boot_load(boot_class, true).await;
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
        peer_manager: Peers,
        pending_sdk_attachments: std::rc::Rc<std::cell::RefCell<Vec<PendingSdkAttachment>>>,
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
        peer_manager: Peers,
        pending_sdk_attachments: std::rc::Rc<std::cell::RefCell<Vec<PendingSdkAttachment>>>,
        boot_control_port: Option<web_sys::MessagePort>,
    ) -> Self {
        // Seed the system peer's knowledge base with the embedded docs.
        // Mode-aware: Direct does sync in-process L0 puts; Worker does
        // fingerprint-gated fire-and-forget dispatch_write. Runs in
        // both modes so the browser/mobile (Worker) build shows docs,
        // not just Tauri (Direct).
        crate::views::knowledge_base::ingest::ingest_embedded_docs(&peer_manager);

        let mut window_manager = WindowManager::new();
        // Single source of the roster (drift-guarded) — the settings
        // startup-surface control reads the same list via
        // `window_registry::standard_window_type_meta`.
        for window_type in crate::window_registry::standard_window_types() {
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
        let repaint_fn: crate::window::RepaintFn = std::rc::Rc::new(|| {});

        let dom = crate::dom::DomRenderer::new(repaint_fn);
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

        let pending_backend_peers = Arc::new(std::sync::Mutex::new(Vec::new()));
        let system_backend_connect =
            Arc::new(std::sync::Mutex::new(SystemBackendConnect::default()));
        let event_log_writer = EventLogWriter::new(&peer_manager);
        // Sprint #4: route uncaught browser-level errors / unhandled rejections
        // into the in-app Event Log so production failures are visible, not
        // lost to the console. Modest scope — main-thread error/rejection only.
        crate::diagnostics::install_main_thread(event_log_writer.clone());
        let connections_writer = ConnectionsWriter::new(&peer_manager);
        let backend_auth_writer = crate::backend_auth::BackendAuthWriter::new(&peer_manager);
        let dial_markers = crate::dial_markers::DialMarkers::new();
        let connect_attempt = crate::connect_attempt::ConnectAttempt::new();
        let offer_attempt = crate::offer_attempt::OfferAttempt::new();
        let pull_attempt = crate::pull_attempt::PullAttempt::new();
        let mut peer_registry = PeerRegistry::new(&peer_manager);
        // Seed the roster from boot peers (primary + any persisted)
        // so the registry is populated before the first frame.
        peer_registry.sync(&peer_manager);
        // User-theme registry: subscribe the themes prefix now (Worker arm:
        // the observe is what feeds the cache mirror) — the watch starts
        // dirty, so the first frame's sync performs the boot load.
        let user_themes = crate::user_themes::UserThemes::new(&peer_manager);
        let share_sync = {
            let pid = peer_manager.system_peer_id().to_string();
            crate::share::ShareSync::new(&peer_manager, &pid)
        };
        let files_handler = std::rc::Rc::new(std::cell::RefCell::new(None));
        if let Some(crate::writer_handle::WriterHandle::Direct(ctx)) =
            peer_manager.writer_handle_for(peer_manager.system_peer_id())
        {
            let (slot, pid) = (files_handler.clone(), peer_manager.system_peer_id().to_string());
            wasm_bindgen_futures::spawn_local(async move {
                match crate::person_files::handler::install_on(&ctx, &pid).await {
                    Ok(handle) => *slot.borrow_mut() = Some(handle),
                    Err(e) => tracing::warn!(error = %e, "files: the handler did not register — shared folders serve no bytes"),
                }
            });
        }
        let kept_take_back = {
            let pid = peer_manager.system_peer_id().to_string();
            crate::kept_files::TakeBack::new(&peer_manager, &pid)
        };
        let kept_sync = {
            let pid = peer_manager.system_peer_id().to_string();
            crate::folder_sync::KeptSync::new(&peer_manager, &pid)
        };
        // Subscribe the backend-auth prefix at boot, so the pending count is
        // readable before any window asks for it (`B-107` step 3, `D27`).
        let device_auth = crate::device_authorizations::PendingDevices::new(&peer_manager);
        let connectors = crate::connectors::ConnectorRegistry::new(&peer_manager);
        // Capture what this session booted with, BEFORE any frame can run —
        // `ConnectorRegistry::sync` rewrites the mirror from the tree on its
        // first dirty frame, so asking later would read the live selection and
        // the two sides of the comparison would be the same value by
        // construction (a notice that can never fire).
        #[cfg(target_arch = "wasm32")]
        // One call that both returns and records — `readiness::collect` reads
        // the recorded half, and a second resolve taken later would be "what a
        // reload would use", not "what we booted with".
        let webrtc_booted = crate::connectors::capture_booted(&webrtc_url_query());

        // If running in Tauri, fetch persisted backend peers so they
        // appear in the Peers window on startup (as stopped).
        if crate::tauri_ipc::is_tauri() {
            let pending = pending_backend_peers.clone();
            let log = event_log_writer.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::tauri_ipc::list_backend_peers().await {
                    Ok(peers) => {
                        tracing::info!(count = peers.len(), "loaded persisted backend peers");
                        if let Ok(mut q) = pending.lock() {
                            q.extend(peers);
                        }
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
            let log = event_log_writer.clone();
            let manager_pid = peer_manager.system_peer_id().to_string();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::tauri_ipc::ensure_system_backend(&manager_pid).await {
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
                        if let Ok(mut q) = pending.lock() {
                            q.push(info.clone());
                        }
                        if let Ok(mut c) = connect.lock() {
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
        let status_closures = crate::window::new_closure_vec();
        let mut site_overlay = None;
        if let Some(ref dom) = dom {
            crate::dom::util::wire_site_toggle(
                dom.action_sink(),
                dom.repaint_handle(),
                &status_closures,
            );
            site_overlay = Some(crate::dom::site_overlay::SiteOverlay::new(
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
                if let Some(entry) = crate::access_log_store::dispatch_to_entry(&actor_for_cb, fact) {
                    crate::access_log_store::global().record(entry);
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
        if crate::tauri_ipc::is_tauri() {
            wasm_bindgen_futures::spawn_local(async move {
                let mut cursor = 0u64;
                loop {
                    if let Ok(tail) = crate::tauri_ipc::backend_access_log_tail(cursor).await {
                        cursor = tail.cursor;
                        for r in tail.records {
                            let (target_peer, handler) =
                                crate::access_log_store::parse_target(&r.target_uri);
                            crate::access_log_store::global().record(
                                crate::access_log_store::AccessEntry {
                                    direction: crate::access_log_store::AccessDirection::Inbound,
                                    actor: r.caller,
                                    target_peer,
                                    handler,
                                    operation: r.operation,
                                    resource: None,
                                    outcome: crate::access_log_store::classify(r.status),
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
            event_log_writer,
            connections_writer,
            backend_auth_writer,
            dial_markers,
            connect_attempt,
            offer_attempt,
            pull_attempt,
            peer_registry,
            user_themes,
            share_sync,
            _files_handler: files_handler,
            kept_take_back,
            kept_sync,
            device_auth,
            save_watch: Default::default(),
            connectors,
            #[cfg(target_arch = "wasm32")]
            webrtc_applied: webrtc_booted,
            // Filled by `new_wasm` right after this returns — the slot is built
            // in the same breath as the peer it is installed on, and threading
            // it through two builder signatures that no other caller needs would
            // buy nothing. The Worker arm leaves both `None`: there the worker
            // host installs the establisher from `InitParams`, so there is no
            // main-thread slot to arm and `decide_late_arm` answers `NoSlot`.
            #[cfg(target_arch = "wasm32")]
            late_establisher: None,
            #[cfg(target_arch = "wasm32")]
            webrtc_seed: None,
            #[cfg(target_arch = "wasm32")]
            url_rendezvous_adopted: false,
            access_log_sink,
            dom,
            pending_backend_peers,
            system_backend_connect,
            pending_sdk_attachments,
            pending_idb_peers: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            engine_state: std::collections::HashMap::new(),
            maintained_peers: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            xworker_broker,
            boot_control_port: stashed_boot_port,
            status_closures,
            last_site_state: None,
            site_overlay,
            maximized_window: None,
            window_index_witness: None,
            app_settings_watch: crate::window_watch::WindowWatch::new(),
            site_deeplink_active: false,
            // Read the escape hatch synchronously at boot so it's honored from
            // the first frame (a locked deployment must be recoverable even if
            // boot_load is slow / the home is unreachable).
            chrome_override: chrome_override(),
            // Safe default: refuse creation until boot_load proves durability.
            // The window between construction and boot_load (no rAF frame runs
            // yet, so no create action can fire) makes this purely defensive.
            can_persist: false,
            last_status_text: None,
            // Taken once, here, so the gauges have history from the first
            // second rather than from whenever somebody first looked. The
            // settings toggle drops and re-takes it (`sync_status_gauge_hold`);
            // it is taken at construction because the tree is not readable yet
            // and ON is the default, so a profile that switched it off spends
            // at most one second of sampling before the first read.
            status_gauge_hold: Some(crate::monitor::sampler::hold()),
            status_app_order: Vec::new(),
            status_settings_checked_ms: 0.0,
        }
    }

    /// The owned, awaited boot-load step (reframe §2.4). Runs after the
    /// synchronous builder constructs `Self` and **before** `main.rs` arms
    /// the rAF loop, so every boot seed is durable and sequenced rather than
    /// a fire-and-forget write racing the first frame — the root cause of
    /// the Phase-21 race and the clobber bug (they are the same disease:
    /// boot was unowned).
    ///
    /// Sequence:
    ///   1. Resolve the [`SessionConfig`](crate::session_config) spine against
    ///      the **durable** tree: preserve the persisted config (`profile` /
    ///      `boot_surface` / `home_site` / posture — the clobber-safe part) and
    ///      derive the runtime surface (`active`) from `boot_surface`, then
    ///      write it awaited + cache-reflected. Boot lands per config,
    ///      deterministically.
    ///   2. If a remote-fixture origin is requested (e2e / showcase only),
    ///      seed it durably via `put_if_absent` and **await** it before
    ///      navigating the overlay, so the overlay's first resolve reads a
    ///      populated origin instead of racing the write.
    ///
    /// The ordering is load-bearing on the Worker arm: step 1's durable `get`
    /// runs first, and its `.await` is the executor yield that lets the
    /// overlay's already-queued `observe` tasks register their subscriptions —
    /// so the subsequent `put_and_wait`s' cache reflection is honored
    /// (`covered`) rather than silently skipped.
    #[cfg(target_arch = "wasm32")]
    /// `durable_substrate`: whether the system peer's tree persists across a
    /// reload THIS session (Worker+OPFS = always true; Direct = `idb_active`;
    /// ephemeral / multi-tab-secondary = false). This is NOT
    /// `boot_class.tree_is_durable()` — that is true only for `WarmDurable`
    /// (a *returning* durable boot), whereas a fresh durable boot is `Cold`.
    /// The roster backfill/reconcile need "is the substrate durable", which
    /// `BootClass` loses on a cold boot (durable + ephemeral first-boots both
    /// classify `Cold`), so the caller threads the real bit here.
    ///
    /// **Returns the [`BootPlan`] phase 2 needs.** The caller decides *when* to
    /// run phase 2 — spawned after the frame loop goes live (the shipped order)
    /// or inline before it (`?boot=inline`, the control and the escape hatch).
    /// See [`EntityApp::boot_phase2`].
    async fn boot_load(
        &mut self,
        boot_class: crate::boot::BootClass,
        durable_substrate: bool,
    ) -> BootPlan {
        // 1a durability gate (MAP §10): record whether this tab can durably
        // save, so `CreatePeerWithMode` can refuse on an ephemeral/secondary
        // primary instead of writing a peer whose tree evaporates on reload.
        // This is the same bit that gates the roster backfill below — one
        // authoritative durability signal, set before the rAF loop arms.
        self.can_persist = durable_substrate;

        // Generous: a Worker-arm seed is two round-trips (durable get, then
        // put + cache poll). Boot is one-shot, off the per-frame path.
        const SEED_TIMEOUT_MS: u32 = 5_000;
        let primary_pid = self.peer_manager.primary_peer_id().to_string();
        // The session/startup config is GLOBAL → it lives on the **system
        // peer** (handoff §4.2), reached through the single accessor so the
        // future system/primary split is a pure change. Today system == primary.
        let system_pid = self.peer_manager.system_peer_id().to_string();
        tracing::info!(
            boot_class = boot_class.label(),
            cold = boot_class.is_cold(),
            durable_tree = boot_class.tree_is_durable(),
            primary = %primary_pid,
            system = %system_pid,
            "boot_load: begin"
        );

        // (0) One-time roster backfill (Brick 3): shadow the durable spawn-list
        // (set A, localStorage `entity_peers`) into the authoritative roster on
        // the system peer, keyed on each peer's seed-DERIVED id (BUG-A
        // invariant). The ONE sanctioned bulk write of the roster (model
        // invariant 2); steady-state is per-op dual-write only.
        //
        // Gated by (a) `tree_is_durable` — shadowing an ephemeral/secondary-tab
        // roster is pointless and must not set the done-flag (so a later durable
        // boot still backfills), and (b) the localStorage `entity_roster_migrated`
        // flag, NOT a roster tree read (the Worker sync mirror would read the
        // unwatched roster prefix as silently empty → re-backfill every boot).
        // Runs after primary construction, so it captures the cold-boot fresh
        // primary already written to set A during construction (app.rs ~516).
        crate::boot_progress::step("peer roster"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
        let roster_migrated_before = crate::persistence::roster_migration_done(&system_pid);
        if durable_substrate && !roster_migrated_before {
            let entries = crate::persistence::load_all_peer_entries();
            if let Some(handle) = self.peer_manager.writer_handle() {
                for e in &entries {
                    let peer_id = e.persisted.keypair.peer_id().to_string();
                    crate::roster::put_entry(
                        &handle,
                        &system_pid,
                        &crate::roster::RosterEntry {
                            peer_id,
                            mode: e.mode,
                            label: e.persisted.label.clone(),
                        },
                    );
                }
                // Keep before marking done: the roster puts are L0 writes the
                // IDB store queues, so a crash before they land would lose the
                // backfill while the flag wrongly suppresses a retry. Worker/OPFS
                // is flush-on-write (None → treat as kept).
                let flushed = match self.peer_manager.keep_unscoped() {
                    Some(keep) => keep.await.is_ok(),
                    None => true,
                };
                if flushed {
                    crate::persistence::mark_roster_migration_done(&system_pid);
                    tracing::info!(count = entries.len(), "roster backfill: shadowed set A into the roster");
                } else {
                    tracing::warn!(count = entries.len(), "roster backfill: checkpoint failed; will retry next boot");
                }
            }
        }

        // (0b) Reconcile honesty (Brick 3 gate + D13 surface): prove the roster
        // shadow-matches the durable spawn-list (set A). A drift is logged LOUD
        // (silence-is-the-enemy), and the e2e greps this after create/delete.
        // Read via the async L1 path — the sync mirror is Worker-blind for the
        // unwatched roster prefix.
        //
        // Only on a boot where the roster was DURABLY REPLAYED, never the boot
        // that just backfilled it (`roster_migrated_before`): the backfill puts
        // are fire-and-forget on the Worker arm, so an immediate same-boot L1
        // read could race them and report a false DRIFT. After a reload the
        // OPFS/IDB roster is replayed before this runs — no race.
        if durable_substrate && roster_migrated_before {
            let roster = crate::roster::read_roster_async(&self.peer_manager).await;
            let spawn_list = crate::roster::spawn_list_derived();
            let report = crate::roster::reconcile_report(&roster, &spawn_list);
            if report.is_clean() {
                tracing::info!(
                    roster = roster.len(),
                    spawn_list = spawn_list.len(),
                    "roster reconcile: CLEAN (roster shadow-matches set A)"
                );
            } else {
                tracing::warn!(
                    missing = ?report.missing_from_roster,
                    extra = ?report.extra_in_roster,
                    mode_mismatch = ?report.mode_mismatch,
                    "roster reconcile: DRIFT (roster disagrees with set A) — repairing"
                );
                // REPAIR (audit HIGH-2 + review MEDIUM-1): set A is the
                // synchronous truth; the roster lags it across the async write path.
                // Converge the roster toward set A in BOTH directions — symmetric so
                // it works on the Worker arm too (`new_wasm_worker` has no spawn-time
                // self-heal; only the Direct `new_wasm` does):
                //   - `missing_from_roster` (in set A, absent from the roster — a
                //     dropped fire-and-forget Worker roster put, or a cross-session
                //     gap) → RE-SHADOW from set A (labels pulled from the vault).
                //     Safe because set A IS the live-peer floor: anything in it
                //     SHOULD be in the roster. (On the Direct arm these are usually
                //     already healed at spawn time; re-putting is idempotent.)
                //   - `extra_in_roster` (in the roster, gone from set A — a delete
                //     whose async roster-removal lagged) → PRUNE. This is the only
                //     destructive roster op; it is provably safe against live peers
                //     ONLY because both sides key on the seed-DERIVED id
                //     (`keypair.peer_id()`, the BUG-A invariant) — never the stored
                //     `peer_id` field. Any future write path that stores the field id
                //     instead would make this prune drop a live peer; keep them derived.
                // Idempotent; stops a transient drift from festering into permanent
                // DRIFT. Checkpoint-flush on the IDB arm (Worker = flush-on-write).
                if let Some(handle) = self.peer_manager.writer_handle() {
                    if !report.missing_from_roster.is_empty() {
                        let entries = crate::persistence::load_all_peer_entries();
                        let by_id: std::collections::HashMap<String, &crate::persistence::PersistedPeerEntry> =
                            entries
                                .iter()
                                .map(|e| (e.persisted.keypair.peer_id().to_string(), e))
                                .collect();
                        for id in &report.missing_from_roster {
                            if let Some(e) = by_id.get(id) {
                                crate::roster::put_entry(
                                    &handle,
                                    &system_pid,
                                    &crate::roster::RosterEntry {
                                        peer_id: id.clone(),
                                        mode: e.mode,
                                        label: e.persisted.label.clone(),
                                    },
                                );
                            }
                        }
                    }
                    for id in &report.extra_in_roster {
                        crate::roster::remove_entry(&handle, &system_pid, id);
                    }
                    if let Some(keep) = self.peer_manager.keep_unscoped() {
                        let _ = keep.await;
                    }
                    tracing::info!(
                        shadowed = report.missing_from_roster.len(),
                        pruned = report.extra_in_roster.len(),
                        "roster reconcile: repaired toward set A (the live-peer floor)"
                    );
                }
            }
        }

        // (0c) The window index (`window_index.rs`): which windows existed last
        // session, so a re-opened window addresses its OWN persisted state
        // rather than whatever ordinal it happens to draw.
        //
        // **Placed here, not beside its consumer, because it has to precede
        // every spawn** — and the first one (`BootSurface::Window`, step 1) is
        // several hundred lines below inside this same function. A window that
        // spawns before the claims are installed gets a fresh ordinal and reads
        // a stranger's slot, which is the defect this closes; putting the load
        // next to the code that benefits would reintroduce it silently.
        //
        // On the PRIMARY peer, not the system peer: `SpawnWindow` binds a
        // window to the primary by default and `window_state_path` is qualified
        // by the bound peer, so the index and the state it indexes live in the
        // same tree. (Session config sits on the system peer because it is
        // global; this is not.) The two are the same id today.
        //
        // ⭐ **It also feeds the RESTORE** (`restorable` below, consumed at the
        // end of this function). For four years of this module's life the index
        // was read for three things — claims, an id floor, a sweep — and *put
        // the windows back* was not one of them, so a reload came back empty
        // while the record of what had been open sat in the tree, correct and
        // unread (`AUDIT-2026-10-29-b` §4).
        let mut restorable: Vec<crate::window_index::WindowIndexEntry> = Vec::new();
        {
            crate::boot_progress::step("window index"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            let resolution = crate::window_index::resolve_at_boot(
                &self.peer_manager,
                &primary_pid,
                crate::app_paths::APP_ID,
            )
            .await;
            if resolution.outcome.authorizes_sweep() {
                // ⚠ **Only this branch feeds the restore, and that is AP30
                // corollary (a), not caution.** The other branch could not
                // vouch for the index it read — so it claims nothing and
                // deletes nothing, and re-opening windows whose state we cannot
                // vouch for would be the one action in this function that
                // *acts* on an answer we just said we did not get.
                restorable = resolution.index.entries.clone();
                self.window_manager.adopt_index(&resolution.index);
            } else {
                // Claim nothing, delete nothing — but do not hand out an id a
                // persisted slot is sitting on (AP30 corollary (a): a read that
                // could not answer changes nothing, and "changes nothing" has
                // to include "does not renumber the workspace").
                self.window_manager.raise_id_floor(resolution.floor);
            }
            crate::window_index::report(
                &crate::app_paths::window_index_path(crate::app_paths::APP_ID, &primary_pid),
                resolution.outcome,
                self.window_manager.peek_next_id(),
                resolution.swept,
            );
        }

        // (0d) Remembered window heights (`window_size.rs`). Local, one entity,
        // and before any spawn so a restored window opens at its height rather
        // than jumping to it. A read that could not answer installs nothing and
        // writes nothing (AP30 corollary (a)) — the defaults stand.
        {
            let path = crate::app_paths::settings_path(
                crate::app_paths::APP_ID,
                &primary_pid,
                crate::window_size::SIZES_SUFFIX,
            );
            match self.peer_manager.get_entity_async(&primary_pid, &path).await {
                Ok(Some(e)) => match crate::window_size::decode(&e) {
                    Some(map) => {
                        tracing::info!(sizes = map.len(), "window sizes: restored");
                        crate::window_size::install_loaded(map);
                    }
                    None => tracing::warn!(path = %path, "window sizes: unreadable entity, using defaults"),
                },
                Ok(None) => {
                    crate::window_size::install_loaded(Default::default());
                }
                Err(e) => tracing::warn!(error = %e, "window sizes: could not read, using defaults"),
            }
        }

        // (0e) The global settings entity (`settings/ui`, SYSTEM peer): take a
        // standing subscription on it.
        //
        // ⚠⚠ **This is not reactivity — it is the only thing that makes the
        // five SYNCHRONOUS readers of that entity answer on the Worker arm.**
        // `Peers::get_entity` is a real tree read on Direct and a **cache
        // mirror** read on Worker, and the mirror holds only prefixes some
        // `watch_prefix` has primed. The sole subscriber was the Settings
        // *window's* own watch, and no Settings window is open at boot — so
        // `windowing_mode()`, `tile_preset()`, `new_window_at()`,
        // `singleton_windows_enabled()` and `status_gauges_enabled()` all read
        // their DEFAULTS on every Worker boot, and a stored windowing mode
        // reverted on every reload with nothing on screen to say so.
        //
        // **Measured, both arms, Firefox, 2026-10-29**: the `audit-worker-reads`
        // lamp named this exact path, and the product reverted on `?worker=1`
        // while holding on Direct
        // (`docs/plans/AUDIT-2026-10-29-b-WINDOWING-STATE-OWNERSHIP-…` §6).
        //
        // **Here, not beside a consumer, and before the frame loop arms** — the
        // same reason as (0c): the first read happens on the first frame, so a
        // subscription taken later would leave that frame reading a default.
        // The SYSTEM peer, matching every one of those five readers.
        {
            let sys = self.peer_manager.system_peer_id().to_string();
            let path = crate::app_paths::settings_path(
                crate::app_paths::APP_ID,
                &sys,
                crate::views::settings::model::SETTINGS_PATH,
            );
            self.peer_manager
                .watch_prefix(&mut self.app_settings_watch, &sys, path.clone());
            // D13: say what was subscribed, so a boot that silently took no
            // subscription is distinguishable from one that did. Without this
            // line the failure mode above is invisible in a log.
            tracing::info!(path = %path, "app settings: standing subscription registered");
        }

        // (1) The session config spine (§4-A). Two distinct concerns, and
        // getting them apart is the clobber fix:
        //   * CONFIG (`profile` / `boot_surface` / `home_site` / posture) is
        //     durable and must be PRESERVED across a warm boot — re-seeding
        //     the default over a persisted config was the original clobber
        //     bug. We read it from the **durable** tree (L1 `get_entity_async`,
        //     not the cold cache mirror), defaulting only when truly absent.
        //   * the runtime surface (`active`, "is the overlay showing now") is
        //     DERIVED at boot from `boot_surface` — boot lands where the config
        //     says, NOT wherever a previous session's toggle last left it. A
        //     persisted runtime flag driving the next boot is exactly the kind
        //     of incidental, non-deterministic boot the reframe removes. (The
        //     *location* a user left off at persists separately; this is only
        //     the surface.)
        // The write is AWAITED + cache-reflected (`put_and_wait`, covered by
        // the overlay's session-config subscription) so the first
        // `apply_site_mode` reads the correct surface — no boot-write race.
        // The config block yields the four locals phase 2 needs. It was a bare
        // scope before the boot split; making it an expression keeps that
        // scoping (nothing else in phase 1 can see `durable`, `deployment` and
        // friends) while letting the `BootPlan` be built from them below.
        let (cfg_path, cfg, config_was_absent) = {
            crate::boot_progress::step("session config"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            let cfg_path = crate::session_config::state_path(&system_pid);
            let durable = self
                .peer_manager
                .get_entity_async(&system_pid, &cfg_path)
                .await
                .ok()
                .flatten();
            // Whether a durable session config PRE-EXISTED this boot — the
            // honest "is there persisted browse state to preserve?" signal. Used
            // below to decide whether to re-point the overlay at the configured
            // home. Captured BEFORE `durable` is moved into `cfg`. NOTE: this is
            // deliberately NOT `boot_class.tree_is_durable()` — on the IDB arm
            // `boot_class` is unreliable (the multi-tab election's
            // `system_seed_id()` persists the system seed before `new_wasm`
            // measures `was_persisted`, so a fresh boot misclassifies as
            // WarmDurable). The config-presence read is the direct, arm-proof
            // signal — same lesson as the roster backfill's `durable_substrate`.
            let config_was_absent = durable.is_none();
            // Cut 2b: when there's NO durable config, fetch the per-domain
            // deployment config (`/entity-deployment.json`) and apply it over
            // the build default — precedence: persisted > fetched > build-time.
            // A returning user's persisted config always wins, so we only fetch
            // on a fresh deployment. Best-effort: a 404 / unparseable doc
            // returns `None` and the build default stands (D16). `deployment`
            // is also threaded into the origin-registration below.
            // (B3) The read is three-state now. `deployment` stays the
            // `Option<DeploymentConfig>` every consumer below wants, but the
            // OUTCOME is kept beside it — because "no config this boot" is four
            // different situations and the lines that report on it were saying
            // one thing for all of them. `not-heard` in particular is a fact
            // about the network, never about whether the deployment has a
            // document.
            // **Two-phase boot (row 8).** The per-domain deployment document is
            // a NETWORK read, and it is the only thing on this path that can
            // block for a bounded-but-visible stretch. It, and everything that
            // depends on it, now lives in `boot_phase2` — see that function's
            // doc comment for the split and its stated bound. Phase 1 derives
            // the config from what is already durable: a returning profile's
            // persisted config (which always won anyway), or the build-time
            // default. Phase 2 applies the document over it.
            let mut cfg = match durable {
                Some(e) => crate::session_config::SessionConfig::from_entity(&e),
                None => crate::session_config::boot_default(),
            };
            // Retired publishers, loaded BEFORE anything hydrates persisted
            // navigation state. Ordering is the whole contract: a surface that
            // decodes its stored location before this lands would resolve
            // against an empty map and keep the dead peer for the life of that
            // session. See `peer_supersession`.
            crate::boot_progress::step("publisher records"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            crate::peer_supersession::load(&self.peer_manager, &system_pid).await;
            // DERIVE the runtime surface from the durable `boot_surface` — boot
            // lands where config says, not wherever a previous session's toggle
            // last left it. Everything else on the entity (boot_surface,
            // home_site, posture) is PRESERVED — re-seeding a default over a
            // persisted config was the original clobber bug.
            cfg.active = cfg.active_from_boot_surface();
            match self
                .peer_manager
                .put_and_wait(&system_pid, &cfg_path, cfg.to_entity(), SEED_TIMEOUT_MS)
                .await
            {
                Ok(()) => tracing::info!(
                    boot_surface = %cfg.boot_surface.describe(),
                    active = cfg.active,
                    home_site = %cfg.home_site.id,
                    show_toggle = cfg.site_mode.show_toggle,
                    "boot_load: session config resolved (config preserved, surface derived)"
                ),
                Err(e) => tracing::error!(error = %e, "boot_load: session config write failed"),
            }
            // ADOPT THE PERSISTED LOCATION, authoritatively.
            //
            // `SiteOverlay::new` ran ~700 lines above this, synchronously, and
            // its `ContentSiteModel::initialize` read the nav state with the
            // SYNC `get_entity`. On the Worker arm — the arm a `?worker=1`
            // browser defaults to — that answers from the per-prefix cache
            // mirror, which holds only prefixes some `watch_prefix` has primed;
            // the overlay subscribes *after* the read, and **nothing subscribes
            // the overlay's state path at all**. So that read is `None` on every
            // Worker boot, warm or cold, and the overlay opened on the build
            // default with the user's real location sitting in the tree unread.
            // Measured with the `audit-worker-reads` lamp
            // (`docs/plans/AUDIT-WORKER-ARM-NAVIGATION-2026-08-30.md` §7).
            //
            // The rule is not new — it is the one stated 300 lines up for this
            // very config (*"we read it from the durable tree (L1
            // `get_entity_async`, not the cold cache mirror)"*) and in
            // `tree_children_async`'s doc comment for listings. The nav state
            // never got it.
            //
            // Placement is load-bearing, both ends:
            //   * AFTER the `put_and_wait` above, so the config this reads is
            //     the final one and the default it derives is the deployment's
            //     home rather than the build default;
            //   * BEFORE the `config_was_absent || adopted_identity` re-point
            //     below, so that branch decides against the real location and
            //     its `navigate` — which bumps `nav_generation` — wins over
            //     anything this adopted.
            // It is unconditional on purpose: a local-home profile persists a
            // location exactly like a remote-home one (AP36 — put the guard on
            // the decision, never on the acquisition).
            if let Some(overlay) = self.site_overlay.as_ref() {
                // Five outcomes, one field — `adopted` alone would have said
                // the same thing for "we restored your location" and "you have
                // never had one", which is the conflation this whole thread has
                // been about. `unheard` in particular is the one an incident is
                // debugged from: it means the location on screen is a default
                // standing in for a value we could not read, not a default
                // because there is nothing to read.
                let outcome = overlay.hydrate_durable(&self.peer_manager).await;
                tracing::info!(
                    location = outcome.label(),
                    "boot_load: overlay location resolved against the durable tree"
                );
            }
            // Keep the pre-peer fast-paint kill switch (localStorage mirror, cut
            // 2c) in sync with the durable config. The mirror is what `start()`
            // reads BEFORE the peer exists; refreshing it here self-heals it for
            // the next boot from whatever the persisted config now says (the
            // settings toggle also writes it immediately for this-reload effect).
            crate::boot_fast_paint::write_enabled_mirror(cfg.fast_paint);

            // Same move for the §6a resolver ceiling: mirror the durable value
            // where a resolution can read it. The shell's `name` verb runs in a
            // `spawn_task` holding no config, and a ceiling that applies only
            // where a handle happened to be threaded is the half-reachable-gate
            // shape. Set from the RESOLVED config, so a deployment's value and a
            // returning profile's persisted one land identically.
            crate::session_config::set_active_resolver_ceiling(cfg.name_resolver_max_ttl_ms);

            // And the §7.4 registry pin, by the same mechanism and for the same
            // reason. Setting it from the RESOLVED config is the load-bearing
            // half: a warm boot never re-fetches `/entity-deployment.json`, so a
            // pin installed at fetch time would be present on a cold boot and
            // absent on every one after it — a default that works once [AP22].
            crate::session_config::set_active_registry_pin(cfg.name_registry_pin.clone());

            // The USER's pin, restored from its localStorage mirror. It only
            // ever outranks the deployment's — never replaces it — so restoring
            // it here rather than in the seed above keeps the precedence in one
            // place (`session_config::pinned_registry`). A user who pinned a
            // registry and reloaded must not be silently moved back onto the
            // deployment's, which is what a pin scoped to one window did.
            #[cfg(target_arch = "wasm32")]
            crate::session_config::restore_user_registry_pin();

            // **The §4-B surface spawn is NOT here, and that is a finding.** It
            // was, for one run: phase 1 looked like the right home for "what the
            // user is looking at". It is not, and
            // `rekeyed_domain_heals_on_next_boot_window_surface` reds on it —
            // because a spawned window hydrates its persisted location, and on a
            // re-key that location names the RETIRED publisher until phase 2's
            // `peer_supersession::persist` records A→B. The contract is already
            // written down seventy lines up: *"loaded BEFORE anything hydrates
            // persisted navigation state ... a surface that decodes its stored
            // location before this lands would resolve against an empty map and
            // keep the dead peer for the life of that session."* Phase 1 loads
            // the records a PREVIOUS boot wrote; the one this boot discovers is
            // phase 2's. So the spawn stays behind the adoption.
            //
            // The overlay survives the same ordering only because it has a
            // re-point (`config_was_absent || adopted_identity`) that a spawned
            // window has no equivalent of.
            (cfg_path, cfg, config_was_absent)
        };

        tracing::info!("boot_load: phase 1 complete (durable config resolved, surface applied)");
        BootPlan {
            system_pid,
            primary_pid,
            cfg_path,
            cfg,
            config_was_absent,
            restorable,
        }
    }

    /// Re-open the windows the previous session had open, from the durable
    /// window index.
    ///
    /// # What was missing, because it is not what it looks like
    ///
    /// The index has been written, read and acted on since it landed — but for
    /// three things only, and *put the windows back* was never one of them:
    /// claims (so a re-opened window addresses its own state), an id floor, and
    /// an exact sweep ([`crate::window_index`]). The record of what had been
    /// open sat in the tree, correct and complete, while a reload came back to
    /// an empty surface. The operator found it: *"my windows and apps and all
    /// just disappear on refreshes … I thought we had some of that persist in
    /// the tree, but apparently we just throw it away."*
    ///
    /// Nothing was thrown away. This is the walk nobody wrote.
    /// (`AUDIT-2026-10-29-b` §4.)
    ///
    /// # Why this needs no new durable shape
    ///
    /// Every piece it stands on already exists and is already gated: the entry
    /// carries `(id, type_name, peer_id)`; [`crate::window::WindowManager::spawn_at`]
    /// makes the re-opened pair **claim its own id**, so `window_state_path`
    /// lands on its own state; and the view hydrates through
    /// [`crate::window_hydration`], which is also what brings a mounted app back
    /// (the `selected` naming it lives on that same per-window entity). **No new
    /// entity, no new path, no new key.** The expensive half — keying durable
    /// identity `(type_name, peer_id)` rather than by `WindowId`, because ids
    /// restart at 1 — was the index's whole point and was already paid for.
    ///
    /// ⛔ **This restores WHICH windows, not WHERE they were.** Desks, parcels
    /// and slot occupancy are renderer-owned and die with the tab (B-37), so a
    /// restored window is placed by the ordinary insertion rule for whatever
    /// mode is in force. That is a deliberate scope line: B-37 needs a bounded
    /// durable shape *and* a visible reset (B-44) before it can ship, and
    /// *which* is coherent without *where* while the reverse cannot exist.
    ///
    /// # The three things it refuses to do
    ///
    /// 1. **Nothing, when the setting is off.** *Fresh slate* is a real choice
    ///    and the index is still written, so turning it back on restores the
    ///    session you had — the preference changes what boot *does*, never what
    ///    is *recorded*.
    /// 2. **Re-open a window whose bound peer this device does not host**, and
    ///    say so where a person can see it. Same predicate and the same sink as
    ///    [`Self::apply_window_surface`]: a window's bound peer is the local
    ///    store it reads, so a peer we do not host has no store here and the
    ///    window could not render in a degraded way. B-22 is the scar — a
    ///    retired peer surviving window-state restore 404'd every site fetch.
    /// 3. **Duplicate a window that is already open.** The startup surface
    ///    spawns first and claims its pair; `find_open` is the same identity
    ///    test singleton windows use.
    #[cfg(target_arch = "wasm32")]
    fn restore_windows(
        &mut self,
        entries: Vec<crate::window_index::WindowIndexEntry>,
        system_pid: &str,
        enabled: bool,
    ) {
        if entries.is_empty() {
            return;
        }
        if !enabled {
            // D13: a boot that deliberately restored nothing must be
            // distinguishable from one where the walk silently did nothing.
            tracing::info!(
                candidates = entries.len(),
                "window restore: skipped — 'restore windows' is off (fresh slate)"
            );
            return;
        }
        let _ = system_pid;
        let hosted = self.peer_manager.peer_ids();
        // Every pair already on screen — the startup surface's, if it spawned.
        let already_open: Vec<(String, String)> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open)
            .map(|w| {
                (
                    crate::window::canonical_window_type(w.view.type_name()).to_string(),
                    w.view.peer_id().to_string(),
                )
            })
            .collect();
        // ⭐ **The decision is `window_index::plan_restore`, not this function.**
        // This half is wasm-only, so anything decided here is unreachable from
        // `make test` and would report green without running (AP61). What is
        // left here is execution: spawn, log, and surface the refusal.
        let plan = crate::window_index::plan_restore(crate::window_index::RestoreAsk {
            entries: &entries,
            enabled,
            hosted: &hosted,
            already_open: &already_open,
        });
        let mut restored = 0usize;
        let mut skipped_open = 0usize;
        let mut refused_unhosted: Vec<String> = Vec::new();
        for action in &plan {
            match action {
                crate::window_index::RestoreAction::SkipAlreadyOpen { .. } => skipped_open += 1,
                crate::window_index::RestoreAction::RefuseUnhosted { type_name } => {
                    refused_unhosted.push(type_name.clone())
                }
                crate::window_index::RestoreAction::Reopen {
                    recorded_id,
                    type_name,
                    peer_id,
                } => {
                    match self
                        .window_manager
                        .spawn_at(type_name, peer_id, None, &self.peer_manager)
                    {
                        Some(id) => {
                            restored += 1;
                            tracing::info!(
                                window_type = %type_name,
                                peer_id = %peer_id,
                                recorded_id = recorded_id,
                                window_id = id,
                                "window restore: re-opened"
                            );
                        }
                        None => tracing::warn!(
                            window_type = %type_name,
                            "window restore: unknown window type in the index; skipping"
                        ),
                    }
                }
            }
        }
        if !refused_unhosted.is_empty() {
            // Say it where the user can see it, not only in a log — the
            // `apply_window_surface` lesson verbatim: a surface the user had
            // open was dropped, and a silent drop is indistinguishable from a
            // preference that never saved. The Event Log is this codebase's
            // in-app sink for that and is tree-backed, so the record outlives
            // the boot that produced it.
            let detail = format!(
                "{n} window(s) from your last session were not re-opened: {types}. They were \
                 bound to a peer this device does not host, so there is no local store for \
                 them to read.", // i18n-ignore — diagnostics sink, per the four `diagnostics::note` calls that share this marker
                n = refused_unhosted.len(),
                types = refused_unhosted.join(", "),
            );
            tracing::warn!(
                count = refused_unhosted.len(),
                types = ?refused_unhosted,
                "window restore: refused — bound peer not hosted on this device"
            );
            crate::diagnostics::note(detail);
        }
        tracing::info!(
            restored,
            skipped_already_open = skipped_open,
            refused_unhosted = refused_unhosted.len(),
            candidates = entries.len(),
            "window restore: complete"
        );
    }

    /// Whether boot re-opens the previous session's windows (`settings/ui`,
    /// system peer). **Defaults to ON** — the operator set the default with the
    /// option: *"maybe that's a setting too, maybe defaults it's on, but if a
    /// user just wants to every time they come, they get a fresh clean slate,
    /// that's an option as well."*
    ///
    /// Read through the same entity as [`Self::windowing_mode`], which is why
    /// the standing subscription at boot step (0e) is a prerequisite rather
    /// than a nicety: without it this read answers `None` on the Worker arm and
    /// the default is what you get whatever you chose.
    ///
    /// ⛔ **Awaited** (`B-171`): since core step 5 (e) the settings body is on
    /// disk after a boot, and a synchronous read answered *loading*, which
    /// `unwrap_or(true)` took for *restore on* — windows the person chose not
    /// to restore came back about one boot in eight on Direct (measured,
    /// d3de497c). This read loads, on both arms.
    #[cfg(target_arch = "wasm32")]
    async fn restore_windows_enabled(&self) -> bool {
        let sys = self.peer_manager.system_peer_id().to_string();
        let path = crate::app_paths::settings_path(
            crate::app_paths::APP_ID,
            &sys,
            crate::views::settings::model::SETTINGS_PATH,
        );
        let read = self.peer_manager.get_entity_async(&sys, &path).await;
        tracing::info!(
            answer = match &read {
                Ok(Some(_)) => "read",
                Ok(None) => "absent",
                Err(_) => "unreadable",
            },
            "window restore: preference read"
        );
        match read {
            Ok(Some(e)) => crate::views::settings::model::SettingsState::from_entity(&e).restore_windows,
            // Nothing chosen: the default, which is on.
            Ok(None) => true,
            Err(e) => {
                tracing::warn!(error = %e, "window restore: the preference could not be read; restoring, the default");
                true
            }
        }
    }

    /// Apply a [`BootSurface::Window`] surface: spawn the window on its peer and
    /// promote it to the full-viewport surface. Extracted from `boot_load` when
    /// the boot split landed, because **both phases may apply a surface** — phase
    /// 1 from the durable config, phase 2 if the deployment document declares a
    /// different one — and two copies of this branch is how the two would drift.
    ///
    /// A non-`Window` surface is a no-op here: the overlay's visibility is
    /// derived from the persisted config (`active_from_boot_surface`) and
    /// propagates through the config write, not through this call.
    #[cfg(target_arch = "wasm32")]
    fn apply_window_surface(
        &mut self,
        effective_surface: &crate::session_config::BootSurface,
        system_pid: &str,
    ) {
        if let crate::session_config::BootSurface::Window { peer_id, window_type, target } =
            &effective_surface
        {
            // Resolve the bound peer: empty `peer_id` = the system peer
            // (presets/overrides can't bake a runtime id). Then VALIDATE that
            // this device HOSTS it — a config can reference a peer that was
            // since deleted (the delete path self-heals the config, but this is
            // the boot-time backstop, handoff §4 reactive self-heal). Not
            // hosted → fall back to chrome, loudly, rather than spawn into the
            // void.
            //
            // ⚠ **This message used to say "targets a peer that no longer
            // exists", and that was false in the case it actually fired on.**
            // The predicate is `peer_ids()` — peers this device HOSTS — so it is
            // also unsatisfiable for a peer that is perfectly alive somewhere
            // else, which is what `set_boot_kind` was writing into the slot
            // (B-19). The same boot logged that very peer as `home_peer` with
            // outcome `Unchanged`, so "no longer exists" was a claim about local
            // hosting dressed as a claim about the peer. Say what is checked.
            let bound_peer = if peer_id.is_empty() {
                system_pid.to_string()
            } else {
                peer_id.clone()
            };
            if !self.peer_manager.peer_ids().iter().any(|p| p == &bound_peer) {
                // A window's bound peer is the local store it READS. A peer we
                // do not host has no store here, so this is not a surface that
                // could be rendered in a degraded way — chrome is the only
                // honest outcome. What was wrong was doing it silently.
                // `i18n-ignore` matches the established convention for this
                // sink (`watchdog.rs`'s three `diagnostics::note` calls carry
                // the same marker): the Event Log is a diagnostics surface, and
                // its entries are not part of the translated chrome. If that
                // call is ever revisited, all four move together.
                let detail = format!(
                    "Startup surface not applied: the {window_type} window is bound to peer \
                     {bound_peer}, which this device does not host, so it has no local store to \
                     read. Started in the window chrome instead. Settings → Startup can re-point \
                     it at a peer on this device." // i18n-ignore — diagnostics sink
                );
                tracing::warn!(
                    window_type = %window_type,
                    bound_peer = %bound_peer,
                    "boot_load: BootSurface::Window is bound to a peer this device does not \
                     host (deleted, or never local — the slot is a local-store binding, not \
                     an address); falling back to chrome"
                );
                // **And say it where the user can see it.** The fallback was a
                // `tracing::warn!` only, so a surface the user explicitly chose
                // in Settings was discarded with nothing on screen and no way
                // to tell a refusal from a preference that never saved. The
                // Event Log is this codebase's in-app sink for exactly that
                // (`diagnostics`), and it is tree-backed, so the record
                // outlives the boot that produced it.
                crate::diagnostics::note(detail);
            } else {
                // Spawn the window on its peer and promote it to the full-
                // viewport surface via the SAME maximize path used at runtime
                // (step 5) — no parallel host, no new render path. `active`
                // stayed false (a `Window` surface is non-overlay via
                // `active_from_boot_surface`), so the site overlay is off.
                // Window ids are ephemeral → the durable `(peer, type)` is
                // the stable identifier, re-spawned each boot; no extra
                // persistence needed.
                match self.window_manager.spawn_at(
                    window_type,
                    &bound_peer,
                    target.as_ref(),
                    &self.peer_manager,
                ) {
                    Some(id) => {
                        self.maximized_window = Some(id);
                        tracing::info!(
                            window_type = %window_type,
                            bound_peer = %bound_peer,
                            window_id = id,
                            // `bound_peer` is the local store; this is the
                            // publisher. Both, because a deployment that boots
                            // the Feed window at nobody and one that boots it at
                            // a publisher are the same line otherwise.
                            aimed_at = %crate::open_target::write(target.as_ref()),
                            "boot_load: booted into maximized window surface"
                        );
                    }
                    None => tracing::warn!(
                        window_type = %window_type,
                        "boot_load: BootSurface::Window names an unknown window type; \
                         staying in chrome"
                    ),
                }
            }
        }
    }


    /// **Phase 2 of the boot — everything that depends on the per-domain
    /// deployment document** (`/entity-deployment.json`): the routing reconcile,
    /// supersession revalidation, origin registration and the home-site
    /// provision that follows from them.
    ///
    /// # Why it is a separate phase
    ///
    /// `AUDIT-BOOT-PATH-2026-08-27` §4: an application-tier boot step must not be
    /// able to blank the page. The document read is the only NETWORK await on
    /// this path, it is the step that has actually stalled in production, and
    /// it runs **after the frame loop is live** — so a stalled origin costs a
    /// late-arriving config, not a dead app.
    ///
    /// # The cost that was priced here, and why it turned out not to exist
    ///
    /// This function shipped behind `?boot=twophase`, default off, on the belief
    /// that deferring cost a visible flicker: the first frames rendering against
    /// a not-yet-reconciled config, so on a profile with no durable config the
    /// surface changes (chrome → the deployment's site) and the overlay re-points
    /// once the home is known. **That was real, and it was an artifact of taking
    /// the boot surface down at the rAF arm — not of the ordering.** The two are
    /// separate signals now ([`crate::boot_progress`]): the frame loop goes live
    /// early, which is the entire anti-brick property, and the boot surface comes
    /// down when *this* function hands the page over. The user sees the same
    /// single transition they always did. There is no trade left to price, so
    /// this is the default and `?boot=inline` is only a control.
    ///
    /// # The bound this stage does NOT yet close
    ///
    /// The deferred **network** read holds no borrow of the app. The local tree
    /// work after it does — this function takes `&mut self`, so on the deferred
    /// path the rAF loop logs `FRAME SKIP` for its duration (normally
    /// milliseconds; the pathological ceiling is the `SEED_TIMEOUT_MS` seeds).
    /// That is a stutter on a painted page, not a blank one, and it is strictly
    /// better than today's behaviour, where the same window is spent before the
    /// loop exists at all. Removing it entirely means giving the deferred helpers
    /// an owned handle (`DispatchHandle` widened with `get`/`list`) instead of
    /// `&Peers`; that is the next stage and it does not change what the operator
    /// is being asked to look at.
    /// The one NETWORK read on the boot path, lifted out of [`Self::boot_phase2`]
    /// so it can be awaited **holding no borrow of the app**.
    ///
    /// This separation is the entire point of the split and it is not cosmetic:
    /// on the deferred path the frame loop is already running, and a
    /// `RefCell::borrow_mut()` held across this await is the `FRAME SKIP` blank
    /// page that `AUDIT-BOOT-PATH` §4a warns the naive fix reproduces. Awaiting
    /// here, then borrowing to apply the result, is the shape `DispatchHandle`'s
    /// module doc describes.
    ///
    /// **One read serves both branches, and that is today's behaviour, not a
    /// change.** The old inline code had two `read_document()` call sites — a
    /// cold-boot one and a warm-boot one — under conditions (`config_was_absent`
    /// / `deployment.is_none() && !config_was_absent`) that are exhaustive and
    /// mutually exclusive, so exactly one ever fired. The `!config_was_absent`
    /// guard that made that true is documented as costing a second full D23
    /// deadline when it was missing (G1: 3244 ms → 6195 ms); hoisting keeps the
    /// property structurally instead of by a guard someone has to preserve.
    #[cfg(target_arch = "wasm32")]
    pub async fn boot_document_read() -> crate::deployment_config::DocumentRead {
        crate::boot_progress::step("deployment document"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
        crate::deployment_config::read_document().await
    }

    /// **Open what the steps name** — `startup`'s or a link's, already read
    /// by [`crate::open_link::expand`]; `carrier` says which, for the log.
    ///
    /// ⛔ **A window already open is re-aimed, not stacked on** (`SpawnWindow`'s
    /// *an aim is a navigation*): a link stays in the address bar, so a reload
    /// of `?open=app:x` must not add an Apps window per reload. One open window
    /// per `open`, so a link that opens two still gets two.
    #[cfg(target_arch = "wasm32")]
    fn apply_open_links(&mut self, links: Vec<crate::open_link::OpenLink>, system_pid: &str, carrier: &'static str) {
        let mut reusable: Vec<(&'static str, Vec<crate::window::WindowId>)> = Vec::new();
        for link in links {
            match link {
                crate::open_link::OpenLink::Window { window_type, target } => {
                    if !reusable.iter().any(|(t, _)| *t == window_type) {
                        reusable.push((window_type, self.window_manager.open_of(window_type, system_pid)));
                    }
                    let open = reusable
                        .iter_mut()
                        .find(|(t, _)| *t == window_type)
                        .and_then(|(_, ids)| (!ids.is_empty()).then(|| ids.remove(0)));
                    let (id, reused) = match open.and_then(|id| self.window_manager.get_mut(id).map(|w| (id, w))) {
                        Some((id, win)) => {
                            win.view.aim(&target, &self.peer_manager);
                            (Some(id), true)
                        }
                        None => (self.window_manager.spawn_at(window_type, system_pid, Some(&target), &self.peer_manager), false),
                    };
                    tracing::info!(
                        carrier,
                        window_type,
                        aimed_at = %crate::open_target::write(Some(&target)),
                        window_id = ?id,
                        reused,
                        "boot_load: a step opened a window"
                    );
                }
                crate::open_link::OpenLink::Refused { value, why } => {
                    tracing::warn!(carrier, %value, why, "boot_load: a step names nothing this build can open; skipped");
                    crate::diagnostics::note(format!(
                        "A {carrier} step asked to open {value:?}, and nothing was opened for it: {why}." // i18n-ignore — diagnostics sink
                    ));
                }
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn boot_phase2(
        &mut self,
        plan: BootPlan,
        read: crate::deployment_config::DocumentRead,
    ) {
        const SEED_TIMEOUT_MS: u32 = 5_000;
        let BootPlan {
            system_pid,
            primary_pid,
            cfg_path,
            mut cfg,
            config_was_absent,
            restorable,
        } = plan;
        {
            let doc_outcome = read.label();
            let document = read.into_config();
            // The cold-boot arm: no durable config, so the document is the
            // deployment's chance to say what this profile should be. Applied
            // over the build default exactly as it was when this stood inline.
            let mut deployment = if config_was_absent {
                document.clone()
            } else {
                None
            };
            if let Some(dc) = &deployment {
                cfg = dc.apply_to(cfg);
            }
            // (R1) WARM-BOOT ROUTING RECONCILE — **replaces the old (1.2.5)
            // origin reconcile**, which used to sit ~200 lines below this and is
            // gone. Read the whole story before changing this block:
            // `docs/plans/DESIGN-RESILIENCE-RECONCILIATION-AND-ENTITY-DOCTOR.md`
            // §1.1a. Regression gate: `rekeyed_domain_heals_on_next_boot`.
            //
            // The incident (`ecdeos.org`, 2026-08-24): a domain re-keyed onto a
            // new publisher identity. Every returning visitor had persisted the
            // OLD publisher at first contact and never re-read the deployment
            // doc, so every request went to a publisher that no longer
            // publishes — newest WASM, 404s, and it looks like a working app.
            //
            // (1.2.5) was written for exactly this class and could not reach it,
            // for a reason worth stating because it is the general lesson: it
            // re-fetched only when the home peer's origin was **unregistered**,
            // which repairs *the origin for the peer you already have* and can
            // never repair *the peer you have being wrong*. On the incident the
            // first cold boot had registered that origin, so the gate was false
            // and the re-fetch never ran — the narrow gate did not merely fail
            // to help, it PREVENTED the broad path from running. Confirmed on
            // the operator's live profile: the `1978` warn is absent from the
            // boot log while three other `WARN`s printed.
            //
            // So: no gate on origin-presence. When the home is a REMOTE peer, the
            // domain's own doc is re-read and **identity** is compared. It costs
            // one same-origin GET of a ~400-byte document served
            // `max-age=0, must-revalidate` (measured on all four production
            // apexes), and only on the deployed-content-site path — a local or
            // demo home never pays it.
            //
            // What may be adopted is bounded by the trust boundary (design §8):
            // **routing facts only** — who publishes, where their artifacts
            // live, which registry to ask. Posture (`site_mode`, `surface`,
            // `window_type`) is a user preference and is NOT touched, which is
            // the invariant (1.2.5)'s comment got right and is preserved here.
            // Nothing the user holds state in is replaced, which is why this
            // does not wait on the atomic-vs-per-item adoption decision.

            let mut adopted_identity = false;
            // `!config_was_absent` — do not re-ask an origin this boot already
            // asked. When the config was absent the cold path above has ALREADY
            // fetched, and if that yielded `None` the origin is unreachable
            // *right now*; asking again buys nothing and costs another full
            // D23 deadline. Measured: without this the black-hole gate went
            // from 3244 ms to **6195 ms** with three stalled requests instead
            // of two — the suite stayed green and only the printed margin
            // showed it, which is the entire reason that budget prints on
            // success.
            //
            // The repair still lands, one boot later: the next load has a
            // durable config, `config_was_absent` is false, and the
            // `never_established` branch below runs then. That is the same
            // "reload is the universal repair" shape the rest of this design
            // targets, rather than a retry loop inside one boot.
            if deployment.is_none() && !config_was_absent {
                let stale_peer = cfg.home_site.peer_id.clone();
                // **The whole "which home wins" question moved out of this
                // function.** `session_config::decide_home` is the single
                // expression of it, pure and exhaustively gated natively; every
                // hard-won rule that used to be spelled out here — why the
                // signal is the WHOLE build default rather than an empty field,
                // why `peer_id.is_empty()` is a sentinel and not a test, why
                // `id.is_empty()` is dead code that can never fire — lives in
                // its doc comment now, next to the code that obeys it.
                // (B2) **READ the document on every warm boot; ADOPT only what a
                // remote-home profile does not own.** The fetch used to sit
                // inside the `!home_is_local` gate, which conflated two
                // different questions — *may we adopt this profile's home?* and
                // *may we read the domain's document at all?* — and answered
                // both with the first. A profile whose home is LOCAL therefore
                // re-read `/entity-deployment.json` exactly never, which cost it
                // three things it is entitled to and does not own:
                //
                //   1. **Origins.** The registration loop below is inside
                //      `if let Some(dc) = &deployment`, so a local-home profile
                //      never adopted a moved origin — the CDN-move repair landed
                //      for the deployed content-site profiles and for nobody
                //      else. Origins are routing facts about OTHER peers; there
                //      is nothing of this profile's in them.
                //   2. **Supersession revalidation** (F2, below). It runs only
                //      when a document was read this boot, so a local-home
                //      profile's durable retirement records were never
                //      re-examined against their own premise — boot audit B-5,
                //      the same gap from the other end.
                //   3. **Reportability.** `deployment-config: applied |
                //      unreachable | not served` is emitted by `fetch()` itself.
                //      With no fetch there is no line at ANY level, which is why
                //      a devops seat could see nothing and correctly conclude
                //      nothing — the observation that made the two halves of
                //      this incident look inconsistent.
                //
                // **What does NOT change, and it is the whole reason the gate
                // was written this way:** the obvious fix — dropping the
                // `home_is_local` guard outright — is wrong and already rejected
                // on the record. An empty `peer_id` is a documented sentinel for
                // *the system peer* (`set_home_site`, `repair_for_deleted_peer`),
                // so adopting the document's home every boot would overwrite a
                // local-home user's deliberate setting, violating R1's own
                // invariant that routing may be adopted and preferences may not.
                // So the guard moves off the FETCH and onto the ADOPTION, which
                // is where it always belonged.
                //
                // Cost: one same-origin GET of a ~400-byte document, bounded by
                // D23, on warm boots that previously paid nothing. The
                // `!config_was_absent` guard above still prevents the second
                // fetch within one boot — the regression that took G1 from
                // 3244 ms to 6195 ms and that only a budget printing on success
                // caught.
                // The read itself was hoisted to `boot_document_read` (see its
                // doc comment) — it is the same single fetch this line used to
                // make, awaited before any borrow of the app is taken. The
                // branch stays exactly where it was, because *what the document
                // is allowed to do* is decided here and nowhere else.
                deployment = document.clone();
                // **The decision is not made here.** `decide_home` is pure and
                // lives beside the config it reasons about
                // (`session_config::decide_home`), so every combination of
                // provenance × declaration is gated by `make test` on both arms
                // instead of only through a browser — the same split as
                // `pinned_registry`, and for the same reason.
                //
                // What used to stand here was an inline chain over
                // `never_established` / `home_is_local` / `new_peer != stale_peer`,
                // and it carried the defect: `home_is_local` reads *"the user set
                // this"* as *"the user set this to something LOCAL"*, so a user
                // who chose a cached FOREIGN site had it overwritten on the next
                // boot and got a durable supersession record naming their own
                // choice as retired. Gate:
                // `a_home_the_user_chose_is_not_overwritten_by_the_deployments_declaration`.
                //
                // An absent/empty declared peer is a document declining to say,
                // never a statement that this profile's home is wrong — a
                // truncated file must not be able to re-home a working browser.
                let declared = deployment
                    .as_ref()
                    .and_then(|dc| dc.home_site.as_ref().map(|h| h.peer_id.as_str()))
                    .filter(|p| !p.is_empty());
                let decision = crate::session_config::decide_home(&cfg, &system_pid, declared);
                match decision {
                    // **The first contact that failed, run late.** Not a re-key:
                    // nothing was ever adopted, so there is no divergence and no
                    // retired publisher to record. Routing alone is not enough
                    // — it would leave the profile reachable but permanently on
                    // the build-time surface, so a kiosk deployment would boot
                    // into windowed chrome forever. Apply the WHOLE document,
                    // which is what the cold path would have done.
                    //
                    // Applied over the CURRENT config, never over
                    // `boot_default()`: `apply_to` only sets fields the document
                    // actually declares, so anything it is silent about survives.
                    crate::session_config::HomeDecision::FirstContact => {
                        if let Some(dc) = &deployment {
                            tracing::warn!(
                                new_peer = ?declared,
                                "boot_load: this profile never read the deployment \
                                 document — applying it now (a first contact that \
                                 failed, recovered on a later boot)"
                            );
                            cfg = dc.apply_to(cfg);
                            adopted_identity = dc.home_site.is_some();
                        }
                    }
                    // The home came from a deployment and the deployment now
                    // names someone else. This is incident A, and adopting is
                    // correct **because the value was theirs**.
                    crate::session_config::HomeDecision::AdoptDeclared => {
                        if let (Some(dc), Some(new_peer)) = (&deployment, declared) {
                            tracing::warn!(
                                stale_peer = %stale_peer,
                                new_peer = %new_peer,
                                "boot_load: warm boot — the domain now publishes under a \
                                 DIFFERENT identity; adopting the new routing facts \
                                 (posture preserved)"
                            );
                            // The whole `SiteRef`, not just the peer: if the
                            // publisher moved, the domain's declaration of
                            // *which* site is home is the authority, and keeping
                            // a site id from the retired publisher can leave a
                            // dangling home under the new one.
                            if let Some(home) = dc.home_site.clone() {
                                cfg.home_site = home;
                                cfg.home_site_source =
                                    crate::session_config::HomeSource::Deployment;
                            }
                            // NOTE: the pin used to be adopted HERE, and that was
                            // the defect. It is a routing fact, so it is
                            // refreshed by the block below on every boot that
                            // read a document — not only on the boots where the
                            // home peer also happened to move. Two writers of one
                            // value is the drift shape (C15); there is one now.
                            //
                            // Record the supersession DURABLY. This is what
                            // repairs every *other* durable reference to the
                            // retired peer — every window's nav state, the
                            // overlay's, and anything added later — without
                            // enumerating any of them.
                            //
                            // It must be durable because this branch runs
                            // exactly ONCE: the next boot's config already
                            // agrees with the domain, so there is no divergence
                            // left to detect. An in-memory-only record would
                            // repair whatever happened to be open and nothing
                            // else, ever again.
                            crate::peer_supersession::persist(
                                &self.peer_manager,
                                &system_pid,
                                &stale_peer,
                                new_peer,
                            )
                            .await;
                            adopted_identity = true;
                        }
                    }
                    // **The user chose this home. Report, do not obey.**
                    //
                    // A divergence here is a fact about the world worth stating
                    // — the domain publishes as someone else and this profile is
                    // deliberately pointed elsewhere — but it is not a fault and
                    // it is not ours to reconcile. Writing a supersession record
                    // here would name the user's own choice as *retired* and
                    // rewrite every stored reference to it, which is the defect
                    // this arm exists to remove.
                    //
                    // This line is the D13 channel for the whole class, and it
                    // is what the health check reads: without it, "we kept your
                    // choice" and "there was nothing to decide" are the same
                    // silence.
                    crate::session_config::HomeDecision::KeptUserChoice => {
                        tracing::info!(
                            chosen_peer = %stale_peer,
                            declared_peer = ?declared,
                            decision = decision.label(),
                            "boot_load: the domain declares a different publisher, and this \
                             profile's home was chosen by the user — keeping it. Routing \
                             facts are still adopted; the home is not"
                        );
                    }
                    // (B2) The local-home profile. The document was READ — its
                    // origins are adopted below, F2 revalidation has its input,
                    // and `fetch()` has already logged `applied` / `unreachable`
                    // / `not served`. Nothing it declares about the HOME is
                    // touched: that is this profile's own setting, and adopting
                    // it here is the rejected fix, not the fix.
                    crate::session_config::HomeDecision::LocalHome => {
                        tracing::debug!(
                            home_site = %cfg.home_site.id,
                            document = doc_outcome,
                            decision = decision.label(),
                            "boot_load: local home — deployment document read for routing only \
                             (origins, supersession revalidation); the home is this profile's own \
                             and is not adopted from it"
                        );
                    }
                    crate::session_config::HomeDecision::Unchanged => {}
                }
            }
            // REFRESH the remaining deployer-owned ROUTING knobs from the
            // document — every boot that read one, not only the boots where the
            // home peer moved.
            //
            // R1 established *routing facts may be adopted, preferences may not*
            // and then applied it to `home_site` and `origins`, leaving these two
            // behind in different shapes of the same defect (AP36 — the guard
            // answering one question while standing in for another):
            //
            //   * `name_registry_pin` was written inside the `AdoptDeclared` arm
            //     above, so a deployment that ADDED or MOVED its registry pin
            //     reached a returning profile only if the home peer changed in
            //     the same publish. `entitychurchfoundation.org` declares a pin
            //     whose peer differs from its home peer, so this is the deployed
            //     shape, not a hypothetical one.
            //   * `name_resolver_max_ttl_ms` was refreshed on NO warm boot at
            //     all — only by `apply_to` on a cold one — so a deployer
            //     tightening the §6a resolver ceiling reached nobody who had
            //     already booted. That is the knob that protects the consumer
            //     against the registry, which makes it the worse of the two to
            //     leave stale.
            //
            // Same reachability as the origins loop below: gated on *a document
            // was read*, never on what the home did.
            //
            // **Posture IS here now, as of B-21** — `apply_posture_to`, just
            // below. It used to be excluded on the reading that *routing is
            // adopted and preferences are not*, which is design §8's trust
            // boundary and is still right; what was wrong was taking "already
            // visited" as the test for whether a preference was the user's.
            // §4.2's provenance axis is the test, the override mark is how it is
            // recorded, and the census records which side each field is on.
            if let Some(dc) = &deployment {
                // **Say what was read and NOT adopted (B-21).** The census above
                // is deliberate — posture is not routing — but the boot log said
                // nothing about the withheld half, so the only line a deployer
                // had was `deployment-config: applied …`, emitted at FETCH time
                // and meaning *served and parsed*. A deployer who changed
                // `site_mode.show_toggle` and watched it not take had no way to
                // tell "my document is wrong" from "the document is right and
                // this profile will never take it".
                //
                // Self-guarding by construction: `posture_not_adopted` compares
                // DECLARED against EFFECTIVE, so the first-contact arm above —
                // which really does apply the whole document — leaves nothing to
                // report, and a profile that already agrees reports nothing
                // either. No warm/cold branch to keep in sync.
                //
                // WARN, not INFO: on a healthy deployment this is silent, and
                // when it fires it is the single most useful line in a "my
                // deployment setting isn't taking" report. It does **not** mean
                // anything is broken, which is why it says *by design*.
                // **REFRESH POSTURE, per field, on every boot that read a
                // document (B-21).** Posture is publisher-owned (design §4.2);
                // what protects the end user is the OVERRIDE MARK, not the fact
                // that they have visited before. Applied BEFORE the report
                // below, so `posture_not_adopted` names exactly the fields the
                // user actually set — which is what it was always computing
                // (declared vs EFFECTIVE), so it needed no change to stay
                // self-guarding.
                cfg = dc.apply_posture_to(cfg);
                let withheld = dc.posture_not_adopted(&cfg);
                if !withheld.is_empty() {
                    for (field, declared, effective) in &withheld {
                        tracing::warn!(
                            field = %field,
                            declared = %declared,
                            effective = %effective,
                            "boot_load: the document declares this posture field and this \
                             profile will NOT adopt it — the END USER set this field, so \
                             their choice outranks the declaration (every posture field they \
                             did not set has just been refreshed)"
                        );
                    }
                    tracing::warn!(
                        fields = withheld.len(),
                        "boot_load: deployment posture applied EXCEPT these fields, which \
                         carry a user override — tell the user to change them back if the \
                         deployment's value is the one they want"
                    );
                }
                use crate::session_config::{decide_routing_refresh, RoutingRefresh};
                // The pin. `cfg.name_registry_pin` is only ever the DEPLOYMENT's
                // seed — a user's pin lives in the localStorage mirror and wins
                // at every read via `pinned_registry()` — so refreshing this
                // cannot overwrite a user's choice. Guarding it "for safety"
                // would instead freeze the deployment's own value, which is the
                // `put_if_absent` mistake `origins` already paid for.
                let pin_decision = decide_routing_refresh(
                    cfg.name_registry_pin.as_ref(),
                    dc.name_registry_pin.as_ref(),
                );
                if let RoutingRefresh::Adopt(pin) = &pin_decision {
                    tracing::warn!(
                        pin_peer = %pin.peer_id,
                        pin_origin = %pin.origin,
                        was = ?cfg.name_registry_pin.as_ref().map(|p| p.peer_id.clone()),
                        "boot_load: the domain declares a DIFFERENT name-registry pin; \
                         adopting it (the user's own pin, if any, still outranks it)"
                    );
                    cfg.name_registry_pin = Some(pin.clone());
                } else {
                    tracing::debug!(
                        decision = pin_decision.label(),
                        "boot_load: name-registry pin not refreshed"
                    );
                }
                // The §6a resolver ceiling. Deployer-only — there is no surface
                // where a user sets it — so the document is authoritative
                // whenever it speaks, and silence leaves the held value alone.
                let ttl_decision = decide_routing_refresh(
                    cfg.name_resolver_max_ttl_ms.as_ref(),
                    dc.name_resolver_max_ttl_ms.as_ref(),
                );
                if let RoutingRefresh::Adopt(ms) = &ttl_decision {
                    tracing::warn!(
                        max_ttl_ms = %ms,
                        was = ?cfg.name_resolver_max_ttl_ms,
                        "boot_load: the domain declares a DIFFERENT name-resolver TTL \
                         ceiling; adopting it"
                    );
                    cfg.name_resolver_max_ttl_ms = Some(*ms);
                } else {
                    tracing::debug!(
                        decision = ttl_decision.label(),
                        "boot_load: name-resolver TTL ceiling not refreshed"
                    );
                }
            }
            // (F2) REVALIDATE the durable supersession records against the live
            // deployment document, and drop the ones it contradicts.
            //
            // Audit finding F2: a supersession was written durably with no
            // delete path, no listing and no expiry, so a transient bad
            // `/entity-deployment.json` became PERMANENT client state that
            // survived the origin being fixed. Recovery was clear-site-data,
            // which with no export costs the user everything else too — brick
            // matrix cell **#6 at E5**. Re-reading the record's premise on every
            // boot that has a document moves it to **E1: a reload repairs it**.
            //
            // Three things about this block are load-bearing, and all three are
            // the difference between a repair and a new way to lose data:
            //
            // 1. **It runs AFTER the adoption above, never before.** A second
            //    re-key (`A→B` recorded, the domain now publishes `C`) arrives
            //    as a document that agrees with no existing record until
            //    adoption has written `B→C`. Checking first would delete `A→B`,
            //    the record a window still on `A` depends on.
            // 2. **The authority is the DOCUMENT, not `cfg.home_site`.** The
            //    config may hold a persisted value the document never spoke to;
            //    revalidating against ourselves would be circular and would let
            //    a local edit retire a record the domain still stands behind.
            // 3. **No document means no change.** `deployment` is `None` when we
            //    are offline, when the doc declined to name a home peer, or when
            //    D23's deadline expired — and the last of those is *more* likely
            //    since C1 bounded the fetch, not less. A truncated document must
            //    never be able to wipe a valid repair, which is the same rule
            //    the adoption path states as "says nothing" ≠ "says something
            //    different".
            // 4. **The document can now AFFIRM more than its home peer.**
            //    `origins` is a map and a domain may host several publishers
            //    (`hosted_peer_origins` above logs when it does), so judging
            //    every record against the home peer alone deleted correct
            //    records about the others — written on one boot, gone the next,
            //    forever (§1.1f). What widened is the *declared* set, NOT the
            //    routed one: an `origins` entry says "reachable here", which a
            //    retired peer deliberately stays through a re-key transition.
            if let Some(dc) = deployment.as_ref() {
                // Adoption before revalidation — the ordering in note 1, which
                // the declared set is subject to exactly as the inferred home
                // re-key is.
                crate::peer_supersession::adopt_declared(
                    &self.peer_manager,
                    &system_pid,
                    &dc.superseded,
                )
                .await;
                crate::peer_supersession::revalidate(
                    &self.peer_manager,
                    &system_pid,
                    dc.affirmed_home(),
                    &dc.superseded,
                )
                .await;
            } else {
                tracing::debug!(
                    "peer-supersession: no live deployment document this boot — records \
                     left untouched (absence of evidence is not evidence)"
                );
            }
            // **Report the heal, once (D13).** `list_origins` resolves retired
            // publishers on every read and is otherwise completely silent — which
            // is exactly how the 2026-09-05 Apps incident would recur unnoticed:
            // the fault heals, nobody can tell it ever existed, and the next
            // surface that forgets to consume the fact looks identical to one
            // that consumed it. Taken here rather than in `list_origins` because
            // that runs every frame; taken AFTER `revalidate` so it reports the
            // records this boot actually settled on. A boot where nothing moved
            // logs nothing (AP54).
            {
                let (before, after, resolved) = crate::content_site::origins::supersession_effect(
                    &self.peer_manager,
                    &system_pid,
                );
                if !resolved.is_empty() {
                    for (retired, live) in &resolved {
                        tracing::info!(
                            retired = %retired,
                            live = %live,
                            "site-origins: a registered publisher is RETIRED — reads resolve \
                             forward to its successor (the registry row is left in place; the \
                             resolve is read-time, so a corrected document can still drop it)"
                        );
                    }
                    tracing::info!(
                        rows_before = before,
                        rows_after = after,
                        resolved = resolved.len(),
                        "site-origins: supersession applied to the origin registry"
                    );
                }
            }

            // **B-24 — re-point the live surfaces, now that the map has
            // settled.** The asymmetry this closes: the origin registry is
            // re-resolved after a phase-2 adoption (just above) and persisted
            // *navigation* state was not.
            //
            // On the boot that first reads a DECLARED succession, the record
            // does not exist when the overlay decodes its location in phase 1 —
            // `peer_supersession::load` installs what a PREVIOUS boot wrote, and
            // `adopt_declared` writes this one's here. So `hydration_job`'s
            // re-resolve ran against an empty map (correctly reporting
            // `AlreadyResolved`) and `boot_load`'s corrective re-point is gated
            // on `config_was_absent || adopted_identity`, neither of which a
            // declaration that does not move the home sets. Nothing re-pointed
            // the reader and they spent the whole load on a publisher that
            // 404s. The re-key path has no such gap: it moves the home, so
            // `adopted_identity` is true and the re-point fires on its
            // discovering boot.
            //
            // **Ordering: after `revalidate`, not between it and
            // `adopt_declared`.** `revalidate` can DROP a record this boot's
            // document no longer stands behind, so correcting in between would
            // re-point a reader onto a succession that is about to be retracted.
            // Same rule, same reason, as the origin-registry report above being
            // taken after rather than before.
            //
            // **In-memory, with a repaint, and no tree write** — the record
            // stays the single durable statement of the succession, so a later
            // `revalidate` that drops a false one un-does this too.
            {
                let overlay_moved = self
                    .site_overlay
                    .as_ref()
                    .map(|o| o.repoint_if_retired())
                    .unwrap_or(crate::views::content_site::model::Hydration::AlreadyResolved);
                let windows_asked = self.window_manager.repoint_after_supersession();
                // Reported only when something actually moved (AP54): a boot
                // where no publisher was retired is the overwhelming majority
                // and must stay silent, or the line is noise that teaches the
                // next reader to skip it.
                if overlay_moved == crate::views::content_site::model::Hydration::Repointed {
                    tracing::info!(
                        windows_asked,
                        "peer-supersession: the overlay was parked on a publisher this boot \
                         learned was RETIRED, and has been re-pointed at its successor \
                         (declared succession — the record did not exist when the location \
                         was decoded)"
                    );
                }
            }
            // DERIVE the runtime surface from the durable `boot_surface` — boot
            // lands where config says, not wherever a previous session's toggle
            // last left it. Everything else on the entity (boot_surface,
            // home_site, posture) is PRESERVED — re-seeding a default over a
            // persisted config was the original clobber bug.
            cfg.active = cfg.active_from_boot_surface();
            match self
                .peer_manager
                .put_and_wait(&system_pid, &cfg_path, cfg.to_entity(), SEED_TIMEOUT_MS)
                .await
            {
                Ok(()) => tracing::info!(
                    boot_surface = %cfg.boot_surface.describe(),
                    active = cfg.active,
                    home_site = %cfg.home_site.id,
                    show_toggle = cfg.site_mode.show_toggle,
                    "boot_load: session config resolved (config preserved, surface derived)"
                ),
                Err(e) => tracing::error!(error = %e, "boot_load: session config write failed"),
            }
            // Mirror the routing facts where a DEAD app can still be read.
            //
            // The `ecdeos.org` re-key was undiagnosed for days not because the
            // failure was subtle but because nothing could state it: the profile
            // logged `boot_load: complete`, armed its frame loop, installed its
            // watchdog and rendered local content, while every remote path under
            // the retired publisher 404'd. Diagnosing it needs one comparison —
            // who this profile is pointed at, beside who the domain says
            // publishes it — and the second half is a plain GET the L1 recovery
            // console already makes. This is the first half, put somewhere that
            // console can reach: it cannot decode the tree, by design, because it
            // has to work when the peer does not boot.
            //
            // Placed AFTER the supersession revalidation above so the mirror
            // shows the repaired state rather than a snapshot mid-repair, and
            // after `cfg` is final so `home_site` is the adopted value. Nothing
            // branches on it — it exists to be reported, and it is rewritten
            // every boot, which is what keeps it a mirror rather than a second
            // source of truth (AP17/AP30).
            crate::boot_diagnostics::write_routing_mirror(
                &cfg.home_site.peer_id,
                &cfg.home_site.id,
                &crate::peer_supersession::snapshot(),
            );
            // Same move for the §6a resolver ceiling: mirror the durable value
            // where a resolution can read it. The shell's `name` verb runs in a
            // `spawn_task` holding no config, and a ceiling that applies only
            // where a handle happened to be threaded is the half-reachable-gate
            // shape. Set from the RESOLVED config, so a deployment's value and a
            // returning profile's persisted one land identically.
            crate::session_config::set_active_resolver_ceiling(cfg.name_resolver_max_ttl_ms);

            // And the §7.4 registry pin, by the same mechanism and for the same
            // reason. Setting it from the RESOLVED config is the load-bearing
            // half: a warm boot never re-fetches `/entity-deployment.json`, so a
            // pin installed at fetch time would be present on a cold boot and
            // absent on every one after it — a default that works once [AP22].
            crate::session_config::set_active_registry_pin(cfg.name_registry_pin.clone());

            // NOTE: the old "(1.2.5) Warm-boot origin RECONCILE" stood here. It
            // is **retired, not moved** — superseded by the (R1) routing
            // reconcile above, which subsumes it: re-reading the doc whenever the
            // home is remote covers the missing-origin case (1.2.5) was written
            // for *and* the wrong-identity case it structurally could not reach.
            // Deliberately not kept as a sibling — two reconcilers with
            // overlapping triggers is how the first one came to hide the second.

            // (1.3 cut 2b) Register every HTTP origin the per-domain deployment
            // config declares, durably and **authoritatively adopted**
            // (`adopt_deployment_origin` — see below; this used to be
            // `put_if_absent`, and that rationale is retired), under the system
            // peer. This is how a generic bundle on a CDN learns where each
            // hosting peer's published artifacts live — the resolver HTTP-polls
            // these on first browse — without a per-domain WASM rebuild. Covers
            // the home peer's origin too; the `ENTITY_HOME_ORIGIN` env fallback
            // in the home-provision branch below only fires when no deployment
            // config supplied it.
            //
            // **Reachability, stated because it bounds the fix above:** this
            // loop runs only when a document was READ this boot. A warm boot
            // whose home is LOCAL never re-reads one (the `!home_is_local` gate
            // on the R1 re-fetch), so a local-home profile never adopts a moved
            // origin. That is map-B2, and until it lands the CDN-move repair
            // covers the deployed content-site profiles and not the rest.
            if let Some(dc) = &deployment {
                // Four of these at a 5 s seed timeout each is the bulk of the
                // bounded worst case the boot audit measures (§2).
                crate::boot_progress::step("content origins"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
                // Collect the resolved (peer, origin) pairs as we register them,
                // to hand to the site-discovery warm-up below — sourced here
                // rather than read back via `list_origins` because the Worker-arm
                // cache mirror isn't seeded for the freshly-written registry
                // prefix yet at boot (`feedback_worker_cache_get_needs_subscription`).
                let mut warm_targets: Vec<(String, String)> = Vec::new();
                for (target_peer, origin) in &dc.origins {
                    // Expand `""`/`self` to the SPA's own origin (the portable
                    // same-origin CDN case — the registry treats an empty origin
                    // as unregistered, so we store the concrete URL).
                    let Some(resolved) = crate::deployment_config::expand_origin(origin) else {
                        tracing::warn!(
                            target_peer = %target_peer,
                            "boot_load: deployment-config origin is same-origin but \
                             window.location.origin is unavailable — skipping"
                        );
                        continue;
                    };
                    // **Adopt, do not merely seed.** This used to be
                    // `put_if_absent`, on the rationale that a returning user's
                    // override wins — but an absence check cannot tell "the user
                    // overrode this" from "we wrote it ourselves last boot", so a
                    // domain that moved a peer's origin (new CDN, same publisher
                    // identity) left every returning profile on the old one
                    // FOREVER. R1 does not catch that: it compares identity, and
                    // the identity did not change. The override is now marked,
                    // which is the only thing that can actually deliver the
                    // stated rationale (AP30 / D24, one layer down from the
                    // record shape).
                    match crate::content_site::origins::adopt_deployment_origin(
                        &self.peer_manager,
                        &system_pid,
                        target_peer,
                        &resolved,
                        SEED_TIMEOUT_MS,
                    )
                    .await
                    {
                        Ok(outcome) => tracing::info!(
                            target_peer = %target_peer,
                            origin = %resolved,
                            outcome = ?outcome,
                            "boot_load: registered deployment-config origin"
                        ),
                        Err(e) => tracing::error!(
                            error = %e,
                            target_peer = %target_peer,
                            "boot_load: deployment-config origin seed failed"
                        ),
                    }
                    warm_targets.push((target_peer.clone(), resolved));
                }
                // Roster summary — the multi-tenant signal (design §8): how many
                // hosted-peer origins this domain declares. >1 means a
                // multi-tenant umbrella (the read-side `origins::list_origins`
                // is the canonical reachable roster the browse-all front-door
                // reads; this is the boot-time, race-free declared count).
                tracing::info!(
                    hosted_peer_origins = dc.origins.len(),
                    "boot_load: domain deployment hosts {} peer origin(s)",
                    dc.origins.len()
                );
                // §1.1f **item 3** — un-name the publishers this domain has
                // stopped declaring. The paired removal for the adopt loop
                // directly above (D9): that loop only ever ADDS, so before this
                // a peer a deployment stopped hosting kept a registered origin
                // that 404s on every visit — in the browse-all roster, in the
                // retry ladder, and in Doctor's `fetch-failure-by-peer`.
                //
                // Placed here, and the position is the argument:
                //
                // - **After the adopt loop**, so the rows the document *does*
                //   declare are already written and the listing it judges is
                //   final. Judging first would withdraw a row this same boot is
                //   about to re-seed.
                // - **Inside `if let Some(dc)`**, so no document means no change
                //   — `revalidate`'s precondition one field over, and for the
                //   same reason: D23's bounded fetch makes "no document" more
                //   common, and a truncated one must never be able to empty the
                //   registry.
                // - **Before `mirror_to_all_local_peers`** below, so what gets
                //   copied to the other local peers is the swept state.
                //
                // The exemptions live in `withdrawn_rows` and are gated there;
                // the one worth knowing at this call site is that the HOME peer
                // is passed from the RESOLVED `cfg`, not from the document — a
                // home the user chose (D25) may name a peer this document does
                // not host, and taking its origin away is strictly worse than
                // leaving a row a later document can correct.
                crate::content_site::origins::unname_withdrawn_origins(
                    &self.peer_manager,
                    &system_pid,
                    &dc.origins,
                    &cfg.home_site.peer_id,
                    SEED_TIMEOUT_MS,
                )
                .await;
                // Warm each registered peer's site index NOW — fetch its
                // `sites.list` + manifests and write them through into my store —
                // so a foreign published peer's sites appear in the directory rail
                // on FIRST paint instead of only after a manual navigate. The
                // origin registration above records *where* a peer is; this
                // enumerates *what* it hosts (fire-and-forget; manifest-pinned).
                crate::content_site::discovery::warm_peer_sites(
                    &self.peer_manager,
                    &system_pid,
                    warm_targets,
                );
            }
            // Make the origin writers reach every reader. Both production
            // writers — the adopt above and the Registry Browser's *Open in
            // Site Browser* — register under the SYSTEM peer, while a Site
            // Browser reads the registry of the peer it is BOUND to
            // (`resolver.rs` `get_origin(peers, &self.our_peer_id, …)`). Those
            // agree only for a window on the system peer. A window bound
            // elsewhere — `open "Site Browser" @somepeer` in the Shell binds any
            // window to any local peer — reads an empty registry and reports a
            // site that resolved perfectly as unreachable.
            //
            // The read is deliberately NOT widened: the registry has to sit on
            // the same peer as the content cache (`site_cache_prefix`,
            // `resolve_from_my_store`), which is what makes a reload and an
            // offline read work. So the writers come to the readers instead.
            // Runs after the adopt loop, so the source is final before it is
            // copied. See `origins::mirror_to_all_local_peers` for the bound.
            crate::content_site::origins::mirror_to_all_local_peers(&self.peer_manager).await;
            // (1.4) Provision the home site — thin-lens, not eager warehouse
            // (boot-closure reframe). The bundled demo is seeded
            // ONLY when `home_site` is the LOCAL demo (empty/system peer +
            // demo id) — the offline floor / dev default. A `home_site`
            // pointing at another peer (a real content-site deployment) seeds
            // NOTHING here; that content materializes lazily from its origin
            // via the resolver on first browse (`origins.rs` + `MultiResolver`,
            // already built + e2e-proven). This replaces the OLD unconditional
            // `ensure_demo_site` in the synchronous `SiteOverlay::new` builder,
            // which seeded the demo on EVERY boot regardless of what the
            // deployment's home site actually is (D5 — boot deps are owned and
            // sequenced, not a construction side-effect; D9 — we seed only what
            // we chose to). Idempotent (gated on the manifest), arm-aware.
            crate::boot_progress::step("home site"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            let home_peer = cfg.home_site.peer_id.clone();
            let home_id = cfg.home_site.id.clone();
            let home_loc = cfg.home_site.loc.clone();
            let home_is_local = home_peer.is_empty() || home_peer == system_pid;
            if home_is_local && home_id == crate::views::content_site::DEMO_SITE_ID {
                crate::views::content_site::ensure_demo_site(&self.peer_manager, &system_pid);
                tracing::info!(
                    home_site = %home_id,
                    "boot_load: provisioned bundled demo home site (local offline floor)"
                );
            } else if !home_is_local {
                // Remote thin-lens home (cut 2a): a real content-site
                // deployment whose home lives on ANOTHER peer. We seed NO
                // content — it materializes lazily from the peer's origin via
                // the resolver's HTTP-poll arm on first browse. Two things make
                // that work:
                //   (a) the site-origin registry must know WHERE that peer's
                //       artifacts are. The per-domain deployment config (cut 2b)
                //       is the production source — if it declared the home
                //       peer's origin, it was already registered in the (1.3)
                //       loop above, so here we only need the build-time
                //       `ENTITY_HOME_ORIGIN` env FALLBACK (cut 2a), seeded via
                //       `put_if_absent` (a returning user's override wins), under
                //       the SYSTEM peer (the overlay's peer), AWAITED so the
                //       first resolve reads it.
                //   (b) the overlay was constructed + seeded to the pre-config
                //       demo default BEFORE this config resolved. When NO durable
                //       session config pre-existed (`config_was_absent` — a fresh
                //       or wiped deployment) that seed is wrong, so re-point the
                //       overlay at the configured home. A returning boot that
                //       already has a persisted config + browse location is left
                //       alone (don't clobber where the user left off). We gate on
                //       config-presence, NOT `boot_class.tree_is_durable()`: on
                //       the IDB arm boot_class misclassifies a fresh boot as
                //       WarmDurable (the seed is persisted by the multi-tab
                //       election before new_wasm reads it), which silently SKIPPED
                //       this re-point and stranded a content-site deployment on
                //       the bundled demo (live trace, IDB-default arm).
                let home_origin_from_deployment = deployment
                    .as_ref()
                    .map(|d| d.origins.contains_key(&home_peer))
                    .unwrap_or(false);
                if home_origin_from_deployment {
                    tracing::debug!(
                        home_peer = %home_peer,
                        "boot_load: remote home origin came from the deployment config"
                    );
                } else if let Some(origin) = crate::session_config::home_origin_default() {
                    match self
                        .peer_manager
                        .put_if_absent(
                            &system_pid,
                            crate::content_site::origins::origin_path(&system_pid, &home_peer),
                            crate::content_site::origins::origin_entity(&origin),
                            SEED_TIMEOUT_MS,
                        )
                        .await
                    {
                        Ok(seeded) => tracing::info!(
                            home_peer = %home_peer,
                            origin = %origin,
                            seeded,
                            "boot_load: registered remote home origin (env fallback)"
                        ),
                        Err(e) => tracing::error!(
                            error = %e,
                            "boot_load: remote home origin seed failed"
                        ),
                    }
                } else {
                    // **Ask before diagnosing.** This used to warn unconditionally,
                    // with the warning's own text conceding it could not tell the
                    // cases apart (*"it will only resolve if the origin is
                    // persisted/registered elsewhere"*) — and that escape hatch is
                    // what applies on a HEALTHY profile whose origin was persisted
                    // on an earlier boot. So the line fired on working profiles,
                    // and a devops seat debugging the stale-bundle incident read it
                    // as the cause: two round trips spent on a red herring.
                    //
                    // AP33, one surface out from the user, and it extends that
                    // entry from user-facing strings to LOG LINES — whose audience
                    // is someone debugging an incident at their least skeptical.
                    // The read is authoritative (`get_entity_async`, not the Worker
                    // cache mirror, which is unsubscribed for this prefix at boot
                    // and would answer `None` for every profile).
                    let registered = self
                        .peer_manager
                        .get_entity_async(
                            &system_pid,
                            &crate::content_site::origins::origin_path(&system_pid, &home_peer),
                        )
                        .await
                        .ok()
                        .flatten()
                        .is_some();
                    if registered {
                        tracing::debug!(
                            home_peer = %home_peer,
                            document = doc_outcome,
                            "boot_load: remote home origin is registered from an earlier boot \
                             (no deployment-config entry this boot, ENTITY_HOME_ORIGIN unset)"
                        );
                    } else {
                        // (B3) `document` carries WHY there was no entry, and
                        // the four answers are not the same problem. `unheard`
                        // means we never reached the origin — the home may well
                        // resolve on the next load — while `not-served` means
                        // the domain genuinely declares nothing and somebody has
                        // to go add it. One field, because the alternative is
                        // the next incident debugged from a sentence that
                        // cannot tell them apart, which is C1 all over again.
                        tracing::warn!(
                            home_peer = %home_peer,
                            document = doc_outcome,
                            "boot_load: remote home has NO registered origin — no \
                             deployment-config entry, ENTITY_HOME_ORIGIN unset, and none \
                             persisted from an earlier boot. This home cannot resolve."
                        );
                    }
                }
                // Re-point the overlay when there is no durable config (a fresh
                // deployment) OR when (R1) just adopted a new publisher identity.
                //
                // The second case is load-bearing and was the easy half of this
                // fix to miss. The overlay's navigation state PERSISTS — its
                // `peer` field (`views/content_site/model.rs`, `ContentSiteState`)
                // still names the retired publisher — so repairing the session
                // config alone leaves the user parked on the dead peer while the
                // config reports healthy. That is the original defect in new
                // clothes: internally consistent, completely wrong, looks fine.
                // Re-using this existing navigate path (rather than rewriting the
                // persisted entity directly) keeps one code path for "point the
                // overlay at the configured home".
                if config_was_absent || adopted_identity {
                    if let Some(overlay) = self.site_overlay.as_ref() {
                        let uri = if home_loc.is_empty() {
                            format!("entity://{home_peer}/sites/{home_id}")
                        } else {
                            format!("entity://{home_peer}/sites/{home_id}/pages/{home_loc}")
                        };
                        overlay.navigate(&uri, &self.peer_manager);
                        tracing::info!(
                            target = %uri,
                            adopted_identity,
                            "boot_load: pointed overlay at remote home"
                        );
                    }
                }
            } else {
                // Local, non-demo home: a deployment that names a local site
                // other than the bundled demo. We don't seed it (the deployment
                // owns its own content); just record it.
                tracing::info!(
                    home_site = %home_id,
                    "boot_load: home site is local non-demo — not seeding (deployment owns it)"
                );
            }

            // §4-B Surfaces seam: boot straight into a maximized window on a
            // chosen peer. **Placed here — after the adoption, the supersession
            // record and the overlay re-point — and not earlier.** See the note
            // in phase 1 for what moving it costs: a window hydrates its
            // persisted location, and on a re-key that location names the
            // retired publisher until this boot's A→B record is written above.
            //
            // The EFFECTIVE surface this session is the persisted
            // `boot_surface`, except a `?boot_window=[{peer}:]{type}` URL
            // override (e2e/showcase, never production) wins — for the *spawn
            // only*. The override is deliberately NOT folded into `cfg`, so it
            // can't clobber the durable config (a normal reload still honors the
            // real persisted surface). In production `effective_surface` IS
            // `cfg.boot_surface`, so a persisted `Window` boots identically.
            let effective_surface = boot_window_override()
                .map(|raw| {
                    // `{peer}:{type}` or bare `{type}` (peer empty → system).
                    let (peer_id, window_type) = match raw.split_once(':') {
                        Some((p, t)) => (p.to_string(), t.to_string()),
                        None => (String::new(), raw),
                    };
                    // `?window=` is a developer override for the SURFACE, not
                    // for an address — the query grammar is `{peer}:{type}` and
                    // widening it to carry a URI is a separate decision.
                    crate::session_config::BootSurface::Window {
                        peer_id,
                        window_type,
                        target: None,
                    }
                })
                .unwrap_or_else(|| cfg.boot_surface.clone());
            self.apply_window_surface(&effective_surface, &system_pid);

            // ⭐⭐ **Put the previous session's windows back.**
            //
            // **Placed immediately after the surface spawn, and inside this
            // same block, for the same reason that spawn is here and not in
            // phase 1** — a window hydrates its persisted location, and on a
            // re-key that location names the retired publisher until this
            // boot's A→B supersession record is written above. See
            // `BootPlan::restorable`.
            //
            // **After, not before**, so the configured startup surface wins the
            // claim on its own `(type, peer)` pair: the skip below then leaves
            // it alone instead of opening a second window of that type behind
            // the maximized one.
            // A FIRST visit: no durable config and nothing to put back. Taken
            // before the restore consumes the list.
            let first_visit = config_was_absent && restorable.is_empty();
            // Awaited before the restore decides (B-171), and only when there is
            // something to restore.
            let enabled = restorable.is_empty() || self.restore_windows_enabled().await;
            self.restore_windows(restorable, &system_pid, enabled);

            // ⭐ **Steps — the deployment's `startup`, then a link's `?open=` /
            // `?layout=`** (`B-134`, `crate::open_link`, design §4). After the
            // restore, so the window a link names is the last one opened and the
            // one in front. A link is ephemeral like `?site=`: read here, written
            // nowhere. `layouts` are the document's, read live, never stored.
            //
            // `startup` runs on a first visit only — afterwards the windows are
            // the person's, and the restore above is what a return visit does.
            let no_layouts = std::collections::BTreeMap::new();
            let layouts = document.as_ref().map_or(&no_layouts, |d| &d.layouts);
            if first_visit {
                if let Some(startup) = document.as_ref().map(|d| &d.startup).filter(|s| !s.is_empty()) {
                    let links = crate::open_link::expand(startup, layouts, &system_pid);
                    self.apply_open_links(links, &system_pid, "startup");
                }
            }
            let search = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
            let links = crate::open_link::expand(&crate::open_link::steps_from_query(&search), layouts, &system_pid);
            self.apply_open_links(links, &system_pid, "link");
        }
        // (1.5) Deep-link override: `?site={peer}/{site}/{page}` boots straight
        // into the site overlay at that page — the static→live round-trip ([F3]).
        // Ephemeral like `?boot_window=`: we navigate the overlay + force it on
        // for this session (`site_deeplink_active`), but never write the durable
        // config, so a normal reload honors the persisted surface. `self` ⇒ the
        // system peer (the overlay's own peer, where the demo site is seeded), so
        // a same-origin deep link resolves locally regardless of the publish
        // peer's id; a real peer-id routes through the resolver (origins/HTTP-poll).
        if let Some((peer, site, page)) = site_deeplink_override() {
            let is_self =
                peer == crate::content_site::paths::SELF_PEER || peer.is_empty();
            let target_peer = if is_self { system_pid.clone() } else { peer };
            // A real (non-`self`) peer-id deep link addresses content published
            // same-origin at `/{peer}/sites/…` (the static→live round-trip from a
            // real publish peer — e.g. an ingested corpus's "Open in live peer"
            // banner). The content is NOT on the system peer, so the resolver must
            // HTTP-poll `{peer}`, which needs a same-origin origin entry. Seed one
            // `put_if_absent` (a deployment-config / home origin for this peer
            // already wins) BEFORE navigating, so the first resolve hits HTTP-poll
            // rather than a local read that 404s as "No site manifest". Mirrors the
            // §1.3 deployment-config origin registration above.
            if !is_self {
                if let Some(resolved) = crate::deployment_config::expand_origin("") {
                    match self
                        .peer_manager
                        .put_if_absent(
                            &system_pid,
                            crate::content_site::origins::origin_path(&system_pid, &target_peer),
                            crate::content_site::origins::origin_entity(&resolved),
                            SEED_TIMEOUT_MS,
                        )
                        .await
                    {
                        Ok(seeded) => tracing::info!(
                            target_peer = %target_peer,
                            origin = %resolved,
                            seeded,
                            "boot_load: ?site deep-link — same-origin origin for foreign peer"
                        ),
                        Err(e) => tracing::error!(
                            error = %e,
                            target_peer = %target_peer,
                            "boot_load: ?site deep-link origin seed failed"
                        ),
                    }
                }
            }
            let uri = if page.is_empty() {
                format!("entity://{target_peer}/sites/{site}")
            } else {
                format!("entity://{target_peer}/sites/{site}/pages/{page}")
            };
            if let Some(overlay) = self.site_overlay.as_ref() {
                overlay.navigate(&uri, &self.peer_manager);
                tracing::info!(target = %uri, "boot_load: ?site deep-link → site overlay");
            }
            // Force the overlay on for this session even if the durable surface
            // is Chrome (the deep link is an explicit "show me this site" intent).
            self.site_deeplink_active = self.site_overlay.is_some();
        }

        // (2) Remote-fixture hook (e2e / showcase; never production). Seed
        // the origin durably and AWAIT before navigating — the Phase-21 fix.
        if remote_fixture_requested() {
            tracing::debug!(primary = %primary_pid, "boot_load: remote_fixture — seeding origin then navigating");
            match self
                .peer_manager
                .put_if_absent(
                    &primary_pid,
                    crate::content_site::origins::origin_path(&primary_pid, REMOTE_FIXTURE_PEER),
                    crate::content_site::origins::origin_entity("/remote-fixture"),
                    SEED_TIMEOUT_MS,
                )
                .await
            {
                Ok(seeded) => tracing::info!(seeded, "boot_load: remote-fixture origin"),
                Err(e) => {
                    tracing::error!(error = %e, "boot_load: remote-fixture origin seed failed")
                }
            }
            if let Some(overlay) = self.site_overlay.as_ref() {
                overlay.navigate(
                    &format!("entity://{REMOTE_FIXTURE_PEER}/sites/labs"),
                    &self.peer_manager,
                );
            }
        }

        // (2b) `?revision_probe` — `B-85` increment 3. Runs the auto-version
        // probe on whichever arm is routing and publishes its report on
        // `window.__ENTITY_REVISION_PROBE__` for a gate to read. E2e/diagnostic
        // only; absent from the query string this is not reached.
        //
        // ⛔ It runs HERE, on the boot path, and that is the one thing about it
        // worth checking against `D23`: it is **not** a network await — every
        // step is a local dispatch — and it is behind a query flag, so no
        // ordinary boot pays for it. A probe of the storage layer has to run
        // where the storage layer is up and nothing else is competing for it.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        if crate::revision_probe::requested() {
            let reports = crate::revision_probe::run(&self.peer_manager, &primary_pid).await;
            crate::revision_probe::publish(&reports);
        }

        // (2c) `?share_probe` — `B-105`. Does a share actually author a
        // capability **in a browser**, and does a withdrawal write the entry
        // empty? The native suite answers both for Direct over a memory
        // transport (`ShareSync::sync_awaited`, `share::withdrawal_tests`); this
        // is the same pass in a browser, on whichever arm is routing.
        //
        // ⛔ Same `D23` reading as the revision probe above: every step is a
        // **local** dispatch (our own `system/capability` and our own
        // `system/tree`), so it is not a network await on the boot path — and it
        // is behind a query flag, so no ordinary boot pays for it. ⚠ It runs
        // here because the thing it measures is the reconcile's convergence as
        // the Worker arm's cache mirror seeds, which only exists while the
        // storage layer is coming up.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        if crate::share_probe::requested() {
            let report = crate::share_probe::run(&self.peer_manager, &primary_pid).await;
            crate::share_probe::publish(&report);
        }

        // (2c') `?same_pass_probe` — `B-178` step 5's measurement. Awaited, as
        // the share probe is: it waits on IndexedDB's commit and nothing else.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        crate::same_pass_probe::run_if_requested(&self.peer_manager, &primary_pid).await;

        // (2d) `?commit_probe` — core-rust `K-47`'s wire falsifier. ⛔ **Spawned,
        // unlike the two above** (`D23`): it dials a network peer and then waits
        // on the gate's signals, so awaiting it here would hold the boot path on
        // the network. See `commit_probe`'s module doc.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        if let Some((address, subscriber)) = crate::commit_probe::requested() {
            if let Some(handle) = self.peer_manager.dispatch_handle(&primary_pid) {
                let connect = self.peer_manager.connect_peer(&primary_pid, address);
                wasm_bindgen_futures::spawn_local(crate::commit_probe::run(
                    handle,
                    primary_pid.clone(),
                    connect,
                    subscriber,
                ));
            }
        }

        // (3) Cache-awareness: pre-cache the MANIFESTS of every site each
        // registered foreign origin hosts, so the directory rail lists all of a
        // peer's sites BEFORE any is visited (page bodies still fetch lazily on
        // click). Fire-and-forget — never blocks boot; the rail re-renders
        // reactively as manifests land. (The "browse a bunch of sites" path.)
        self.precache_origin_sites(&system_pid);

        tracing::info!("boot_load: complete");
    }

    /// Fire-and-forget cache-awareness: for each registered foreign origin,
    /// fetch its `sites.list` and bring the MANIFEST of every site it lists **up
    /// to date** — written into MY store at the natural
    /// `/{foreign}/sites/{site}/manifest` cached-foreign address + a provenance
    /// record, exactly like the resolver's on-navigate write-through
    /// ([`crate::content_site::resolver`] `persist_to_cache`), but eagerly and
    /// for ALL sites. This is what lets [`crate::content_site::discovery::scan_local_sites`]
    /// enumerate a freshly-published peer's whole site set so the directory rail
    /// shows every site up front. Manifest-only (lightweight); page bodies fetch
    /// lazily on first visit. Borrows nothing across the await — grabs a
    /// `'static` writer handle + the origin roster first (the
    /// `refresh_site_index` pattern).
    ///
    /// # It used to skip manifests it already held, and that was the defect
    ///
    /// The sync snapshot taken up front used to be a **presence set**, and a
    /// site in it was skipped outright — so a returning profile's directory rail
    /// showed whatever titles it first saw, for the life of the profile, while
    /// its sibling [`crate::content_site::discovery::warm_peer_sites`] refetched
    /// every manifest unconditionally. Two functions that each other's comments
    /// call siblings, disagreeing about when a copy is current.
    ///
    /// The snapshot is now a **pin set** ([`foreign_cache::held_set`]): the
    /// per-site request that says whether anything moved is always issued (58
    /// bytes, `no-store`), and only the *body* is skipped when it did not. Blast
    /// radius of the old behaviour, stated because it is smaller than it sounds:
    /// page bodies were never affected — `resolve_closure_via` is a pure-network
    /// two-hop — so what went stale was the directory listing, not the content.
    /// Install the §6.5 establisher if a rendezvous node is now resolvable and
    /// the slot is not already pointed at it.
    ///
    /// **This is the call that removes the reload.** The seam is a constructor
    /// argument, so before `crate::late_establish` a node chosen after boot could
    /// not reach the running peer: the session found peers and could never be
    /// connected back to, which is what made a fresh profile look like broken
    /// chat. Now the slot is always installed and this fills it.
    ///
    /// Runs **every frame** and is therefore built to be silent and cheap in the
    /// steady state — `decide_late_arm` short-circuits to `AlreadyArmed` on a
    /// string compare, and only a transition writes or logs (AP43: an idempotent
    /// operation reported as an event is a bug one layer up).
    ///
    /// The resolve goes through `resolve_provisioning_quietly` — the one
    /// expression of selection mirror > URL > build knob, the same one boot uses
    /// — so this and `connectors::node_in_force` (what `meet` dials) can never
    /// name two different nodes. They did, until 2026-09-16, and the session it
    /// broke was the commonest one there is: a device on a desktop-served page
    /// that added a connector.
    ///
    /// **This is the path that makes a connector chosen mid-session take
    /// effect**, which is why the selection is above the URL rather than below
    /// it: a `?webrtc_node=` the app server put in the address bar would
    /// otherwise outrank every later choice for the life of the tab.
    #[cfg(target_arch = "wasm32")]
    fn arm_webrtc_if_provisioned(&mut self) -> LateArm {
        let resolved_with_source =
            crate::connectors::resolve_provisioning_quietly(&webrtc_url_query());
        let resolved = resolved_with_source.clone().map(|(p, _)| p);
        let outcome = decide_late_arm(
            self.late_establisher.is_some() && self.webrtc_seed.is_some(),
            self.webrtc_applied.as_ref(),
            resolved.as_ref(),
        );
        let LateArm::Armed { ref node, .. } = outcome else {
            return outcome;
        };
        let (Some(slot), Some(seed)) = (self.late_establisher.clone(), self.webrtc_seed) else {
            return LateArm::NoSlot;
        };
        // Whatever happens next, this session has now acted on `resolved`: it is
        // armed from it, or it refused it on purpose. Recording that is what
        // stops the next frame deciding the same thing again, and what the
        // reload notice compares against.
        self.webrtc_applied = resolved.clone();
        crate::connectors::record_applied(resolved_with_source.clone());
        let primary = self.peer_manager.primary_peer_id().to_string();
        // Rebuild through the SAME builder boot uses, so there is one expression
        // of what an establisher is made of (carrier, ICE, policy, observer).
        // A second construction site here is exactly how the two would drift.
        let Some((built_node, inner)) = build_direct_webrtc_establisher(seed, &primary) else {
            // The resolver said yes and the builder said no — `?webrtc_enable=0`
            // is the one way that happens, and it is a deliberate refusal, not a
            // failure. Report it as "nothing provisioned"; `webrtc_applied`
            // above keeps it from being retried on every frame.
            return LateArm::NoProvisioning;
        };
        debug_assert_eq!(&built_node, node, "the builder and the resolver disagreed on the node");
        // Reachability follows the arm — this is what un-silences the meet
        // surfaces, and what makes `peer_has_webrtc` true without a reload.
        //
        // `install`, not `arm`: the decision above already established that
        // something changed, and that includes the same node with different
        // reflectors — a node's §4.5.1 advertisement lands a moment after it is
        // added, and `arm` would keep the establisher built without them.
        let armed = slot.install(&built_node, inner);
        self.peer_manager.set_webrtc_peer(&primary, true);
        // **Report from the ARM, never from the decision.** Logging at the call
        // site off the returned outcome looked equivalent and is not: it states
        // what we resolved to do rather than what happened, so a defect between
        // the two would print "armed" over a session that armed nothing. Caught
        // by a neuter that returned `Armed` without arming — the gate still red,
        // at message delivery, but its *first* assertion passed and would have
        // named the wrong layer. Silent in the steady state, because
        // `Arm::Unchanged` is where every frame after the first lands (AP43).
        match &armed {
            crate::late_establish::Arm::Armed => tracing::info!(
                node_peer_id = %built_node,
                "webrtc: armed the §6.5 establisher from a node chosen after \
                 boot — this session is now reachable, no reload needed"
            ),
            crate::late_establish::Arm::Rearmed { from } if from == &built_node => tracing::info!(
                node_peer_id = %built_node,
                "webrtc: rebuilt the §6.5 establisher for the same rendezvous node — \
                 its reflectors or relay changed; no reload needed"
            ),
            crate::late_establish::Arm::Rearmed { from } => tracing::info!(
                node_peer_id = %built_node,
                previous = %from,
                "webrtc: re-pointed the §6.5 establisher at a different rendezvous \
                 node — no reload needed"
            ),
            crate::late_establish::Arm::Unchanged => {}
        }
        outcome
    }

    #[cfg(target_arch = "wasm32")]
    fn precache_origin_sites(&self, me: &str) {
        use crate::content_site::foreign_cache::{self, Currency, ForeignArtifact};
        use crate::content_site::{cache, discovery, http_poll, origins};

        let origins_list = origins::list_origins(&self.peer_manager, me);
        // What we currently hold, as PINS rather than as a presence set — see
        // the doc comment. Foreign sites only; our own are not fetched over HTTP.
        let held_artifacts: Vec<ForeignArtifact> =
            discovery::scan_local_sites(&self.peer_manager, me)
                .into_iter()
                .filter(|r| !r.owned)
                .map(|r| ForeignArtifact::Manifest { peer: r.peer, site: r.site })
                .collect();
        let held = foreign_cache::held_set(&self.peer_manager, me, &held_artifacts);
        let Some(writer) = self.peer_manager.writer_handle_for(me) else {
            return;
        };
        let me = me.to_string();
        wasm_bindgen_futures::spawn_local(async move {
            let src = http_poll::FetchBinSource;
            for (foreign, origin) in origins_list {
                if foreign == me {
                    continue; // owned sites are already local
                }
                let Ok(site_ids) = http_poll::fetch_sites_list(&src, &origin, &foreign).await
                else {
                    tracing::debug!(peer = %foreign, "precache: peer exposes no sites.list — skipping enumeration");
                    continue;
                };
                let (mut fetched, mut current) = (0usize, 0usize);
                for site in &site_ids {
                    let what =
                        ForeignArtifact::Manifest { peer: foreign.clone(), site: site.clone() };
                    match foreign_cache::ensure_current(
                        &src,
                        &writer,
                        held.get(&what),
                        &origin,
                        &what,
                    )
                    .await
                    {
                        // `ensure_current` wrote the manifest; the provenance
                        // record is ours to keep beside it — it is what the rail
                        // reads for "which host served this", and (see
                        // `warm_site_writes`) it is the dirty signal every Site
                        // Browser watches unconditionally.
                        //
                        // Written only on a real change: rewriting an unchanged
                        // record every boot is a durable write per site per boot
                        // that nothing decides on (D9), and it would flip every
                        // open Site Browser dirty on every boot.
                        Currency::Fetched(manifest_ent) => {
                            fetched += 1;
                            let prov = cache::CacheProvenance {
                                last_reconciled: now_ms().unwrap_or(0.0) as u64,
                                pinned_root_hash: cache::manifest_hash_hex(&manifest_ent),
                                source_transport: origin.clone(),
                            };
                            writer.put(
                                cache::provenance_path(&me, &foreign, site),
                                prov.to_entity(),
                            );
                        }
                        Currency::Unchanged => current += 1,
                        Currency::NotKept(e) => tracing::warn!(
                            peer = %foreign, site = %site, error = %e,
                            "precache: the fetched manifest was not kept"
                        ),
                        Currency::Unavailable(e) => tracing::debug!(
                            peer = %foreign, site = %site, error = ?e,
                            "precache: manifest check failed — the copy we hold stands"
                        ),
                    }
                }
                // Printed unconditionally, including the zero case: this is the
                // boot sweep's price, and a measurement that only speaks when it
                // is interesting cannot tell a cheap sweep from one that did not
                // run (the standing "a budget prints on success" rule).
                tracing::info!(
                    peer = %foreign, fetched, current, listed = site_ids.len(),
                    "precache: {fetched} manifest(s) fetched, {current} already current"
                );
            }
        });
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
        crate::wake_probe::note_frame(&self.peer_manager);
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
        crate::reach_keeper::global().pump(&self.peer_manager);

        // Per-frame window tick — lets a window make progress every frame,
        // independent of the dirty-gated render (e.g. Chat draining its delivery
        // pipeline). Disjoint field borrows: windows mutable, peer_manager
        // shared. Cheap no-op for every window that doesn't override it.
        for win in &mut self.window_manager.windows {
            if win.open {
                win.view.tick(&self.peer_manager);
            }
        }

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
        // Re-author share policy, and finish any withdrawal, when the shares
        // prefix or the reconcile's ledger changed. Its position is NOT
        // load-bearing — it spawns a pass that reads by dispatch and writes
        // policy, and touches no render input (`B-164`).
        self.share_sync.sync(&self.peer_manager);
        self.kept_take_back.sync(&self.peer_manager);
        self.kept_sync.tick(&self.peer_manager);
        // ⭐⭐ **`B-107` step 3 — ask whether a device is waiting, whatever window
        // is open.** This used to be a push from System Overview's `render_dom`,
        // which made the one surface that could tell a person about a refused
        // device correct only while they were looking at it. The read writes the
        // subscribed mirror (so the card repaints) and dedupes, so this is quiet
        // when nothing changed — and it is still the real S↔B liveness probe: a
        // stale link surfaces as the read failing, then self-heals on reconnect.
        #[cfg(target_arch = "wasm32")]
        {
            if let Some((local, backend)) = self.device_auth.due(&self.peer_manager) {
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
                    sink.borrow_mut().push(crate::action::Action::OpenWindow {
                        type_name: crate::views::system_overview::TYPE_NAME,
                    });
                    repaint();
                });
                self.device_auth.show_banner(&self.peer_manager, on_review);
            }
            // `B-153` P0.5 — a full disk, or saving failing for long, is said at
            // the top of the layout whatever window is open, and is gone again
            // once the writes reach the disk.
            if self.dom.is_some() {
                self.save_watch.due(js_sys::Date::now(), &self.peer_manager);
            }
        }
        // **This order IS load-bearing now** — it was not when this call landed,
        // and the note that said so was true at the time: the mirror's only
        // consumer was the next reload's PRE-peer boot path, so nothing in a
        // render read it. The reload notice changed that. `render` below now
        // asks the mirror what a reload WOULD resolve, so a sync after it would
        // compare against a mirror one frame stale and the notice would lag the
        // click that caused it. Same class as `user_themes.sync` above; keep
        // both above the render, and check the mechanism before moving either.
        self.connectors.sync(&self.peer_manager);

        // **The node this page was served by becomes a row the user can see.**
        // Above the arm, so the first arm of a fresh profile already resolves
        // through the selection this writes rather than through the URL —
        // one source, from the first frame.
        #[cfg(target_arch = "wasm32")]
        self.adopt_url_rendezvous();

        // **Arm the §6.5 seam if a rendezvous node has appeared since boot.**
        // This is what makes the ordinary flow — open the app, add a connector,
        // meet someone — work without a reload. See `crate::late_establish`.
        #[cfg(target_arch = "wasm32")]
        let _ = self.arm_webrtc_if_provisioned();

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
        let provisioning_drifted = crate::connectors::provisioning_drifted(
            self.webrtc_applied.as_ref(),
            crate::connectors::resolve_provisioning_quietly(&webrtc_url_query())
                .map(|(p, _)| p)
                .as_ref(),
        );

        let mut actions = Vec::new();
        // Read before taking `&mut self.dom` — this reads the settings entity
        // through `self`, so it cannot happen inside the borrow.
        let mode = self.windowing_mode();
        let preset = self.tile_preset();
        let new_window_at = self.new_window_at();
        if let Some(ref mut dom) = self.dom {
            dom.render(&self.peer_manager, &self.window_manager, &mut actions, self.maximized_window, mode, preset, new_window_at, &self.dial_markers, &self.connect_attempt, &self.offer_attempt, &self.pull_attempt, provisioning_drifted);
        }
        if !actions.is_empty() {
            self.process_actions(actions);
        }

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
        self.apply_site_mode();
        if self.last_site_state.as_ref().is_some_and(|s| s.active) {
            self.render_site_overlay();
        }

        self.update_status_bar();
    }

    /// Refresh the always-on status bar with a small live summary —
    /// open windows · peers · durability — so the bar carries useful
    /// at-a-glance state instead of a never-changing label. Cheap: only
    /// writes to the DOM when the computed string actually changed.
    #[cfg(target_arch = "wasm32")]
    fn update_status_bar(&mut self) {
        let windows = self.window_manager.open_count();
        let peers = self.peer_manager.peer_ids().len();
        // ✓ *Saved* only while saving works — never under a *saving is failing*
        // banner (AP83). Both readings below take this one value.
        let saved = self.can_persist && self.save_watch.saving();
        let summary = status_summary(windows, peers, saved);

        // ⚠ **Holding the sampler is not enough — something has to ROLL it.**
        // The hooks accumulate into a current-second bucket and `roll` is what
        // moves that bucket into the history rings. Until 2026-09-16 the ONLY
        // caller was the System Monitor window's own tick, so a status bar that
        // held the sampler recorded diligently into a bucket nobody ever
        // emptied: every hook fired, every accumulator grew, and `history()`
        // stayed empty forever. Found by the browser gate, not by reasoning —
        // the native tests call `roll` by hand, which is exactly why none of
        // them could see it (a test population that does the caller's job for
        // it cannot notice the caller is missing).
        //
        // It belongs on the frame path rather than in a window, for AP44's
        // reason: `roll` is per-tab state and every surface that reads history
        // needs it to have happened. The monitor keeps its own call — `roll`
        // only acts once a second and is already designed for several callers
        // ("the first to tick rolls it"), and with no holders `with_active`
        // returns before touching anything, so this is free when the gauges are
        // off.
        let now = js_sys::Date::now();
        crate::monitor::sampler::roll(now);
        // ⚠ **This clock is OURS, and the first cut used the sampler's.**
        // `roll` reports whether the second turned — which looked like the one
        // cheap signal already on this path, and is not: `with_active` returns
        // early when nothing holds the sampler, so `roll` answers `false`
        // forever once the gauges are off. Gating the settings re-read on it
        // made the switch ONE-WAY — off was reachable and on was not.
        //
        // AP36, in the smallest possible form: the guard went on the
        // ACQUISITION (is the sampler running) when the question is a DECISION
        // (does the user still want it running), and the acquisition is the
        // thing the decision turns off. Found by reading `with_active` while
        // falsifying an unrelated neuter, not by a test.
        if settings_recheck_due(self.status_settings_checked_ms, now) {
            self.status_settings_checked_ms = now;
            self.sync_status_gauge_hold();
        }

        // With no hold the sampler answers an empty history, `segments` omits
        // every gauge, and the bar degrades to the three counts — which is the
        // off-switch working rather than a special case to write.
        let history = crate::monitor::sampler::history();
        let metrics = crate::status_bar::Metrics::from_history(
            &history,
            windows,
            peers,
            saved,
            &self.status_app_order,
        );
        // Carry the ranking forward — this is the state half of the bar's
        // hysteresis, and it is written back EVERY frame rather than only when
        // the second turns: a window closing between rolls must leave the
        // order, or a stale id keeps an incumbency nothing can spend.
        self.status_app_order = metrics.app_order();
        let all = crate::status_bar::segments(&metrics);
        let cells = crate::dom::util::status_bar_cells();
        let shown = crate::status_bar::layout(&all, cells);

        // Write-on-change, per the WHOLE bar: a gauge moves once a second, so
        // keying on a cheap fingerprint keeps a still bar from touching the DOM
        // every frame (the property the old string compare had, kept).
        let fingerprint = format!("{cells}|{summary}|{shown:?}");
        if self.last_status_text.as_deref() != Some(fingerprint.as_str()) {
            crate::dom::status_bar::render(&shown, &summary);
            self.last_status_text = Some(fingerprint);
        }
    }

    /// Take or drop the status bar's sampling hold to match the user's
    /// `status_gauges` setting.
    ///
    /// **Called once a second, not every frame** — the caller gates on
    /// `sampler::roll` reporting that the second turned. A settings read is a
    /// tree read plus a CBOR decode, which is nothing at 1 Hz and is not
    /// nothing at 60; a preference a person flips by hand does not need frame
    /// resolution.
    ///
    /// Read per call and never retained, which is the [`SettingsModel`] shape
    /// the charter names as the safe one (AP41 is about *retaining* a
    /// construction read, not about taking one). On the Worker arm a cold cache
    /// mirror answers the default — **on** — and self-heals on the next second
    /// once the mirror fills, so the failure direction is "the feature you
    /// asked for is visible", never "your setting was silently discarded".
    ///
    /// Dropping the hold is a real off: the sampler goes dormant, `history()`
    /// answers empty and `segments` omits every gauge. There is no `enabled`
    /// branch anywhere in the bar.
    #[cfg(target_arch = "wasm32")]
    fn sync_status_gauge_hold(&mut self) {
        let want = self.status_gauges_enabled();
        match (want, self.status_gauge_hold.is_some()) {
            (true, false) => {
                self.status_gauge_hold = Some(crate::monitor::sampler::hold());
            }
            (false, true) => {
                self.status_gauge_hold = None;
                // The carried ranking is about a history that no longer exists.
                self.status_app_order.clear();
            }
            _ => {}
        }
    }

    /// Read the status-bar gauge preference from the global settings entity
    /// (system peer, `settings/ui`). Defaults to **on** when the entity is
    /// absent — the same shape as [`Self::singleton_windows_enabled`], which
    /// defaults to its own historical behaviour.
    #[cfg(target_arch = "wasm32")]
    fn status_gauges_enabled(&self) -> bool {
        let sys = self.peer_manager.system_peer_id();
        let path = crate::app_paths::settings_path(
            crate::app_paths::APP_ID,
            sys,
            crate::views::settings::model::SETTINGS_PATH,
        );
        self.peer_manager
            .get_entity(sys, &path)
            .map(|e| crate::views::settings::model::SettingsState::from_entity(&e).status_gauges)
            .unwrap_or(true)
    }

    /// Apply the site-overlay surface to the DOM: container mode class +
    /// status-bar toggle (visibility + symbol). Cheap idempotent guard:
    /// no-ops when the config is unchanged since last frame. The overlay
    /// *content* is rendered separately
    /// ([`render_site_overlay`](Self::render_site_overlay)).
    ///
    /// Maximize is **independent** of this: a maximized window is a
    /// `position: fixed` full-viewport surface (the `.maximized` CSS rule)
    /// that covers everything — including the status bar — on top, and you
    /// can only maximize from windowed chrome, so the two surfaces never
    /// fight. This stays site-only.
    #[cfg(target_arch = "wasm32")]
    fn apply_site_mode(&mut self) {
        let pid = self.peer_manager.system_peer_id().to_string();
        let mut cfg = crate::session_config::read(&self.peer_manager, &pid);
        // A `?site=` deep link ([F3]) forces the overlay on for this session,
        // without persisting — OR it into the per-frame `active` read.
        if self.site_deeplink_active {
            cfg.active = true;
        }
        // `?chrome=1` ([`chrome_override`]) is the operator escape from a locked
        // deployment: force the chrome surface AND expose the toggle/site so the
        // operator can reach Settings (and dip back into the site if they want).
        // Ephemeral — only mutates this per-frame read, never the durable config.
        // Wins over the deep-link force above (an explicit "get me out").
        if self.chrome_override {
            cfg.active = false;
            cfg.site_mode.enabled = true;
            cfg.site_mode.show_toggle = true;
            // The escape forces the CHROME surface for this per-frame read, so
            // the toggle-visibility gate below re-exposes the toggle even for a
            // Window/Site deployment (the operator explicitly asked for chrome).
            cfg.boot_surface = crate::session_config::BootSurface::Chrome;
        }
        if self.last_site_state.as_ref() == Some(&cfg) {
            return;
        }
        crate::dom::util::set_container_mode(if cfg.active {
            "mode-site"
        } else {
            "mode-dom"
        });
        // In Site Mode the overlay fills the whole page — hide the status
        // bar so it reads as a real site; the "Exit Site" control lives in
        // the rendered site's nav bar (see dom::content_site, Overlay host).
        // The status-bar toggle is the chrome-side site entry point — shown
        // only when the toggle is exposed AND a site is actually available
        // (no site configured ⇒ inert, so it can't drop you into an empty
        // surface).
        crate::dom::util::set_status_bar_visible(!cfg.active);
        crate::dom::util::set_site_toggle(cfg.status_toggle_visible(), cfg.active);
        self.last_site_state = Some(cfg);
    }

    /// Render the active content site into `#site-layer` (the overlay's
    /// own equality guard skips no-op rebuilds). Called each frame while
    /// the overlay is active.
    #[cfg(target_arch = "wasm32")]
    fn render_site_overlay(&mut self) {
        let Some(dom) = self.dom.as_ref() else {
            return;
        };
        let sink = dom.action_sink();
        let repaint = dom.repaint_handle();
        if let Some(overlay) = self.site_overlay.as_mut() {
            overlay.render(&self.peer_manager, sink, repaint);
        }
    }


    /// Read the single-instance-windows preference from the global settings
    /// entity (system peer, `settings/ui`). Read live on each spawn so a
    /// toggle takes effect immediately. Defaults to `false` (multi-instance)
    /// when the entity is absent.
    fn singleton_windows_enabled(&self) -> bool {
        let sys = self.peer_manager.system_peer_id();
        let path = crate::app_paths::settings_path(
            crate::app_paths::APP_ID,
            sys,
            crate::views::settings::model::SETTINGS_PATH,
        );
        self.peer_manager
            .get_entity(sys, &path)
            .map(|e| crate::views::settings::model::SettingsState::from_entity(&e).singleton_windows)
            .unwrap_or(false)
    }

    /// The window arrangement in force: the stored preference from the same
    /// settings entity as [`Self::singleton_windows_enabled`], narrowed by the
    /// viewport.
    ///
    /// Read per frame rather than cached, for the same reason the singleton
    /// preference is read per spawn — a toggle takes effect at once — and
    /// because the narrowing input (viewport width) changes with no tree write
    /// at all, so a cache keyed on the entity would miss a window resize.
    fn windowing_mode(&self) -> crate::windowing_mode::WindowingMode {
        let sys = self.peer_manager.system_peer_id();
        let stored = crate::windowing_mode::WindowingMode::from_key(
            &crate::views::settings::model::read_state_for(&self.peer_manager, sys).windowing_mode,
        );
        crate::windowing_mode::effective_now(stored)
    }

    /// The tiled mode's named arrangement, from the same settings entity.
    ///
    /// Read per frame beside [`Self::windowing_mode`], and read **in every
    /// mode** — the renderer only applies it when tiling is in force, but
    /// reading it unconditionally keeps one code path and costs the same tree
    /// read the mode already does.
    fn tile_preset(&self) -> crate::tiling::TilePreset {
        let sys = self.peer_manager.system_peer_id();
        crate::tiling::TilePreset::from_key(
            &crate::views::settings::model::read_state_for(&self.peer_manager, sys).tile_preset,
        )
    }

    /// Where a new window appears, from the same settings entity
    /// (`crate::window_order`).
    ///
    /// ⚠ **The SYSTEM peer, like the two above.** The settings entity is one
    /// per profile and the system peer is where it lives; reading it from the
    /// primary peer would return the default on every boot and the preference
    /// would look like it never saved.
    fn new_window_at(&self) -> crate::window_order::NewWindowAt {
        let sys = self.peer_manager.system_peer_id();
        crate::window_order::NewWindowAt::from_key(
            &crate::views::settings::model::read_state_for(&self.peer_manager, sys).new_window_at,
        )
    }

    fn process_actions(&mut self, actions: Vec<Action>) {
        for action in &actions {
            match action {
                Action::SpawnWindow { type_name, peer_id, target } => {
                    let open = self.window_manager.open_count();
                    let pid = peer_id.as_deref()
                        .unwrap_or(self.peer_manager.primary_peer_id());
                    // Single-instance ("immutable") windows: if enabled and a
                    // window of this type is already open for this peer, focus
                    // it instead of spawning a duplicate.
                    //
                    // ⭐⭐ **…and an AIMED spawn reuses one whatever that setting
                    // says, because an aim is a NAVIGATION.** *Open in Feed*
                    // pressed four times left four Feed windows stacked on each
                    // other, every one of them showing a publisher the person
                    // had already moved on from — so the cost of following a
                    // registry walk was closing the windows it opened behind
                    // you. A control carrying an address is asking for
                    // *somewhere to be shown*, and the window that already shows
                    // that kind of thing is where it belongs; `aim` below is
                    // what re-points it, and it is the same call the singleton
                    // arm has made since it existed.
                    //
                    // The condition is `find_open`'s `(type, peer)`, which is
                    // exactly what the operator asked for — *open it if it is
                    // not already open* — and it is why this is not a policy
                    // about window count: two Feed windows bound to two
                    // different peers stay two windows.
                    let is_aimed = target.is_some();
                    if self.singleton_windows_enabled() || is_aimed {
                        if let Some(existing) = self.window_manager.find_open(type_name, pid) {
                            tracing::info!(
                                type_name = %type_name,
                                peer_id = %pid,
                                existing,
                                // Which rule reused it. A log that said only
                                // "focusing existing" could not tell a profile
                                // with singleton windows on from an aimed open
                                // — and only one of them owes the window an
                                // address afterwards.
                                reason = if is_aimed { "aimed" } else { "singleton" },
                                "SpawnWindow: focusing existing"
                            );
                            if self.maximized_window.is_some_and(|m| m != existing) {
                                self.maximized_window = None;
                            }
                            if let Some(dom) = self.dom.as_ref() {
                                dom.focus_window(existing);
                            }
                            // **Focusing is not opening, and a focused window is
                            // still owed the address.** Singleton mode reuses the
                            // open instance, so a second *Open* click at a
                            // different publisher would otherwise focus a window
                            // still showing the first one — the button doing
                            // nothing, which is the defect `open_target` was
                            // built to fix arriving through the other arm.
                            if let (Some(target), Some(win)) =
                                (target.as_ref(), self.window_manager.get_mut(existing))
                            {
                                let outcome = win.view.aim(target, &self.peer_manager);
                                tracing::info!(
                                    window_type = %type_name,
                                    window_id = existing,
                                    subject_peer = %target.peer(),
                                    outcome = outcome.label(),
                                    "focused window re-aimed at a target"
                                );
                            }
                            continue;
                        }
                    }
                    tracing::info!(type_name = %type_name, peer_id = %pid, open_windows = open, "SpawnWindow");
                    // A maximized window covers the whole viewport, so a window
                    // opened behind it is invisible — the person clicked the
                    // menu and nothing happened (VM design §8). Opening one
                    // restores the surface, the same rule `ShowWindow` follows.
                    self.maximized_window = None;
                    self.window_manager.spawn_at(
                        type_name,
                        pid,
                        target.as_ref(),
                        &self.peer_manager,
                    );
                }
                Action::CloseWindow(id) => {
                    tracing::info!(window_id = id, "CloseWindow");
                    // Clean up per-window state from the tree. Routes
                    // through Peers::dispatch_remove so it works in
                    // both Direct and Worker modes.
                    if let Some(win) = self.window_manager.get(*id) {
                        let pid = win.view.peer_id().to_string();
                        self.peer_manager.dispatch_remove(
                            &pid,
                            crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, *id),
                        );
                        self.peer_manager.dispatch_remove(
                            &pid,
                            crate::app_paths::window_results_path(crate::app_paths::APP_ID, &pid, *id),
                        );
                        // D9 §2.B: per-panel selection slot is window-scoped;
                        // remove it on close. The app-aggregate slot stays
                        // (other open panels may still hold it).
                        crate::selection::clear_panel_selection_on_close(
                            &self.peer_manager,
                            &pid,
                            *id,
                        );
                    }
                    // The state above is gone, so the index must stop
                    // advertising the slot. Live windows leave the index by
                    // closing; this covers the other half — an id inherited
                    // from last session and closed without ever being
                    // re-opened is not reachable through `windows` at all.
                    self.window_manager.forget_retained(*id);
                    // Closing the maximized window pops the surface back to
                    // the base (chrome / site).
                    if self.maximized_window == Some(*id) {
                        self.maximized_window = None;
                    }
                    crate::window_size::forget_window(*id);
                    self.window_manager.close(*id);
                }
                Action::OpenWindow { type_name } => {
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    // Any open one, whichever peer it is bound to: the person
                    // asked for "File Manager", not for a peer's.
                    let open = self.window_manager.find_open(type_name, &pid).or_else(|| {
                        self.window_manager.windows.iter().find(|w| w.open && w.view.type_name() == *type_name).map(|w| w.id)
                    });
                    match open {
                        Some(existing) => {
                            if self.maximized_window.is_some_and(|m| m != existing) {
                                self.maximized_window = None;
                            }
                            tracing::info!(type_name = %type_name, existing, "OpenWindow: showing the open one");
                            if let Some(dom) = self.dom.as_ref() {
                                dom.focus_window(existing);
                            }
                        }
                        None => {
                            tracing::info!(type_name = %type_name, "OpenWindow: spawning");
                            self.maximized_window = None;
                            self.window_manager.spawn(type_name, &pid, &self.peer_manager);
                        }
                    }
                }
                Action::RevealInEntityTree { path } => {
                    let type_name = crate::views::entity_tree::TYPE_NAME;
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    let id = match self.window_manager.find_open(type_name, &pid) {
                        Some(existing) => {
                            if let Some(dom) = self.dom.as_ref() {
                                dom.focus_window(existing);
                            }
                            Some(existing)
                        }
                        None => self.window_manager.spawn(type_name, &pid, &self.peer_manager),
                    };
                    if self.maximized_window.is_some_and(|m| Some(m) != id) {
                        self.maximized_window = None;
                    }
                    tracing::info!(path = %path, window = ?id, "RevealInEntityTree");
                    // The same per-window Navigate a click in the tree raises, so
                    // selection publishing and the hydration witness see an
                    // ordinary move, not a second way to select.
                    if let Some(win) = id.and_then(|id| self.window_manager.get_mut(id)) {
                        win.view.handle_action(&Action::Navigate(win.id, path.clone()), &self.peer_manager);
                    }
                }
                Action::ShowWindow(id) => {
                    // A maximized window covers everything else, so showing a
                    // different one restores it first (a pure CSS reconcile, no
                    // rebuild — see ToggleMaximizeWindow). Showing the maximized
                    // window itself leaves it maximized.
                    if self.maximized_window.is_some_and(|m| m != *id) {
                        self.maximized_window = None;
                    }
                    tracing::info!(window_id = id, "Action::ShowWindow");
                    if let Some(dom) = self.dom.as_ref() {
                        dom.focus_window(*id);
                    }
                }
                Action::SetWindowSize(id, pref) => {
                    let Some(win) = self.window_manager.get(*id) else {
                        crate::window_size::clear_live(*id);
                        continue;
                    };
                    let key = crate::window_size::size_key(
                        win.view.type_name(),
                        win.view.running_app_key().as_deref(),
                    );
                    let map = crate::window_size::set_pref(&key, *pref);
                    // The grip kept its live size until now, so no frame drew the old one.
                    crate::window_size::clear_live(*id);
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    let path = crate::app_paths::settings_path(
                        crate::app_paths::APP_ID,
                        &pid,
                        crate::window_size::SIZES_SUFFIX,
                    );
                    self.peer_manager.seed_write(&pid, path, crate::window_size::encode(&map));
                    tracing::info!(window_id = id, key = %key, pref = ?pref, "window size remembered");
                }
                // The row's axis. ⚠ The same entity and the same path as the
                // height above — one row per size key, two fields — so the two
                // writers cannot disagree about where a window's size lives.
                Action::SetWindowWidth(id, px) => {
                    let Some(win) = self.window_manager.get(*id) else {
                        crate::window_size::clear_live_width(*id);
                        continue;
                    };
                    let key = crate::window_size::size_key(
                        win.view.type_name(),
                        win.view.running_app_key().as_deref(),
                    );
                    let map = crate::window_size::set_width(&key, *px);
                    crate::window_size::clear_live_width(*id);
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    let path = crate::app_paths::settings_path(
                        crate::app_paths::APP_ID,
                        &pid,
                        crate::window_size::SIZES_SUFFIX,
                    );
                    self.peer_manager.seed_write(&pid, path, crate::window_size::encode(&map));
                    tracing::info!(window_id = id, key = %key, width = ?px, "window width remembered");
                }
                Action::SetTilePreset(preset) => {
                    // ⚠ The SYSTEM peer, matching the reader (`tile_preset()`)
                    // and `windowing_mode()`. The settings entity is one per
                    // profile and the system peer is where it lives; writing it
                    // to the primary peer instead would store a value nothing
                    // ever reads back.
                    let sys = self.peer_manager.system_peer_id().to_string();
                    crate::views::settings::model::set_tile_preset(
                        &self.peer_manager,
                        &sys,
                        preset.key(),
                    );
                    tracing::info!(preset = preset.key(), "Action::SetTilePreset");
                }
                Action::ToggleMaximizeWindow(id) => {
                    // One-deep (reframe §4-B decision #3): maximizing replaces
                    // any prior maximized window; toggling the current one
                    // restores it. The `.maximized` class AND the header glyph
                    // are reconciled per-frame from `maximized_window` in the
                    // DOM renderer — we deliberately do NOT mark the affected
                    // windows dirty here. A section rebuild tears down live
                    // DOM-side state the tree can't reconstruct (the Games/Apps
                    // sandboxed iframe resets its running app), so the surface
                    // toggle must be a pure CSS/glyph reconcile, not a rebuild.
                    let prev = self.maximized_window;
                    self.maximized_window =
                        if prev == Some(*id) { None } else { Some(*id) };
                    tracing::info!(
                        window_id = id,
                        maximized = ?self.maximized_window,
                        "Action::ToggleMaximizeWindow"
                    );
                }
                Action::Navigate(id, _)
                | Action::NavigateUp(id)
                | Action::EntityTreeToggleExpand(id, _)
                | Action::EntityTreeSetSearch(id, _)
                | Action::SetSelectionSource(id, _)
                | Action::ShellClear(id) => {
                    if let Some(win) = self.window_manager.get_mut(*id) {
                        win.view.handle_action(action, &self.peer_manager);
                    }
                }
                Action::ShellSubmit { window_id, .. }
                | Action::ShellTabComplete { window_id, .. }
                | Action::ShellHistoryPrev { window_id, .. }
                | Action::ShellHistoryNext { window_id, .. }
                | Action::ShellTail { window_id, .. }
                | Action::ChatSend { window_id, .. }
                | Action::ChatStartWith { window_id, .. }
                | Action::ChatLeave { window_id, .. } => {
                    match self.window_manager.get_mut(*window_id) {
                        Some(win) => win.view.handle_action(action, &self.peer_manager),
                        // A dropped action here is a **submitted command that
                        // vanished** — the user pressed Enter, the DOM closure
                        // fired, and nothing happened. Silently, because the
                        // window this action names is gone or was never in the
                        // manager (a closure captures `ctx.window_id` at render
                        // time). That is indistinguishable by eye from a frozen
                        // app, and it cost most of a session's debugging with no
                        // log line to point at it. D13: say it.
                        None => tracing::warn!(
                            window_id = *window_id,
                            action = ?std::mem::discriminant(action),
                            open_windows = self.window_manager.open_count(),
                            "action DROPPED — no such window; a submitted command \
                             was silently discarded"
                        ),
                    }
                }
                Action::WindowEvent { window_id, .. }
                | Action::SiteNavigate { window_id, .. }
                | Action::SiteBack { window_id }
                | Action::SiteOpen { window_id, .. }
                | Action::SiteBookmarkToggle { window_id, .. }
                | Action::SiteKeepToggle { window_id, .. }
                | Action::SiteRailFilter { window_id, .. } => {
                    if let Some(win) = self.window_manager.get_mut(*window_id) {
                        win.view.handle_action(action, &self.peer_manager);
                    }
                }
                Action::ToggleSiteMode => {
                    let pid = self.peer_manager.system_peer_id().to_string();
                    // Honor lockdown: a `locked` deployment (strict-site) has no
                    // chrome↔site toggle, so refuse the exit — the user can't be
                    // stranded in chrome with no way back (BUG-1). The overlay
                    // already hides the "Exit Site" control when locked; this
                    // guards every OTHER dispatch path (status-bar toggle, a
                    // future palette command, a stale `?site=` boot). This is
                    // what makes `locked` actually gate behavior, closing the
                    // §4-C "held seam, no behavior gates on it yet" gap.
                    // `?chrome=1` (the operator escape) unlocks the toggle for
                    // this session, so an escaping operator can also dip back
                    // INTO the site if they want — without it, the lock would
                    // refuse the toggle in both directions.
                    if !self.chrome_override
                        && crate::session_config::read(&self.peer_manager, &pid)
                            .site_mode
                            .locked
                    {
                        tracing::warn!(
                            "Action::ToggleSiteMode ignored — site mode is locked (strict-site)"
                        );
                        continue;
                    }
                    // An explicit toggle (the "Exit Site" button or the
                    // status-bar toggle) RELEASES any ephemeral `?site=`
                    // deep-link override: the override seeds only the INITIAL
                    // surface, and the user's action must win afterward — else
                    // `apply_site_mode` keeps ORing it back on and Exit Site
                    // can't exit (the bug after a `?site=` boot).
                    self.site_deeplink_active = false;
                    // Set `active` to the negation of what's actually VISIBLE
                    // now (the last applied surface), NOT a blind flip of the
                    // persisted flag: the deep-link override (or a just-changed
                    // boot surface) can desync the persisted value from the
                    // visible surface, so a blind toggle would no-op or invert
                    // wrong. `apply_site_mode` at frame end reflects it.
                    let visible = self.last_site_state.as_ref().is_some_and(|s| s.active);
                    let active =
                        crate::session_config::set_active(&self.peer_manager, &pid, !visible);
                    tracing::info!(active, "Action::ToggleSiteMode");
                }
                Action::SiteOverlayNavigate { target } => {
                    // The overlay is a distinct surface (no window_id) —
                    // route to the overlay's model. WASM-only (the overlay
                    // is DOM-side); a no-op elsewhere.
                    #[cfg(target_arch = "wasm32")]
                    if let Some(overlay) = self.site_overlay.as_ref() {
                        overlay.navigate(target, &self.peer_manager);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    let _ = target;
                }
                Action::SiteOverlayBack => {
                    #[cfg(target_arch = "wasm32")]
                    if let Some(overlay) = self.site_overlay.as_ref() {
                        overlay.back(&self.peer_manager);
                    }
                }
                Action::ConnectPeer { peer_id, addr } => {
                    tracing::info!(peer_id = %peer_id, addr = %addr, "Action::ConnectPeer received");
                    self.handle_connect_peer(peer_id.clone(), addr.clone());
                }
                Action::ForgetConnection { remote_pid } => {
                    tracing::info!(remote_pid = %remote_pid, "Action::ForgetConnection");
                    // Drop the remembered row so a dead backend stops cluttering
                    // the known-devices list; the kernel liveness surface deletes
                    // on its own convergence (the read-model needs no app write).
                    self.connections_writer.remove(remote_pid);
                    // Drop the published route too, or Forget doesn't forget:
                    // the registry row goes while a durable transport profile
                    // keeps telling the ladder how to dial the peer the user
                    // just dismissed. Swept across every local peer, since any
                    // of them may have published one.
                    let swept = self.peer_manager.forget_routes_to(remote_pid);
                    tracing::debug!(remote_pid = %remote_pid, local_peers = swept, "forgetting published routes");
                    // And stop *being reachable to* them, which is the half a
                    // route sweep cannot cover. `reach_keeper` intent is this
                    // peer form's substitute for a listening socket, and it
                    // never gives up by design — so without this the user
                    // dismisses a peer and we keep standing at the rendezvous
                    // for it forever, dispatching a probe every ~30s at
                    // somebody they told us to forget. Same rule as the route
                    // above, one direction over: teardown travels with it.
                    let dropped = crate::reach_keeper::global().forget_remote(remote_pid);
                    tracing::debug!(remote_pid = %remote_pid, intents = dropped, "withdrawing reach intent");
                    // Drop any in-memory dial transient — a forgotten peer must
                    // not linger as "Connecting…"/Offline in the link chip.
                    self.dial_markers.clear(remote_pid);
                }
                Action::StartListener(addr) => {
                    tracing::info!(addr = %addr, "Action::StartListener received");
                    self.handle_start_listener(addr.clone());
                }
                Action::CreatePeerWithMode { label, mode } => {
                    // Entry marker — the downstream "Created frontend
                    // peer …" / "spawning worker for new peer …" lines
                    // already carry mode + peer_id, so keep this at
                    // debug to cut info-level noise.
                    tracing::debug!(label = ?label, mode = %mode.label(), "Action::CreatePeerWithMode");
                    // 1a+1b gate (MAP §10): refuse on a non-durable / secondary
                    // tab (S-1 vault multi-writer + L-2 silent-loss) or a
                    // capability-disabled deployment (L-3). The hard backstop —
                    // it runs BEFORE any vault write, regardless of which surface
                    // (Peers window, shell verb) issued the action. Silence is
                    // the enemy (D13): a refused create is logged loud, written
                    // to the Event Log, and surfaced as a transient banner.
                    if let Some(reason_key) = self.peer_create_refusal() {
                        // `reason_key` is an i18n key — the log keeps the stable
                        // identifier, the user-facing banner gets the resolved text.
                        tracing::warn!(
                            reason = reason_key,
                            mode = %mode.label(),
                            "CreatePeerWithMode REFUSED — no peer created, no vault write"
                        );
                        let reason = crate::i18n::t(reason_key, &[]);
                        self.event_log_writer
                            .log(crate::i18n::t("peercreate.log", &[("reason", &reason)]));
                        #[cfg(target_arch = "wasm32")]
                        crate::storage_durability::show_action_refused_banner(&reason);
                    } else {
                        match mode {
                            crate::peer_mode::PeerMode::Frontend => {
                                // Hosted on the primary SDK. Direct primary:
                                // synchronous. Worker primary: async round-trip.
                                #[cfg(target_arch = "wasm32")]
                                self.create_frontend_peer(label.clone());
                            }
                            crate::peer_mode::PeerMode::FrontendIdb => {
                                // Durable this-tab peer: async IDB build off the
                                // frame loop, then inserted on a later frame.
                                #[cfg(target_arch = "wasm32")]
                                self.create_frontend_idb_peer(label.clone());
                            }
                            crate::peer_mode::PeerMode::BackendMemory
                            | crate::peer_mode::PeerMode::BackendOpfs => {
                                #[cfg(target_arch = "wasm32")]
                                {
                                    self.handle_create_worker_peer_in_new_sdk(
                                        label.clone(),
                                        *mode,
                                    );
                                }
                            }
                        }
                    }
                }
                Action::CreateBackendPeer { label } => {
                    tracing::info!(label = ?label, "Action::CreateBackendPeer");
                    self.handle_create_backend_peer(label.clone());
                }
                Action::StartBackendPeer(peer_id) => {
                    tracing::info!(peer_id = %peer_id, "Action::StartBackendPeer");
                    self.handle_start_backend_peer(peer_id.clone());
                }
                Action::StopBackendPeer(peer_id) => {
                    tracing::info!(peer_id = %peer_id, "Action::StopBackendPeer");
                    self.handle_stop_backend_peer(peer_id.clone());
                }
                Action::RenamePeer { peer_id, label } => {
                    tracing::info!(peer_id = %peer_id, label = ?label, "Action::RenamePeer");
                    match self.peer_manager.set_peer_label(peer_id, label.clone()) {
                        Ok(()) => {
                            let disp = label.as_deref().unwrap_or("(unlabeled)");
                            self.event_log_writer.log(format!(
                                "Renamed peer {} → \"{}\"",
                                &peer_id[..12.min(peer_id.len())],
                                disp,
                            ));
                            // The label-bearing palette signature includes
                            // metadata; rebuilds will pick up the new
                            // label on the next render (palette rebuilds
                            // when its signature changes).
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "RenamePeer failed");
                            self.event_log_writer
                                .log(format!("RenamePeer failed: {}", e));
                        }
                    }
                }
                Action::DeletePeer(peer_id) => {
                    // Close windows bound to this peer.
                    let to_close: Vec<_> = self.window_manager.windows.iter()
                        .filter(|w| w.open && w.view.peer_id() == peer_id)
                        .map(|w| w.id)
                        .collect();
                    for id in &to_close {
                        // F-BOOT-3: closing the maximized window via the delete
                        // path must also pop the surface back to base — mirror
                        // the CloseWindow guard, else maximized_window dangles to
                        // a torn-down id.
                        if self.maximized_window == Some(*id) {
                            self.maximized_window = None;
                        }
                        self.window_manager.close(*id);
                    }
                    // Check if this is a backend peer — needs Tauri IPC to stop it.
                    let is_backend = crate::peer_display::PeerDisplay::classify(
                        &self.peer_manager, peer_id,
                    ) == crate::peer_display::PeerDisplay::Remote;
                    if is_backend {
                        self.handle_delete_backend_peer(peer_id.clone());
                    }

                    // Persistence cleanup is **synchronous on delete-
                    // initiation** (restores pre-§4.5 behaviour):
                    //  - OPFS-dir mark: a deferred-to-next-boot cleanup
                    //    queue marker (the dedicated worker still holds
                    //    OPFS sync handles); not transactional state.
                    //  - keypair (`entity_peers`) removal: must be
                    //    synchronous so a reload during the async
                    //    worker-delete window cannot resurrect the peer
                    //    from a stale localStorage entry.
                    // §4.5's "defer keypair to post-confirm" was
                    // premised on a *panic* mid-delete tearing state —
                    // §4.1a removed that panic (uniform delete, no
                    // twin), so deferral is moot AND introduces a
                    // reload-resurrection race. Sub-item withdrawn;
                    // see review §8.6.
                    // Which peers need LOCAL persistence cleanup here?
                    // Every locally-persisted peer: browser frontend
                    // AND browser worker-hosted backend (Memory/OPFS).
                    // Only Tauri-IPC native backend peers skip it —
                    // Tauri owns their on-disk persistence.
                    //
                    // This used to be gated on `!is_backend`, which
                    // *relied on* backend peers being misclassified as
                    // frontend (so they fell here). With classification
                    // fixed, browser backend peers correctly read as
                    // backend and would otherwise route only to the
                    // Tauri-only `handle_delete_backend_peer` (a no-op
                    // in the browser) — losing both the OPFS tombstone
                    // and the keypair removal (a reload-resurrection
                    // bug). Gate on the Tauri-IPC case instead.
                    #[cfg(target_arch = "wasm32")]
                    {
                        let tauri_ipc_backend =
                            is_backend && crate::tauri_ipc::is_tauri();
                        if !tauri_ipc_backend {
                            let deleted_mode = crate::persistence::load_all_peer_entries()
                                .iter()
                                .find(|e| e.persisted.keypair.peer_id().to_string() == *peer_id)
                                .map(|e| e.mode);
                            if deleted_mode == Some(crate::peer_mode::PeerMode::BackendOpfs) {
                                crate::persistence::mark_opfs_for_cleanup(peer_id);
                            }
                            // A durable this-tab (frontend-idb) peer owns its own
                            // entity-peer-{id} IndexedDB database — tombstone it for
                            // boot-time destruction so a deleted peer doesn't orphan
                            // its store (D9: add → paired remove).
                            if deleted_mode == Some(crate::peer_mode::PeerMode::FrontendIdb) {
                                crate::persistence::mark_idb_for_cleanup(peer_id);
                            }
                            crate::persistence::delete_peer(peer_id);
                            // Roster dual-write (Brick 3): remove from the
                            // authoritative roster on the SYSTEM peer,
                            // synchronously + unconditionally ahead of the async
                            // SDK teardown (model invariant 3), keyed on the same
                            // derived id `delete_peer` matches. Checkpoint-flush
                            // on the IDB arm so the removal survives an immediate
                            // reload (the BUG-A durability contract). Tauri-IPC
                            // backends are never in the roster (not set-A
                            // writers), so this stays inside `!tauri_ipc_backend`.
                            if let Some(h) = self.peer_manager.writer_handle() {
                                crate::roster::remove_entry(
                                    &h,
                                    self.peer_manager.system_peer_id(),
                                    peer_id,
                                );
                                if let Some(keep) = self.peer_manager.keep_unscoped() {
                                    wasm_bindgen_futures::spawn_local(async move {
                                        if let Err(e) = keep.await {
                                            tracing::warn!(error = %e, "roster delete keep failed");
                                        }
                                    });
                                }
                            }
                        }
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        if !is_backend {
                            crate::persistence::delete_peer(peer_id);
                        }
                    }

                    // Reactive self-heal: the startup config can't reference a
                    // peer that no longer exists. If this peer was the boot
                    // target (a `Window` on it, or `home_site` on it), reset
                    // that reference so the next boot is predictable — the
                    // Settings config subscription re-renders the control too.
                    // The boot-time validation in `boot_load` is the backstop;
                    // this keeps the durable state honest (handoff §4).
                    {
                        let system_pid = self.peer_manager.system_peer_id().to_string();
                        if crate::session_config::repair_for_deleted_peer(
                            &self.peer_manager,
                            &system_pid,
                            peer_id,
                        ) {
                            tracing::info!(
                                peer_id = %peer_id,
                                "delete: repaired startup config referencing the deleted peer"
                            );
                        }
                    }

                    // §4.1a: ONE uniform call. No `peer_host_is_worker`
                    // band-aid, no caller-side Direct/Worker arm choice
                    // — `delete_peer` routes per target peer and
                    // returns a detached future (Direct already-ready,
                    // Worker awaits the proxy). Closes the delete-bug
                    // arc; the band-aid is gone.
                    let delete_future = self.peer_manager.delete_peer(peer_id);
                    let event_log = self.event_log_writer.clone();
                    #[cfg(target_arch = "wasm32")]
                    let xworker_broker = self.xworker_broker.clone();
                    let pid = peer_id.clone();
                    let task = async move {
                        match delete_future.await {
                            Ok(true) => {
                                tracing::info!(peer_id = %pid, "Deleted peer");
                                event_log.log(format!(
                                    "Deleted peer {}",
                                    &pid[..12.min(pid.len())]
                                ));
                                // Drop the broker route for this peer so
                                // `xworker://<pid>` from sibling Workers
                                // resolves to ChannelDenied rather than
                                // dispatching to a dead Worker. If the
                                // Worker hosted only this peer, its
                                // control port is now fully unrooted on
                                // the broker side.
                                #[cfg(target_arch = "wasm32")]
                                {
                                    let _ = xworker_broker.unregister_peer(&pid);
                                }
                            }
                            Ok(false) => {
                                tracing::warn!(peer_id = %pid, "Cannot delete peer (primary or not found)");
                                event_log.log(format!(
                                    "Cannot delete peer {} (primary or unknown)",
                                    &pid[..12.min(pid.len())]
                                ));
                            }
                            Err(e) => {
                                tracing::warn!(peer_id = %pid, error = %e, "delete peer failed");
                                event_log.log(format!("Delete peer failed: {e}"));
                            }
                        }
                    };
                    wasm_bindgen_futures::spawn_local(task);
                }
                Action::ClearEventLog => {
                    self.event_log_writer.clear();
                }
                Action::Execute { peer_id, handler_uri, operation, resource, params } => {
                    tracing::info!(peer = %peer_id, uri = %handler_uri, op = %operation, resource = ?resource, "Action::Execute");
                    self.handle_execute(peer_id.clone(), handler_uri.clone(), operation.clone(), resource.clone(), params.clone());
                }
                Action::DownloadFile { peer_id, handler_uri, path, filename } => {
                    tracing::info!(peer = %peer_id, uri = %handler_uri, path = %path, "Action::DownloadFile");
                    let finish = self.pull_finisher(None, None);
                    self.handle_download_file(peer_id.clone(), handler_uri.clone(), path.clone(), filename.clone(), finish, None);
                }
                Action::PullFile { peer_id, target, plan, keep } => {
                    tracing::info!(peer = %peer_id, target = %target, plan = ?plan, keep, "Action::PullFile");
                    self.handle_pull_file(peer_id.clone(), target.clone(), plan.clone(), *keep);
                }
                Action::UploadFile { peer_id, handler_uri, path, bytes, window_id } => {
                    tracing::info!(peer = %peer_id, uri = %handler_uri, path = %path, len = bytes.len(), "Action::UploadFile");
                    self.handle_upload_file(peer_id.clone(), handler_uri.clone(), path.clone(), bytes.clone(), *window_id);
                }
                Action::OfferFile { peer_id, filename, bytes } => {
                    tracing::info!(peer = %peer_id, file = %filename, len = bytes.len(), "Action::OfferFile");
                    self.handle_offer_file(peer_id.clone(), filename.clone(), bytes.clone());
                }
                Action::WithdrawOffer { peer_id, offer_id, filename } => {
                    tracing::info!(peer = %peer_id, offer = %offer_id, "Action::WithdrawOffer");
                    self.handle_withdraw_offer(peer_id.clone(), offer_id.clone(), filename.clone());
                }
                Action::SaveOwnOffer { peer_id, offer_id, filename } => {
                    tracing::info!(peer = %peer_id, offer = %offer_id, "Action::SaveOwnOffer");
                    self.handle_save_own_offer(peer_id.clone(), offer_id.clone(), filename.clone(), None);
                }
                Action::SaveKeptFile { peer_id, file_id, filename, store } => {
                    tracing::info!(peer = %peer_id, file = %file_id, store = ?store, "Action::SaveKeptFile");
                    self.handle_save_own_offer(peer_id.clone(), file_id.clone(), filename.clone(), Some(store.clone()));
                }
                Action::OfferKeptFile { peer_id, file_id, filename, store } => {
                    tracing::info!(peer = %peer_id, file = %file_id, store = ?store, "Action::OfferKeptFile");
                    self.handle_offer_kept_file(peer_id.clone(), file_id.clone(), filename.clone(), store.clone());
                }
                Action::Query { peer_id, expression } => {
                    tracing::info!(peer = %peer_id, expr_type = %expression.entity_type, "Action::Query");
                    self.handle_query(peer_id.clone(), expression.clone());
                }
                Action::Count { peer_id, expression } => {
                    tracing::info!(peer = %peer_id, expr_type = %expression.entity_type, "Action::Count");
                    self.handle_count(peer_id.clone(), expression.clone());
                }
                Action::RefreshBackendAuth { local_peer_id, backend_pid } => {
                    tracing::info!(local = %local_peer_id, backend = %backend_pid, "Action::RefreshBackendAuth");
                    self.handle_refresh_backend_auth(local_peer_id.clone(), backend_pid.clone());
                }
                Action::AuthorizePeer { local_peer_id, backend_pid, target_pid, profile } => {
                    tracing::info!(local = %local_peer_id, backend = %backend_pid, target = %target_pid, profile = %profile, "Action::AuthorizePeer");
                    self.handle_authorize_peer(local_peer_id.clone(), backend_pid.clone(), target_pid.clone(), profile.clone());
                }
            }
        }
        self.window_manager.gc_closed();
    }

    /// Connect to a remote peer (async, spawned on runtime).
    ///
    /// Direct: replicates peer.connect_to() inline — connect transport,
    /// handshake, pool the connection for subsequent execute() calls.
    /// Worker (Parity-D-narrow, PROTOCOL_VERSION=5): routes through
    /// `Peers::connect_peer` → `proxy.connect_peer` → host
    /// `Peer::connect_to`. Pooling happens inside the worker; subsequent
    /// `entity://{remote_pid}/...` execute calls flow through Parity-A's
    /// proxy.execute arm and find the pooled connection there. §4.1b
    /// unified `Peers::connect_peer` so the connect step has no
    /// caller-facing arm choice; post-connect type-fetch is still
    /// arm-specific because the worker uses the wire-shape proxy
    /// directly (avoids re-encoding through `entity_handler`).
    fn handle_connect_peer(&self, peer_id: String, addr: String) {
        // C7/AP2: connect FROM the window's bound peer, not the primary.
        // A Peer-scoped Peer Connections window can be bound to a
        // non-primary peer; routing through the primary was a reachable
        // peer-scoping bug (D15).
        let pid = peer_id;
        let log = self.event_log_writer.clone();
        let connections = self.connections_writer.clone();
        // The window-visible outcome of THIS press. Previously the only report
        // was the Event Log line below plus a `tracing::error!` on failure —
        // neither of which the Peer Connections window shows, so pressing
        // Connect cleared the box and said nothing whether it failed OR
        // succeeded (D13). Armed before the dial so the in-flight state is
        // visible too.
        let attempt = self.connect_attempt.clone();
        // Waking the window is NOT optional here. Rebuilds are subscription-
        // driven (`WindowWatch`), and this outcome lives in memory precisely so
        // it never becomes a tree entity — so no write fires, no subscription
        // fires, and the window would keep rendering the pre-press view with
        // the result sitting unread in the slot. The e2e caught exactly that:
        // the address survived the failed dial (that fix worked) while the
        // error line never appeared.
        //
        // Flags are taken from the *currently open* Peer Connections windows
        // before the dial and marked as the outcome changes. A window opened
        // later needs no flag — it renders from scratch and reads the slot.
        let watchers: Vec<crate::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && w.view.type_name() == "Peer Connections") // i18n-ignore — stable type identifier, not UI text
            .map(|w| w.view.watch().flag())
            .collect();
        let wake = move |flags: &[crate::window_watch::DirtyFlag]| {
            for f in flags {
                f.mark();
            }
        };
        attempt.set_dialing(&addr);
        wake(&watchers);

        log.log(format!("Connecting to {}...", addr));

        // Snapshot other remembered identities already recorded at THIS address.
        // A network address hosts one peer at a time, so once the (possibly
        // re-provisioned) backend answers with its current id, any *other* id at
        // the same address is definitively stale — prune it so reconnecting
        // REPLACES the dead row instead of piling up a new one (the "four dead
        // peers" bug).
        #[cfg(target_arch = "wasm32")]
        let same_addr_pids: Vec<String> = crate::connections::read_connections(&self.peer_manager)
            .into_iter()
            .filter(|c| c.addr == addr)
            .map(|c| c.remote_pid)
            .collect();

        // Evict any pooled connection to a peer remembered at THIS address
        // BEFORE reconnecting. `connect_peer` ends in an insert-if-absent pool
        // insert, so without this a repeat Connect silently keeps the existing
        // (often dead) connection — the "shows connected, but I must reconnect,
        // and even that's inconsistent" bug (`BUGLOG-2026-07-14` B3/B4/B5). A
        // fresh connect (no remembered pid here) evicts nothing and is unchanged.
        #[cfg(target_arch = "wasm32")]
        let evictions: Vec<_> = same_addr_pids
            .iter()
            .map(|stale| self.peer_manager.disconnect_peer(&pid, stale))
            .collect();

        let connect_future = self.peer_manager.connect_peer(&pid, addr.clone());

        #[cfg(target_arch = "wasm32")]
        let proxy = self.peer_manager.worker_proxy_handle_for(&pid);
        #[cfg(target_arch = "wasm32")]
        let shared = self.peer_manager.direct_peer_shared(&pid);
        #[cfg(target_arch = "wasm32")]
        let pid_for_fetch = pid.clone();

        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            // Drop stale pooled connections first (idempotent; absent = no-op),
            // so the connect below actually re-handshakes instead of no-opping
            // on insert-if-absent. Must complete before the dial.
            for ev in evictions {
                let _ = ev.await;
            }
            let remote_pid = match connect_future.await {
                Ok(p) => p,
                Err(msg) => {
                    tracing::error!("{}", msg);
                    // Surface it where the user pressed the button, carrying the
                    // reason verbatim — the Event Log line alone left the Peer
                    // Connections window showing nothing at all.
                    attempt.set_failed(&addr, &msg);
                    wake(&watchers);
                    log.log(msg);
                    return;
                }
            };
            // Record the address that just worked so this backend is
            // remembered + one-tap reconnectable (§13.2). `addr` was moved
            // in for exactly this.
            connections.add(&remote_pid);
            // Prune stale identities that were remembered at this same address
            // (a re-provisioned / wiped backend). The address just answered as
            // `remote_pid`, so any other id here is dead — drop it so the
            // known-devices list collapses to the one live row. (The pre-connect
            // eviction already tore down its pooled connection, so the kernel
            // read-model shows it disconnected; no app liveness write needed.)
            for old in &same_addr_pids {
                if old != &remote_pid {
                    connections.remove(old);
                }
            }
            // Reactive liveness is the kernel's now: `connect_and_pool` wrote
            // `system/peer/status = connected` for this handshake, which the
            // subscribed read-model surfaces — no app-side mirror write.
            log.log(format!("Connected to {}", remote_pid));
            // Report the success in the window too. This is the case that read
            // as "the button did nothing": the connect worked, and the row it
            // produced was filtered out of Known devices as infrastructure. The
            // filter is gone, but a connect must still name who answered — an
            // address can resolve to a peer whose row the user isn't watching.
            attempt.set_connected(&addr, &remote_pid);
            wake(&watchers);

            let uri = format!("entity://{}/system/tree", remote_pid);
            log.log(format!("Fetching types from {}...", remote_pid));
            let params = entity_entity::Entity::new(
                "system/empty",
                entity_ecf::to_ecf(&entity_ecf::Value::Null),
            )
            .unwrap();

            // Worker primary: route the type fetch through the proxy's
            // wire surface (avoids re-encoding through entity_handler
            // back into wire). Direct primary: use the existing
            // `make_execute_fn` flow with cloned shared state.
            if let Some(proxy) = proxy {
                let wire_params = match entity_wasm_worker_protocol::WireEntity::try_from(params) {
                    Ok(w) => w,
                    Err(e) => {
                        log.log(format!("Type fetch param conversion failed: {}", e));
                        return;
                    }
                };
                let opts = entity_wasm_worker_protocol::WireExecuteOptions {
                    resource_targets: vec!["system/type/".into()],
                    resource_exclude: vec![],
                };
                match proxy.execute(pid_for_fetch, uri, "get".into(), wire_params, opts).await {
                    Ok(result) => log.log(format!("Remote types: status {}", result.status)),
                    Err(e) => log.log(format!("Type fetch failed: {:?}", e)),
                }
                return;
            }
            if let Some(shared) = shared {
                let opts = entity_handler::ExecuteOptions {
                    resource: Some(entity_capability::ResourceTarget {
                        targets: vec!["system/type/".into()],
                        exclude: vec![],
                    }),
                    ..Default::default()
                };
                let execute_fn = entity_peer::connection::make_execute_fn(
                    shared,
                    None,
                    std::collections::HashMap::new(),
                    None,
                    None,
                entity_peer::connection::DispatchCeiling::PeerRoot,
                );
                match execute_fn(uri, "get".into(), params, opts).await {
                    Ok(result) => log.log(format!(
                        "Remote types: {}",
                        crate::format::format_handler_result(&result)
                    )),
                    Err(e) => log.log(format!("Type fetch failed: {}", e)),
                }
            }
        });
    }

    /// Start a WS listener on native (no-op on WASM).
    fn handle_start_listener(&self, addr: String) {
        #[cfg(feature = "native-ws")]
        {
            // The app's own listener belongs to the system (host) peer —
            // it feeds the system-owned listener_state (F-SYS-1).
            let pid = self.peer_manager.system_peer_id().to_string();
            let Some(peer) = self.peer_manager.peer(&pid) else { return };
            let Some(shared) = self.peer_manager.direct_peer_shared(&pid) else { return };
            peer.start_engines(&shared); // start engines on our shared state
            let log = self.event_log_writer.clone();
            let listener_writer = self.listener_state_writer.clone();

            // native-ws is a default feature but `EntityApp` is
            // wasm-only after the native-renderer removal, so this body has no
            // host in any current build. Spawn via the ambient runtime
            // (same idiom as `execute_console`/`knowledge_base`) rather
            // than a stored handle, so it stays correct if a native
            // `EntityApp` host is ever reintroduced or a test drives it.
            let listener_task = async move {
                tracing::info!(addr = %addr, "starting WebSocket listener...");
                match entity_peer::transport::WebSocketListener::bind(&addr).await {
                    Ok(listener) => {
                        let raw_addr = listener.local_addr();
                        // Resolve the actual LAN IP for the QR code.
                        let listen_addr = match local_ip_address::local_ip() {
                            Ok(ip) => {
                                // Replace 0.0.0.0 or 127.x with real LAN IP, keep port.
                                let port = listener.socket_addr().port();
                                format!("ws://{}:{}", ip, port)
                            }
                            Err(_) => raw_addr.clone(),
                        };
                        tracing::info!(addr = %listen_addr, raw = %raw_addr, "WebSocket listener started");
                        log.log(format!("Listening on {}", listen_addr));
                        listener_writer.set_address(&listen_addr);
                        if let Err(e) = entity_peer::server::run(listener, shared).await {
                            tracing::error!(error = %e, "listener stopped");
                            log.log(format!("Listener error: {}", e));
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "failed to bind listener");
                        log.log(format!("Bind failed: {}", e));
                    }
                }
            };
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(listener_task);
            } else {
                tracing::warn!("WS listener: no tokio runtime available");
            }
        }

        #[cfg(not(feature = "native-ws"))]
        {
            let _ = addr;
            tracing::warn!("WS listener not available (native-ws feature disabled)");
        }
    }

    /// Execute a handler operation via the local primary peer.
    /// handler_uri encodes the target: "system/tree" (local) or
    /// "entity://{remote_pid}/system/tree" (remote, routed via connection pool).
    /// Run an L1 query via the typed SDK helper and log the result.
    /// Replaces the generic `Action::Execute("system/query", "find", ...)`
    /// path for `find` operations so we get structured matches in the log
    /// instead of opaque envelope text.
    fn handle_query(&self, pid: String, expression: entity_entity::Entity) {
        let log = self.event_log_writer.clone();

        log.log("→ system/query find".to_string());

        let fut = self.peer_manager.query(&pid, expression);
        let task = async move {
            match fut.await {
                Ok(results) => {
                    let cursor_note = if let Some(c) = &results.cursor {
                        format!(" cursor={}", c)
                    } else {
                        String::new()
                    };
                    log.log(format!(
                        "← system/query find → {} match(es), total={}, has_more={}{}", // i18n-ignore — console diagnostic (dev log surface)
                        results.matches.len(),
                        results.total,
                        results.has_more,
                        cursor_note,
                    ));
                    for m in results.matches.iter().take(20) {
                        let included_note = if m.entity.is_some() { " [+entity]" } else { "" };
                        log.log(format!("    {} ({}){}", m.path, m.entity_type, included_note));
                    }
                    if results.matches.len() > 20 {
                        log.log(format!("    ... ({} more)", results.matches.len() - 20));
                    }
                }
                Err(e) => {
                    let msg = format!("✗ system/query find → {}", e); // i18n-ignore — console diagnostic (dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        };

        wasm_bindgen_futures::spawn_local(task);
    }

    /// Run an L1 count via the arm-aware `Peers` method and log it.
    fn handle_count(&self, pid: String, expression: entity_entity::Entity) {
        let log = self.event_log_writer.clone();

        log.log("→ system/query count".to_string());

        let fut = self.peer_manager.count(&pid, expression);
        let task = async move {
            match fut.await {
                Ok(n) => log.log(format!("← system/query count → {}", n)), // i18n-ignore — console diagnostic (dev log surface)
                Err(e) => {
                    let msg = format!("✗ system/query count → {}", e); // i18n-ignore — console diagnostic (dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        };

        wasm_bindgen_futures::spawn_local(task);
    }

    fn handle_execute(&self, pid: String, handler_uri: String, operation: String, resource: Option<String>, custom_params: Option<entity_entity::Entity>) {
        let log = self.event_log_writer.clone();

        log.log(format!(
            "→ {} {} {}",
            handler_uri, operation, resource.as_deref().unwrap_or("")
        ));

        let uri_for_log = handler_uri.clone();
        let op_for_log = operation.clone();
        // `ops::execute` self-heals a remote 403 / dead pooled connection
        // (evict + reconnect + retry once) — every dispatch chokepoints there.
        let fut = crate::ops::execute(&self.peer_manager, crate::ops::ExecuteRequest {
            peer_id: pid,
            handler_uri,
            operation,
            params: custom_params,
            resource,
        });
        wasm_bindgen_futures::spawn_local(async move {
            match fut.await {
                Ok(resp) => {
                    let msg = format!("← {} {} → {}", uri_for_log, op_for_log, resp.summary);
                    tracing::info!("{}", msg);
                    log.log(msg);
                }
                Err(e) => {
                    let msg = format!("✗ {} {} → {}", uri_for_log, op_for_log, e);
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        });
    }

    /// Pull the selected file, whichever way its peer serves it, and save it.
    ///
    /// The `match` is the *only* place the two kinds of serving peer diverge
    /// after the model decided — a share `read` (native peer, real directory)
    /// or the content-closure walk (browser peer, hash-addressed offer). The
    /// window, the row and the button are identical for both.
    #[cfg(target_arch = "wasm32")]
    fn handle_pull_file(&self, pid: String, target: String, plan: crate::action::PullPlan, keep: bool) {
        use crate::action::PullPlan;
        // The Pull card's own report of THIS press (B-13): the button disables
        // while it runs and a failure lands next to it, not only in the Results
        // pane at the bottom of the window.
        let report = self.pull_report(&target, plan.filename());
        report.start();
        let keep_to = keep.then(|| self.peer_manager.dispatch_handle(&pid)).flatten();
        if keep && keep_to.is_none() {
            let why = crate::file_offer::not_routed_message(&pid);
            self.event_log_writer.log(format!("✗ keep → {why}"));
            report.failed(&why);
            return;
        }
        let finish = self.pull_finisher(keep_to, Some(report.clone()));
        match plan {
            PullPlan::Share { path, filename } => {
                self.handle_download_file(pid, format!("entity://{target}/local/files"), path, filename, finish, Some(report))
            }
            PullPlan::Offer { blob_hex, filename } => {
                let log = self.event_log_writer.clone();
                log.log(format!("↓ pulling {} from {}...", filename, crate::views::short_pid(&target)));
                let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
                    log.log(format!("✗ pull {filename} → local peer {pid} is not routed"));
                    report.failed(&crate::file_offer::not_routed_message(&pid));
                    return;
                };
                let blob = match crate::file_offer::hash_from_id(&blob_hex) {
                    Ok(h) => h,
                    Err(e) => {
                        log.log(format!("✗ pull {filename} → unreadable content id: {e}"));
                        report.failed(&crate::i18n::t(
                            "filetransfer.pull_bad_content_id",
                            &[("why", &e)],
                        ));
                        return;
                    }
                };
                // Progress, because a closure walk is N round trips and the
                // whole of it happens between "↓ pulling" and "✓ saved". One
                // line per batch (`file_offer::FETCH_BATCH` chunks ≈ 4 MiB), and the first fires as
                // soon as the blob names its chunks — so the user learns the
                // size of the job before waiting for it. `last` suppresses the
                // repeat when a batch adds nothing (the stall path reports
                // itself, loudly, a moment later).
                let progress_log = log.clone();
                let progress_name = filename.clone();
                let progress_report = report.clone();
                let mut last = 0usize;
                let progress = move |held: usize, total: usize| {
                    if held == last && held != 0 {
                        return;
                    }
                    last = held;
                    progress_log.log(format!("↓ {progress_name} — {held}/{total} chunks"));
                    progress_report.progress(held, total);
                };
                let progress = std::cell::RefCell::new(progress);
                wasm_bindgen_futures::spawn_local(async move {
                    let on_progress = |held, total| (progress.borrow_mut())(held, total);
                    match crate::file_offer::pull_offer_with(&dispatch, &target, &blob, on_progress)
                        .await
                    {
                        Ok(bytes) => finish(filename, bytes),
                        Err(e) => {
                            log.log(format!("✗ pull {filename} → {e}"));
                            report.failed(&e.to_string());
                        }
                    }
                });
            }
        }
    }

    /// The Pull card's report handle for one press: the slot, and the dirty
    /// flags of every open window that renders it. Waking is not optional — the
    /// outcome lives in memory precisely so it never becomes a tree entity, so
    /// no write fires and no subscription fires (`handle_offer_file`'s lesson).
    #[cfg(target_arch = "wasm32")]
    fn pull_report(&self, target: &str, filename: &str) -> PullReport {
        PullReport {
            attempt: self.pull_attempt.clone(),
            watchers: self
                .window_manager
                .windows
                .iter()
                .filter(|w| w.open && w.view.type_name() == "File Transfer") // i18n-ignore — stable type identifier
                .map(|w| w.view.watch().flag())
                .collect(),
            target: target.to_string(),
            filename: filename.to_string(),
        }
    }

    /// Publish a file this device is willing to serve (`crate::file_offer`).
    ///
    /// No target: an offer is made to *whoever may read us*, not pushed at one
    /// peer — which is why this handler names no `entity://` URI and does not
    /// care whether anybody is connected right now. The manifest write dirties
    /// the offers prefix, so the window's own "you are offering" list repaints
    /// through its subscription; nothing here pokes the view.
    ///
    /// The size ceiling lives in the model (`file_offer::MAX_OFFER_BYTES`), not
    /// here — the Shell verb must be refused on the same terms as the window.
    #[cfg(target_arch = "wasm32")]
    fn handle_offer_file(&self, pid: String, filename: String, bytes: Vec<u8>) {
        let log = self.event_log_writer.clone();
        let len = bytes.len() as u64;
        // The window-visible outcome of THIS press. The Results pane below it
        // gets the same lines, but a pane at the bottom of the window is not
        // where anyone is looking on a phone — which is how every failure mode
        // of this button arrived as "I hit it and nothing happened" (D13).
        let attempt = self.offer_attempt.clone();
        // Waking the window is not optional: this outcome lives in memory
        // precisely so it never becomes a tree entity, so no write fires and no
        // subscription fires. Success would repaint anyway (the offer manifest
        // dirties the prefix this window watches) — a FAILURE would not, which
        // is exactly the case that must be visible. Same lesson, same shape as
        // `handle_connect_peer`.
        let watchers: Vec<crate::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && shows_own_files(w.view.type_name()))
            .map(|w| w.view.watch().flag())
            .collect();
        let wake = move |flags: &[crate::window_watch::DirtyFlag]| {
            for f in flags {
                f.mark();
            }
        };

        let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
            let why = crate::file_offer::not_routed_message(&pid);
            log.log(format!("✗ offer {filename} → local peer {pid} is not routed"));
            attempt.set_failed(&filename, &why);
            wake(&watchers);
            return;
        };
        attempt.set_preparing(&filename);
        wake(&watchers);
        // State the shape of the work before starting it: chunking and ingest
        // are one synchronous pass with nothing to report from inside, so the
        // count is the only honest progress an offer has.
        log.log(format!(
            "↑ offering {} ({}, ~{} chunks)…",
            filename,
            crate::file_offer::human_bytes(len),
            crate::file_offer::chunk_estimate(len)
        ));
        // The generalized row is a plain write, so it rides the same spawned
        // task — no deferral needed. Its grant is authored by
        // `share_sync`'s reconcile, which this write dirties.
        let share_writer = self.peer_manager.writer_handle_for(&pid);
        wasm_bindgen_futures::spawn_local(offer_and_publish(
            dispatch, share_writer, pid, filename, bytes, log, attempt, watchers,
        ));
    }

    /// Offer one of the files an app kept privately (`Action::OfferKeptFile`) —
    /// the deliberate act that shares it. Reads the bytes from the private store
    /// and runs the ordinary offer path, with **no app source** on the offer: an
    /// offer naming an app is one `kept_files::TakeBack` takes back, because by
    /// construction nobody chose it.
    #[cfg(target_arch = "wasm32")]
    fn handle_offer_kept_file(&self, pid: String, file_id: String, filename: String, store: crate::user_files::PrivateStore) {
        let log = self.event_log_writer.clone();
        let attempt = self.offer_attempt.clone();
        let watchers: Vec<crate::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && shows_own_files(w.view.type_name()))
            .map(|w| w.view.watch().flag())
            .collect();
        let fail = |why: String| {
            log.log(format!("✗ offer {filename} → {why}"));
            attempt.set_failed(&filename, &why);
            for f in &watchers {
                f.mark();
            }
        };
        let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
            return fail(crate::file_offer::not_routed_message(&pid));
        };
        let blob = match crate::file_offer::hash_from_id(&file_id) {
            Ok(h) => h,
            Err(e) => return fail(e),
        };
        attempt.set_preparing(&filename);
        for f in &watchers {
            f.mark();
        }
        let share_writer = self.peer_manager.writer_handle_for(&pid);
        wasm_bindgen_futures::spawn_local(async move {
            // Each of the store's namespaces in turn (`B-187`, never empty); the
            // first one's error is the one reported.
            let namespaces = store.namespaces();
            let mut read = crate::file_offer::read_own_in(&dispatch, &namespaces[0], &blob).await;
            for ns in &namespaces[1..] {
                if read.is_ok() {
                    break;
                }
                if let Ok(bytes) = crate::file_offer::read_own_in(&dispatch, ns, &blob).await {
                    read = Ok(bytes);
                }
            }
            match read {
                Ok(bytes) => {
                    offer_and_publish(dispatch, share_writer, pid, filename, bytes, log, attempt, watchers).await
                }
                Err(why) => {
                    log.log(format!("✗ offer {filename} → {why}"));
                    attempt.set_failed(&filename, &why);
                    for f in &watchers {
                        f.mark();
                    }
                }
            }
        });
    }

    /// Stop listing one of our own offers. Fire-and-forget through the writer
    /// (the removal dirties the same prefix the window watches), and worded as
    /// what it is: the listing goes, the bytes stay reachable by content id for
    /// anyone who already has one (`file_offer::withdraw_offer`).
    #[cfg(target_arch = "wasm32")]
    fn handle_withdraw_offer(&self, pid: String, offer_id: String, filename: String) {
        let log = self.event_log_writer.clone();
        let Some(writer) = self.peer_manager.writer_handle_for(&pid) else {
            log.log(format!("✗ stop offering {filename} → local peer {pid} is not routed"));
            return;
        };
        // All three removals — the manifest, the generalized share row, and the
        // offer-LIST share if this was the last offer. One expression, in
        // `file_offer`, because the Sharing window reaches the same rule.
        crate::file_offer::withdraw_offer_fully(&self.peer_manager, &writer, &pid, &offer_id);
        log.log(format!(
            "✓ stopped offering {filename} (already-shared content ids still resolve)"
        ));
    }

    /// Save one of our own offers to this device (`Action::SaveOwnOffer`).
    ///
    /// The outcome goes to the card's status slot as well as the event log, for
    /// the reason `handle_offer_file` gives: on a phone the Results pane is not
    /// where anyone is looking. Success is the download itself.
    #[cfg(target_arch = "wasm32")]
    /// `kept`: the file is one an app kept privately (`crate::kept_files`), read
    /// from that store; otherwise one of our offers.
    /// `store`: the private store holding the bytes, or `None` for an offer.
    fn handle_save_own_offer(&self, pid: String, offer_id: String, filename: String, store: Option<crate::user_files::PrivateStore>) {
        let log = self.event_log_writer.clone();
        let attempt = self.offer_attempt.clone();
        let watchers: Vec<crate::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && shows_own_files(w.view.type_name()))
            .map(|w| w.view.watch().flag())
            .collect();
        let wake = move |flags: &[crate::window_watch::DirtyFlag]| {
            for f in flags {
                f.mark();
            }
        };
        let fail = |why: String| {
            log.log(format!("✗ save {filename} → {why}"));
            attempt.set_save_failed(
                &filename,
                &crate::i18n::t("filetransfer.save_failed", &[("name", &filename), ("why", &why)]),
            );
            wake(&watchers);
        };
        let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
            fail(crate::file_offer::not_routed_message(&pid));
            return;
        };
        let blob = match crate::file_offer::hash_from_id(&offer_id) {
            Ok(h) => h,
            Err(e) => {
                fail(e);
                return;
            }
        };
        attempt.set_saving(&filename);
        wake(&watchers);
        wasm_bindgen_futures::spawn_local(async move {
            // A batch at a time into the download's parts: the file is never
            // whole in wasm (`B-153` P3b-2).
            // Each of the store's namespaces in turn (`B-187`): a folder's own,
            // then the legacy one. A walk that fails writes no download.
            let namespaces = store.map_or_else(|| vec![crate::file_offer::NAMESPACE.to_string()], |s| s.namespaces());
            let mut outcome = Err(String::new());
            for (i, ns) in namespaces.iter().enumerate() {
                let tried =
                    crate::file_offer::save_to_device(&dispatch, crate::file_offer::Holder::Local, ns, &blob, &filename, |_, _| {})
                        .await;
                if tried.is_ok() || i == 0 {
                    outcome = tried;
                }
                if outcome.is_ok() {
                    break;
                }
            }
            match outcome {
                Ok(n) => {
                    log.log(format!("✓ saved {filename} to this device ({n} bytes)"));
                    tracing::info!(file = %filename, bytes = n, "saved to this device");
                    attempt.set_saved(&filename, n);
                }
                Err(why) => {
                    log.log(format!("✗ save {filename} → {why}"));
                    attempt.set_save_failed(
                        &filename,
                        &crate::i18n::t("filetransfer.save_failed", &[("name", &filename), ("why", &why)]),
                    );
                }
            }
            wake(&watchers);
        });
    }

    /// Where pulled bytes go: the browser's downloads, or — with a dispatch
    /// handle — My files. One function for every pull, so no two of them word
    /// the outcome differently.
    #[cfg(target_arch = "wasm32")]
    fn pull_finisher(
        &self,
        keep_to: Option<crate::dispatch_handle::DispatchHandle>,
        report: Option<PullReport>,
    ) -> impl Fn(String, Vec<u8>) + 'static {
        let log = self.event_log_writer.clone();
        move |filename: String, bytes: Vec<u8>| {
            let n = bytes.len();
            match keep_to.clone() {
                Some(dispatch) => {
                    let log = log.clone();
                    let report = report.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        // ⭐ `S-2`: a kept pull is a file at the root of My
                        // files — one of the person's folders, never the legacy
                        // `user-file`. Same name again is a new version of it.
                        let kept = async {
                            let label = crate::i18n::t("files.place_hub", &[]);
                            let root = crate::person_files::ensure_root_folder(&dispatch, &label).await?;
                            let rel = crate::user_files::clean_name(&filename);
                            crate::person_files::place_bytes(&dispatch, &root, &rel, &bytes, None, None, None).await
                        };
                        match kept.await {
                            Ok(_) => {
                                log.log(format!("✓ kept {filename} in the Files Hub ({n} bytes)"));
                                report.iter().for_each(PullReport::done);
                            }
                            Err(e) => {
                                log.log(format!("✗ keep {filename} → {e}"));
                                report.iter().for_each(|r| r.failed(&e.to_string()));
                            }
                        }
                    });
                }
                None => match crate::ops::download::save_bytes(&filename, &bytes) {
                    Ok(()) => {
                        log.log(format!("✓ saved {filename} ({n} bytes)"));
                        report.iter().for_each(PullReport::done);
                    }
                    Err(e) => {
                        log.log(format!("✗ save {filename} → {e}"));
                        report.iter().for_each(|r| r.failed(&e.to_string()));
                    }
                },
            }
        }
    }

    /// Pull a file from `handler_uri` (`local/files:read` on `path`) and hand
    /// its bytes to `finish` ([`Self::pull_finisher`]: a download, or My files).
    /// Reuses the same execute path as `handle_execute` but captures the
    /// structured result (with its `included` blob/chunks) rather than
    /// logging only a summary. WASM-only.
    #[cfg(target_arch = "wasm32")]
    fn handle_download_file(
        &self,
        pid: String,
        handler_uri: String,
        path: String,
        filename: String,
        finish: impl Fn(String, Vec<u8>) + 'static,
        report: Option<PullReport>,
    ) {
        let log = self.event_log_writer.clone();
        log.log(format!("↓ pulling {}...", path));

        // Dispatch liveness is the kernel's: a transport error on this execute
        // demotes the peer to `suspect` in the read-model (the app no longer
        // guesses reachability from the outcome).
        let fut = crate::ops::execute(&self.peer_manager, crate::ops::ExecuteRequest {
            peer_id: pid,
            handler_uri,
            operation: "read".into(),
            params: None,
            resource: Some(path.clone()),
        });
        wasm_bindgen_futures::spawn_local(async move {
            match fut.await {
                Ok(resp) => {
                    // A handler-level error (e.g. 404) comes back as Ok with a
                    // non-OK status; surface it loudly rather than trying to
                    // reassemble an error entity.
                    if resp.result.status != entity_handler::STATUS_OK {
                        log.log(format!("✗ pull {} → {}", path, resp.summary));
                        report.iter().for_each(|r| r.failed(&resp.summary));
                        return;
                    }
                    match crate::ops::download::materialize(&resp.result) {
                        Ok(bytes) => finish(filename, bytes),
                        Err(e) => {
                            log.log(format!("✗ save {} → {}", filename, e));
                            report.iter().for_each(|r| r.failed(&e.to_string()));
                        }
                    }
                }
                Err(e) => {
                    log.log(format!("✗ pull {} → {}", path, e));
                    report.iter().for_each(|r| r.failed(&e.to_string()));
                }
            }
        });
    }

    /// Push `bytes` up to `handler_uri` as `local/files:write` on `path`.
    /// The handler chunks the bytes and writes the file to the peer's
    /// disk (DOMAIN-LOCAL-FILES §4.3) — the phone→desktop upload. WASM-only.
    #[cfg(target_arch = "wasm32")]
    fn handle_upload_file(&self, pid: String, handler_uri: String, path: String, bytes: Vec<u8>, window_id: crate::window::WindowId) {
        let log = self.event_log_writer.clone();
        let len = bytes.len();
        log.log(format!("↑ uploading {} ({} bytes)...", path, len));

        // S5 write-refresh: on a confirmed upload, re-list the initiating
        // window's share so the new file appears without a manual Refresh. We
        // enqueue a `ft_refresh` WindowEvent into the shared action sink (drained
        // next frame) rather than touching the view here — same mechanism the
        // window's own Refresh button uses.
        let refresh_handle = self
            .dom
            .as_ref()
            .map(|d| (d.action_sink(), d.repaint_handle()));
        // Write params: a single `bytes` field the handler decodes via
        // WriteRequestData::from_params. The params entity type is not
        // inspected by the handler; only the fields are read.
        let params_data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "bytes" => entity_ecf::Value::Bytes(bytes)
        });
        let params = match entity_entity::Entity::new("app/entity-browser/upload", params_data) {
            Ok(e) => Some(e),
            Err(e) => {
                log.log(format!("✗ upload {} → build params: {}", path, e));
                return;
            }
        };

        let write_fut = crate::ops::execute(
            &self.peer_manager,
            crate::ops::ExecuteRequest {
                peer_id: pid.clone(),
                handler_uri: handler_uri.clone(),
                operation: "write".into(),
                params,
                resource: Some(path.clone()),
            },
        );
        // Read-back verification: a `read` of the same path, dispatched only
        // after the write reports OK. If the write truly landed on the peer
        // this returns the bytes; if the "confirmed" 200 was synthetic (write
        // not actually forwarded/persisted) this 404s — turning an ambiguous
        // "says OK but no file" into a definitive signal. Built eagerly (the
        // future is `'static` and dispatches at await time), awaited after.
        let verify_fut = crate::ops::execute(
            &self.peer_manager,
            crate::ops::ExecuteRequest {
                peer_id: pid,
                handler_uri,
                operation: "read".into(),
                params: None,
                resource: Some(path.clone()),
            },
        );
        wasm_bindgen_futures::spawn_local(async move {
            let write_result = write_fut.await;
            match write_result {
                Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
                    let msg = format!("✓ FILE-XFER uploaded {} ({} bytes) — backend confirmed", path, len);
                    tracing::info!("{}", msg);
                    log.log(msg);
                    // S5 write-refresh: the file just landed — re-list the share
                    // so it shows up without the user hitting Refresh.
                    if let Some((sink, repaint)) = &refresh_handle {
                        sink.borrow_mut().push(crate::action::Action::WindowEvent {
                            window_id,
                            event: "ft_refresh".into(),
                            value: String::new(),
                        });
                        repaint();
                    }
                    // Now prove it's really there.
                    match verify_fut.await {
                        Ok(v) if v.result.status == entity_handler::STATUS_OK => {
                            let vmsg = format!("✓ FILE-XFER verified {} readable back ({})", path, v.summary.lines().next().unwrap_or("")); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                            tracing::info!("{}", vmsg);
                            log.log(vmsg);
                        }
                        Ok(v) => {
                            let vmsg = format!("✗ FILE-XFER VERIFY FAILED {} → write reported OK but read-back is {} — the write did NOT land on the peer", path, v.summary.lines().next().unwrap_or("")); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                            tracing::error!("{}", vmsg);
                            log.log(vmsg);
                        }
                        Err(e) => {
                            let vmsg = format!("✗ FILE-XFER VERIFY FAILED {} → read-back errored: {}", path, e); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                            tracing::error!("{}", vmsg);
                            log.log(vmsg);
                        }
                    }
                }
                // A handler-level rejection (403 read_only_root, 400 missing
                // bytes, …) comes back as Ok with a non-OK status. Surface it
                // at error level so it stands out RED in the tauri-run terminal
                // (greppable: "FILE-XFER") rather than getting lost in the log.
                Ok(resp) => {
                    let msg = format!("✗ FILE-XFER upload REJECTED {} → {}", path, resp.summary); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
                Err(e) => {
                    let msg = format!("✗ FILE-XFER upload FAILED {} → {}", path, e); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        });
    }

    /// Refresh the backend-auth observability surface for one backend B
    /// (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3 Step 3`). Builds the two one-shot
    /// remote reads over S's manager grant and spawns the shared derive-record
    /// task ([`derive_and_record_backend_auth`]).
    #[cfg(target_arch = "wasm32")]
    fn handle_refresh_backend_auth(&self, local_pid: String, backend_pid: String) {
        let (session_fut, policy_fut) = self.backend_auth_read_futures(&local_pid, &backend_pid);
        let prev = self.backend_auth_prev(&backend_pid);
        wasm_bindgen_futures::spawn_local(derive_and_record_backend_auth(
            session_fut,
            policy_fut,
            self.backend_auth_writer.clone(),
            self.event_log_writer.clone(),
            self.peer_manager.system_peer_id().to_string(),
            backend_pid,
            prev,
        ));
    }

    /// The mirror's current observation for a backend (for dedupe at record
    /// time). Reads the local backend-auth mirror on the system peer.
    #[cfg(target_arch = "wasm32")]
    fn backend_auth_prev(
        &self,
        backend_pid: &str,
    ) -> Option<crate::backend_auth::BackendAuthObservation> {
        let sys = self.peer_manager.system_peer_id().to_string();
        let path =
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, backend_pid);
        self.peer_manager
            .get_entity(&sys, &path)
            .map(|e| crate::backend_auth::BackendAuthObservation::from_entity(&e))
    }

    /// Build the two `'static` remote-read futures for a backend-auth refresh:
    /// B's `system/peer/session/*` (connected) and `system/capability/policy/*`
    /// (authorized). A trailing `/` makes `system/tree:get` return a
    /// single-level listing whose child keys are the peer-id keys (hex). The
    /// futures dispatch at await time, so callers may build them ahead and
    /// await them later (e.g. after an authorize).
    #[cfg(target_arch = "wasm32")]
    fn backend_auth_read_futures(
        &self,
        local_pid: &str,
        backend_pid: &str,
    ) -> (
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::ops::ExecuteResponse, String>>>>,
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::ops::ExecuteResponse, String>>>>,
    ) {
        let session_fut = crate::ops::execute(
            &self.peer_manager,
            crate::ops::ExecuteRequest {
                peer_id: local_pid.to_string(),
                handler_uri: format!("entity://{}/system/tree", backend_pid),
                operation: "get".into(),
                params: None,
                resource: Some("system/peer/session/".into()),
            },
        );
        let policy_fut = crate::ops::execute(
            &self.peer_manager,
            crate::ops::ExecuteRequest {
                peer_id: local_pid.to_string(),
                handler_uri: format!("entity://{}/system/tree", backend_pid),
                operation: "get".into(),
                params: None,
                resource: Some("system/capability/policy/".into()),
            },
        );
        (session_fut, policy_fut)
    }

    /// Authorize `target_pid` on backend B under a grant `profile`
    /// (`§2.2`, `§3 Step 3.3`). Authors `policy/{target}` on B via the
    /// capability `configure` op (over S's manager cap), mirrors the profile
    /// to the S-side `authz` entity, and re-reads the surface so the peer moves
    /// pending → authorized. The grant applies on the target's **next
    /// handshake** (the design's fresh-reconnect constraint, §3 Step 4) — this
    /// authors it; making the peer re-handshake is the reconnect affordance.
    #[cfg(target_arch = "wasm32")]
    fn handle_authorize_peer(
        &self,
        local_pid: String,
        backend_pid: String,
        target_pid: String,
        profile: String,
    ) {
        let log = self.event_log_writer.clone();
        let connections = self.connections_writer.clone();
        let writer = self.backend_auth_writer.clone();
        let system_pid = self.peer_manager.system_peer_id().to_string();

        let Some(prof) = crate::backend_auth::GrantProfile::from_token(&profile) else {
            log.log(format!("✗ authorize {} → unknown grant profile '{}'", target_pid, profile));
            return;
        };
        let params = match crate::backend_auth::build_authorize_params(&backend_pid, &target_pid, prof) {
            Ok(p) => p,
            Err(e) => {
                log.log(format!("✗ authorize {} → {}", target_pid, e));
                return;
            }
        };

        log.log(format!(
            "authorizing {} on {} as '{}'...",
            &target_pid[..12.min(target_pid.len())],
            &backend_pid[..12.min(backend_pid.len())],
            profile
        ));

        let configure_fut = crate::ops::execute(
            &self.peer_manager,
            crate::ops::ExecuteRequest {
                peer_id: local_pid.clone(),
                handler_uri: format!("entity://{}/system/capability", backend_pid),
                operation: "configure".into(),
                params: Some(params),
                resource: None,
            },
        );
        // Built ahead (dispatch at await time) so the post-authorize refresh
        // runs in the same task once the grant has landed — no self needed.
        let (session_fut, policy_fut) = self.backend_auth_read_futures(&local_pid, &backend_pid);
        let refresh_log = log.clone();
        let prev = self.backend_auth_prev(&backend_pid);

        wasm_bindgen_futures::spawn_local(async move {
            match configure_fut.await {
                Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
                    log.log(format!("✓ authorized {} on backend as '{}'", target_pid, profile));
                    // Mirror the decision locally (§4). Keyed by the target as
                    // B reports it (hex); the base58↔hex reconciliation for the
                    // app-side connection join is a step-5 item.
                    connections.set_authorized(&target_pid, &profile);
                    // Re-read so the row reclassifies pending → authorized.
                    derive_and_record_backend_auth(
                        session_fut,
                        policy_fut,
                        writer,
                        refresh_log,
                        system_pid,
                        backend_pid,
                        prev,
                    )
                    .await;
                }
                Ok(resp) => {
                    log.log(format!("✗ authorize {} REJECTED → {}", target_pid, resp.summary));
                }
                Err(e) => {
                    log.log(format!("✗ authorize {} FAILED → {}", target_pid, e));
                }
            }
        });
    }

    /// Create a backend peer via Tauri IPC (WASM only — Tauri IPC is
    /// JS-based). `EntityApp` is wasm-only; there is no native build.
    fn handle_create_backend_peer(&mut self, label: Option<String>) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::tauri_ipc::is_tauri() {
                tracing::warn!("CreateBackendPeer: not running in Tauri");
                self.event_log_writer
                    .log("Backend peers require Tauri desktop app");
                return;
            }

            let log = self.event_log_writer.clone();
            log.log("Creating backend peer...");

            // We can't mutate peer_manager from inside the async block,
            // so the IPC result is queued and picked up on the next frame
            // via a pending registration queue.
            let pending = self.pending_backend_peers.clone();

            wasm_bindgen_futures::spawn_local(async move {
                match crate::tauri_ipc::create_backend_peer(label).await {
                    Ok(info) => {
                        tracing::info!(
                            peer_id = %info.peer_id,
                            ws_addr = ?info.ws_addr,
                            "Backend peer created"
                        );
                        log.log(format!(
                            "Backend peer created: {}",
                            &info.peer_id[..12.min(info.peer_id.len())]
                        ));
                        if let Ok(mut q) = pending.lock() {
                            q.push(info);
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "Failed to create backend peer");
                        log.log(format!("Backend peer creation failed: {}", e));
                    }
                }
            });
        }

    }

    /// Start a backend peer via Tauri IPC.
    fn handle_start_backend_peer(&self, peer_id: String) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::tauri_ipc::is_tauri() { return; }
            let log = self.event_log_writer.clone();
            let pending = self.pending_backend_peers.clone();
            // Designate this system peer (S) as the backend's manager so B can
            // self-seed S's manager grant (increment 3, step 1).
            let manager_pid = self.peer_manager.system_peer_id().to_string();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::tauri_ipc::start_backend_peer(&peer_id, &manager_pid).await {
                    Ok(info) => {
                        log.log(format!(
                            "Backend peer started: {}",
                            info.ws_addr.as_deref().unwrap_or("?")
                        ));
                        if let Ok(mut q) = pending.lock() { q.push(info); }
                    }
                    Err(e) => {
                        log.log(format!("Start failed: {}", e));
                    }
                }
            });
        }
    }

    /// Stop a backend peer via Tauri IPC.
    fn handle_stop_backend_peer(&self, peer_id: String) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::tauri_ipc::is_tauri() { return; }
            let log = self.event_log_writer.clone();
            let pending = self.pending_backend_peers.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::tauri_ipc::stop_backend_peer(&peer_id).await {
                    Ok(info) => {
                        log.log("Backend peer stopped");
                        if let Ok(mut q) = pending.lock() { q.push(info); }
                    }
                    Err(e) => {
                        log.log(format!("Stop failed: {}", e));
                    }
                }
            });
        }
    }

    /// Delete a backend peer via Tauri IPC.
    fn handle_delete_backend_peer(&self, peer_id: String) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::tauri_ipc::is_tauri() { return; }
            let log = self.event_log_writer.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(e) = crate::tauri_ipc::delete_backend_peer(&peer_id).await {
                    log.log(format!("Delete failed: {}", e));
                }
            });
        }
    }

    /// Drain pending backend peer updates from async IPC results.
    /// Handles both new registrations and updates (start/stop changing addresses).
    #[cfg(target_arch = "wasm32")]
    /// Integrate Worker SDKs that finished spawning since last frame.
    /// Each attachment becomes a new `Sdk::Worker` in `Peers.sdks`;
    /// the peer it was spawned for is routed via `peer_routes`. Logs
    /// + bumps the peer-registry signal so peer-list views refresh.
    #[cfg(target_arch = "wasm32")]
    fn drain_pending_sdk_attachments(&mut self) {
        let pending: Vec<PendingSdkAttachment> =
            self.pending_sdk_attachments.borrow_mut().drain(..).collect();
        for p in pending {
            let pid = p.primary_in_sdk.clone();
            let control_port = p.control_port_main_side;
            // Snapshot the full peer-id list BEFORE `peer_mirror`
            // moves into `WorkerPeerStore::new`. Each peer hosted in
            // this Worker becomes independently reachable via
            // `xworker://` (per the upstream multi-peer
            // reachability fix).
            let all_pids_in_worker: Vec<String> = p
                .peer_mirror
                .iter()
                .map(|pi| pi.peer_id.clone())
                .collect();
            let store = crate::peers_worker::WorkerPeerStore::new(
                p.proxy,
                p.primary_in_sdk,
                p.peer_mirror,
            );
            let idx = self.peer_manager.attach_worker_sdk(store);
            // Register EVERY peer hosted in this Worker against the
            // cross-Worker broker, all pointing at the same control
            // port (clone is cheap — JsValue handle to the same JS
            // MessagePort). Backends spawned via the manual
            // `Worker::new` + `with_control_port` path supply the
            // port; legacy paths leave it None (those Workers stay
            // reachable only via WS).
            //
            // The JS `MessagePort.onmessage` slot is single-valued, so
            // the broker's last `register_peer` call overwrites the
            // prior onmessage handler — harmless because every
            // closure routes via the same `workers` map lookup. See
            // `MessagePortBroker::register_peer` docstring.
            if let Some(port) = control_port {
                for reg_pid in &all_pids_in_worker {
                    self.xworker_broker.register_peer(reg_pid.clone(), port.clone());
                }
                tracing::info!(
                    primary_pid = %pid,
                    peer_count = all_pids_in_worker.len(),
                    "registered worker peers with xworker broker"
                );
            }
            tracing::info!(
                sdk_idx = idx,
                peer_id = %pid,
                mode = %p.mode.label(),
                "attached worker SDK"
            );
            // No manual per-window dirty-mark: the end-of-frame
            // `peer_registry.sync()` writes the newly-attached peer's
            // registry entity, and every peer-aware window subscribes
            // to that prefix — so they rebuild through the ordinary
            // subscription path, same one-frame latency as the old
            // signal bump.
            self.event_log_writer.log(format!(
                "Attached {} peer {} (SDK #{})",
                p.mode.label(),
                &pid[..12.min(pid.len())],
                idx,
            ));
            let _ = p.label;
        }
    }

    /// The 1a+1b peer-creation gate (MAP §10): why a `CreatePeerWithMode`
    /// must be refused right now, or `None` when it's allowed. Composes this
    /// tab's runtime durability ([`can_persist`](Self::can_persist) — 1a) with
    /// the deployment capability flag read from the session config
    /// (`peer_creation_enabled` — 1b). Both the action handler (hard backstop,
    /// prevents the vault write) and any caller use this single decision so the
    /// guard and the hidden UI never disagree (CR-5).
    fn peer_create_refusal(&self) -> Option<&'static str> {
        let enabled = crate::session_config::read(
            &self.peer_manager,
            self.peer_manager.system_peer_id(),
        )
        .peer_creation_enabled;
        crate::session_config::peer_create_refusal_reason(self.can_persist, enabled)
    }

    /// Create a "Frontend" peer — one hosted on the primary SDK.
    ///
    /// Direct primary: create synchronously, persist the seed, set
    /// metadata, spawn the event bridge while we still hold `&mut self`.
    /// Worker primary: spawn the async round-trip; persist when it
    /// lands (the worker host installs its own event bridge).
    ///
    /// The roster is reconciled into the tree registry by the
    /// end-of-frame `peer_registry.sync()` — no signal bump here.
    /// (Backend* modes go through `handle_create_worker_peer_in_new_sdk`.)
    #[cfg(target_arch = "wasm32")]
    fn create_frontend_peer(&mut self, label: Option<String>) {
        // §4.1b: unified `Peers::create_new_peer` — Direct's future
        // resolves synchronously (already-ready) with metadata
        // installed and the event-bridge already spawned; Worker
        // awaits the host round-trip. The caller is uniform across
        // arms.
        let create_future = self.peer_manager.create_new_peer(label.clone());
        let event_log = self.event_log_writer.clone();
        let label_for_persist = label.clone();
        // Worker mode only: hand the spawned future a clone of the
        // boot port + broker Rc so the new Frontend peer can be
        // registered with the xworker broker on success. Without
        // this, runtime-added Frontends are silently unreachable via
        // `xworker://` even though the boot worker's host binds a
        // listener for them (the multi-peer reachability fix).
        // Direct mode leaves both None — nothing to register.
        let xworker_broker = self.xworker_broker.clone();
        let boot_port = self.boot_control_port.clone();
        // Roster dual-write (Brick 3): capture the system-peer writer handle +
        // id + the keep BEFORE the spawn (the future can't borrow self).
        // The roster lives on the SYSTEM peer, so writer_handle() (system-bound)
        // is correct here — NOT the per-peer writer_handle_for. The keep is
        // Some only on the Direct arm; awaiting it makes the create durable
        // across an immediate reload.
        let roster_handle = self.peer_manager.writer_handle();
        let roster_sys = self.peer_manager.system_peer_id().to_string();
        let roster_keep = self.peer_manager.keep_unscoped();
        wasm_bindgen_futures::spawn_local(async move {
            match create_future.await {
                Ok((new_pid, seed, _metadata)) => {
                    tracing::info!(peer_id = %new_pid, "Created frontend peer");
                    let keypair = entity_crypto::Keypair::from_seed(seed);
                    crate::persistence::save_peer(
                        &new_pid,
                        &keypair,
                        label_for_persist.as_deref(),
                    );
                    // Shadow the spawn-list (set A) into the authoritative
                    // roster, keyed on the seed-derived `new_pid` (BUG-A
                    // invariant: identity is always re-derived).
                    if let Some(h) = roster_handle.as_ref() {
                        crate::roster::put_entry(
                            h,
                            &roster_sys,
                            &crate::roster::RosterEntry {
                                peer_id: new_pid.clone(),
                                mode: crate::peer_mode::PeerMode::Frontend,
                                label: label_for_persist.clone(),
                            },
                        );
                        if let Some(keep) = roster_keep {
                            if let Err(e) = keep.await {
                                tracing::warn!(error = %e, "roster create keep failed (frontend)");
                            }
                        }
                    }
                    if let Some(port) = boot_port {
                        xworker_broker.register_peer(new_pid.clone(), port);
                        tracing::info!(
                            peer_id = %new_pid,
                            "registered runtime-added Frontend with xworker broker"
                        );
                    }
                    event_log.log(format!(
                        "Created peer {}",
                        &new_pid[..12.min(new_pid.len())]
                    ));
                }
                Err(e) => {
                    tracing::warn!(error = %e, "frontend create failed");
                    event_log.log(format!("Create peer failed: {e}"));
                }
            }
        });
    }

    /// Create a durable **this-tab (`frontend-idb`)** peer. The IDB
    /// `PeerContext` build is async (`Peers::build_idb_ctx`), so it runs in a
    /// `spawn_local` off the frame loop; the built ctx lands in
    /// `pending_idb_peers` and is inserted + persisted on a later frame by
    /// [`drain_pending_idb_peers`]. Direct posture only — refused loudly on a
    /// Worker primary (the UI also gates the option to Direct).
    #[cfg(target_arch = "wasm32")]
    fn create_frontend_idb_peer(&self, label: Option<String>) {
        if self.peer_manager.primary_as_direct().is_none() {
            let reason = "persistent this-tab peers require the Direct arm"; // i18n-ignore — internal arm invariant, dev log detail
            tracing::warn!(reason, "frontend-idb create refused");
            self.event_log_writer
                .log(format!("Cannot create peer: {reason}"));
            return;
        }
        let keypair = entity_crypto::Keypair::generate();
        let seed = keypair.secret_key_bytes();
        let new_pid = keypair.peer_id().to_string();
        let queue = self.pending_idb_peers.clone();
        let event_log = self.event_log_writer.clone();
        // ⛔ B-162: the key is in the vault, and the vault is KEPT (a strict
        // commit), before the build creates `entity-peer-{id}`. Otherwise a
        // crash can keep the database and lose the only key that opens it.
        // The drain saves it again with the same values; a failed build takes
        // it back out.
        crate::persistence::save_peer_with_mode(
            &new_pid,
            &keypair,
            label.as_deref(),
            crate::peer_mode::PeerMode::FrontendIdb,
        );
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = crate::persistence::keep_peer_vault().await {
                tracing::warn!(error = %e, "durable this-tab peer: the key could not be kept before the build");
            }
            match crate::peers::Peers::build_idb_ctx(keypair).await {
                Ok(ctx) => {
                    queue.borrow_mut().push(PendingIdbPeer { ctx, seed, label });
                }
                Err(e) => {
                    tracing::warn!(error = %e, "durable this-tab peer build failed");
                    crate::persistence::delete_peer(&new_pid);
                    event_log.log(format!("Create peer failed: {e}"));
                }
            }
        });
    }

    /// Start the kernel extension engines for every local peer that lacks them —
    /// the subscription **delivery** loop and the EXTENSION-NETWORK `PeerLink`
    /// bind (Piece C). Runs once per peer, tracked by `engines_started`.
    ///
    /// **Why a per-frame sweep and not a boot call.** Engines and the connection
    /// pool are both **per-peer** (`PeerShared::remote`) — S→R is a different
    /// connection from P→R — so every local peer that must answer `maintain-peer`
    /// on its own `/{peer}/system/network`, or deliver its tree changes to a
    /// remote subscriber, needs its own start. And local peers arrive *after*
    /// boot: a durable `frontend-idb` peer lands frames later
    /// ([`drain_pending_idb_peers`]), a backend peer on IPC completion. Sweeping
    /// the roster is the one wiring point that cannot miss a creation site —
    /// per-site calls are how half the peers silently end up without engines.
    ///
    /// Cheap: once a peer is settled it costs one `HashSet` hit per frame. Both
    /// *settled* outcomes are recorded — a Worker-arm peer is settled too (its
    /// engines belong in the worker), because leaving it unrecorded would re-run
    /// the router lookup for every Worker peer on every frame, forever. Only
    /// `Unknown` — a peer that may simply not be registered *yet* — is retried.
    #[cfg(target_arch = "wasm32")]
    fn sync_peer_engines(&mut self) {
        use crate::peers::EnginesStart;
        // S is not guaranteed to appear in `peer_ids()` (same reason
        // `system_overview` unions it in explicitly), and it is the one peer the
        // backend auto-connect drain depends on — so name it rather than assume.
        let mut candidates = self.peer_manager.peer_ids();
        candidates.push(self.peer_manager.system_peer_id().to_string());
        for pid in candidates {
            if self.engine_state.contains_key(&pid) {
                continue;
            }
            match self.peer_manager.start_engines(&pid) {
                EnginesStart::Started => {
                    self.engine_state.insert(pid.clone(), EnginesStart::Started);
                    tracing::info!(peer = %pid, "started kernel extension engines");
                }
                EnginesStart::NotApplicable => {
                    self.engine_state
                        .insert(pid.clone(), EnginesStart::NotApplicable);
                }
                EnginesStart::Unknown => {}
            }
        }
    }

    /// Hand every window-bound conversation to the EXTENSION-NETWORK driver, so
    /// a peer the user deliberately bound survives a drop the same way the
    /// system backend does (Piece C step 2).
    ///
    /// For each open window's `(local peer, remote peer)` pair
    /// ([`WindowView::maintained_remotes`]) this EXECUTEs `maintain-peer` on the
    /// **local peer's own** `/{local}/system/network` — not S's. The pool is
    /// per-peer, so maintaining S→R would do nothing for a conversation running
    /// on P→R. That handler 500s "not bound" until the local peer's engines are
    /// running, which [`sync_peer_engines`](Self::sync_peer_engines) guarantees
    /// on the Direct arm.
    ///
    /// One EXECUTE per pair: on 200 the pair is settled and the extension owns
    /// connect-on-drop for it. `maintain-peer` connects if needed, so binding a
    /// chat to a remembered-but-currently-offline peer now also *establishes*
    /// the connection rather than sitting inert.
    ///
    /// **Released on unbind** by the release pass below ([`Self::release_unbound_peers`]):
    /// closing the last window that binds a pair EXECUTEs the extension's
    /// `release-peer` with reason `idle` — never a bare pool eviction (AGENTS.md
    /// "evict ≠ release"), and never `shutdown`, which would hang up a peer the
    /// user may still be using elsewhere. Proven end to end by
    /// `releasing_a_conversation_stops_the_retries_but_leaves_the_connection_up`
    /// (peers.rs): after the release the connection still carries traffic, and a
    /// subsequent drop draws no dials at all.
    /// Persist the window index when — and only when — the set of window slots
    /// actually changed.
    ///
    /// # Why this is per-frame and witness-driven
    ///
    /// AP44: *if the rule needs the word "every", the structure has to enforce
    /// it.* The alternative is a write at each spawn and each close, which is
    /// correct the day it lands and wrong the first time somebody adds a third
    /// way to create a window. Deriving the answer from
    /// [`WindowManager::durable_index`] every frame and writing on a byte
    /// difference has no call site to keep in step.
    ///
    /// # Why the byte comparison and not just a put
    ///
    /// The store is content-addressed, so an identical put fires no
    /// subscription and is close to free — but it is still an L1 dispatch per
    /// frame per profile, and on the Worker arm that is a `postMessage` at
    /// 60 Hz for a value that changes a handful of times per session. The
    /// witness is the cheap half.
    ///
    /// Note this is the *opposite* of AP43's hazard rather than an instance of
    /// it: nothing renders from this entity and nothing waits on its watch, so
    /// a suppressed duplicate write cannot fail to wake a surface.
    #[cfg(target_arch = "wasm32")]
    fn sync_window_index(&mut self) {
        let index = self.window_manager.durable_index();
        let entity = index.to_entity();
        if self.window_index_witness.as_deref() == Some(entity.data.as_slice()) {
            return;
        }
        let pid = self.peer_manager.primary_peer_id().to_string();
        let path = crate::app_paths::window_index_path(crate::app_paths::APP_ID, &pid);
        tracing::debug!(
            path = %path,
            entries = index.entries.len(),
            "persisting window index"
        );
        self.window_index_witness = Some(entity.data.clone());
        self.peer_manager.dispatch_write(&pid, path, entity);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_maintained_peers(&mut self) {
        // A burst of ~1s-spaced tries (covers a peer that is up but momentarily
        // busy), then a slow retry — never a per-frame execute, and never a
        // permanent stop (see the burst-exhausted branch for why).
        const BURST_ATTEMPTS: u32 = 5;
        const BACKOFF_FRAMES: u32 = 60;
        const RETRY_COOLDOWN: u32 = 900; // ~15s between bursts

        // Collect the raw bindings — `windows` is borrowed here, and the execute
        // below needs `&self.peer_manager`. Windows with no remote binding (the
        // overwhelming majority, always) drop out immediately.
        let bindings: Vec<(String, Vec<String>)> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open)
            .map(|w| (w.view.peer_id().to_string(), w.view.maintained_remotes()))
            .filter(|(_, remotes)| !remotes.is_empty())
            .collect();

        // --- Release pass: relationships whose window is gone ---------------
        //
        // Runs BEFORE the no-bindings early return, because closing the *last*
        // chat window is precisely when this must fire. Built from the raw
        // bindings, not the engine-gated ones, so a pair is only ever released
        // when genuinely no window binds it.
        let bound_now: std::collections::HashSet<(String, String)> = bindings
            .iter()
            .flat_map(|(l, rs)| rs.iter().map(move |r| (l.clone(), r.clone())))
            .collect();
        self.release_unbound_peers(&bound_now);

        if bindings.is_empty() {
            return;
        }
        let eligible = maintain_candidates(&bindings, &self.engine_state);
        if eligible.is_empty() {
            return;
        }

        // Pass 1 — tick the per-pair state and pick out what is ready to fire
        // THIS frame. Done entirely under the lock, touching nothing else.
        //
        // This gate is load-bearing: `read_connections` in pass 2 is a tree
        // listing plus an entity read per row, and this method runs EVERY FRAME
        // (~60/s). A settled pair, a pair mid-flight, and a pair in its backoff
        // must all cost nothing but this bookkeeping — otherwise one bound
        // conversation would put a registry scan on every frame, forever.
        let mut ready: Vec<(String, String)> = Vec::new();
        let mut exhausted: Vec<(String, String)> = Vec::new();
        {
            let Ok(mut m) = self.maintained_peers.lock() else {
                return;
            };
            for (local, remote) in &eligible {
                let entry = m.entry((local.clone(), remote.clone())).or_default();
                if entry.done || entry.in_flight {
                    continue;
                }
                if entry.cooldown > 0 {
                    entry.cooldown -= 1;
                    continue;
                }
                if entry.attempts >= BURST_ATTEMPTS {
                    // Burst exhausted — slow-retry rather than give up. A FIRST
                    // maintain-peer against an unreachable peer is a 502 that
                    // drops the session (the 200-with-retry-armed contract only
                    // covers re-entry from the backoff continuation), so if we
                    // stopped here a conversation bound while its peer was
                    // offline would never become maintained — not even once the
                    // peer came back. Keep trying, slowly, until one lands.
                    entry.attempts = 0;
                    entry.cooldown = RETRY_COOLDOWN;
                    if !entry.warned {
                        entry.warned = true;
                        exhausted.push((local.clone(), remote.clone()));
                    }
                    continue;
                }
                ready.push((local.clone(), remote.clone()));
            }
        }

        // Tell the user once per unreachable relationship — outside the lock,
        // since the event log writes through the tree.
        for (local, remote) in exhausted {
            tracing::warn!(local = %local, remote = %remote, "maintain-peer: bound conversation unreachable — slow-retrying");
            self.event_log_writer
                .log(format!("Can't reach {remote} yet — still trying"));
        }

        if ready.is_empty() {
            return;
        }

        // Pass 2 — resolve addresses and fire. The address comes from the
        // KERNEL's route entity, resolved inside `read_connections`; the app
        // row itself carries no address any more (`MODEL-REMOTE-PEER-FACTS`
        // §1). Reached only when `ready` is non-empty, so the extra per-row
        // read costs nothing in the steady state where every pair is `done`.
        let addressed: std::collections::HashMap<String, String> =
            crate::connections::read_connections(&self.peer_manager)
                .into_iter()
                .filter(|r| !r.addr.is_empty())
                .map(|r| (r.remote_pid, r.addr))
                .collect();

        for (local, remote) in ready {
            let key = (local.clone(), remote.clone());
            let Some(addr) = addressed.get(&remote).cloned() else {
                // Never paired with this peer, so there is nothing to dial.
                // Charge an attempt anyway: the pair stays eligible (the user
                // may pair it at any moment) and without this it would re-read
                // the registry on every single frame.
                if let Ok(mut m) = self.maintained_peers.lock() {
                    let entry = m.entry(key).or_default();
                    entry.attempts += 1;
                    entry.cooldown = BACKOFF_FRAMES;
                }
                continue;
            };

            let fut = self.peer_manager.maintain_peer(&local, &remote, &addr);

            {
                let Ok(mut m) = self.maintained_peers.lock() else {
                    return;
                };
                let entry = m.entry(key).or_default();
                entry.in_flight = true;
                entry.attempts += 1;
                entry.cooldown = BACKOFF_FRAMES;
            }
            tracing::debug!(local = %local, remote = %remote, "maintain-peer: offering a bound conversation to the network extension");

            let state = self.maintained_peers.clone();
            let (l, r) = (local.clone(), remote.clone());
            wasm_bindgen_futures::spawn_local(async move {
                // 200 ⇒ connected AND the reconnect graph is installed; the
                // extension owns this pair from here, so settle it.
                let ok = matches!(fut.await, Ok(res) if res.status == 200);
                if let Ok(mut m) = state.lock() {
                    let entry = m.entry((l.clone(), r.clone())).or_default();
                    entry.in_flight = false;
                    if ok {
                        entry.done = true;
                        entry.warned = false;
                        tracing::info!(local = %l, remote = %r, "maintain-peer: the network extension now keeps this conversation connected");
                    }
                }
            });
        }
    }

    /// Stop maintaining relationships whose window is gone — the teardown half
    /// of [`sync_maintained_peers`].
    ///
    /// **Why `reason = "idle"` and not `"shutdown"`.** The two are different
    /// operations in the extension (§4.2): `shutdown` drops the session AND
    /// evicts the connection AND writes the terminal `released` status;
    /// anything else drops the maintain machinery but **leaves the connection
    /// up for resumption**. Closing a chat window means "stop auto-reconnecting
    /// this forever", not "hang up on a peer the user may still be using from
    /// Peer Connections or File Transfer" — so `idle` is the honest one. It
    /// also cannot strand the read-model: the connection really is still up, so
    /// `connected` remains true rather than stale.
    ///
    /// **The backend is refused.** The extension keys sessions by *remote* peer
    /// id, so on the shipped single-local-peer desktop a chat bound to B shares
    /// B's session with `drain_system_backend_connect`. Releasing that pair
    /// would tear down the backend's reconnect graph while everything still
    /// looked connected — Piece C undone, invisibly. Hence
    /// `SystemBackendConnect::identity`, which outlives the drain's own disarm.
    ///
    /// Anything that ever wants a true hang-up (a "Disconnect" affordance) must
    /// use `shutdown`, never a bare pool eviction — AGENTS.md "evict ≠ release".
    #[cfg(target_arch = "wasm32")]
    fn release_unbound_peers(&mut self, bound_now: &std::collections::HashSet<(String, String)>) {
        let backend = self
            .system_backend_connect
            .lock()
            .ok()
            .and_then(|c| c.identity.clone());

        let to_release = {
            let Ok(m) = self.maintained_peers.lock() else {
                return;
            };
            if m.is_empty() {
                return; // the common case — nothing has ever been maintained
            }
            release_candidates(
                m.iter().map(|(k, e)| (k.clone(), e.done, e.in_flight)),
                bound_now,
                backend.as_deref(),
            )
        };

        for (local, remote) in to_release {
            // Drop the bookkeeping first: this is a fire-and-forget teardown, and
            // leaving the entry would re-release it every frame.
            if let Ok(mut m) = self.maintained_peers.lock() {
                m.remove(&(local.clone(), remote.clone()));
            }
            let params = release_request_entity(&remote, "idle");
            let fut = self.peer_manager.execute(
                &local,
                format!("/{local}/system/network"),
                "release-peer".to_string(),
                params,
                entity_handler::ExecuteOptions::default(),
            );
            tracing::info!(local = %local, remote = %remote, "release-peer: no window binds this conversation any more — stopping maintain (connection left up)");
            wasm_bindgen_futures::spawn_local(async move {
                if !matches!(fut.await, Ok(r) if r.status == 200) {
                    // Not fatal: the worst case is we keep maintaining a
                    // relationship nobody asked for, which is what we did before
                    // this existed. Worth seeing, not worth retrying forever.
                    tracing::warn!("release-peer did not return 200 — the relationship stays maintained");
                }
            });
        }
    }

    /// Drain durable `frontend-idb` peers whose async build finished: insert
    /// each into the primary Direct SDK, persist it app-side (vault + roster,
    /// mode `FrontendIdb`), and checkpoint both the roster write and the new
    /// peer's own store so the create survives an immediate reload.
    #[cfg(target_arch = "wasm32")]
    fn drain_pending_idb_peers(&mut self) {
        let drained: Vec<PendingIdbPeer> =
            self.pending_idb_peers.borrow_mut().drain(..).collect();
        for PendingIdbPeer { ctx, seed, label } in drained {
            let new_pid = match self.peer_manager.insert_built_idb_peer(ctx, label.clone())
            {
                Ok(pid) => pid,
                Err(e) => {
                    tracing::warn!(error = %e, "durable this-tab peer insert failed");
                    self.event_log_writer.log(format!("Create peer failed: {e}"));
                    continue;
                }
            };
            tracing::info!(peer_id = %new_pid, "Created durable this-tab (idb) peer");
            let keypair = entity_crypto::Keypair::from_seed(seed);
            crate::persistence::save_peer_with_mode(
                &new_pid,
                &keypair,
                label.as_deref(),
                crate::peer_mode::PeerMode::FrontendIdb,
            );
            // Roster dual-write (Brick 3) on the SYSTEM peer, keyed on the
            // seed-derived id, mode = FrontendIdb. Checkpoint makes it durable.
            if let Some(h) = self.peer_manager.writer_handle() {
                crate::roster::put_entry(
                    &h,
                    self.peer_manager.system_peer_id(),
                    &crate::roster::RosterEntry {
                        peer_id: new_pid.clone(),
                        mode: crate::peer_mode::PeerMode::FrontendIdb,
                        label: label.clone(),
                    },
                );
            }
            // Keep the roster write and the NEW peer's own store (its build's
            // writes), so both survive an immediate reload. One wait covers
            // both: `keep` waits on every store this tab holds.
            if let Some(keep) = self.peer_manager.keep_unscoped() {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(e) = keep.await {
                        tracing::warn!(error = %e, "durable this-tab peer: create keep failed");
                    }
                });
            }
            self.event_log_writer.log(format!(
                "Created peer {}",
                &new_pid[..12.min(new_pid.len())]
            ));
        }
    }

    /// Spawn a new Worker SDK that hosts a fresh peer in the requested
    /// backend mode. Generates a keypair on the main thread, persists
    /// it immediately (orphans on spawn failure are benign — user can
    /// delete), then dispatches the worker spawn through
    /// [`spawn_worker_sdk_for_peer_into`].
    #[cfg(target_arch = "wasm32")]
    fn handle_create_worker_peer_in_new_sdk(
        &self,
        label: Option<String>,
        mode: crate::peer_mode::PeerMode,
    ) {
        let keypair = entity_crypto::Keypair::generate();
        let peer_id = keypair.peer_id().to_string();
        crate::persistence::save_peer_with_mode(
            &peer_id,
            &keypair,
            label.as_deref(),
            mode,
        );
        // Roster dual-write (Brick 3): shadow set A into the authoritative
        // roster on the SYSTEM peer. `peer_id` is already the seed-derived id
        // (keypair.peer_id()). Sync fn → spawn the checkpoint await.
        if let Some(h) = self.peer_manager.writer_handle() {
            crate::roster::put_entry(
                &h,
                self.peer_manager.system_peer_id(),
                &crate::roster::RosterEntry {
                    peer_id: peer_id.clone(),
                    mode,
                    label: label.clone(),
                },
            );
            if let Some(keep) = self.peer_manager.keep_unscoped() {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(e) = keep.await {
                        tracing::warn!(error = %e, "roster create keep failed (backend)");
                    }
                });
            }
        }
        spawn_worker_sdk_for_peer_into(
            self.pending_sdk_attachments.clone(),
            Some(self.event_log_writer.clone()),
            peer_id,
            keypair.secret_key_bytes().to_vec(),
            label,
            mode,
            // v11: a newly-created backend peer does not opt into WebRTC — that
            // is a later, explicit UI decision, never inferred here.
            false,
        );
    }

    /// Establish + hand off the auto-provisioned system backend (Phase 1c,
    /// `DESIGN-SYSTEM-BACKEND-PEER.md` §10.2/§10.3). EXECUTEs `maintain-peer`
    /// from S against B: the EXTENSION-NETWORK driver connects if needed AND
    /// installs the §4.1 reconnect continuation graph, so **once the first call
    /// returns 200 the extension owns reconnect-on-drop** (with its own backoff
    /// + the `system/peer/status` writes the read-model subscribes) and the app
    /// disarms — it never re-dials. All this loop does is land that first
    /// establish through the boot provision→listener-bind readiness race
    /// (a first-call failure returns 502 with no graph, so the app must retry).
    /// Requires the kernel engines running on S — the network handler's link
    /// binds there, or `maintain-peer` 500s "not bound". [`sync_peer_engines`]
    /// runs first in the frame to guarantee that.
    /// Replaces the old hand-rolled dial-and-re-dial loop (task #3 / Piece C).
    #[cfg(target_arch = "wasm32")]
    fn drain_system_backend_connect(&mut self) {
        // ~1s between tries at 60fps; a burst, then a slow retry.
        const MAX_ATTEMPTS: u32 = 8;
        const BACKOFF_FRAMES: u32 = 60;
        const RETRY_COOLDOWN: u32 = 600; // ~10s slow-retry after a failed burst

        let target = {
            let Ok(mut c) = self.system_backend_connect.lock() else {
                return;
            };
            // Disarmed ⇒ the first maintain-peer already succeeded; the
            // extension maintains from here, nothing for us to do.
            let Some(info) = c.target.clone() else {
                return;
            };
            // A maintain-peer execute is still in flight — don't fire another.
            if c.establishing {
                return;
            }
            if c.cooldown > 0 {
                c.cooldown -= 1;
                return;
            }
            if c.attempts >= MAX_ATTEMPTS {
                // Can't reach the backend yet — back off and keep retrying so a
                // backend that comes up later still gets maintained without a
                // reload. Honest per D13/S6: the kernel wrote no status (we never
                // handshook), so this app-owned "gave up" fact is the in-memory
                // dial marker (→ the link chip reads Offline, not a fake
                // "Connecting…"), not a tree write.
                c.attempts = 0;
                c.cooldown = RETRY_COOLDOWN;
                drop(c);
                self.dial_markers.set_failed(&info.peer_id);
                tracing::warn!("system backend maintain-peer failed after {MAX_ATTEMPTS} tries — backing off, will retry");
                return;
            }
            info
        };

        let Some(ws_addr) = target.ws_addr.clone() else {
            // No address to reach — clear so we don't spin.
            if let Ok(mut c) = self.system_backend_connect.lock() {
                c.target = None;
            }
            return;
        };

        // First establish in progress — surface "Connecting…" via the in-memory
        // dial marker while the boot provision→handshake latency plays out. The
        // kernel models no dialing state (ruling D); once maintain-peer lands the
        // read-model's real `connected` supersedes this and the success path
        // clears it.
        self.dial_markers.set_dialing(&target.peer_id);

        // EXECUTE `maintain-peer` from S (the frontend system peer) against B.
        // `reconnect`/`resubscribe` default true, so the request carries only
        // peer_id + address. A local execute on S's own `system/network` handler
        // — no connection pool, no self-heal.
        let system_pid = self.peer_manager.system_peer_id().to_string();
        let fut = self
            .peer_manager
            .maintain_peer(&system_pid, &target.peer_id, &ws_addr);

        {
            let Ok(mut c) = self.system_backend_connect.lock() else {
                return;
            };
            c.establishing = true;
            c.attempts += 1;
            c.cooldown = BACKOFF_FRAMES;
        }

        let state = self.system_backend_connect.clone();
        let markers = self.dial_markers.clone();
        let peer_id = target.peer_id.clone();
        wasm_bindgen_futures::spawn_local(async move {
            // 200 ⇒ established + reconnect graph installed. Anything else (a 502
            // boot-readiness race, a transport error) ⇒ leave `target` armed for
            // the next backoff retry.
            let established = matches!(fut.await, Ok(r) if r.status == 200);
            if let Ok(mut c) = state.lock() {
                c.establishing = false;
                if established {
                    // Hand off to the extension: disarm so we never fire again.
                    c.target = None;
                    c.attempts = 0;
                    c.cooldown = 0;
                }
            }
            if established {
                markers.clear(&peer_id);
            }
        });
    }

    fn drain_pending_backend_peers(&mut self) {
        let pending: Vec<crate::tauri_ipc::BackendPeerInfo> = {
            let mut q = self.pending_backend_peers.lock().unwrap();
            q.drain(..).collect()
        };
        for info in pending {
            if self.peer_manager.sdk_primary().peer_metadata(&info.peer_id).is_some() {
                // Existing peer — update metadata (addresses changed on start/stop).
                self.peer_manager.sdk_mut_primary().set_metadata(&info.peer_id, entity_sdk::sdk::PeerMetadata {
                    label: info.label.clone(),
                    persisted: true,
                    listen_addresses: info.listen_addresses(),
                });
            } else {
                // New peer — register it.
                self.peer_manager.register_backend_peer_primary(
                    info.peer_id.clone(),
                    info.label.clone(),
                    info.listen_addresses(),
                );
            }
            self.adopt_backend_rendezvous(&info);
        }
        // No signal bump: the end-of-frame `peer_registry.sync()`
        // reconciles these registered/updated backend peers into the
        // tree registry, which every peer-aware window subscribes to.
    }

    /// **The node that served this page becomes a row the user can see.**
    ///
    /// # Why this exists
    ///
    /// `src-tauri`'s app server redirects `/` → `/?webrtc_node_peer=…&webrtc_node=…`,
    /// so every device that walks over and types the desktop's address is
    /// provisioned by a URL — with an **empty connector registry**. That node was
    /// therefore invisible: it appeared in no list, `connector rm` could not
    /// remove it, and nothing on screen could name it. A fourth source of the
    /// same fact that no surface could show, which is exactly what
    /// [`Self::adopt_backend_rendezvous`]'s doc argues against for the desktop's
    /// own backend. *The principle was written down and applied to one source.*
    ///
    /// It is also what makes the precedence flip safe. With the user's selection
    /// now above the URL (`connectors::resolve_provisioning_quietly`), a
    /// returning profile that already has a selection would otherwise have **no
    /// way to reach the node this page is offering** — it would lose silently and
    /// be unlistable. As a row it loses *visibly*, and is one click away.
    ///
    /// # The rules, and each is load-bearing
    ///
    /// - **Once per load.** The URL cannot change under a running tab, and
    ///   re-deciding per frame would rewrite a row the user had just deleted —
    ///   `connector rm` would be a button that does nothing.
    /// - **Selects only when nothing is selected**, which is `plan_write`'s
    ///   existing rule and the whole of *chosen beats seeded*. A fresh profile
    ///   gets the zero-config path exactly as before; a profile with a choice
    ///   keeps it.
    /// - **Keep the label, take the address** (`plan_self_adoption`, shared with
    ///   the backend adoption). A served node's identity is durable and its port
    ///   is not — the 4041 bind falls back to an ephemeral port when something
    ///   else holds it — so a row keeping yesterday's port would rendezvous at a
    ///   process that has moved.
    /// - **The reflectors ride along.** `?webrtc_ice=` is part of the same
    ///   provisioning; dropping it would make the row resolve to a host-only
    ///   session the moment the selection sourced from it — a NAT regression
    ///   introduced by a row we wrote ourselves.
    /// - **A disagreement is reported, never resolved silently.** If this page
    ///   was served by one node and the user has chosen another, that is a fact
    ///   they need. Picking one without saying so is how the split this repairs
    ///   started.
    #[cfg(target_arch = "wasm32")]
    fn adopt_url_rendezvous(&mut self) {
        if self.url_rendezvous_adopted {
            return;
        }
        // ⛔ B-161: not until the registry is read. The adoption compares
        // against the existing row and may take the selection, and a row or a
        // selection still on disk read as absent was overwritten. Runs every
        // frame, so waiting costs one frame per pass, not the adoption.
        if crate::connectors::add_context(&self.peer_manager, self.peer_manager.system_peer_id()).is_err() {
            return;
        }
        self.url_rendezvous_adopted = true;
        let Some(p) = crate::session_config::webrtc_provisioning_from_query(&webrtc_url_query())
        else {
            return;
        };
        let sys = self.peer_manager.system_peer_id().to_string();
        let existing = crate::connectors::read_connectors(&self.peer_manager, &sys)
            .into_iter()
            .find(|c| c.node_peer_id == p.node_peer_id);
        let default_label = crate::i18n::t("connector.served_this_page", &[]);
        match crate::connectors::plan_self_adoption(
            existing.as_ref().map(|c| (c.node_addr.as_str(), c.label.as_str())),
            &p.node_addr,
            &default_label,
        ) {
            crate::connectors::AdoptPlan::Unchanged => {}
            crate::connectors::AdoptPlan::Write { label } => {
                let row = crate::connectors::Connector {
                    node_peer_id: p.node_peer_id.clone(),
                    node_addr: p.node_addr.clone(),
                    label,
                    ice: p
                        .ice_servers
                        .iter()
                        .filter(|s| !s.is_relay())
                        .flat_map(|s| s.urls.iter().cloned())
                        .collect::<Vec<_>>()
                        .join(" "),
                    // `plan_write` preserves whatever the node advertised; the
                    // caller's value is ignored by construction.
                    ice_advertised: String::new(),
                    relay: String::new(),
                    relay_username: String::new(),
                    relay_credential: String::new(),
                };
                match crate::connectors::add_connector(&self.peer_manager, &sys, &row) {
                    Ok(outcome) => tracing::info!(
                        node = %p.node_peer_id, addr = %p.node_addr,
                        selected = outcome.selected, repointed = existing.is_some(),
                        "adopted the rendezvous node this page was served by"
                    ),
                    // Never fatal: the URL still provisions this session through
                    // the precedence. What is lost is the row — the ability to
                    // name the node and to manage it.
                    Err(e) => tracing::warn!(
                        node = %p.node_peer_id, error = %e,
                        "could not write a connector row for the node that served this \
                         page — it still provisions this session, but it will not appear \
                         in the connector list"
                    ),
                }
            }
        }
        // The disagreement, said out loud. A selection pointing elsewhere is
        // legitimate and we keep it — but a person who loaded this page
        // expecting its node is owed the reason it is not the one in force.
        if let Some(sel) = crate::connectors::selected_connector(&self.peer_manager, &sys) {
            if sel.node_peer_id != p.node_peer_id {
                tracing::info!(
                    served_by = %p.node_peer_id,
                    in_force = %sel.node_peer_id,
                    "this page was served by one rendezvous node and a different one is \
                     selected — keeping your choice; the page's node is in the connector list"
                );
            }
        }
    }

    /// **If this desktop's own backend is serving a rendezvous, use it.**
    ///
    /// # The bug this closes
    ///
    /// The Tauri WebView loads `frontendDist` over Tauri's custom protocol —
    /// not over HTTP — so it never sees the SPA server's
    /// `?webrtc_node_peer=…` redirect, and unless the user typed a connector by
    /// hand it booted with **no provisioning at all**. The result, reported from
    /// the outside and reproduced: a browser on another device loads the URL this
    /// desktop is serving and meets a peer fine, while **the desktop's own UI**
    /// answers *"no signaling node"* — the one client of the rendezvous that
    /// could not find it was the process running it.
    ///
    /// # Why a connector row rather than a special case
    ///
    /// A row is the durable, user-visible, user-removable form: it shows up in
    /// Peer Connections, `connector ls` lists it, and `connector rm` gets rid of
    /// it. A hidden "and also check the backend" branch inside provisioning
    /// would be a fourth source of the same fact that no surface could show and
    /// nobody could turn off.
    ///
    /// `add_connector` **auto-selects when there is no selection and never
    /// overrides one**, so this seeds a desktop that has never been configured
    /// and stays out of the way of a user who chose a different node.
    ///
    /// # The reload, stated rather than discovered [AP22]
    ///
    /// Provisioning is consumed at boot, so the row written here installs no
    /// establisher until the next load.
    ///
    /// ⚠ **Both halves of that paragraph have since moved and the correction is
    /// the useful part.** It used to read *"`meet` works immediately anyway
    /// (`connectors::node_in_force` reads the registry at call time), but a peer
    /// met before the reload has no way to connect back"* — which described a
    /// **split**, not a workaround: meeting at a node you are not armed at is
    /// the failure, not the consolation. `node_in_force` answers from the arm
    /// now, and `arm_webrtc_if_provisioned` applies a row chosen mid-session
    /// without a reload, so the row written here takes effect on the frame after
    /// it lands and `meet` follows it. See `connectors::node_in_force`.
    fn adopt_backend_rendezvous(&mut self, info: &crate::tauri_ipc::BackendPeerInfo) {
        if !info.signaling_node {
            return;
        }
        let Some(addr) = info.ws_addr.as_deref().filter(|a| !a.is_empty()) else {
            // Serving with no address is not a state the backend reports; if it
            // ever did, a connector row with no address is unusable.
            return;
        };
        let sys = self.peer_manager.system_peer_id().to_string();
        // ⛔ B-161: not until the registry is read (the label kept below and
        // the selection the add may take are read from it). Back on the queue,
        // so the next frame's drain tries again; re-registering is idempotent.
        if crate::connectors::add_context(&self.peer_manager, &sys).is_err() {
            self.pending_backend_peers.lock().unwrap().push(info.clone());
            return;
        }
        // **A label is the user's; an address is the backend's.**
        //
        // This used to skip outright when a row with this peer-id existed, to
        // protect an edited label. That was half right and it produced a real
        // failure: the backend **identity is durable** (`~/.entity/backend-peers/
        // {peer_id}` survives every restart) while its **port is not** — the
        // 4041 bind falls back to an ephemeral port whenever 4041 is taken,
        // which is exactly what an earlier Tori still running does. So the row
        // kept the port from a previous run and the desktop rendezvoused at a
        // bucket belonging to a process that had moved, while browsers reaching
        // the live node met each other perfectly. Measured on this box: a row
        // reading `:33697` (a 20-hour-old process) against a live backend on
        // `:40805`, same peer-id, `Check` disagreeing with the table.
        //
        // So: keep the label if there is one, take the address every time.
        //
        // The decision itself is `connectors::plan_self_adoption`, where a
        // native test can read it — this method is wasm-only.
        let existing = crate::connectors::read_connectors(&self.peer_manager, &sys)
            .into_iter()
            .find(|c| c.node_peer_id == info.peer_id);
        let default_label = crate::i18n::t("connector.this_desktop", &[]);
        let label = match crate::connectors::plan_self_adoption(
            existing.as_ref().map(|c| (c.node_addr.as_str(), c.label.as_str())),
            addr,
            &default_label,
        ) {
            crate::connectors::AdoptPlan::Unchanged => return,
            crate::connectors::AdoptPlan::Write { label } => label,
        };
        if let Some(prev) = &existing {
            tracing::info!(
                node = %info.peer_id, was = %prev.node_addr, now = %addr,
                "this desktop's rendezvous moved — repointing its connector row"
            );
        }
        let row = crate::connectors::Connector {
            node_peer_id: info.peer_id.clone(),
            node_addr: addr.to_string(),
            label,
            // No reflectors and no relay: a desktop serving its own LAN needs
            // neither (`e2e-webrtc-lan` connects on host candidates alone), and
            // inventing one here would enrol a third party the user never chose.
            // If the node advertises reflectors, `learn_node_reflectors` fills
            // `ice_advertised` on the first call — which is its job, not ours.
            ice: String::new(),
            ice_advertised: String::new(),
            relay: String::new(),
            relay_username: String::new(),
            relay_credential: String::new(),
        };
        match crate::connectors::add_connector(&self.peer_manager, &sys, &row) {
            Ok(outcome) => {
                tracing::info!(
                    node = %info.peer_id, %addr, selected = outcome.selected,
                    repointed = existing.is_some(),
                    "adopted this desktop's own rendezvous"
                );
                // Only worth a line when it became the one in force; a row added
                // beside a node the user already chose changes nothing they need
                // to know about.
                if outcome.selected {
                    self.event_log_writer
                        .log(crate::i18n::t("connector.adopted_backend", &[("addr", addr)]));
                }
            }
            Err(e) => tracing::warn!(error = %e, "could not adopt the backend's rendezvous"),
        }
    }
}

/// Shared derive-and-record task for the backend-auth observability surface
/// (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3 Step 3`). Awaits the two prebuilt
/// remote reads (B's `session/*` and `policy/*`), derives pending
/// (`session ∧ ¬policy`) via `peer_auth::classify`, and records the result to
/// the local mirror. Any read failure records a `failed` observation + a loud
/// log line (§5) — never a silent blank that reads as "no peers". Shared by the
/// refresh handler and the post-authorize re-read so the two stay in lockstep.
#[cfg(target_arch = "wasm32")]
async fn derive_and_record_backend_auth(
    session_fut: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<crate::ops::ExecuteResponse, String>>>,
    >,
    policy_fut: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<crate::ops::ExecuteResponse, String>>>,
    >,
    writer: crate::backend_auth::BackendAuthWriter,
    log: EventLogWriter,
    system_pid: String,
    backend_pid: String,
    // The mirror's current observation, captured at trigger time. Used to
    // dedupe: an identical result (same rows, or the same failure) is neither
    // re-logged nor re-written — so the reactive periodic refresh is silent when
    // nothing changed, and a persistently-dead link logs its error once.
    prev: Option<crate::backend_auth::BackendAuthObservation>,
) {
    let session_keys = match session_fut.await {
        Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
            crate::backend_auth::parse_listing_keys(&resp.result.result)
        }
        Ok(resp) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("session read returned status {}", resp.result.status), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
        Err(e) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("the backend link isn't ready ({})", e), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
    };
    let policy_keys = match policy_fut.await {
        Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
            crate::backend_auth::parse_listing_keys(&resp.result.result)
        }
        Ok(resp) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("policy read returned status {}", resp.result.status), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
        Err(e) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("policy read failed ({})", e), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
    };

    // Exclude S (manager) and B (self) — base58. Sessions are hex-keyed; S's
    // base58 won't string-match its hex session key, but S holds the manager
    // policy grant → once that self-heals to hex at S's handshake, classify
    // marks S Authorized (not Pending), so it never surfaces as an *actionable*
    // row. Cleanly hiding the manager row entirely would need S's identity-hash
    // hex — a documented follow-up (the `peer_auth` keying contract).
    let mut exclude = std::collections::BTreeSet::new();
    exclude.insert(system_pid);
    exclude.insert(backend_pid.clone());
    let authorized: std::collections::BTreeSet<String> = policy_keys.into_iter().collect();
    let rows = crate::peer_auth::classify(&session_keys, &authorized, &exclude);
    let pending = rows
        .iter()
        .filter(|r| r.state == crate::peer_auth::AuthState::Pending)
        .count();
    // The read reached B and came back — B is live. Liveness is the kernel's:
    // the dispatch that just succeeded keeps `system/peer/status = connected`,
    // and a failed one would have demoted it to `suspect` — no app write here.
    let obs = crate::backend_auth::BackendAuthObservation::ok(&backend_pid, rows);
    // Dedupe: unchanged since the last read → stay silent (no event-log line, no
    // mirror rewrite → no needless repaint). Keeps the reactive periodic refresh
    // quiet when nothing's new.
    if prev.as_ref() == Some(&obs) {
        return;
    }
    log.log(format!(
        "✓ auth-refresh {} → {} connected, {} authorized, {} pending",
        backend_pid,
        session_keys.len(),
        authorized.len(),
        pending
    ));
    writer.record(&obs);
}

/// Record a loud backend-auth read failure (§5): the observation mirror gets a
/// `failed` entry (so the window renders an error banner, not "no peers") and
/// the event log gets a line.
#[cfg(target_arch = "wasm32")]
fn record_auth_failure(
    writer: &crate::backend_auth::BackendAuthWriter,
    log: &EventLogWriter,
    backend_pid: &str,
    detail: String,
    prev: &Option<crate::backend_auth::BackendAuthObservation>,
) {
    // The probe couldn't reach/read B; the failed dispatch demoted the peer to
    // `suspect` in the kernel read-model (`demote_peer_on_transport_error`) — no
    // app-side liveness write needed.
    let msg = format!("cannot read backend authorizations — {}", detail); // i18n-ignore — auth-failure diagnostic detail (dev log surface)
    let obs = crate::backend_auth::BackendAuthObservation::failed(backend_pid, msg);
    // Dedupe: the same failure is already recorded → don't re-log or re-write
    // (so a persistently-stale link logs its error once, not every refresh tick).
    if prev.as_ref() == Some(&obs) {
        return;
    }
    log.log(format!(
        "✗ auth-refresh {} → {}",
        backend_pid,
        obs.error.as_deref().unwrap_or("")
    ));
    writer.record(&obs);
}

/// The `(local, remote)` pairs worth considering for `maintain-peer` — the
/// **cheap** gates, applied before any tree I/O. Pure, so the rules are testable
/// without a DOM, a frame loop, or a wasm target; each is a way to turn a
/// working app into a broken one:
///
/// 1. **The local peer's engines must be running.** `maintain-peer` executes on
///    that peer's *own* `/{local}/system/network`; unbound, it 500s. A Worker-arm
///    peer (engines live in the worker, unwired) is dropped **silently** — not
///    backed off — because its chat still delivers over the poll, and burning a
///    retry burst to tell the user a working conversation is "unreachable" would
///    be a lie.
/// 2. **Never self-maintain.** The handler rejects it, and an unbound chat
///    window's conversation is with itself.
///
/// Duplicates are collapsed: two windows bound to the same peer are one
/// relationship, not two.
///
/// The remaining gate — *do we know an address to dial?* — is deliberately NOT
/// here: answering it costs a registry read, so it belongs in the caller's
/// second pass, where a miss can charge a backoff instead of re-asking every
/// frame.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn maintain_candidates(
    bindings: &[(String, Vec<String>)],
    engines: &std::collections::HashMap<String, crate::peers::EnginesStart>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (local, remotes) in bindings {
        if local.is_empty() {
            continue;
        }
        if engines.get(local) != Some(&crate::peers::EnginesStart::Started) {
            continue;
        }
        for remote in remotes {
            if remote == local || remote.is_empty() {
                continue;
            }
            let pair = (local.clone(), remote.clone());
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

/// Which maintained pairs should stop being maintained. Pure, because every
/// rule here is a way to break something that currently works:
///
/// 1. **Only pairs we actually established** (`done`). A pair still mid-flight
///    is not ours to tear down yet.
/// 2. **Only when no window binds it.** A second window on the same
///    conversation keeps it alive — this is why the caller passes the *raw*
///    window bindings rather than the engine-gated ones.
/// 3. **Never the system backend.** The extension keys sessions by remote peer
///    id, so on a single-local-peer desktop a chat bound to B shares B's
///    session with the backend drain; releasing it would kill the backend's
///    reconnect graph while everything still looked connected.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn release_candidates(
    maintained: impl Iterator<Item = ((String, String), bool, bool)>,
    bound_now: &std::collections::HashSet<(String, String)>,
    system_backend: Option<&str>,
) -> Vec<(String, String)> {
    maintained
        .filter(|(_, done, in_flight)| *done && !*in_flight)
        .map(|(pair, _, _)| pair)
        .filter(|pair| !bound_now.contains(pair))
        .filter(|(_, remote)| Some(remote.as_str()) != system_backend)
        .collect()
}

/// Build the `release-peer` request entity (EXTENSION-NETWORK §4.2). `reason`
/// is load-bearing, not a label: `"shutdown"` evicts the connection and writes
/// the terminal status, anything else keeps the connection for resumption.
#[cfg(target_arch = "wasm32")]
fn release_request_entity(peer_id: &str, reason: &str) -> entity_entity::Entity {
    let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
        (entity_ecf::text("peer_id"), entity_ecf::text(peer_id)),
        (entity_ecf::text("reason"), entity_ecf::text(reason)),
    ]));
    entity_entity::Entity::new(entity_network::TYPE_RELEASE_REQUEST, data)
        .expect("release-request entity construction is infallible")
}

/// The always-on status-bar summary (`N windows · M peers · Saved`).
///
/// **One expression, in [`crate::status_bar`]** — it is both the bar's narrowest
/// tier and its fallback, so a copy here would be a second wording for one
/// phrase with nothing keeping them equal (C15). It lived here until
/// 2026-09-16, when the bar became a list of segments.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn status_summary(windows: usize, peers: usize, can_persist: bool) -> String {
    crate::status_bar::summary_text(windows, peers, can_persist)
}

#[cfg(test)]
mod maintain_candidates_tests {
    use super::maintain_candidates;
    use crate::peers::EnginesStart;
    use std::collections::HashMap;

    fn engines(pairs: &[(&str, EnginesStart)]) -> HashMap<String, EnginesStart> {
        pairs.iter().map(|(p, s)| (p.to_string(), *s)).collect()
    }

    #[test]
    fn a_bound_conversation_on_an_engined_peer_is_maintained() {
        let out = maintain_candidates(
            &[("local".into(), vec!["remote".into()])],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert_eq!(out, vec![("local".to_string(), "remote".to_string())]);
    }

    /// The Worker arm runs its peers' engines inside the worker, which is not
    /// wired — `maintain-peer` there 500s "network handler not bound". Firing
    /// anyway would burn a retry burst and tell the user a conversation that is
    /// delivering fine over the poll is unreachable.
    #[test]
    fn a_worker_arm_peer_is_skipped_not_attempted() {
        let out = maintain_candidates(
            &[("local".into(), vec!["remote".into()])],
            &engines(&[("local", EnginesStart::NotApplicable)]),
        );
        assert!(
            out.is_empty(),
            "no maintain without the local peer's engines"
        );
    }

    /// A peer still being built has no entry at all — also not eligible yet.
    #[test]
    fn a_peer_without_settled_engines_is_skipped() {
        let out = maintain_candidates(
            &[("local".into(), vec!["remote".into()])],
            &HashMap::new(),
        );
        assert!(out.is_empty());
    }

    #[test]
    fn self_maintain_is_never_offered() {
        let out = maintain_candidates(
            &[("local".into(), vec!["local".into()])],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert!(out.is_empty(), "the handler rejects maintaining self");
    }

    /// Two windows bound to the same peer are ONE relationship. Without the
    /// dedupe each would run its own burst against the same target.
    #[test]
    fn two_windows_on_the_same_pair_collapse_to_one() {
        let out = maintain_candidates(
            &[
                ("local".into(), vec!["remote".into()]),
                ("local".into(), vec!["remote".into()]),
            ],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert_eq!(out.len(), 1);
    }

    /// A group conversation must maintain every participant — maintaining only
    /// the first would leave the rest of the room to drop silently.
    #[test]
    fn every_participant_of_a_group_is_maintained() {
        let out = maintain_candidates(
            &[("local".into(), vec!["r1".into(), "r2".into(), "r3".into()])],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert_eq!(out.len(), 3);
    }

    /// Two different local peers may each hold their own relationship with the
    /// SAME remote — the pool is per-peer, so those are two distinct
    /// connections and both need maintaining.
    #[test]
    fn the_same_remote_under_two_local_peers_is_two_relationships() {
        let out = maintain_candidates(
            &[
                ("localA".into(), vec!["remote".into()]),
                ("localB".into(), vec!["remote".into()]),
            ],
            &engines(&[
                ("localA", EnginesStart::Started),
                ("localB", EnginesStart::Started),
            ]),
        );
        assert_eq!(out.len(), 2, "per-peer pool ⇒ per-peer maintain");
    }
}

#[cfg(test)]
mod release_candidates_tests {
    use super::release_candidates;
    use std::collections::HashSet;

    fn pair(l: &str, r: &str) -> (String, String) {
        (l.to_string(), r.to_string())
    }

    fn bound(pairs: &[(&str, &str)]) -> HashSet<(String, String)> {
        pairs.iter().map(|(l, r)| pair(l, r)).collect()
    }

    #[test]
    fn a_maintained_pair_with_no_window_left_is_released() {
        let out = release_candidates(
            [(pair("local", "remote"), true, false)].into_iter(),
            &bound(&[]),
            None,
        );
        assert_eq!(out, vec![pair("local", "remote")]);
    }

    #[test]
    fn a_pair_a_window_still_binds_is_kept() {
        let out = release_candidates(
            [(pair("local", "remote"), true, false)].into_iter(),
            &bound(&[("local", "remote")]),
            None,
        );
        assert!(out.is_empty(), "a bound conversation must stay maintained");
    }

    /// A second window on the same conversation keeps it alive — closing one of
    /// two chats with the same peer must not stop maintaining it.
    #[test]
    fn one_of_two_windows_closing_keeps_the_relationship() {
        // Both windows collapse to the same pair, so the pair is still bound.
        let out = release_candidates(
            [(pair("local", "remote"), true, false)].into_iter(),
            &bound(&[("local", "remote")]),
            None,
        );
        assert!(out.is_empty());
    }

    /// THE TRAP: the extension keys sessions by remote peer id, so on the
    /// shipped single-local-peer desktop a chat bound to the backend shares the
    /// backend's session. Releasing it would tear down the backend's reconnect
    /// graph while everything still looked connected — Piece C undone.
    #[test]
    fn the_system_backend_is_never_released() {
        let out = release_candidates(
            [(pair("local", "backend"), true, false)].into_iter(),
            &bound(&[]),
            Some("backend"),
        );
        assert!(
            out.is_empty(),
            "releasing B would kill the backend's reconnect graph"
        );
    }

    /// Not established yet, or an execute still in flight — not ours to tear
    /// down on this frame.
    #[test]
    fn unestablished_or_in_flight_pairs_are_left_alone() {
        let out = release_candidates(
            [
                (pair("local", "pending"), false, false),
                (pair("local", "inflight"), true, true),
            ]
            .into_iter(),
            &bound(&[]),
            None,
        );
        assert!(out.is_empty());
    }
}

#[cfg(test)]
mod settings_recheck_tests {
    use super::settings_recheck_due;

    /// Once a second, and immediately on the first frame.
    #[test]
    fn a_settings_recheck_is_due_once_a_second_and_on_the_first_frame() {
        assert!(settings_recheck_due(0.0, 1.0), "the first frame must not wait a second");
        assert!(!settings_recheck_due(1_000.0, 1_500.0), "half a second is not due");
        assert!(settings_recheck_due(1_000.0, 2_000.0), "exactly a second is");
        assert!(settings_recheck_due(1_000.0, 9_000.0));
    }

    /// ⚠ **A clock that went backwards must not wedge the switch.** This is the
    /// same class as the defect this function exists to fix: the whole point is
    /// that the re-read cannot be stopped by anything the setting controls, and
    /// `Date::now()` is a wall clock that an NTP step or a suspend can move
    /// backwards. Never-due is the failure mode with no way out of it.
    #[test]
    fn a_clock_that_went_backwards_is_due_rather_than_never_due() {
        assert!(settings_recheck_due(9_000.0, 1_000.0));
        assert!(settings_recheck_due(f64::NAN, 1_000.0));
    }
}

#[cfg(test)]
mod status_summary_tests {
    use super::status_summary;

    #[test]
    fn pluralizes_and_labels_durability() {
        // Counts route through t_plural, which bidi-isolates the {n} arg
        // (U+2068 … U+2069) so numbers render correctly in RTL locales too.
        assert_eq!(
            status_summary(1, 1, true),
            "\u{2068}1\u{2069} window · \u{2068}1\u{2069} peer · Saved"
        );
        assert_eq!(
            status_summary(3, 2, true),
            "\u{2068}3\u{2069} windows · \u{2068}2\u{2069} peers · Saved"
        );
        assert_eq!(
            status_summary(0, 0, false),
            "\u{2068}0\u{2069} windows · \u{2068}0\u{2069} peers · Not saved"
        );
    }
}

/// **The late §6.5 arm — the decision that removes the reload.**
///
/// Native because `decide_late_arm` is pure; the wiring that consumes it is
/// behind `cfg(wasm32)` and reads the URL and localStorage, which is exactly why
/// the decision was split out. `crate::late_establish` gates the slot itself.
#[cfg(test)]
mod late_arm_tests {
    use super::*;
    use crate::session_config::{IceServer, WebRtcProvisioning};

    fn prov(node: &str) -> WebRtcProvisioning {
        WebRtcProvisioning {
            node_peer_id: node.to_string(),
            node_addr: format!("ws://{node}.lan:4041"),
            ice_servers: Vec::new(),
            poll_interval_ms: None,
            max_deadline_ms: None,
        }
    }

    /// Tests below were written against node strings; `p` keeps them readable.
    fn p(node: &str) -> Option<WebRtcProvisioning> {
        Some(prov(node))
    }

    /// **The regression, stated as a test.** A fresh profile boots with nothing
    /// resolving, the user adds a rendezvous node, and the very next frame must
    /// arm — no reload. Before this, the seam was a constructor argument and the
    /// whole first session was unreachable: peers met and no message moved.
    #[test]
    fn a_node_chosen_after_boot_arms_without_a_reload() {
        assert_eq!(
            decide_late_arm(true, None, p("2KNodeA").as_ref()),
            LateArm::Armed { node: "2KNodeA".to_string(), replaced: None },
            "a node chosen after boot must arm the running peer, not wait for a reload"
        );
    }

    /// The steady state, hit on every frame after the first. It must be
    /// distinguishable from "nothing to do because nothing is configured", or a
    /// per-frame caller writes and logs forever (AP43).
    #[test]
    fn an_already_armed_slot_is_not_re_armed_every_frame() {
        assert_eq!(
            decide_late_arm(true, p("2KNodeA").as_ref(), p("2KNodeA").as_ref()),
            LateArm::AlreadyArmed
        );
        assert_ne!(
            decide_late_arm(true, p("2KNodeA").as_ref(), p("2KNodeA").as_ref()),
            LateArm::NoProvisioning,
            "already armed and nothing configured are different facts — only one \
             of them means the user still has to act"
        );
    }

    /// Switching connectors mid-session re-points the live establisher and names
    /// what it left, so the log can state the transition rather than a bare
    /// "armed" that reads as a first install.
    #[test]
    fn switching_connectors_re_points_the_live_establisher() {
        assert_eq!(
            decide_late_arm(true, p("2KNodeA").as_ref(), p("2KNodeB").as_ref()),
            LateArm::Armed {
                node: "2KNodeB".to_string(),
                replaced: Some("2KNodeA".to_string())
            }
        );
    }

    /// Nothing configured stays nothing configured — this must never invent an
    /// arm, or a profile with no node would report itself reachable and the meet
    /// warning would go silent for the case it exists to cover.
    #[test]
    fn no_provisioning_never_arms() {
        assert_eq!(decide_late_arm(true, None, None), LateArm::NoProvisioning);
        assert_eq!(
            decide_late_arm(true, p("2KNodeA").as_ref(), None),
            LateArm::NoProvisioning,
            "a resolve that stops answering does not disarm what is already \
             working — this session keeps the establisher it has"
        );
    }

    /// **No slot outranks everything**, and it is its own outcome rather than
    /// folded into `NoProvisioning`: the ephemeral in-memory fallback and the
    /// Worker arm have nowhere to install, so a node resolving changes nothing
    /// and the difference is what stops a caller retrying forever.
    #[test]
    fn a_profile_with_no_slot_reports_that_rather_than_a_missing_node() {
        assert_eq!(decide_late_arm(false, None, p("2KNodeA").as_ref()), LateArm::NoSlot);
        assert_eq!(decide_late_arm(false, None, None), LateArm::NoSlot);
        assert_ne!(
            decide_late_arm(false, None, p("2KNodeA").as_ref()),
            LateArm::NoProvisioning,
            "nowhere to install and nothing to install are different problems"
        );
    }

    /// **The same node with new reflectors re-arms.** A connector's §4.5.1
    /// reflectors land a moment after it is added; a decision keyed on the node
    /// alone armed without them and never looked again, which left a reload as
    /// the only way to pick them up.
    #[test]
    fn the_same_node_with_learned_reflectors_re_arms() {
        let bare = prov("2KNodeA");
        let mut learned = prov("2KNodeA");
        learned.ice_servers.push(IceServer {
            urls: vec!["stun:192.168.1.10:3478".to_string()],
            username: None,
            credential: None,
        });
        assert_eq!(
            decide_late_arm(true, Some(&bare), Some(&learned)),
            LateArm::Armed { node: "2KNodeA".to_string(), replaced: Some("2KNodeA".to_string()) },
            "reflectors learned after the add must reach the running establisher"
        );
        assert_eq!(
            decide_late_arm(true, Some(&learned), Some(&learned)),
            LateArm::AlreadyArmed,
            "and once applied, the next frame must be quiet again (AP43)"
        );
    }

    /// Four outcomes, all reachable, none merged — the count asserted so a fifth
    /// cannot quietly reuse one of these.
    #[test]
    fn every_late_arm_outcome_is_reachable_and_distinct() {
        let outcomes = [
            decide_late_arm(false, None, None),
            decide_late_arm(true, None, None),
            decide_late_arm(true, p("n").as_ref(), p("n").as_ref()),
            decide_late_arm(true, None, p("n").as_ref()),
        ];
        let mut seen = std::collections::BTreeSet::new();
        for o in &outcomes {
            assert!(
                seen.insert(format!("{o:?}").split(' ').next().unwrap().to_string()),
                "two inputs collapsed onto the same outcome: {outcomes:?}"
            );
        }
        assert_eq!(seen.len(), 4);
    }
}

/// The windows an offer/save/keep press wakes: both surfaces that list this
/// device's own files (File Transfer's offers and kept files, and the Files
/// window). A handler that woke only one would leave the other showing a press
/// that never finished.
#[cfg(target_arch = "wasm32")]
/// One Pull press's report handle (`EntityApp::pull_report`): writes the slot and
/// wakes the File Transfer windows that render it. Every terminal path of a pull
/// calls exactly one of `done` / `failed`, or the button stays disabled for the
/// rest of the session.
#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
struct PullReport {
    attempt: crate::pull_attempt::PullAttempt,
    watchers: Vec<crate::window_watch::DirtyFlag>,
    target: String,
    filename: String,
}

#[cfg(target_arch = "wasm32")]
impl PullReport {
    fn wake(&self) {
        for f in &self.watchers {
            f.mark();
        }
    }
    fn start(&self) {
        self.attempt.start(&self.target, &self.filename);
        self.wake();
    }
    fn progress(&self, held: usize, total: usize) {
        self.attempt.progress(&self.target, &self.filename, held, total);
        self.wake();
    }
    fn done(&self) {
        self.attempt.done(&self.target, &self.filename);
        self.wake();
    }
    fn failed(&self, why: &str) {
        self.attempt.failed(&self.target, &self.filename, why);
        self.wake();
    }
}

fn shows_own_files(type_name: &str) -> bool {
    matches!(type_name, "File Transfer" | "Files") // i18n-ignore — stable type identifiers, not UI text
}

/// Offer `bytes` under `filename` and publish its share row — the one offer path,
/// shared by a file a person picked (`handle_offer_file`) and a file an app kept
/// that the person chose to share (`handle_offer_kept_file`).
#[cfg(target_arch = "wasm32")]
#[allow(clippy::too_many_arguments)]
async fn offer_and_publish(
    dispatch: crate::dispatch_handle::DispatchHandle,
    share_writer: Option<crate::writer_handle::WriterHandle>,
    share_pid: String,
    filename: String,
    bytes: Vec<u8>,
    log: EventLogWriter,
    attempt: crate::offer_attempt::OfferAttempt,
    watchers: Vec<crate::window_watch::DirtyFlag>,
) {
    let wake = |flags: &[crate::window_watch::DirtyFlag]| {
        for f in flags {
            f.mark();
        }
    };
    match crate::file_offer::offer_file(&dispatch, &filename, &bytes).await {
        Ok(offer) => {
            log.log(format!(
                "✓ offering {} ({}) — id {}",
                offer.name,
                crate::file_offer::human_bytes(offer.size),
                offer.id()
            ));
            attempt.set_offered(&offer.name, offer.size);
            wake(&watchers);
            if let Some(writer) = share_writer {
                // Both share rows, the offer's and the offer LIST's (`B-102`).
                let now = crate::share::now_epoch_ms();
                for e in crate::file_offer::publish_offer_shares(&writer, &share_pid, &offer, now) {
                    tracing::warn!(error = %e, "offer share publish failed");
                }
            }
        }
        Err(e) => {
            log.log(format!("✗ offer {filename} → {e}"));
            attempt.set_failed(&filename, &e);
            wake(&watchers);
        }
    }
}
