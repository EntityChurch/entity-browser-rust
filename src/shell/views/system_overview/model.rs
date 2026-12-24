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
    AppServerView, BackendStatusView, HereCard, MapEdge, MapNode, MyAccess, NativePeerSwitch, NodeKind, PeerCard, PeerKind,
    PeerMap, PickedActs, SeenRow, SystemOverviewOutput, MAP_WIDTH, NODE_H, TREE_INDENT, TREE_WIDTH,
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
    /// What the last *Save* of the computer's own name said, beside that field (and whether it failed).
    name_notice: Option<(String, bool)>,
    /// ⭐ **The setting asked for and not yet shown in effect by B's record**: its row says so at
    /// once and offers no second press (operator's desktop, 12-13: a row that did not move read as
    /// a dead button, and the second press restarted B again).
    applying: Option<entity_browser_host_settings::Setting>,
    /// The native peer switched on (`true`) or off, asked of the shell and not yet answered.
    native_applying: Option<bool>,
    /// The log section is open (display state; closed at open).
    log_open: bool,
    /// ⭐ The peer whose panel *My Peers* shows (`B-422`); `None` is this desktop's native peer, else the
    /// first one we manage. Display state, not persisted: who you were looking at is not a fact.
    selected: Option<String>,
    /// *Seen before* is unfolded (display state; folded at open).
    seen_open: bool,
    /// Which form is open in the picked peer's panel (`DESIGN-2026-12-21-b` §3). One at a time.
    panel: Option<PanelForm>,
    /// What the last full-access press did, and whether it failed. Session-only: it is about the click.
    act_notice: Option<(String, bool)>,
    /// ⭐ **Every peer the map has drawn since this window opened** (operator 12-21 (f): *"peers coming and
    /// going"*): one that drops stays where it was, faded, instead of leaving the map and moving the rest.
    /// Display state, gone with the window; never a list of peers (`AP77`: who they are is still derived).
    drawn: std::collections::BTreeSet<String>,
}

/// The form open in the picked peer's panel.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PanelForm {
    /// *Name…*; `then_share` on the way to *Share…*; `refused` after an empty name there.
    Name { peer: String, then_share: bool, refused: bool },
    Forget(String),
    /// *Share…*'s next step: a share is made on a folder, in Files.
    Share(String),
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
        let native_pid = native.as_ref().map(|r| r.peer_id.clone());
        let mut my_peers = my_peers(peers, dials, native_pid.as_deref(), &inner.drawn);
        // ⭐ **Whose panel: the one the person picked** (`B-422`), else this desktop's native peer, else
        // the first peer we manage. A pick that left the list falls back the same way.
        //
        // ⭐ **This page's own peer (its checks) when the person picked it, or there is nothing else to
        // show** — a plain browser managing no computer. ⛔ **Never because a check found something**
        // (operator 12-21 (c): *"pops in right in the middle"*): that is the badge on *You*. The desktop
        // with its native peer off still opens on that peer's switch.
        let here_id = peers.system_peer_id().to_string();
        let picked_here = inner.selected.as_deref() == Some(here_id.as_str());
        let picked = inner.selected.clone().filter(|p| my_peers.iter().any(|c| &c.peer_id == p));
        let fallback = native_pid.clone().or_else(|| {
            my_peers.iter().find(|c| c.access == MyAccess::Manage).map(|c| c.peer_id.clone())
        });
        let here_selected = picked_here
            || (picked.is_none() && fallback.is_none() && !is_tauri_runtime());
        let host_pid = if here_selected { None } else { picked.or(fallback) };
        for c in my_peers.iter_mut() {
            c.selected = host_pid.as_deref() == Some(c.peer_id.as_str());
        }
        // The desktop process's own facts (run/quit, its log, its folder) are about the peer it runs, never
        // about another computer the person picked.
        let local = host_pid.is_none() || host_pid == native_pid;
        let record = host_pid.as_deref().and_then(settings_of);
        let selected_note = match (&record, local, my_peers.iter().find(|c| c.selected)) {
            (None, false, Some(c)) => Some(match c.kind {
                PeerKind::Browser => "mypeers.note_browser",
                PeerKind::Computer => "mypeers.note_not_managed",
                PeerKind::NotKnown => "mypeers.note_not_known",
            }),
            _ => None,
        };
        let (connected, dialing) = match &host_pid {
            Some(pid) if !local => {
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

        let backend_view = host_pid.as_ref().filter(|_| local || record.is_some()).map(|pid| {
            let short = pid.chars().take(12).collect::<String>();
            // Listen address from the registry, else B's own record, else the IPC poll.
            let ws_addr = native
                .as_ref()
                .filter(|_| local)
                .and_then(|r| r.listen_addresses.first().cloned())
                .or_else(|| record.as_ref().and_then(|r| r.ws_addr.clone()))
                .or_else(|| inner.backend.as_ref().and_then(|b| b.ws_addr.clone()));
            // Lifecycle string ("running"/"stopped") is genuine native-process
            // state not in the tree — take it from the IPC poll when present;
            // else derive from the link so the row is never blank.
            let status = inner
                .backend
                .as_ref()
                .filter(|_| local)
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
                own_name: record.as_ref().map(|r| r.name.clone().unwrap_or_default()),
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
        let native_peer = inner.backend.as_ref().filter(|_| local).map(|b| NativePeerSwitch {
            enabled: b.enabled,
            running: b.status == "running",
            manager_pid: peers.system_peer_id().to_string(),
            tray_up: inner.tray_up.unwrap_or(false),
            applying: inner.native_applying,
        });

        inner.settings_host = host_pid.clone();
        let here_name = crate::i18n::t(if is_tauri_runtime() { "mypeers.this_window" } else { "mypeers.this_browser" }, &[]);
        let (map, seen_before) = peer_map(&my_peers, &here_id, &here_name, here_selected);
        inner.drawn.extend(map.nodes.iter().filter(|n| n.kind != NodeKind::You).map(|n| n.id.clone()));
        let map_narrow = tree_layout(&map);
        let picked_acts = my_peers.iter().find(|c| c.selected).map(|c| picked_acts(peers, c, &inner));

        SystemOverviewOutput {
            native_peer,
            backend: backend_view,
            fetched: inner.fetched,
            connected,
            dialing,
            share_path: inner.share_path.clone().filter(|_| local),
            log_level,
            log_lines: inner.lines.clone(),
            tauri: is_tauri_runtime() && local,
            app_server,
            settings_notice: inner.settings_notice.clone(),
            name_notice: inner.name_notice.clone(),
            applying: inner.applying.clone(),
            log_open: inner.log_open,
            my_peers,
            selected_note,
            here: HereCard {
                selected: here_selected,
                desktop: is_tauri_runtime(),
                self_name: crate::adapters::connectivity::self_names::self_name_of(peers, &here_id),
                name_form: match &inner.panel {
                    Some(PanelForm::Name { peer, refused, .. }) if *peer == here_id => {
                        Some(crate::shell::views::peer_connections::output::NameForm {
                            peer: here_id.clone(),
                            short: crate::shell::views::short_pid(&here_id),
                            current: crate::adapters::connectivity::self_names::self_name_of(peers, &here_id).unwrap_or_default(),
                            then_share: false,
                            refused: *refused,
                            own: true,
                        })
                    }
                    _ => None,
                },
                peer_id: here_id.clone(),
                notice: inner.act_notice.clone().filter(|_| here_selected),
            },
            map,
            map_narrow,
            seen_before,
            seen_open: inner.seen_open,
            picked_acts,
        }
    }

    /// *Name…* on the picked peer.
    pub fn open_name(&self, peer: &str) {
        self.inner.lock().unwrap().panel = Some(PanelForm::Name { peer: peer.to_string(), then_share: false, refused: false });
    }

    /// *Forget…* on the picked peer: asked before it is done (Connections' question, the same words).
    pub fn ask_forget(&self, peer: &str) {
        self.inner.lock().unwrap().panel = Some(PanelForm::Forget(peer.to_string()));
    }

    /// *Share…*: a named peer goes to the next step; a peer nobody named is asked for a name first (Q7).
    pub fn share(&self, peers: &Peers, peer: &str) {
        let named = crate::adapters::connectivity::connections::read_name(peers, peer).is_some();
        self.inner.lock().unwrap().panel = Some(if named {
            PanelForm::Share(peer.to_string())
        } else {
            PanelForm::Name { peer: peer.to_string(), then_share: true, refused: false }
        });
    }

    /// Save the name the form collected (`"{peer}\x1f{name}"`), by Connections' rule (`save_name_step`).
    pub fn save_name(&self, peers: &Peers, value: &str, dirty: crate::adapters::entity::window_watch::DirtyFlag) {
        use crate::shell::views::peer_connections::model::{save_name_step, NameStep};
        let Some((peer, name)) = value.split_once('\u{1f}') else { return };
        if peer == peers.system_peer_id() {
            return self.name_self(peers, name, dirty);
        }
        let mut inner = self.inner.lock().unwrap();
        let then_share = matches!(&inner.panel, Some(PanelForm::Name { peer: p, then_share: true, .. }) if p == peer);
        match save_name_step(name, then_share) {
            NameStep::Refuse => {
                if let Some(PanelForm::Name { refused, .. }) = inner.panel.as_mut() {
                    *refused = true;
                }
            }
            NameStep::Save { then_share } => {
                let w = crate::adapters::connectivity::connections::ConnectionsWriter::new(peers);
                w.set_name(peer, name);
                inner.panel = if then_share {
                    w.add(peer);
                    Some(PanelForm::Share(peer.to_string()))
                } else {
                    None
                };
            }
        }
    }

    /// ⭐ **This peer names itself** (`B-441`): its alias for itself at `/{me}/system/peer/self/alias`, which the peers
    /// that can read it show beside its key. An empty name is refused in the form, as Connections'.
    /// ⛔ **Said, both ways** (operator 12-22: *"hit save. Did it work?"*): *Saving…*, then *Saved* or
    /// *Not saved*, in the card the form was in (`act_notice`).
    fn name_self(&self, peers: &Peers, name: &str, dirty: crate::adapters::entity::window_watch::DirtyFlag) {
        use entity_sdk_port::write::Rewrite;
        let mut inner = self.inner.lock().unwrap();
        if name.trim().is_empty() {
            if let Some(PanelForm::Name { refused, .. }) = inner.panel.as_mut() {
                *refused = true;
            }
            return;
        }
        inner.panel = None;
        let me = peers.system_peer_id().to_string();
        let Some(writer) = crate::adapters::connectivity::self_names::own_writer(peers) else {
            inner.act_notice = Some((crate::i18n::t("statusbar.not_saved", &[]), true));
            return;
        };
        inner.act_notice = Some((crate::i18n::t("save.saving", &[]), false));
        drop(inner);
        let (name, now) = (name.trim().to_string(), crate::base::clock::now_ms() as u64);
        let inner = self.inner.clone();
        crate::shell::windowing::act::act(
            async move { entity_sdk_feed::profile::name_self(writer, &me, &name, now).await },
            move |r| {
                tracing::info!(written = ?r, "this peer named itself");
                let said = match r {
                    Rewrite::Wrote | Rewrite::Sent | Rewrite::Left => (crate::i18n::t("statusbar.saved", &[]), false),
                    _ => (crate::i18n::t("statusbar.not_saved", &[]), true),
                };
                inner.lock().unwrap().act_notice = Some(said);
                dirty.mark();
            },
        );
    }

    /// Close whatever form is open, and what the last press said.
    pub fn close_panel(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.panel = None;
        inner.act_notice = None;
    }

    /// *Give* / *Take back full access* (`"{host}\x1f{peer}\x1f{1|0}"`): the computer's own op, then
    /// what it answered, said in the panel.
    pub fn full_access(&self, peers: &Peers, value: &str, dirty: crate::adapters::entity::window_watch::DirtyFlag) {
        let mut parts = value.split('\u{1f}');
        let (Some(host), Some(peer), Some(give)) = (parts.next(), parts.next(), parts.next()) else { return };
        let give = give == "1";
        let Some(d) = crate::adapters::desktop::device_authorizations::manager_dispatch(peers) else { return };
        let name = crate::shell::views::display_name(peers, peer);
        let (doing, done) = if give {
            ("peerconn.full_access_giving", "peerconn.full_access_given")
        } else {
            ("peerconn.full_access_taking", "peerconn.full_access_taken")
        };
        self.inner.lock().unwrap().act_notice = Some((crate::i18n::t(doing, &[("peer", &name)]), false));
        let (host, peer, inner) = (host.to_string(), peer.to_string(), self.inner.clone());
        crate::shell::windowing::act::act(
            async move { entity_browser_host_settings::access::set_full_access(&d, &host, &peer, give).await },
            move |r| {
                let said = match r {
                    Ok(()) => (crate::i18n::t(done, &[("peer", &name)]), false),
                    Err(why) => (crate::i18n::t("peerconn.full_access_failed", &[("peer", &name), ("why", &why)]), true),
                };
                inner.lock().unwrap().act_notice = Some(said);
                dirty.mark();
            },
        );
    }

    /// Fold or unfold *Seen before*. Display state only.
    pub fn toggle_seen(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.seen_open = !inner.seen_open;
    }

    /// Show `peer`'s panel (`B-422`). Display state only. A form open on another peer closes.
    pub fn select(&self, peer: &str) {
        let mut inner = self.inner.lock().unwrap();
        if inner.selected.as_deref() != Some(peer) {
            inner.panel = None;
            inner.act_notice = None;
        }
        inner.selected = Some(peer.to_string());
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

    /// What the computer's own-name field says under it (`Setting::Name`).
    pub fn set_name_notice(&self, notice: Option<(String, bool)>) {
        self.inner.lock().unwrap().name_notice = notice;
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
/// ⭐⭐ **My Peers: every peer this one knows of, one card each** (`B-422`; operator 12-21: *"I have 5
/// computers, I have 3 more on top with browsers. How do I manage all that?"*).
///
/// The population is derived, never a list kept (`AP77`): the peers this app remembers (its registry and
/// its named connections), the ones the kernel says it is connected to now, and the ones it holds a
/// grant ledger read on. This app's own peers are not cards. What each IS comes from what it serves
/// (`peer_rosters`, read over the link); the native peer this desktop runs is a computer before it has
/// been asked. ⚠ **Local, on purpose**: what WE hold on each, and our link to each, never the links
/// between two others (the operator: *"step by step"*). `drawn`: the peers this window's map has drawn
/// (`Inner::drawn`); one of them with a session on a computer we manage stays a card after it drops.
pub fn my_peers(
    peers: &Peers,
    dials: &crate::adapters::connectivity::dial_markers::DialMarkers,
    this_desktop: Option<&str>,
    drawn: &std::collections::BTreeSet<String>,
) -> Vec<PeerCard> {
    use crate::adapters::connectivity::peer_rosters::{self, PeerClass, Roster};
    let sys = peers.system_peer_id().to_string();
    let mut ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    ids.extend(crate::adapters::storage::peer_registry::read_registry(peers).into_iter().map(|r| r.peer_id));
    ids.extend(crate::adapters::connectivity::connections::read_connections(peers).into_iter().map(|r| r.remote_pid));
    ids.extend(crate::adapters::desktop::device_authorizations::connected_remotes(peers, &sys));
    ids.extend(crate::adapters::desktop::device_authorizations::managed_peers(peers, &sys));
    // ⭐ Who is on each computer we manage, by that computer's own session record (`DESIGN-2026-12-21-b`
    // §2): a browser connected to the desktop and not to this page is still one of your peers.
    let mut via: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    // …and where full access is given and held: any session on a computer we manage, live or not.
    let mut on_host: std::collections::BTreeMap<String, (String, bool)> = std::collections::BTreeMap::new();
    for host in crate::adapters::desktop::device_authorizations::managed_peers(peers, &sys) {
        let path = crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, &host);
        let Some(obs) = peers.get_entity(&sys, &path) else { continue };
        let obs = crate::adapters::desktop::backend_auth::BackendAuthObservation::from_entity(&obs);
        for r in &obs.rows {
            if let Some(pid) = &r.remote_pid {
                on_host.entry(pid.clone()).or_insert((host.clone(), obs.full_access.contains(&r.peer_id)));
            }
        }
        for pid in obs.rows.iter().filter(|r| r.live).filter_map(|r| r.remote_pid.clone()) {
            if pid != host && pid != sys {
                via.entry(pid).or_default().push(host.clone());
            }
        }
    }
    ids.extend(via.keys().cloned());
    ids.extend(on_host.keys().filter(|p| drawn.contains(*p)).cloned());
    // This page's own peers are not cards (`peer_ids` would also drop the backend peers, which are).
    ids.retain(|p| !p.is_empty() && !peers.has_peer_context(p));

    let rosters = peer_rosters::global();
    let mut cards: Vec<PeerCard> = ids
        .into_iter()
        .map(|pid| {
            let roster = rosters.get(&pid).map(|(r, _)| r);
            let is_desktop = this_desktop == Some(pid.as_str());
            // A host-settings record is a native peer's own (`B-376`): only a computer has one.
            let managed = settings_record(peers, &pid).is_some();
            let kind = match &roster {
                _ if is_desktop || managed => PeerKind::Computer,
                Some(Roster::Known(c)) if c.class == PeerClass::Native => PeerKind::Computer,
                Some(Roster::Known(_)) => PeerKind::Browser,
                _ => PeerKind::NotKnown,
            };
            let serves = match &roster {
                // ⭐ *A terminal* only where its own record says one is served (core-rust R-21a-1: a Windows
                // peer serves `spawn` and refuses every terminal); `spawn` alone is *runs programs*.
                Some(Roster::Known(c)) => serves_keys(c, settings_record(peers, &pid).is_some_and(|r| r.terminal_serving)),
                _ => Vec::new(),
            };
            let link = crate::adapters::connectivity::peer_liveness::conn_display(
                crate::adapters::connectivity::peer_liveness::liveness_of(peers, &pid),
                dials.hint(&pid),
            );
            let access = if managed {
                MyAccess::Manage
            } else if link == crate::adapters::connectivity::peer_liveness::ConnDisplay::Connected {
                MyAccess::SharesOnly
            } else {
                MyAccess::None
            };
            let label = crate::shell::views::peer_label(peers, &pid);
            PeerCard {
                kept: drawn.contains(&pid),
                name_note: crate::shell::views::name_note(&label.kind),
                name: label.text,
                named: crate::adapters::connectivity::connections::read_name(peers, &pid).is_some(),
                via: via.get(&pid).cloned().unwrap_or_default(),
                on_host: on_host.get(&pid).map(|(h, _)| h.clone()).filter(|_| !is_desktop),
                full_access_held: on_host.get(&pid).is_some_and(|(_, held)| *held),
                peer_id: pid,
                kind,
                link,
                serves,
                access,
                this_desktop: is_desktop,
                selected: false,
            }
        })
        .collect();
    sort_cards(&mut cards);
    cards
}

/// The picked peer's acts, from the same reads Connections' rows made (`RowReach::of`, `last_attempt_for`).
fn picked_acts(peers: &Peers, c: &PeerCard, inner: &Inner) -> PickedActs {
    use crate::shell::views::peer_connections::output::{ForgetAsk, NameForm, RowReach, ShareNext};
    let pid = c.peer_id.as_str();
    let display = c.name.clone();
    let name_form = match &inner.panel {
        Some(PanelForm::Name { peer, then_share, refused }) if peer == pid => Some(NameForm {
            peer: pid.to_string(),
            short: crate::shell::views::short_pid(pid),
            current: crate::shell::views::peer_connections::model::named_or_offered(peers, pid),
            then_share: *then_share,
            refused: *refused,
            own: false,
        }),
        _ => None,
    };
    let connected = c.link == crate::adapters::connectivity::peer_liveness::ConnDisplay::Connected;
    PickedActs {
        peer_id: pid.to_string(),
        local: peers.system_peer_id().to_string(),
        reach: RowReach::of(
            c.link,
            crate::adapters::connectivity::reach_window::is_armed(pid),
            crate::adapters::connectivity::reachability::verdict_for(pid),
        ),
        last_attempt: crate::adapters::connectivity::reachability::last_attempt_for(pid),
        connected,
        full_access: c.on_host.as_ref().map(|h| (format!("{h}\u{1f}{pid}"), c.full_access_held)),
        this_desktop: c.this_desktop,
        name_form,
        forget_ask: match &inner.panel {
            Some(PanelForm::Forget(peer)) if peer == pid => {
                Some(ForgetAsk { peer: pid.to_string(), display: display.clone(), named: c.named, connected })
            }
            _ => None,
        },
        share_next: match &inner.panel {
            Some(PanelForm::Share(peer)) if peer == pid => Some(ShareNext { peer: pid.to_string(), name: display }),
            _ => None,
        },
        notice: inner.act_notice.clone(),
    }
}

/// ⭐⭐ **Lay out the map** (`DESIGN-2026-12-21-b` §2), pure: *You* in column 0; computers, then browsers
/// linked to you, in column 1; a peer only reached through a computer in column 2, beside that
/// computer. On the map: live (to you or on a computer you manage), named by you, or managed. Every
/// other card is *Seen before*. Deterministic: the same cards draw the same picture.
pub fn peer_map(cards: &[PeerCard], here_id: &str, here_name: &str, here_selected: bool) -> (PeerMap, Vec<SeenRow>) {
    use crate::adapters::connectivity::peer_liveness::ConnDisplay;
    const COLS: [f32; 3] = [10.0, 230.0, 450.0];
    const TOP: f32 = 10.0;
    const PITCH: f32 = NODE_H + 14.0;
    let reached = |c: &PeerCard| matches!(c.link, ConnDisplay::Connected | ConnDisplay::Dialing);
    let on_map =
        |c: &PeerCard| reached(c) || c.access == MyAccess::Manage || c.this_desktop || c.named || !c.via.is_empty() || c.kept;
    // The computer it hangs off: one it is on now, else (drawn before, dropped since) the one it was on.
    let host_of = |c: &PeerCard| c.via.first().or(c.on_host.as_ref().filter(|_| c.kept)).cloned();
    let kind = |c: &PeerCard| match c.kind {
        PeerKind::Computer => NodeKind::Computer,
        PeerKind::Browser => NodeKind::Browser,
        PeerKind::NotKnown => NodeKind::NotKnown,
    };
    let node = |c: &PeerCard, x: f32, y: f32, parent: Option<String>| MapNode {
        id: c.peer_id.clone(),
        parent,
        name: if c.this_desktop { crate::i18n::t("mypeers.this_desktop", &[]) } else { c.name.clone() },
        kind: kind(c),
        link: c.link,
        manage: c.access == MyAccess::Manage,
        selected: c.selected,
        x,
        y,
    };
    let mapped: Vec<&PeerCard> = cards.iter().filter(|c| on_map(c)).collect();
    // Column 2: reached only through a computer that is itself drawn in column 1.
    let is_col1 = |c: &PeerCard| c.kind == PeerKind::Computer || reached(c) || host_of(c).is_none();
    let col1: Vec<&PeerCard> = mapped.iter().copied().filter(|c| is_col1(c)).collect();
    let mut nodes: Vec<MapNode> = Vec::new();
    for (i, c) in col1.iter().enumerate() {
        nodes.push(node(c, COLS[1], TOP + i as f32 * PITCH, None));
    }
    let mut next = TOP;
    for host in &col1 {
        let host_y = TOP + col1.iter().position(|c| c.peer_id == host.peer_id).unwrap_or(0) as f32 * PITCH;
        let mut first = true;
        for c in mapped.iter().filter(|c| !is_col1(c) && host_of(c).as_ref() == Some(&host.peer_id)) {
            if first {
                next = next.max(host_y);
                first = false;
            }
            nodes.push(node(c, COLS[2], next, Some(host.peer_id.clone())));
            next += PITCH;
        }
    }
    // A peer whose computer is not drawn (cannot happen while hosts are managed, so on the map) falls back to column 1.
    for c in mapped.iter().filter(|c| !is_col1(c) && !col1.iter().any(|h| host_of(c).as_ref() == Some(&h.peer_id))) {
        let y = nodes.iter().filter(|n| n.x == COLS[1]).count() as f32 * PITCH + TOP;
        nodes.push(node(c, COLS[1], y, None));
    }
    let bottom = nodes.iter().map(|n| n.y + NODE_H).fold(TOP + NODE_H, f32::max);
    let height = bottom + TOP;
    nodes.insert(
        0,
        MapNode {
            id: here_id.to_string(),
            parent: None,
            name: here_name.to_string(),
            kind: NodeKind::You,
            link: ConnDisplay::Connected,
            manage: false,
            selected: here_selected,
            x: COLS[0],
            y: ((height - NODE_H) / 2.0).max(TOP),
        },
    );
    let mut edges: Vec<MapEdge> = Vec::new();
    for c in &mapped {
        if reached(c) {
            edges.push(MapEdge { from: here_id.to_string(), to: c.peer_id.clone(), up: c.link == ConnDisplay::Connected });
        }
        for host in &c.via {
            if mapped.iter().any(|h| &h.peer_id == host) {
                edges.push(MapEdge { from: host.clone(), to: c.peer_id.clone(), up: true });
            }
        }
    }
    let mut seen: Vec<SeenRow> =
        cards.iter().filter(|c| !on_map(c)).map(|c| SeenRow { peer_id: c.peer_id.clone(), name: c.name.clone() }).collect();
    seen.sort_by_key(|r| r.name.to_lowercase());
    (PeerMap { nodes, edges, height, width: MAP_WIDTH, tree: false }, seen)
}

/// ⭐ **The same map, as an indented tree** for a phone (operator 12-21 (e): *"it looks much smaller than
/// it does on desktop … scale up the sizing"*). Pure, from [`peer_map`]'s columns: *You* first, then each
/// column-1 peer in order, each followed by the column-2 peers its links reach. Depth is the column; the
/// nodes and links are the same ones, only placed.
pub fn tree_layout(map: &PeerMap) -> PeerMap {
    const TOP: f32 = 10.0;
    const PITCH: f32 = NODE_H + 10.0;
    // A node's column is the rank of its x among the distinct x's drawn.
    let mut xs: Vec<f32> = Vec::new();
    for n in &map.nodes {
        if !xs.iter().any(|x| (x - n.x).abs() < 1.0) {
            xs.push(n.x);
        }
    }
    xs.sort_by(f32::total_cmp);
    let col = |n: &MapNode| xs.iter().position(|x| (x - n.x).abs() < 1.0).unwrap_or(0);
    let by_y = |depth: usize| {
        let mut v: Vec<&MapNode> = map.nodes.iter().filter(|n| col(n) == depth).collect();
        v.sort_by(|a, b| a.y.total_cmp(&b.y));
        v
    };
    let mut order: Vec<(&MapNode, usize)> = by_y(0).into_iter().map(|n| (n, 0)).collect();
    let deep = by_y(2);
    for parent in by_y(1) {
        order.push((parent, 1));
        let under = |c: &&&MapNode| c.parent.as_ref() == Some(&parent.id) || map.edges.iter().any(|e| e.from == parent.id && e.to == c.id);
        for child in deep.iter().filter(under) {
            if !order.iter().any(|(n, _)| n.id == child.id) {
                order.push((child, 2));
            }
        }
    }
    // A deeper node no column-1 link reaches (not drawn by `peer_map` today) still has a row.
    for n in deep {
        if !order.iter().any(|(m, _)| m.id == n.id) {
            order.push((n, 2));
        }
    }
    let nodes: Vec<MapNode> = order
        .iter()
        .enumerate()
        .map(|(i, (n, depth))| MapNode { x: 10.0 + *depth as f32 * TREE_INDENT, y: TOP + i as f32 * PITCH, ..(*n).clone() })
        .collect();
    let height = nodes.last().map_or(TOP + NODE_H, |n| n.y + NODE_H) + TOP;
    PeerMap { nodes, edges: map.edges.clone(), height, width: TREE_WIDTH, tree: true }
}

/// What a peer offers, as i18n keys in a fixed order: *My Peers*' cards and Connections' rows say it in
/// the same words (`B-422`). `pty`: its own settings record says a terminal is served; without that,
/// `spawn` is *runs programs* and never *a terminal* (core-rust R-21a-1, `B-428`: the offers must be true).
pub fn serves_keys(c: &crate::adapters::connectivity::peer_rosters::Capabilities, pty: bool) -> Vec<&'static str> {
    [
        (c.disk, "mypeers.serves_disk"),
        (c.terminal && pty, "mypeers.serves_terminal"),
        (c.terminal && !pty, "mypeers.serves_programs"),
        (c.builds, "mypeers.serves_builds"),
        (c.meeting_point, "mypeers.serves_meeting_point"),
        (c.keeps_folders, "mypeers.serves_keeps_folders"),
    ]
    .into_iter()
    .filter_map(|(on, key)| on.then_some(key))
    .collect()
}

/// A computer's line: it keeps running when browsers close, and what it offers. One sentence for both windows;
/// Connections reads no settings record, so it never says *a terminal*.
pub fn offers_line(c: &crate::adapters::connectivity::peer_rosters::Capabilities) -> String {
    offers_line_of(&serves_keys(c, false))
}

/// [`offers_line`] from keys already chosen.
pub fn offers_line_of(serves: &[&'static str]) -> String {
    if serves.is_empty() {
        return crate::i18n::t("mypeers.computer_stays", &[]);
    }
    let offers: Vec<String> = serves.iter().map(|k| crate::i18n::t(k, &[])).collect();
    crate::i18n::t("mypeers.computer_offers", &[("offers", &offers.join(" · "))]) // i18n-ignore — a separator
}

/// Computers first, then browsers, then the unread; inside each, this desktop's, then the ones up now,
/// then by name.
pub fn sort_cards(cards: &mut [PeerCard]) {
    let down = |c: &PeerCard| c.link != crate::adapters::connectivity::peer_liveness::ConnDisplay::Connected;
    cards.sort_by(|a, b| {
        (a.kind, !a.this_desktop, down(a), a.name.to_lowercase()).cmp(&(b.kind, !b.this_desktop, down(b), b.name.to_lowercase()))
    });
}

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
            name: None,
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

    /// ⭐⭐ **My Peers lists every computer, not one** (`B-422`; operator 12-21: *"5 computers … 3 more with
    /// browsers, how do I manage all that"*): the desktop's own native peer and another computer we
    /// manage are two cards, the desktop's first, and *Show* on the other puts ITS panel below — its
    /// settings, with none of the desktop process's own facts.
    #[test]
    fn my_peers_lists_every_computer_and_shows_the_one_picked() {
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        register_native_backend(&mut peers, "REMOTE_B");
        mirror(&peers, "0Other", &record());
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let model = SystemOverviewModel::new();

        let out = model.render_output(&peers, &dials);
        let ids: Vec<&str> = out.my_peers.iter().map(|c| c.peer_id.as_str()).collect();
        assert_eq!(ids, ["REMOTE_B", "0Other"], "two computers, this desktop's first");
        assert!(out.my_peers.iter().all(|c| c.kind == PeerKind::Computer));
        assert!(out.my_peers[0].this_desktop && out.my_peers[0].selected);
        assert_eq!(out.my_peers[1].access, MyAccess::Manage, "we read its settings record");

        model.select("0Other");
        let out = model.render_output(&peers, &dials);
        assert!(out.my_peers[1].selected && !out.my_peers[0].selected);
        let b = out.backend.as_ref().expect("the picked computer's panel");
        assert_eq!(b.peer_id, "0Other");
        assert_eq!(b.ws_addr.as_deref(), Some("ws://192.168.1.2:4041"), "its own address, never the desktop's");
        assert!(out.native_peer.is_none() && !out.tauri, "run/quit and the log are the desktop's own peer's");
        assert_eq!(out.selected_note, None);

        model.select("gone");
        assert_eq!(model.render_output(&peers, &dials).backend.unwrap().peer_id, "REMOTE_B", "a pick not listed falls back");
    }

    /// ⭐⭐ **This page's own peer (*You*): its panel is the checks, and only a click opens it** (operator
    /// 12-21 (c): Problems *"pops in right in the middle"* — it no longer opens by itself; a check that
    /// found something is the badge on *You*). Default is the desktop's computer; picking *You* shows
    /// its checks; a pick of another wins.
    #[test]
    fn this_peer_shows_its_checks_only_when_picked() {
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        register_native_backend(&mut peers, "REMOTE_B");
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let model = SystemOverviewModel::new();

        let out = model.render_output(&peers, &dials);
        assert!(!out.here.selected, "the desktop's computer is the default panel");
        assert!(out.my_peers[0].selected);

        model.select(peers.system_peer_id());
        let out = model.render_output(&peers, &dials);
        assert!(out.here.selected, "clicking *You* shows its checks");
        assert!(out.my_peers.iter().all(|c| !c.selected), "one panel at a time");
        assert!(out.map.nodes.iter().filter(|n| n.selected).count() == 1 && out.map.nodes[0].selected);

        model.select("REMOTE_B");
        assert!(!model.render_output(&peers, &dials).here.selected, "the person's pick wins");
    }

    /// ⭐ **This peer names itself** (`B-441`): *Name…* on *You* opens the form in its own words, an empty
    /// name is refused there, and a name is written to this peer's profile, which the panel then shows.
    #[test]
    fn this_peer_names_itself_from_its_own_panel() {
        let peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let model = SystemOverviewModel::new();
        let me = peers.system_peer_id().to_string();
        model.select(&me);
        assert_eq!(model.render_output(&peers, &dials).here.self_name, None, "premise: not named");

        model.open_name(&me);
        let form = model.render_output(&peers, &dials).here.name_form.expect("the form is open on *You*");
        assert!(form.own && form.current.is_empty());
        let watch = crate::adapters::entity::window_watch::WindowWatch::new();
        model.save_name(&peers, &format!("{me}\u{1f}  "), watch.flag());
        assert!(model.render_output(&peers, &dials).here.name_form.expect("still open").refused, "an empty name is refused");

        model.save_name(&peers, &format!("{me}\u{1f}laptop"), watch.flag());
        let out = model.render_output(&peers, &dials);
        assert!(out.here.name_form.is_none(), "saved: the form closes");
        assert_eq!(out.here.notice, Some((crate::i18n::t("statusbar.saved", &[]), false)), "and says it saved");
        assert_eq!(out.here.self_name.as_deref(), Some("laptop"));
        assert_eq!(crate::adapters::connectivity::connections::read_name(&peers, &me), None, "a self-name is not a name kept for a peer");
    }

    /// A plain browser that manages no computer has nothing else to show: this peer's checks are the
    /// panel, which is also what puts *Problems* in front of a browser at all (`doctor.rs`).
    #[test]
    fn a_browser_with_nothing_to_manage_shows_this_peers_checks() {
        let peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        let out = SystemOverviewModel::new().render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert!(out.my_peers.is_empty());
        assert!(out.here.selected && !out.here.desktop);
        assert_eq!(out.map.nodes.len(), 1, "*You* alone");
        assert_eq!(out.map.nodes[0].kind, NodeKind::You);
    }

    fn card(id: &str, kind: PeerKind, link: crate::adapters::connectivity::peer_liveness::ConnDisplay) -> PeerCard {
        PeerCard {
            peer_id: id.into(),
            name: id.into(),
            kind,
            link,
            serves: vec![],
            access: MyAccess::None,
            this_desktop: false,
            selected: false,
            named: false,
            name_note: None,
            via: vec![],
            on_host: None,
            full_access_held: false,
            kept: false,
        }
    }

    /// ⭐⭐ **The map draws what is live, named or managed, and folds the rest** (operator 12-21 (c):
    /// *"most of these peers I don't even know. They're not even active"*). A browser on the desktop
    /// and not on this page hangs off the desktop in column 2, with the desktop's edge; a peer known
    /// only from an old record is *Seen before*, never a node.
    #[test]
    fn the_map_draws_what_is_live_named_or_managed_and_folds_the_rest() {
        use crate::adapters::connectivity::peer_liveness::ConnDisplay;
        let mut desk = card("desk", PeerKind::Computer, ConnDisplay::Connected);
        desk.this_desktop = true;
        desk.access = MyAccess::Manage;
        let mut tab = card("tab", PeerKind::Browser, ConnDisplay::Unknown);
        tab.via = vec!["desk".into()];
        let mut friend = card("friend", PeerKind::Browser, ConnDisplay::Offline);
        friend.named = true;
        let stale = card("stale", PeerKind::NotKnown, ConnDisplay::Offline);
        let (map, seen) = peer_map(&[desk, tab, friend, stale], "ME", "This window", false);

        let at = |id: &str| map.nodes.iter().find(|n| n.id == id).map(|n| (n.x, n.y));
        assert_eq!(map.nodes[0].kind, NodeKind::You);
        assert_eq!(at("desk").unwrap().0, 230.0, "a computer is column 1");
        assert_eq!(at("tab").unwrap().0, 450.0, "seen only through the desktop: column 2");
        assert_eq!(at("tab").unwrap().1, at("desk").unwrap().1, "beside its computer");
        assert!(at("friend").is_some(), "named: drawn although not connected");
        assert!(at("stale").is_none(), "an old record is not a node");
        assert_eq!(seen, vec![SeenRow { peer_id: "stale".into(), name: "stale".into() }]);

        let edge = |a: &str, b: &str| map.edges.iter().any(|e| e.from == a && e.to == b);
        assert!(edge("ME", "desk"), "you reach the desktop");
        assert!(edge("desk", "tab"), "the desktop's own session record draws its edge");
        assert!(!map.edges.iter().any(|e| e.to == "friend"), "not connected: no edge");
        assert!(map.height >= 2.0 * NODE_H);
    }

    /// ⭐ **A peer that drops stays where it was** (operator 12-21 (f): *"my peers … dropping and then …
    /// peers coming and going"*). A browser on the desktop and not on this page was a node only while the
    /// desktop's record said its session was live, so each drop took it off the map and moved the rest.
    /// Drawn once in this window, it stays under its computer, with no link, in both drawings.
    #[test]
    fn a_peer_that_drops_stays_where_it_was_with_no_link() {
        use crate::adapters::connectivity::peer_liveness::ConnDisplay;
        let mut desk = card("desk", PeerKind::Computer, ConnDisplay::Connected);
        desk.access = MyAccess::Manage;
        let mut phone = card("phone", PeerKind::Browser, ConnDisplay::Unknown);
        phone.on_host = Some("desk".into());
        let other = card("other", PeerKind::Browser, ConnDisplay::Connected);

        let (before, _) = peer_map(&[desk.clone(), phone.clone(), other.clone()], "ME", "This window", false);
        assert!(before.nodes.iter().all(|n| n.id != "phone"), "never drawn and not live: not a node");

        phone.kept = true;
        let (map, seen) = peer_map(&[desk, phone, other], "ME", "This window", false);
        let at = |id: &str| map.nodes.iter().find(|n| n.id == id).map(|n| (n.x, n.y, n.parent.clone()));
        let (x, y, parent) = at("phone").expect("drawn before: still a node");
        assert_eq!((x, parent.as_deref()), (450.0, Some("desk")), "under the computer it was on");
        assert_eq!(y, at("desk").unwrap().1, "beside it, where it was");
        assert!(!map.edges.iter().any(|e| e.to == "phone"), "dropped: no link drawn");
        assert!(seen.iter().all(|r| r.peer_id != "phone"), "not folded into Seen before");

        let tree = tree_layout(&map);
        let order: Vec<&str> = tree.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(order, ["ME", "desk", "phone", "other"], "the tree keeps it under its computer");
    }

    /// ⭐ **On a phone the map is a tree, and the same map** (operator 12-21 (e): *"it looks much smaller
    /// than it does on desktop"*). Every node and every link the columns draw, one row each, top to
    /// bottom; a peer seen through a computer sits right under it, one level in; and the drawing is under
    /// half the columns' width, so a phone draws it more than twice as large.
    #[test]
    fn on_a_phone_the_map_is_a_tree_of_the_same_nodes_and_links() {
        use crate::adapters::connectivity::peer_liveness::ConnDisplay;
        use crate::shell::views::system_overview::output::NODE_W;
        let mut desk = card("desk", PeerKind::Computer, ConnDisplay::Connected);
        desk.access = MyAccess::Manage;
        let mut tab = card("tab", PeerKind::Browser, ConnDisplay::Unknown);
        tab.via = vec!["desk".into()];
        let other = card("other", PeerKind::Browser, ConnDisplay::Connected);
        let (map, _) = peer_map(&[desk, tab, other], "ME", "This window", false);
        let tree = tree_layout(&map);

        assert!(tree.tree && !map.tree);
        assert!(tree.width * 2.0 < map.width, "{} vs {}", tree.width, map.width);
        let ids = |m: &PeerMap| {
            let mut v: Vec<String> = m.nodes.iter().map(|n| n.id.clone()).collect();
            v.sort();
            v
        };
        assert_eq!(ids(&tree), ids(&map), "the same nodes");
        assert_eq!(tree.edges, map.edges, "the same links");

        let order: Vec<&str> = tree.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(order, ["ME", "desk", "tab", "other"], "you, then each peer followed by who is on it");
        assert!(tree.nodes.windows(2).all(|w| w[1].y >= w[0].y + NODE_H), "one row each, none overlapping");
        let x = |id: &str| tree.nodes.iter().find(|n| n.id == id).unwrap().x;
        assert_eq!((x("desk") - x("ME"), x("tab") - x("desk")), (TREE_INDENT, TREE_INDENT), "one level in each");
        assert!(tree.nodes.iter().all(|n| n.x + NODE_W <= tree.width), "inside the drawing");
        assert!(tree.height >= tree.nodes.last().unwrap().y + NODE_H);
    }

    /// Computers, then browsers, then the unread; this desktop's first among computers, then the ones up.
    #[test]
    fn computers_come_first_then_browsers_then_the_unread() {
        use crate::adapters::connectivity::peer_liveness::ConnDisplay;
        let card = |id: &str, kind, link, this_desktop| PeerCard { this_desktop, ..card(id, kind, link) };
        let mut cards = vec![
            card("unread", PeerKind::NotKnown, ConnDisplay::Connected, false),
            card("tab", PeerKind::Browser, ConnDisplay::Connected, false),
            card("b-down", PeerKind::Computer, ConnDisplay::Offline, false),
            card("a-up", PeerKind::Computer, ConnDisplay::Connected, false),
            card("z-desk", PeerKind::Computer, ConnDisplay::Offline, true),
        ];
        sort_cards(&mut cards);
        let ids: Vec<&str> = cards.iter().map(|c| c.peer_id.as_str()).collect();
        assert_eq!(ids, ["z-desk", "a-up", "b-down", "tab", "unread"]);
    }
}
