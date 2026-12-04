//! System Overview window model — the live view of the **System backend** peer
//! (B): its identity/status (polled from `list_backend_peers`), the S↔B
//! connection (read from the connections registry), and a tail of B's native
//! `tracing` output (polled from `backend_log_tail`).
//!
//! Cloneable (`Arc<Mutex<_>>`) so the async poll loop can hold a `Weak` and
//! write results back, then flip the window's [`DirtyFlag`] — the same
//! async-fetch-then-repaint pattern as the File Transfer browse cache. State is
//! in-memory (the log ring is process-lifetime only, DESIGN §7), reset when the
//! window closes.

use std::sync::{Arc, Mutex};

use crate::adapters::entity::peers::Peers;

use super::output::{
    AppServerView, BackendStatusView, NativePeerSwitch, SystemOverviewOutput,
};

pub use crate::adapters::desktop::peer_display::SYSTEM_BACKEND_LABEL;

/// Tree prefix B shares its filesystem root at. Shown in the status panel so
/// the operator knows where shared files live in B's namespace.
///
/// ⭐ **Re-exported, not defined** — one app-side home for the value
/// ([`crate::domain::files::local_files::SHARE_PREFIX`], `B-75` increment 1). See the note
/// there about the backend's own third copy.
pub use crate::domain::files::local_files::SHARE_PREFIX;

/// Log levels the window's control offers, coarsest → finest — must match
/// `src-tauri`'s `backend_log::LEVELS`. `off` silences the backend.
pub const LEVELS: &[&str] = &["off", "error", "warn", "info", "debug", "trace"];

/// Client-side cap on retained log lines. Independent of (and ≤) the server
/// ring; keeps the DOM `<pre>` bounded on a long session.
const MAX_LINES: usize = 2000;

// ⛔ The two backend-auth cadences moved to
// `crate::adapters::desktop::device_authorizations::PendingDevices` with the decision that read
// them (`B-107` step 3). Deleted rather than left here unused: a constant whose
// consumer is gone reads like a cadence this window still owns.

/// Backend identity + lifecycle, as last polled. Plain owned strings so the
/// model compiles + unit-tests natively (the IPC types are wasm-only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackendStatus {
    pub peer_id: String,
    pub status: String,
    pub ws_addr: Option<String>,
    /// Whether the backend is serving `system/signaling` right now — browsers
    /// on this LAN can rendezvous through it. Part of the polled identity so a
    /// change to it dirties the view like any other (the poll compares the
    /// whole struct); a field left out here is a toggle whose result never
    /// repaints.
    pub signaling_node: bool,
    /// The internet-reachable address the router is forwarding here, when one
    /// is open. **`None` is four situations** — not asked, probing, refused,
    /// CGNAT — told apart by `port_mapping` + `port_mapping_note`.
    pub external_addr: Option<String>,
    pub port_mapping: bool,
    pub port_mapping_note: Option<String>,
    /// The persisted *run the native peer* setting. Part of the polled
    /// identity, so the switch repaints when it changes.
    pub enabled: bool,
}

#[derive(Default)]
struct Inner {
    /// The `system-backend` peer as last seen; `None` until first poll returns
    /// (or if it isn't provisioned — shouldn't happen post-Phase-1).
    backend: Option<BackendStatus>,
    /// Whether the backend list has been polled at least once (distinguishes
    /// "not provisioned" from "not fetched yet" — honest empty state, D13).
    fetched: bool,
    /// Tailed log lines in seq order.
    lines: Vec<String>,
    /// Cursor for the next `backend_log_tail` poll.
    cursor: u64,
    /// The backend's on-disk shared-files directory, fetched once (it doesn't
    /// change). `None` until fetched / if the share root couldn't be resolved.
    share_path: Option<String>,
    /// Whether the desktop's tray is up (closing the window hides it). Fetched
    /// once at open; `None` until then.
    tray_up: Option<bool>,
    /// Current backend log level (`off`/…/`trace`). Fetched once at open, then
    /// updated optimistically when the user changes the level control.
    level: String,
    /// What the SPA server is doing — whether another device can load the app
    /// from this desktop, and whether it arrives provisioned.
    ///
    /// Stored **already graded** rather than as the raw IPC report: the IPC type
    /// is `wasm32`-only, and holding it here would drag the whole model out of
    /// `make test`'s reach.
    app_server: AppServerView,
}

#[derive(Clone, Default)]
pub struct SystemOverviewModel {
    inner: Arc<Mutex<Inner>>,
}

impl SystemOverviewModel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build the render output. B's **identity and connection state come from
    /// the entity registries**, not the Tauri IPC poll: the peer registry
    /// (frame-loop populated at boot, window-independent) gives B's id + listen
    /// address, and the kernel liveness read-model (`system/peer/status`) gives
    /// the live S↔B link. So the window shows the real state the instant B
    /// registers at
    /// boot — no waiting for this window's own poll to warm up — and the same
    /// reads work unchanged the day B is a remote peer over a connection instead
    /// of a local native process. The IPC poll now only *supplements*:
    /// native-process-local facts not in the tree (lifecycle status string,
    /// logs, share path, log level).
    pub fn render_output(
        &self,
        peers: &Peers,
        dials: &crate::adapters::connectivity::dial_markers::DialMarkers,
    ) -> SystemOverviewOutput {
        let inner = self.inner.lock().unwrap();

        // B = the peer-registry record classified System + Native (same
        // structural test the Peers roster / System Overview cards use — no
        // magic label string, no IPC).
        let modes = crate::adapters::storage::persistence::peer_modes();
        let native = crate::adapters::storage::peer_registry::read_registry(peers).into_iter().find(|r| {
            let d = crate::adapters::desktop::peer_display::PeerDescriptor::describe(peers, &r.peer_id, &modes);
            d.role == crate::adapters::desktop::peer_display::PeerRole::System
                && d.runtime == crate::adapters::desktop::peer_display::PeerRuntime::Native
        });

        // Live S↔B link, in the one §4c vocabulary — the KERNEL liveness
        // read-model (`system/peer/status`, subscribed below) resolved against
        // the app-owned `Dialing` transient (the in-memory dial marker).
        // `connected` is now the kernel's real `connected` (not the old lenient
        // "registered AND not Unreachable", which lied through a mid-session drop
        // the mirror missed); `dialing` still reads "Connecting…" during the boot
        // dial gap, before the kernel writes any status.
        let display = native.as_ref().map(|r| {
            crate::adapters::connectivity::peer_liveness::conn_display(
                crate::adapters::connectivity::peer_liveness::liveness_of(peers, &r.peer_id),
                dials.hint(&r.peer_id),
            )
        });
        let connected = display == Some(crate::adapters::connectivity::peer_liveness::ConnDisplay::Connected);
        let dialing = display == Some(crate::adapters::connectivity::peer_liveness::ConnDisplay::Dialing);

        // Who is connected to B, and what each sees, is Connections' list
        // (`REFERENCE-CONNECTIONS-UI` §3): this window only points there.
        let has_connections = native.is_some();

        let backend_view = native.as_ref().map(|r| {
            let short = r.peer_id.chars().take(12).collect::<String>();
            // Listen address from the registry; the IPC-polled one is a fallback.
            let ws_addr = r
                .listen_addresses
                .first()
                .cloned()
                .or_else(|| inner.backend.as_ref().and_then(|b| b.ws_addr.clone()));
            // Lifecycle string ("running"/"stopped") is genuine native-process
            // state not in the tree — take it from the IPC poll when present;
            // else derive from the link so the row is never blank.
            let status = inner
                .backend
                .as_ref()
                .map(|b| b.status.clone())
                .unwrap_or_else(|| if connected { "running".into() } else { "starting…".into() });
            // Only the IPC poll knows this — it is native-process state, not a
            // tree fact, and there is no registry fallback. Absent poll ⇒ not
            // serving, which is the truthful reading of "we do not know yet".
            let signaling_node = inner
                .backend
                .as_ref()
                .is_some_and(|b| b.signaling_node);
            // Same reasoning as `signaling_node`: only the IPC poll knows any
            // of this, and an absent poll means "not asking", which is the
            // truthful reading of not knowing yet.
            let (external_addr, port_mapping, port_mapping_note) = inner
                .backend
                .as_ref()
                .map(|b| {
                    (b.external_addr.clone(), b.port_mapping, b.port_mapping_note.clone())
                })
                .unwrap_or((None, false, None));
            BackendStatusView {
                short_id: short,
                peer_id: r.peer_id.clone(),
                status,
                ws_addr,
                signaling_node,
                external_addr,
                port_mapping,
                port_mapping_note,
            }
        });

        // The native-peer switch reads the IPC poll, NOT the registry: a peer
        // the person switched off has no live connection to register, and its
        // switch is exactly what they need to find.
        let native_peer = inner.backend.as_ref().map(|b| NativePeerSwitch {
            enabled: b.enabled,
            running: b.status == "running",
            manager_pid: peers.system_peer_id().to_string(),
            tray_up: inner.tray_up.unwrap_or(false),
        });

        SystemOverviewOutput {
            native_peer,
            backend: backend_view,
            fetched: inner.fetched,
            connected,
            dialing,
            share_prefix: SHARE_PREFIX.to_string(),
            share_path: inner.share_path.clone(),
            log_level: inner.level.clone(),
            log_lines: inner.lines.clone(),
            tauri: is_tauri_runtime(),
            has_connections,
            app_server: inner.app_server.clone(),
        }
    }

    /// Change the backend log level (a user action on the level control).
    /// Optimistic: reflect the choice locally at once, then apply it server-side
    /// over IPC. The effect is self-evident in the stream (more / fewer lines).
    #[cfg(target_arch = "wasm32")]
    pub fn set_level(&self, level: &str) {
        self.inner.lock().unwrap().level = level.to_string();
        let level = level.to_string();
        wasm_bindgen_futures::spawn_local(async move {
            let _ = crate::adapters::desktop::tauri_ipc::set_backend_log_level(&level).await;
        });
    }

    /// Turn the backend's §6.5 rendezvous on or off.
    ///
    /// **Deliberately NOT optimistic**, unlike [`Self::set_level`]. The backend
    /// has to stop and rebuild the peer to add or remove the handler, so the
    /// flip can fail (the config write), and until the restart completes the
    /// node genuinely is not serving. Painting "on" immediately would claim a
    /// rendezvous that browsers would then fail to reach — the exact
    /// "that peer is offline" confusion this whole arc exists to remove. The
    /// poll picks up the real state within its cadence, and the response is
    /// folded in here as soon as it lands so the common case is not a wait.
    #[cfg(target_arch = "wasm32")]
    pub fn set_signaling_node(&self, peer_id: &str, enabled: bool, dirty: crate::adapters::entity::window_watch::DirtyFlag) {
        let peer_id = peer_id.to_string();
        let inner = std::sync::Arc::downgrade(&self.inner);
        wasm_bindgen_futures::spawn_local(async move {
            let result = crate::adapters::desktop::tauri_ipc::set_backend_signaling_node(&peer_id, enabled).await;
            let Some(inner) = inner.upgrade() else { return };
            let Ok(mut inner) = inner.lock() else { return };
            match result {
                Ok(info) => {
                    if let Some(b) = inner.backend.as_mut() {
                        // Report what is actually served, which is not
                        // necessarily what was asked for.
                        b.signaling_node = info.signaling_node;
                        b.status = info.status;
                        b.ws_addr = info.ws_addr;
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "rendezvous toggle failed");
                }
            }
            dirty.mark();
        });
    }

    /// Switch the desktop's native peer on or off, persistently. Not
    /// optimistic: the switch shows what the backend reports after the change
    /// (a start can fail on a held port), never what was asked for.
    #[cfg(target_arch = "wasm32")]
    pub fn set_native_peer(
        &self,
        enabled: bool,
        manager_pid: &str,
        dirty: crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        let manager_pid = manager_pid.to_string();
        let inner = std::sync::Arc::downgrade(&self.inner);
        wasm_bindgen_futures::spawn_local(async move {
            let result =
                crate::adapters::desktop::tauri_ipc::set_system_backend_enabled(enabled, &manager_pid).await;
            let Some(inner) = inner.upgrade() else { return };
            let Ok(mut inner) = inner.lock() else { return };
            match result {
                Ok(info) => {
                    if let Some(b) = inner.backend.as_mut() {
                        b.enabled = info.enabled;
                        b.status = info.status;
                        b.ws_addr = info.ws_addr;
                    }
                }
                Err(e) => tracing::warn!(error = %e, "native peer switch failed"),
            }
            dirty.mark();
        });
    }

    /// Quit the desktop, native peer included.
    #[cfg(target_arch = "wasm32")]
    pub fn quit(&self) {
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = crate::adapters::desktop::tauri_ipc::quit_app().await {
                tracing::warn!(error = %e, "quit failed");
            }
        });
    }

    /// Turn the SPA server on or off.
    ///
    /// **Optimistic is still wrong here, but for a different reason than its two
    /// neighbours.** Nothing restarts — the listener is independent — so the
    /// flip is fast; what can still be wrong is the *outcome*. The port may be
    /// taken (the server moves and reports a different URL), and whether a
    /// visitor arrives provisioned depends on the rendezvous, which this toggle
    /// does not touch. Painting a URL we have not been given back is inventing
    /// the one string the user is about to type into another device.
    #[cfg(target_arch = "wasm32")]
    pub fn set_app_server(
        &self,
        peer_id: &str,
        enabled: bool,
        dirty: crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        let peer_id = peer_id.to_string();
        let inner = std::sync::Arc::downgrade(&self.inner);
        wasm_bindgen_futures::spawn_local(async move {
            let result = crate::adapters::desktop::tauri_ipc::set_backend_app_server(&peer_id, enabled).await;
            let Some(inner) = inner.upgrade() else { return };
            let Ok(mut inner) = inner.lock() else { return };
            match result {
                Ok(info) => {
                    inner.app_server = AppServerView::grade(
                        info.serving,
                        info.url.as_deref(),
                        info.node_peer_id.as_deref(),
                        info.error.as_deref(),
                    )
                }
                Err(e) => tracing::warn!(error = %e, "app-server toggle failed"),
            }
            dirty.mark();
        });
    }

    /// Turn the backend's port mapping on or off.
    ///
    /// **Not optimistic, for the rendezvous toggle's reason and one more.** The
    /// backend restarts (the lease is bound to the port this run bound), and
    /// even after the restart the answer is not known yet: asking a router
    /// takes up to a few seconds and its usual answer is no. So this folds in
    /// what came back — which deliberately carries **no address** — and the
    /// real answer arrives on the next poll. Painting an address here would be
    /// inventing one.
    #[cfg(target_arch = "wasm32")]
    pub fn set_port_mapping(&self, peer_id: &str, enabled: bool, dirty: crate::adapters::entity::window_watch::DirtyFlag) {
        let peer_id = peer_id.to_string();
        let inner = std::sync::Arc::downgrade(&self.inner);
        wasm_bindgen_futures::spawn_local(async move {
            let result = crate::adapters::desktop::tauri_ipc::set_backend_port_mapping(&peer_id, enabled).await;
            let Some(inner) = inner.upgrade() else { return };
            let Ok(mut inner) = inner.lock() else { return };
            match result {
                Ok(info) => {
                    if let Some(b) = inner.backend.as_mut() {
                        b.port_mapping = info.port_mapping;
                        b.external_addr = info.external_addr;
                        b.port_mapping_note = info.port_mapping_note;
                        b.status = info.status;
                        b.ws_addr = info.ws_addr;
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "port-mapping toggle failed");
                }
            }
            dirty.mark();
        });
    }

    // ⛔⛔ **`due_for_auth_refresh` IS GONE — `B-107` step 3, 2026-11-10**, and
    // the deletion is the fix rather than a tidy-up.
    //
    // It owned the backend-auth re-read's cadence and was called from **this
    // window's `render_dom` and nowhere else**, so the one surface that could
    // tell a person *somebody is waiting to be authorized* only asked the
    // question while it was open — and the cold boot does not open it. With
    // `B-107`'s enforced default that is a device refused in silence.
    //
    // The cadence (and `last_auth_refresh_ms` with it) now lives in
    // `crate::adapters::desktop::device_authorizations::PendingDevices`, driven by the app's update
    // pass. ⚠ **Do not add a second one here**: two throttles over one read is
    // twice the remote reads and a cadence nobody can predict.

    /// Clear the displayed log lines (a user "Clear" action). The server ring is
    /// left intact and the poll cursor is unchanged, so we simply stop showing
    /// what we've already seen; new lines still stream in. Reopening the window
    /// re-reads the ring's history.
    pub fn clear_logs(&self) {
        self.inner.lock().unwrap().lines.clear();
    }

    /// Start the background poll loop (WASM + Tauri only). Polls
    /// `list_backend_peers` (for B's status) and `backend_log_tail` (for the log
    /// stream) on a fixed cadence, folds results into the model, and marks the
    /// window dirty only when something changed (preserves scroll + avoids
    /// needless rebuilds). Lifetime-tied to the model via a `Weak`: when the
    /// window closes and drops the model, the next `upgrade` fails and the loop
    /// exits — no leak, no dangling timer.
    #[cfg(target_arch = "wasm32")]
    pub fn start_polling(&self, dirty: crate::adapters::entity::window_watch::DirtyFlag) {
        if !crate::adapters::desktop::tauri_ipc::is_tauri() {
            return; // browser: no backend to poll; the window shows a desktop-only note.
        }
        let weak = Arc::downgrade(&self.inner);
        wasm_bindgen_futures::spawn_local(async move {
            // The tray is decided at launch — fetch it once up front too.
            if let Ok(up) = crate::adapters::desktop::tauri_ipc::tray_status().await {
                if let Some(inner_arc) = weak.upgrade() {
                    inner_arc.lock().unwrap().tray_up = Some(up);
                }
            }
            // The share path is fixed for the process — fetch it once up front.
            if let Ok(Some(path)) = crate::adapters::desktop::tauri_ipc::system_backend_share_path().await {
                if let Some(inner_arc) = weak.upgrade() {
                    inner_arc.lock().unwrap().share_path = Some(path);
                }
            }
            // Seed the level control with the backend's current level.
            if let Ok(level) = crate::adapters::desktop::tauri_ipc::get_backend_log_level().await {
                if !level.is_empty() {
                    if let Some(inner_arc) = weak.upgrade() {
                        inner_arc.lock().unwrap().level = level;
                    }
                }
            }
            // Counts poll ticks so we can nudge a render on a slower cadence
            // (~every 7 ticks ≈ 4s) even when nothing changed — that render
            // drives the reactive backend-auth re-read (which is throttled +
            // deduped, so this stays cheap).
            let mut tick: u32 = 0;
            loop {
                // Bail if the window closed since the last tick.
                let Some(inner_arc) = weak.upgrade() else {
                    break;
                };

                tick = tick.wrapping_add(1);
                let cursor = inner_arc.lock().unwrap().cursor;
                let list = crate::adapters::desktop::tauri_ipc::list_backend_peers().await.ok();
                let tail = crate::adapters::desktop::tauri_ipc::backend_log_tail(cursor).await.ok();
                // Polled in the same tick as everything else rather than on its
                // own timer. Its `node_peer_id` half is changed by the
                // *rendezvous* toggle — a different control — so folding in the
                // app-server toggle's own response is not sufficient: the row
                // would keep saying "visitors must add a connector by hand"
                // after the user had just fixed precisely that.
                let app_server = crate::adapters::desktop::tauri_ipc::app_server_status().await.ok();

                let mut changed = false;
                {
                    let mut inner = inner_arc.lock().unwrap();
                    if let Some(list) = list {
                        inner.fetched = true;
                        let found = list
                            .into_iter()
                            .find(|p| p.label.as_deref() == Some(SYSTEM_BACKEND_LABEL))
                            .map(|p| BackendStatus {
                                peer_id: p.peer_id,
                                status: p.status,
                                ws_addr: p.ws_addr,
                                signaling_node: p.signaling_node,
                                external_addr: p.external_addr,
                                port_mapping: p.port_mapping,
                                port_mapping_note: p.port_mapping_note,
                                enabled: p.enabled,
                            });
                        if found != inner.backend {
                            inner.backend = found;
                            changed = true;
                        }
                    }
                    if let Some(info) = app_server {
                        let graded = AppServerView::grade(
                            info.serving,
                            info.url.as_deref(),
                            info.node_peer_id.as_deref(),
                            info.error.as_deref(),
                        );
                        if inner.app_server != graded {
                            inner.app_server = graded;
                            changed = true;
                        }
                    }
                    if let Some(tail) = tail {
                        inner.cursor = tail.cursor;
                        if !tail.lines.is_empty() {
                            inner.lines.extend(tail.lines);
                            let overflow = inner.lines.len().saturating_sub(MAX_LINES);
                            if overflow > 0 {
                                inner.lines.drain(0..overflow);
                            }
                            changed = true;
                        }
                    }
                }
                // Drop the strong ref before sleeping so the window can drop the
                // model (and end this loop) during the wait.
                drop(inner_arc);
                // Nudge a render on a slow cadence to drive the reactive
                // auth re-read even when logs/status are quiet.
                if changed || tick % 7 == 0 {
                    dirty.mark();
                }
                sleep_ms(600).await;
            }
        });
    }
}

/// Whether we're in a Tauri WebView (backend IPC available). Split out so
/// `render_output` compiles natively (always `false` off-wasm).
#[cfg(target_arch = "wasm32")]
fn is_tauri_runtime() -> bool {
    crate::adapters::desktop::tauri_ipc::is_tauri()
}
#[cfg(not(target_arch = "wasm32"))]
fn is_tauri_runtime() -> bool {
    false
}

/// `setTimeout`-backed async sleep (no timer-crate dep). Resolves a promise from
/// a `window.setTimeout` callback and awaits it.
#[cfg(target_arch = "wasm32")]
async fn sleep_ms(ms: i32) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Register B as the canonical native system backend in the entity peer
    /// registry (the real path — the frame loop does this at boot), then sync it
    /// to the tree so `read_registry` reflects it. Replaces the old
    /// `set_backend_for_test` inner-injection: identity now comes from the
    /// registry, so the test drives the same source production does.
    fn register_native_backend(peers: &mut crate::adapters::entity::peers::PeerHost, pid: &str) {
        peers.register_backend_peer_primary(
            pid.to_string(),
            Some(SYSTEM_BACKEND_LABEL.to_string()),
            vec!["ws://127.0.0.1:4042".to_string()],
        );
        let mut reg = crate::adapters::storage::peer_registry::PeerRegistry::new(peers);
        reg.sync(peers);
    }

    #[test]
    fn empty_model_reports_not_fetched_and_disconnected() {
        let peers = Peers::new_direct();
        let model = SystemOverviewModel::new();
        let out = model.render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert!(out.backend.is_none());
        assert!(!out.fetched);
        assert!(!out.connected);
        assert!(out.log_lines.is_empty());
        assert_eq!(out.share_prefix, SHARE_PREFIX);
        assert!(!out.has_connections, "no backend → nothing to point at");
    }

    #[test]
    fn armed_dialing_surfaces_dialing_not_connected() {
        // The auto-connect drain sets the in-memory `Dialing` marker while it
        // dials, before the transport is up (the kernel writes no status yet).
        // render_output must surface that as `dialing` (→ the link chip reads
        // "Connecting…") without claiming `connected` — the honest boot state.
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        register_native_backend(&mut peers, "REMOTE_B");
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        dials.set_dialing("REMOTE_B");

        let out = SystemOverviewModel::new().render_output(&peers, &dials);
        assert!(out.dialing, "Dialing marker → dialing");
        assert!(!out.connected, "dialing is not yet connected");
    }

    #[test]
    fn exhausted_burst_is_offline_not_dialing() {
        // Once the dial burst gives up it sets the `Failed` marker → neither
        // dialing nor connected, so the chip drops to a genuine Offline (not a
        // perpetual "Connecting…"). The kernel is silent (we never handshook),
        // so this app-owned "gave up" fact comes from the in-memory marker.
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        register_native_backend(&mut peers, "REMOTE_B");
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        dials.set_failed("REMOTE_B");

        let out = SystemOverviewModel::new().render_output(&peers, &dials);
        assert!(!out.dialing, "Failed is not dialing");
        assert!(!out.connected);
    }

    /// ⭐ **System Overview lists no connections of its own**
    /// (`REFERENCE-CONNECTIONS-UI` §3, §9 row 2): with a backend it points at
    /// Connections, whose Requests are the banner's list. Its old card read the
    /// same mirror into a second table with its own words.
    #[test]
    fn with_a_backend_system_overview_points_at_connections() {
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        register_native_backend(&mut peers, "REMOTE_B");
        let out = SystemOverviewModel::new().render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert!(out.has_connections);
    }
}
