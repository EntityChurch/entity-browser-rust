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
    // ⭐ **The settings are not here any more** (`B-376`): what B serves and asks for is B's own
    // record in its tree, read by grant and mirrored (`backend_settings_entry_path`), so a browser
    // peer holding the grant shows the same rows. This poll keeps what only the process knows.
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
    /// The peer whose settings the last render showed, so a control that carries no peer id (the
    /// level selector) asks the peer the person was looking at.
    settings_host: Option<String>,
    /// What the last settings change answered, when it was refused or B is restarting for it.
    settings_notice: Option<String>,
    /// ⭐ **The setting asked for and not yet shown in effect by B's record**: its row says so at
    /// once and offers no second press (operator's desktop, 12-13: a row that did not move read as
    /// a dead button, and the second press restarted B again).
    applying: Option<entity_browser_host_settings::Setting>,
    /// The native peer switched on (`true`) or off, asked of the shell and not yet answered.
    native_applying: Option<bool>,
    /// The log section is open (display state; closed at open).
    log_open: bool,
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
        let mut inner = self.inner.lock().unwrap();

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

        // ⭐ **Whose settings: the native peer this desktop runs, else any peer whose settings this
        // peer may read** (`B-376`). Administering a peer is a caller holding grants (arch `-13-e`
        // §3), so a browser peer given them gets the same rows, from the same record.
        let settings_of = |pid: &str| settings_record(peers, pid);
        let host_pid = native.as_ref().map(|r| r.peer_id.clone()).or_else(|| {
            crate::adapters::desktop::device_authorizations::managed_peers(peers, peers.system_peer_id())
                .into_iter()
                .find(|pid| settings_of(pid).is_some())
        });
        let record = host_pid.as_deref().and_then(settings_of);
        let (connected, dialing) = match (&native, &host_pid) {
            (None, Some(pid)) => {
                let d = crate::adapters::connectivity::peer_liveness::conn_display(
                    crate::adapters::connectivity::peer_liveness::liveness_of(peers, pid),
                    dials.hint(pid),
                );
                (
                    d == crate::adapters::connectivity::peer_liveness::ConnDisplay::Connected,
                    d == crate::adapters::connectivity::peer_liveness::ConnDisplay::Dialing,
                )
            }
            _ => (connected, dialing),
        };

        let backend_view = host_pid.as_ref().map(|pid| {
            let short = pid.chars().take(12).collect::<String>();
            // Listen address from the registry, else B's own record, else the IPC poll.
            let ws_addr = native
                .as_ref()
                .and_then(|r| r.listen_addresses.first().cloned())
                .or_else(|| record.as_ref().and_then(|r| r.ws_addr.clone()))
                .or_else(|| inner.backend.as_ref().and_then(|b| b.ws_addr.clone()));
            // Lifecycle string ("running"/"stopped") is genuine native-process
            // state not in the tree — take it from the IPC poll when present;
            // else derive from the link so the row is never blank.
            let status = inner
                .backend
                .as_ref()
                .map(|b| b.status.clone())
                .unwrap_or_else(|| if connected { "running".into() } else { "starting…".into() });
            // B's own record, as last read. Absent ⇒ not serving and not asking, which is the
            // truthful reading of *we have not read it yet*.
            let rec = record.clone().unwrap_or_default();
            BackendStatusView {
                short_id: short,
                peer_id: pid.clone(),
                status,
                ws_addr,
                signaling_node: rec.signaling_serving,
                external_addr: rec.external_addr,
                port_mapping: rec.port_mapping_asked,
                port_mapping_note: rec.port_mapping_note,
                terminal: rec.terminal_serving,
                terminal_program: rec.terminal_program,
                terminal_unavailable: rec.terminal_unavailable,
            }
        });
        let app_server = record
            .as_ref()
            .map(|r| {
                AppServerView::grade(
                    r.app_server_url.is_some(),
                    r.app_server_url.as_deref(),
                    r.app_server_node.as_deref(),
                    r.app_server_error.as_deref(),
                )
            })
            .unwrap_or_default();
        let log_level = record.as_ref().map(|r| r.log_level.clone()).unwrap_or_default();
        // The record caught up (the mirror's own refresh can land before the verb's read does).
        if let (Some(rec), Some(asked)) = (&record, &inner.applying) {
            if rec.shows(asked) {
                inner.applying = None;
            }
        }

        // The native-peer switch reads the IPC poll, NOT the registry: a peer
        // the person switched off has no live connection to register, and its
        // switch is exactly what they need to find.
        let native_peer = inner.backend.as_ref().map(|b| NativePeerSwitch {
            enabled: b.enabled,
            running: b.status == "running",
            manager_pid: peers.system_peer_id().to_string(),
            tray_up: inner.tray_up.unwrap_or(false),
            applying: inner.native_applying,
        });

        inner.settings_host = host_pid.clone();

        SystemOverviewOutput {
            native_peer,
            backend: backend_view,
            fetched: inner.fetched,
            connected,
            dialing,
            share_path: inner.share_path.clone(),
            log_level,
            log_lines: inner.lines.clone(),
            tauri: is_tauri_runtime(),
            app_server,
            settings_notice: inner.settings_notice.clone(),
            applying: inner.applying.clone(),
            log_open: inner.log_open,
        }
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
        self.inner.lock().unwrap().native_applying = Some(enabled);
        dirty.mark();
        let inner = std::sync::Arc::downgrade(&self.inner);
        wasm_bindgen_futures::spawn_local(async move {
            let result =
                crate::adapters::desktop::tauri_ipc::set_system_backend_enabled(enabled, &manager_pid).await;
            let Some(inner) = inner.upgrade() else { return };
            let Ok(mut inner) = inner.lock() else { return };
            inner.native_applying = None;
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

    /// Open or fold the log section.
    pub fn toggle_log(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.log_open = !inner.log_open;
    }

    /// The peer whose settings the window shows now (`B-376`).
    pub fn settings_host(&self) -> Option<String> {
        self.inner.lock().unwrap().settings_host.clone()
    }

    /// What a settings change answered, shown under the settings until the next one.
    pub fn set_settings_notice(&self, notice: Option<String>) {
        self.inner.lock().unwrap().settings_notice = notice;
    }

    /// A setting was asked for: its row shows it being applied until B's record shows it, or the
    /// ask ends ([`Self::set_applying`] with `None`).
    pub fn set_applying(&self, setting: Option<entity_browser_host_settings::Setting>) {
        self.inner.lock().unwrap().applying = setting;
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
                                enabled: p.enabled,
                            });
                        if found != inner.backend {
                            inner.backend = found;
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

/// A managed peer's settings record, from this peer's mirror of it (`B-376`). `None` when it was
/// never read, the peer keeps none, or it refused.
fn settings_record(peers: &Peers, host_pid: &str) -> Option<entity_browser_host_settings::HostSettingsRecord> {
    let sys = peers.system_peer_id();
    let path = crate::app_paths::backend_settings_entry_path(crate::app_paths::APP_ID, sys, host_pid);
    peers
        .get_entity(sys, &path)
        .and_then(|e| entity_browser_host_settings::HostSettingsRecord::from_entity(&e).ok())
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

    fn record() -> entity_browser_host_settings::HostSettingsRecord {
        entity_browser_host_settings::HostSettingsRecord {
            signaling_node: true,
            signaling_serving: true,
            ws_addr: Some("ws://192.168.1.2:4041".into()),
            port_mapping: true,
            port_mapping_asked: true,
            external_addr: None,
            port_mapping_note: Some("the router answered no".into()),
            app_server: true,
            app_server_url: Some("http://192.168.1.2:8081".into()),
            app_server_error: None,
            app_server_node: Some("2KDesk".into()),
            log_level: "debug".into(),
            terminal: true,
            terminal_serving: true,
            terminal_program: Some("/bin/bash".into()),
            terminal_unavailable: false,
        }
    }

    /// Mirror `rec` as `host`'s settings, and mark `host` managed (its ledger was read).
    fn mirror(peers: &Peers, host: &str, rec: &entity_browser_host_settings::HostSettingsRecord) {
        let sys = peers.system_peer_id().to_string();
        peers.seed_write(
            &sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, host),
            crate::adapters::desktop::backend_auth::BackendAuthObservation::ok(host, vec![]).to_entity(),
        );
        peers.seed_write(
            &sys,
            crate::app_paths::backend_settings_entry_path(crate::app_paths::APP_ID, &sys, host),
            rec.to_entity().unwrap(),
        );
    }

    /// ⭐ **`B-376`: a browser peer holding the grant shows the native peer's settings, from the
    /// native peer's own record** — no registry entry, no IPC, no `is_tauri()` on the road. Each
    /// row reads what is RUNNING (serving, asked, the router's note, the URL with its rendezvous),
    /// and the level selector reads the record's level.
    #[test]
    fn a_managed_peers_settings_record_is_the_settings_rows_anywhere() {
        let peers = Peers::new_direct();
        let model = SystemOverviewModel::new();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        assert!(model.render_output(&peers, &dials).backend.is_none(), "no record read, no settings shown");

        mirror(&peers, "2KDesk", &record());
        let out = model.render_output(&peers, &dials);
        let b = out.backend.as_ref().expect("the managed peer's settings are shown");
        assert_eq!(b.peer_id, "2KDesk");
        assert!(b.signaling_node, "serving a rendezvous, by B's record");
        assert_eq!(b.ws_addr.as_deref(), Some("ws://192.168.1.2:4041"));
        assert!(b.port_mapping && b.external_addr.is_none());
        assert_eq!(b.port_mapping_note.as_deref(), Some("the router answered no"));
        assert_eq!(
            out.app_server,
            AppServerView::Serving { url: "http://192.168.1.2:8081".into(), node_peer_id: "2KDesk".into() }
        );
        assert_eq!(out.log_level, "debug");
        assert_eq!(model.settings_host().as_deref(), Some("2KDesk"), "the level selector asks the peer shown");
    }

    /// ⭐ **A host with no terminal says so in its record, and the view carries it** (operator 12-20 (f):
    /// *"on Windows we don't have the terminal so it won't offer the terminal"*): the row is drawn from
    /// `terminal_unavailable`, never from a guess about the window's own OS.
    #[test]
    fn a_host_with_no_terminal_carries_that_to_the_view() {
        let peers = Peers::new_direct();
        let model = SystemOverviewModel::new();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        mirror(&peers, "2KDesk", &record());
        assert!(!model.render_output(&peers, &dials).backend.unwrap().terminal_unavailable);
        let windows = entity_browser_host_settings::HostSettingsRecord { terminal_unavailable: true, ..record() };
        mirror(&peers, "2KDesk", &windows);
        assert!(model.render_output(&peers, &dials).backend.unwrap().terminal_unavailable, "B's record says it has none");
    }

    /// ⭐ **A setting asked for shows as being applied until B's record shows it in effect** —
    /// and not one render longer (operator's desktop, 12-13: B applied a *Turn off* and the row,
    /// reading the old copy, still offered *Turn off*).
    #[test]
    fn a_setting_asked_for_is_shown_applying_until_the_record_shows_it() {
        use entity_browser_host_settings::Setting;
        let peers = Peers::new_direct();
        let model = SystemOverviewModel::new();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        mirror(&peers, "2KDesk", &record());
        model.set_applying(Some(Setting::SignalingNode(false)));
        assert_eq!(
            model.render_output(&peers, &dials).applying,
            Some(Setting::SignalingNode(false)),
            "the old record still serves: the row must say it is being turned off"
        );
        let mut off = record();
        off.signaling_node = false;
        off.signaling_serving = false;
        mirror(&peers, "2KDesk", &off);
        let out = model.render_output(&peers, &dials);
        assert_eq!(out.applying, None, "the record shows it off: the row is the record's again");
        assert!(!out.backend.unwrap().signaling_node);
    }

    /// The desktop's own native peer, when the registry has one, is the peer whose settings are
    /// shown — not another managed peer that happens to sort first.
    #[test]
    fn the_desktops_native_peer_wins_over_another_managed_peer() {
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        register_native_backend(&mut peers, "REMOTE_B");
        mirror(&peers, "0Other", &record());
        let mut own = record();
        own.signaling_serving = false;
        mirror(&peers, "REMOTE_B", &own);
        let model = SystemOverviewModel::new();
        let out = model.render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        let b = out.backend.as_ref().unwrap();
        assert_eq!(b.peer_id, "REMOTE_B");
        assert!(!b.signaling_node, "another peer's record was shown as the desktop's");
        assert_eq!(b.ws_addr.as_deref(), Some("ws://127.0.0.1:4042"), "the registry's address comes first");
    }
}
