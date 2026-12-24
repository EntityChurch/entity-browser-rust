//! Peer Connections model — mirrored shape.
//!
//! Per-window state: just the manual address input value (persisted
//! to the tree). Render data (connected peers, backend listings, WS
//! listen address, QR payload) is read from `Peers` on demand —
//! these change asynchronously from the window's perspective and
//! don't benefit from caching.

use std::sync::{Arc, Mutex};

use entity_entity::Entity;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::adapters::entity::peers::Peers;

use crate::adapters::desktop::peer_display::PeerDisplay;
use crate::shell::windowing::window::WindowId;

use super::output::{
    BackendPeer, BoundPeerInfo, ForgetAsk, KnownPeer, NameForm, NodeEdit, PeerConnectionsOutput, FullAccess, RequestRow, RowGroup, ShareNext,
};

/// §2's label, by the one display order (`views::label_of`): the name the person gave → this device's
/// label for it → **the pinned registry's name**, `name ✓` → **the name it gives itself, with its key
/// beside it** (`B-441`; until `B-450` these rows skipped it and said *peer 2KLvT…*) → kind and a short
/// id. ⛔ **Never the full key** (§7.1).
pub fn row_label(name: Option<&str>, declared: Option<&str>, registry: Option<&str>, self_name: Option<&str>, pid: &str) -> String {
    use crate::shell::views::{label_of, NameKind};
    let given = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let label = label_of(
        given(name).or_else(|| given(declared)),
        given(registry).map(|r| (r, String::new())),
        given(self_name),
        pid,
    );
    match label.kind {
        NameKind::Key => crate::i18n::t("peerconn.peer_short", &[("id", &crate::shell::views::short_pid(pid))]),
        _ => label.text,
    }
}

/// [`row_label`]'s two reads of `pid` this page makes: the pinned registry's name and the peer's own.
fn names_read(peers: &Peers, pid: &str) -> (Option<String>, Option<String>) {
    (
        crate::shell::registry_names::registry_name_of(peers, pid),
        crate::adapters::connectivity::self_names::self_name_of(peers, pid),
    )
}

/// Which group a known row is in (§3). *This device* is never inferred: only
/// the desktop app's own peer, inside the desktop.
pub fn group_of(name: Option<&str>, own_desktop: bool) -> RowGroup {
    if own_desktop {
        return RowGroup::ThisDevice;
    }
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => RowGroup::Person(n.to_string()),
        None => RowGroup::NotNamed,
    }
}

/// What a *Save name* press does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameStep {
    /// On the way to a share, an empty name is refused: the name is the
    /// confirmation, and sharing with a peer nobody named is what Q7 closes.
    Refuse,
    /// Save it (an empty name, outside a share, forgets one).
    Save { then_share: bool },
}

/// Decide a *Save name* press. Pure, so Q7's rule is gated natively.
pub fn save_name_step(name: &str, then_share: bool) -> NameStep {
    if then_share && name.trim().is_empty() {
        NameStep::Refuse
    } else {
        NameStep::Save { then_share }
    }
}

/// Inside the desktop app, where its own peer is *this device*.
#[cfg(target_arch = "wasm32")]
fn is_desktop() -> bool {
    crate::adapters::desktop::tauri_ipc::is_tauri()
}
#[cfg(not(target_arch = "wasm32"))]
fn is_desktop() -> bool {
    false
}

/// Persisted per-window state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerConnectionsState {
    pub address: String,
    /// Setup folded or unfolded **by a press** — `None` until the person
    /// presses, so the first-render default (*expanded only until one route
    /// works*) is never recorded as their choice (`B-266`, 12-03 (f)).
    pub setup: Option<bool>,
    /// *Connected to this desktop before* unfolded (`B-266`).
    pub earlier: bool,
}

impl Default for PeerConnectionsState {
    fn default() -> Self {
        Self {
            address: default_address(),
            setup: None,
            earlier: false,
        }
    }
}

/// Entity type of this window's persisted state. Window ids are reused across
/// a reload, so a foreign type's state can sit at this path — see
/// [`crate::shell::views::entity_tree::model::STATE_TYPE`] for the full reason.
pub const STATE_TYPE: &str = "app/state/peer_connections";

impl PeerConnectionsState {
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let map = match value.as_map() {
            Some(m) => m,
            None => return Self::default(),
        };
        let mut state = Self::default();
        for (k, v) in map {
            match k.as_text() {
                Some("address") => {
                    if let Some(s) = v.as_text() {
                        state.address = s.to_string();
                    }
                }
                Some("setup") => state.setup = v.as_bool(),
                Some("earlier") => state.earlier = v.as_bool().unwrap_or(false),
                _ => {}
            }
        }
        state
    }

    pub fn to_entity(&self) -> Entity {
        let mut map = entity_ecf::cbor_map! {
            "address" => entity_ecf::text(&self.address),
            "earlier" => entity_ecf::bool_val(self.earlier)
        };
        if let (Some(open), entity_ecf::Value::Map(entries)) = (self.setup, &mut map) {
            entries.push((entity_ecf::text("setup"), entity_ecf::bool_val(open)));
        }
        let data = entity_ecf::to_ecf(&map);
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

/// In plain browser (not Tauri), suggest `ws://{page_host}:4041` —
/// covers the common case of serving WASM from the same machine that's
/// running a native peer with a WS listener.
#[cfg(target_arch = "wasm32")]
fn default_address() -> String {
    if crate::adapters::desktop::tauri_ipc::is_tauri() {
        return String::new();
    }
    web_sys::window()
        .and_then(|w| w.location().hostname().ok())
        .filter(|h| !h.is_empty())
        .map(|host| format!("ws://{}:4041", host))
        .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
fn default_address() -> String {
    String::new()
}

#[derive(Debug)]
pub struct PeerConnectionsModel {
    window_id: WindowId,
    peer_id: String,
    inner: Arc<Mutex<PeerConnectionsState>>,
    /// Did `initialize`'s synchronous read actually answer? On the Direct arm
    /// the in-process store is authoritative, so a surface hydrated there needs
    /// no round-trip (AP41).
    hydrated: Arc<AtomicBool>,
    /// Outcome of the last connector `Check`. Deliberately **in-memory**, not
    /// tree-backed: it is the result of an action in progress, meaningless
    /// across a reload — the same reasoning that keeps `dial_markers` out of
    /// the tree.
    connector_notice: Arc<Mutex<Option<crate::shell::views::peer_connections::output::ConnectorNotice>>>,
    /// Outcome of the last Add, in memory for the same reason.
    add_notice: Arc<Mutex<Option<crate::shell::views::peer_connections::output::ConnectorNotice>>>,
    /// The meet in progress (`crate::adapters::connectivity::rendezvous`). In memory for the same
    /// reason as the notice above — a search is an action in progress, gone on
    /// reload, and a tree-backed one would come back as a search nobody started.
    meet: Arc<Mutex<Option<crate::adapters::connectivity::rendezvous::MeetSession>>>,
    /// Why the last Meet press did nothing, when it did nothing.
    meet_notice: Arc<Mutex<Option<crate::shell::views::peer_connections::output::ConnectorNotice>>>,
    /// Where the last *Find peers here* press has got to. In memory, like the
    /// meet it starts.
    find: Arc<Mutex<Option<FindPeers>>>,
    /// The *name it* question, when open. In memory: a question in progress.
    name_form: Arc<Mutex<Option<NameAsk>>>,
    /// The peer just named to be shared with, while its next step is shown.
    share_next: Arc<Mutex<Option<String>>>,
    /// The last *Give full access* press. In memory: what B grants is B's record, not this.
    full_access: Arc<Mutex<Option<FullAccess>>>,
    /// The other panel a row's button opened under that row (S10): *Forget…*'s
    /// question, or a node's *Edit*. One at a time with the name form —
    /// opening any closes the rest ([`Self::close_panels`]).
    panel: Arc<Mutex<Option<Panel>>>,
    /// What is folded. One slot for every fold, so a new one is a field here
    /// and not a seventh `Arc<Mutex<…>>` on the model (11-30 (h) §5).
    folds: Arc<Mutex<Folds>>,
}

/// A panel open under a row (S10). In memory: a question in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Panel {
    Forget(String),
    NodeEdit { node: String, refused: Option<String> },
}

/// The Forget question for `peer`, from its row: `None` once the row is gone
/// (forgotten from another window), so no question outlives its subject.
fn known_peers_ask(rows: &[KnownPeer], peer: String) -> Option<ForgetAsk> {
    let kp = rows.iter().find(|k| k.remote_pid == peer)?;
    Some(ForgetAsk { display: kp.display.clone(), named: kp.name.is_some(), connected: kp.reach.is_connected(), peer })
}

/// A node's Edit, unpacked: the window's multi-field convention, node first.
fn node_edit_from(value: &str) -> crate::adapters::connectivity::connectors::Connector {
    let mut parts = value.splitn(7, '\u{1f}');
    let mut next = || parts.next().unwrap_or("").to_string();
    crate::adapters::connectivity::connectors::Connector {
        node_peer_id: next(),
        node_addr: next(),
        label: next(),
        ice: next(),
        // Never the caller's: `plan_write` keeps what the node advertised.
        ice_advertised: String::new(),
        relay: next(),
        relay_username: next(),
        relay_credential: next(),
    }
}

/// The window's folds as shown. What the person pressed is durable
/// ([`PeerConnectionsState::setup`] / [`PeerConnectionsState::earlier`],
/// `B-266`); this is the latch over it.
#[derive(Debug, Default)]
struct Folds {
    /// Setup unfolded? `None` until the first render decides — from the
    /// person's stored press, else from whether a route works yet
    /// (`REFERENCE-CONNECTIONS-UI` §3: *expanded only until one route works*).
    /// **Latched**: decided once, then only the person's press changes it, so
    /// adding a node does not fold the form it was added from.
    setup: Option<bool>,
}

/// The open *name it* question, before it is projected for the renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameAsk {
    pub peer: String,
    pub then_share: bool,
    pub refused: bool,
}

/// **Where a *Find peers here* press has got to.**
///
/// The press is three steps the user used to perform by hand, in three cards:
/// dial the address, add the same address as a rendezvous node (and select it),
/// then open *Meet at a name* and start a lobby meet. Each step reports here, in
/// the card that has the button, because the whole point is that the user no
/// longer has to go looking for which card moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindPeers {
    /// Dialing the address; the rendezvous row is written when it answers.
    Adding { addr: String },
    /// The node answered and its row is written. Waiting for it to be the node
    /// in force before the meet starts — the write is dispatched, and a meet
    /// started a frame early would run at whatever node was in force before.
    Switching { addr: String, node: String, frames_left: u32 },
    /// A lobby meet is running at the node.
    Meeting { addr: String, node: String },
    /// Stopped, with the reason in the words of the step that failed.
    Failed { addr: String, reason: String },
    /// **Shown, never stored:** the search this press started is over. Without
    /// it the green *Looking for peers…* line outlived the two-minute meet, and
    /// the operator pressed again every time to find out (11-30 (f)).
    Ended { addr: String },
    /// **Shown, never stored:** nothing was pressed this session, and a node is
    /// in force, so others can already reach this peer through it. After a
    /// reload this card used to say nothing at all, which read as *press again*.
    Ready { addr: String },
}

/// What the *Find peers here* line shows, from the press's own state, the meet
/// it started, and the node in force. Pure, so the two shown-only states are
/// held by a native test.
pub fn find_shown(
    find: Option<FindPeers>,
    meet: Option<&crate::shell::views::peer_connections::output::MeetStatusRow>,
    in_force_addr: Option<&str>,
) -> Option<FindPeers> {
    match find {
        Some(FindPeers::Meeting { addr, .. }) if !meet.is_some_and(|m| m.searching) => {
            Some(FindPeers::Ended { addr })
        }
        None => in_force_addr.map(|a| FindPeers::Ready { addr: a.to_string() }),
        other => other,
    }
}

/// How many frames [`FindPeers::Switching`] waits for the selection to land
/// before it gives up. About ten seconds at 60 fps; the Direct arm lands it on
/// the next frame, the Worker arm on the next mirror event.
pub const FIND_SWITCH_FRAMES: u32 = 600;

/// One frame of [`FindPeers::Switching`], decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindStep {
    /// The node we added is not in force yet; keep waiting.
    Wait,
    /// It is in force — start the lobby meet now.
    StartMeet,
    /// It never became the node in force. Saying so beats a meet at a
    /// different node, which is the silent version of the same failure.
    GiveUp,
}

/// Decide a [`FindPeers::Switching`] frame. Pure, so the ordering — *in force*
/// outranks *out of time* — is gated natively.
pub fn find_step(node: &str, in_force: Option<&str>, frames_left: u32) -> FindStep {
    if in_force == Some(node) {
        return FindStep::StartMeet;
    }
    if frames_left == 0 {
        return FindStep::GiveUp;
    }
    FindStep::Wait
}

impl PeerConnectionsModel {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            window_id,
            peer_id,
            inner: Arc::new(Mutex::new(PeerConnectionsState::default())),
            connector_notice: Arc::new(Mutex::new(None)),
            add_notice: Arc::new(Mutex::new(None)),
            meet: Arc::new(Mutex::new(None)),
            meet_notice: Arc::new(Mutex::new(None)),
            find: Arc::new(Mutex::new(None)),
            name_form: Arc::new(Mutex::new(None)),
            share_next: Arc::new(Mutex::new(None)),
            full_access: Arc::new(Mutex::new(None)),
            panel: Arc::new(Mutex::new(None)),
            folds: Arc::new(Mutex::new(Folds::default())),
            hydrated: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn initialize(&mut self, peers: &Peers) {
        self.ensure_state_in_tree(peers);
        // Best-effort: on the Worker arm this reads nothing, and on Direct-IDB
        // it races the store filling from IndexedDB (AP41).
        // `hydrate_durable` is the authoritative correction.
        let persisted = self.read_window_state_opt(peers);
        self.hydrated.store(persisted.is_some(), Ordering::SeqCst);
        *self.inner.lock().unwrap() = persisted.unwrap_or_default();
    }

    /// AP41's correction, through the shared machinery
    /// (`crate::shell::windowing::window_hydration`), which owns the three traps.
    ///
    /// **Assign, not merge:** every field of `PeerConnectionsState` appears in `to_entity`, so a
    /// decoded state is a complete state and there is no session-only half to
    /// preserve. Verified field-by-field 2026-08-31; if a non-persisted field is
    /// ever added to this struct, this becomes a merge.
    fn hydration_job(
        &self,
        peers: &Peers,
    ) -> Option<impl std::future::Future<Output = crate::shell::windowing::window::Hydration> + 'static> {
        let inner = self.inner.clone();
        let w = self.inner.clone();
        crate::shell::windowing::window_hydration::durable_hydration_job(
            peers,
            &self.peer_id,
            self.state_path(peers),
            STATE_TYPE,
            self.hydrated.clone(),
            move || w.lock().unwrap().to_entity().data,
            {
                let s = self.inner.clone();
                move || s.lock().unwrap().to_entity()
            },
            {
                let folds = self.folds.clone();
                move |e| {
                    let st = PeerConnectionsState::from_entity(e);
                    // A stored press outranks the first render's guess.
                    if st.setup.is_some() {
                        folds.lock().unwrap().setup = None;
                    }
                    *inner.lock().unwrap() = st;
                }
            },
        )
    }

    #[cfg(test)]
    pub async fn hydrate_durable(&self, peers: &Peers) -> crate::shell::windowing::window::Hydration {
        match self.hydration_job(peers) {
            Some(job) => job.await,
            None => crate::shell::windowing::window::Hydration::AlreadyResolved,
        }
    }

    /// [`hydration_job`](Self::hydration_job), driven in the background — the
    /// window factory runs inside the synchronous frame loop and cannot await.
    #[cfg(target_arch = "wasm32")]
    pub fn spawn_hydrate_durable(&self, peers: &Peers) {
        crate::shell::windowing::window_hydration::spawn_hydration(self.hydration_job(peers));
    }

    fn state_path(&self, _peers: &Peers) -> String {
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &self.peer_id, self.window_id)
    }

    fn ensure_state_in_tree(&self, peers: &Peers) {
        let path = self.state_path(peers);
        peers.seed_state_if_absent(
            &self.peer_id,
            path,
            PeerConnectionsState::default().to_entity(),
            "peer_connections",
        );
    }

    /// The persisted state, and **whether the tree actually held ours**.
    ///
    /// `None` covers two cases that are one fact here: nothing at this path, or
    /// another window type's entity in our reused slot (AP42). The type check
    /// has to be here rather than left to `from_entity`, because that reports a
    /// mismatch as `Default` — indistinguishable from a successful read of a
    /// default-valued state, which would make `hydrated` claim an answer it
    /// never got.
    fn read_window_state_opt(&self, peers: &Peers) -> Option<PeerConnectionsState> {
        peers
            .get_entity(&self.peer_id, &self.state_path(peers))
            .filter(|e| e.entity_type == STATE_TYPE)
            .map(|e| PeerConnectionsState::from_entity(&e))
    }

    fn persist_state(&self, peers: &Peers) {
        let entity = self.inner.lock().unwrap().to_entity();
        let path = self.state_path(peers);
        // ⛔ Held while the hydration read is out (`B-193` R8).
        if crate::shell::windowing::window_hydration::held(&path) {
            return;
        }
        peers.dispatch_write(&self.peer_id, path, entity);
    }

    // -- Action methods --
    // (No `set_address`: the in-progress address is a renderer-side draft —
    // `components::text_input` + `ctx.drafts` — not model state.)

    pub fn clear_address(&self) {
        self.inner.lock().unwrap().address.clear();
    }

    pub fn save_state(&self, peers: &Peers) {
        self.persist_state(peers);
    }

    // -- Pure read API --

    pub fn render_output(
        &self,
        peers: &Peers,
        dials: &crate::adapters::connectivity::dial_markers::DialMarkers,
        attempt: &crate::adapters::runtime::connect_attempt::ConnectAttempt,
        connector_reload_pending: bool,
    ) -> PeerConnectionsOutput {
        let kind = PeerDisplay::classify(peers, &self.peer_id);
        let bound_peer = BoundPeerInfo {
            peer_id: self.peer_id.clone(),
            kind,
        };

        // Known peers = the remembered-peer registry, enriched with a
        // reconnect address (§13.2). Display name resolved per entry.
        //
        // The system backend is **shown here like any other device**. It used
        // to be filtered out as "infrastructure managed elsewhere", which was
        // wrong in two independent ways. (a) Being auto-connected is not a
        // reason to be invisible — the user still needs to see whether the link
        // is actually up, and still needs a way to re-dial it when it isn't.
        // (b) Worse, the filter silently swallowed the *result of the user's own
        // action*: a manual connect to the backend's address succeeds, writes
        // its registry row here, and the row was then filtered straight back
        // out — a connect that fully worked was indistinguishable from one that
        // did nothing at all (D13; the reported bug).
        let mut known_peers: Vec<KnownPeer> = crate::adapters::connectivity::connections::read_connections(peers)
            .into_iter()
            .map(|r| KnownPeer {
                display: crate::shell::views::display_name(peers, &r.remote_pid),
                // Kernel read-model is authoritative for real liveness; the
                // in-memory dial marker contributes only the app-owned dial
                // transient (a dial in flight / gave-up-before-connecting) the
                // kernel does not model — and only while the kernel is silent.
                status: crate::adapters::connectivity::peer_liveness::conn_display(
                    crate::adapters::connectivity::peer_liveness::liveness_of(peers, &r.remote_pid),
                    dials.hint(&r.remote_pid),
                ),
                remote_pid: r.remote_pid,
                addr: r.addr,
                // A real registry entry — Forget drops it and the row goes.
                forgettable: true,
                // Set below, once the desktop's peers are known.
                by_address_only: false,
                name: None,
                group: RowGroup::NotNamed,
                sees_nothing: false,
                full_access_host: None,
                full_access_held: false,
                full_access_terminal: false,
                reach: crate::shell::views::peer_connections::output::RowReach::NotYet,
                last_attempt: None,
                capability: None,
            })
            .collect();

        // (Device authorizations moved to the System Backend window, Direction
        // A — it binds to the system peer, the manager that holds B's grant.)

        let all_pids = peers.peer_ids();
        let mut backend_peers = Vec::new();
        for p in &all_pids {
            let Some(meta) = peers.peer_metadata(p) else { continue };
            if PeerDisplay::classify(peers, p) != PeerDisplay::Remote {
                continue;
            }
            if meta.listen_addresses.is_empty() {
                continue;
            }
            let display = crate::shell::views::display_name(peers, p);
            let connect_addresses = meta
                .listen_addresses
                .iter()
                .map(|a| rewrite_for_browser(a))
                .collect();
            backend_peers.push(BackendPeer {
                peer_id: (*p).to_string(),
                display,
                connect_addresses,
            });
        }

        // Surface every reachable backend (the auto-connected system backend
        // included) as a device row, even when it has no remembered-registry
        // entry. It usually has none: `connections::add` runs only on a MANUAL
        // connect (`handle_connect_peer`) or the shell verb, while the boot
        // auto-connect goes through `maintain-peer`, which writes no registry
        // row. So the registry alone renders an empty list on a machine whose
        // backend is up and connected — the user sees nothing while the link is
        // fine. Metadata + the kernel liveness read-model is what actually knows.
        //
        // Deduped by peer id, registry row wins: it carries the address the user
        // actually dialed.
        for bp in &backend_peers {
            if known_peers.iter().any(|k| k.remote_pid == bp.peer_id) {
                continue;
            }
            known_peers.push(KnownPeer {
                remote_pid: bp.peer_id.clone(),
                display: bp.display.clone(),
                addr: bp.connect_addresses.first().cloned().unwrap_or_default(),
                status: crate::adapters::connectivity::peer_liveness::conn_display(
                    crate::adapters::connectivity::peer_liveness::liveness_of(peers, &bp.peer_id),
                    dials.hint(&bp.peer_id),
                ),
                // Derived from live metadata, not the registry: there is nothing
                // for Forget to remove, and the row would survive the click.
                forgettable: false,
                by_address_only: true,
                name: None,
                group: RowGroup::NotNamed,
                sees_nothing: false,
                full_access_host: None,
                full_access_held: false,
                full_access_terminal: false,
                reach: crate::shell::views::peer_connections::output::RowReach::NotYet,
                last_attempt: None,
                capability: None,
            });
        }
        // A registry row for the desktop's own peer is the same peer: native,
        // reached at its address only (`Peers::peer_has_webrtc`'s note).
        for kp in known_peers.iter_mut() {
            if backend_peers.iter().any(|bp| bp.peer_id == kp.remote_pid) {
                kp.by_address_only = true;
            }
        }
        // ⭐ What each row says about reaching it (§4) — `status`, plus whether
        // this app is trying and why the last try failed. Every input is one
        // owner's: the kernel read-model, `reach_window`, `reachability`.
        for kp in known_peers.iter_mut() {
            kp.reach = crate::shell::views::peer_connections::output::RowReach::of(
                kp.status,
                crate::adapters::connectivity::reach_window::is_armed(&kp.remote_pid),
                crate::adapters::connectivity::reachability::verdict_for(&kp.remote_pid),
            );
            // On every row, connected too: what the last try did, and since when,
            // is the line that stays after a Reconnect's flash (operator 12-19).
            kp.last_attempt = crate::adapters::connectivity::reachability::last_attempt_for(&kp.remote_pid);
            kp.capability = crate::adapters::connectivity::peer_rosters::global().get(&kp.remote_pid).map(|(r, _)| r);
        }

        // ⭐ **The Requests, and who sees nothing** (`REFERENCE-CONNECTIONS-UI`
        // §5), from the mirror of every peer this app manages. The Requests are
        // the banner's own list over the banner's own peers
        // (`device_authorizations::{managed_peers, requests}`), so the two
        // cannot disagree (`AP83`); *sees nothing* is every pending row, named or
        // not. ⛔ Not `backend_peers` (a peer with a listen address): B reached
        // over WebRTC has none, and its Requests were counted and never shown.
        let sys = peers.system_peer_id().to_string();
        let mut requests = Vec::new();
        let mut earlier = Vec::new();
        let mut requests_errors = Vec::new();
        let mut sees_nothing: Vec<String> = Vec::new();
        // Every peer B has a session record for, pending or not: whom a full grant can be given to.
        let mut on_host: Vec<(String, String)> = Vec::new();
        // ⭐ …and the ones B says it gave full access, by its markers (AUDIT-2026-12-17-a, D29).
        let mut held_full: Vec<String> = Vec::new();
        for managed in crate::adapters::desktop::device_authorizations::managed_peers(peers, &sys) {
            let path = crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, &managed);
            let Some(obs) = peers
                .get_entity(&sys, &path)
                .map(|e| crate::adapters::desktop::backend_auth::BackendAuthObservation::from_entity(&e))
            else {
                continue;
            };
            // ⛔ `B-434`: this was one slot, so the last failing computer stood for every one, with no name.
            if let Some(why) = &obs.error {
                requests_errors.push(super::output::DevicesError {
                    computer: crate::shell::views::display_name(peers, &managed),
                    why: why.clone(),
                });
            }
            sees_nothing.extend(obs.pending().filter_map(|r| r.remote_pid.clone()));
            on_host.extend(obs.rows.iter().filter_map(|r| r.remote_pid.clone().map(|pid| (pid, managed.clone()))));
            held_full.extend(
                obs.rows
                    .iter()
                    .filter(|r| obs.full_access.contains(&r.peer_id))
                    .filter_map(|r| r.remote_pid.clone()),
            );
            let as_row = |r: crate::adapters::desktop::peer_auth::PeerAuthRow| RequestRow {
                label: r
                    .remote_pid
                    .as_deref()
                    .map(|pid| {
                        let (registry, own) = names_read(peers, pid);
                        row_label(None, None, registry.as_deref(), own.as_deref(), pid)
                    })
                    .unwrap_or_else(|| crate::i18n::t("peerconn.request_checking", &[])),
                key: r.peer_id,
                host: managed.clone(),
                remote_pid: r.remote_pid,
            };
            requests.extend(crate::adapters::desktop::device_authorizations::requests(peers, &sys, &managed).into_iter().map(as_row));
            earlier.extend(crate::adapters::desktop::device_authorizations::earlier(peers, &sys, &managed).into_iter().map(as_row));
        }

        // Labels and groups (§2, §3): the name you gave → the label it declares
        // → kind and short id. The desktop app's own peer is *this device* only
        // inside the desktop, the one place that is known for certain.
        let desktop = is_desktop();
        for kp in known_peers.iter_mut() {
            kp.name = crate::adapters::connectivity::connections::read_name(peers, &kp.remote_pid);
            let own_desktop = desktop && kp.by_address_only;
            let declared = if own_desktop {
                Some(crate::i18n::t("peerconn.desktop_app", &[]))
            } else {
                peers.peer_metadata(&kp.remote_pid).and_then(|m| m.label)
            };
            let (registry, own) = names_read(peers, &kp.remote_pid);
            kp.display = row_label(kp.name.as_deref(), declared.as_deref(), registry.as_deref(), own.as_deref(), &kp.remote_pid);
            kp.group = group_of(kp.name.as_deref(), own_desktop);
            kp.sees_nothing = sees_nothing.contains(&kp.remote_pid);
            kp.full_access_host = (!own_desktop)
                .then(|| on_host.iter().find(|(pid, _)| *pid == kp.remote_pid).map(|(_, host)| host.clone()))
                .flatten();
            kp.full_access_held = kp.full_access_host.is_some() && held_full.contains(&kp.remote_pid);
            kp.full_access_terminal = kp.full_access_host.as_ref().is_some_and(|host| {
                let path = crate::app_paths::backend_settings_entry_path(crate::app_paths::APP_ID, &sys, host);
                peers
                    .get_entity(&sys, &path)
                    .and_then(|e| entity_browser_host_settings::HostSettingsRecord::from_entity(&e).ok())
                    .is_some_and(|r| r.terminal_serving)
            });
        }
        // A request is shown once, in Requests; a saved-but-unnamed row for the
        // same peer would be the same peer twice.
        known_peers.retain(|kp| {
            !requests.iter().chain(earlier.iter()).any(|r| r.remote_pid.as_deref() == Some(kp.remote_pid.as_str()))
        });
        // ⭐ Native peers first in every group (`B-422`): the ones that keep things when browsers close. Stable, so
        // the order within a class is what it was.
        known_peers.sort_by_key(|kp| native_rank(kp.capability.as_ref()));

        // QR pairing advertises an address a phone / another device dials
        // to reach a peer *here*. The WebView frontend never binds a
        // listener, so this is the system's Tauri-managed backend peer, whose
        // listen address (now the host LAN IP — see src-tauri connectable_addr) arrives via
        // IPC into peer metadata and is gathered into `backend_peers` above.
        //
        // When nothing here listens (e.g. a plain browser with no backend
        // started) there is no useful QR — leave it `None` so the display
        // is hidden. Scanning a QR still works from any peer.
        let qr_payload = backend_peers
            .iter()
            .find_map(|bp| bp.connect_addresses.first().map(|a| (a.clone(), bp.peer_id.clone())))
            .map(|(addr, pid)| format!("{}|{}", addr, pid));

        // The connector registry lives on the SYSTEM peer (it is deployment
        // infrastructure, not per-window state), which is also the peer
        // `connectors::ConnectorRegistry` watches and mirrors from.
        let sys_pid = peers.system_peer_id().to_string();
        let selected = crate::adapters::connectivity::connectors::selected_connector(peers, &sys_pid)
            .map(|c| c.node_peer_id);
        // The node the Meet panel can actually use. NOT the same question as
        // which ROW is selected: a session provisioned by URL (the link this
        // desktop serves) or by the build knob (`make pair-serve`) has a working
        // establisher and an EMPTY registry, and gating Meet on a row told those
        // users "add a connector" while they were already rendezvousing through
        // one. The row list above keeps using `selected` — a synthesized node is
        // not a row, and marking it as one would offer a Remove that removes
        // nothing.
        let in_force = crate::adapters::connectivity::connectors::node_in_force(peers, &sys_pid);
        let node_in_force = in_force.as_ref().map(|c| c.node_peer_id.clone());
        #[cfg(target_arch = "wasm32")]
        let armed_from_list = crate::adapters::connectivity::connectors::applied_source()
            == Some(crate::adapters::connectivity::connectors::SOURCE_SELECTION);
        #[cfg(not(target_arch = "wasm32"))]
        let armed_from_list = false;
        let connectors = connector_rows(
            crate::adapters::connectivity::connectors::read_connectors(peers, &sys_pid),
            selected.as_deref(),
            in_force.as_ref(),
            armed_from_list,
        );

        // The Meet section. `remembered` is resolved against the rows above, so
        // a peer already in the registry is not offered a Remember that would
        // change nothing visible.
        let meet = {
            let selected_node = node_in_force.clone();
            let status = self.meet.lock().ok().and_then(|s| s.as_ref().map(|s| s.status()));
            // ⛔ **The reach warning is DERIVED here, every render, never kept.**
            // It used to be written into `meet_notice` once, when the meet
            // started — and *Find peers here* starts its meet the frame the
            // registry names the node, while this session's establisher arms
            // only once the boot mirror has caught up a frame or more later. So
            // the one sentence the press left behind was *"no rendezvous node is
            // set up … then reload"*, true for that frame and kept for the rest
            // of the session over a node that was already live (operator's hand
            // run, 12-18). A fact with a live owner (`peer_has_webrtc`) is read
            // from it; `meet_notice` now holds only a refusal, which has none.
            let reach_warning = status.as_ref().and_then(|_| {
                meet_reach_for(peers, &self.peer_id).message_key().map(|k| {
                    crate::shell::views::peer_connections::output::ConnectorNotice {
                        text: crate::i18n::t(k, &[]),
                        is_error: true,
                    }
                })
            });
            crate::shell::views::peer_connections::output::MeetPanel {
                has_connector: selected_node.is_some(),
                node_short: selected_node
                    .as_deref()
                    .map(crate::shell::views::short_pid)
                    .unwrap_or_default(),
                status: status.map(|st| {
                    crate::shell::views::peer_connections::output::MeetStatusRow {
                        mode_name: st.mode_name.to_string(),
                        mode_input: st.mode_input,
                        searching: !st.phase.is_settled(),
                        error: match &st.phase {
                            crate::adapters::connectivity::rendezvous::MeetPhase::Failed(e) => Some(e.clone()),
                            _ => None,
                        },
                        time_left:
                            crate::shell::views::peer_connections::output::TimeLeft::from_remaining_ms(
                                st.remaining_ms,
                                !st.phase.is_settled(),
                            ),
                        found: st
                            .found
                            .into_iter()
                            .map(|d| crate::shell::views::peer_connections::output::MeetFoundRow {
                                short_pid: crate::shell::views::short_pid(&d.peer_id),
                                remembered: known_peers.iter().any(|k| k.remote_pid == d.peer_id),
                                peer_id: d.peer_id,
                                verified: d.verified,
                            })
                            .collect(),
                    }
                }),
                notice: self.meet_notice.lock().ok().and_then(|n| n.clone()).or(reach_warning),
            }
        };

        // Read once, into locals: a guard taken inside the literal below lives to
        // the end of the statement, and a second one would wait on it forever.
        let setup_open = {
            let st = self.inner.lock().unwrap();
            let mut folds = self.folds.lock().unwrap();
            *folds.setup.get_or_insert(st.setup.unwrap_or(in_force.is_none()))
        };
        let full_access = self.full_access.lock().unwrap().clone();
        let full_access_name = full_access.as_ref().map_or_else(String::new, |f| {
            let (FullAccess::Giving(p) | FullAccess::Given(p) | FullAccess::Taking(p) | FullAccess::Taken(p) | FullAccess::Failed(p, _)) = f;
            crate::shell::views::display_name(peers, p)
        });
        // ⛔ Read before the literal: a guard taken inside it lives to the end of
        // the whole expression, and a second `panel.lock()` there waits forever.
        let panel = self.panel.lock().unwrap().clone();
        PeerConnectionsOutput {
            window_id: self.window_id,
            bound_peer,
            address_input_initial: self.inner.lock().unwrap().address.clone(),
            last_attempt: attempt.read(),
            last_attempt_row: attempt.view().and_then(|v| v.row),
            last_attempt_at: attempt.view().map_or(0, |v| v.at_ms),
            qr_payload,
            connectors,
            connector_reload_pending,
            connector_notice: self.connector_notice.lock().unwrap().clone(),
            add_notice: self.add_notice.lock().unwrap().clone(),
            find: find_shown(
                self.find.lock().unwrap().clone(),
                meet.status.as_ref(),
                in_force.as_ref().map(|c| c.node_addr.as_str()),
            ),
            meet,
            requests,
            requests_errors,
            name_form: self.name_form.lock().unwrap().clone().map(|ask| NameForm {
                short: crate::shell::views::short_pid(&ask.peer),
                current: named_or_offered(peers, &ask.peer),
                peer: ask.peer,
                then_share: ask.then_share,
                refused: ask.refused,
                own: false,
            }),
            setup_open,
            share_next: self.share_next.lock().unwrap().clone().map(|peer| ShareNext {
                name: crate::shell::views::display_name(peers, &peer),
                peer,
            }),
            full_access_name,
            full_access,
            forget_ask: match &panel {
                Some(Panel::Forget(peer)) => known_peers_ask(&known_peers, peer.clone()),
                _ => None,
            },
            node_edit: match panel {
                Some(Panel::NodeEdit { node, refused }) => Some(NodeEdit { node_peer_id: node, refused }),
                _ => None,
            },
            known_peers,
        }
    }

    /// Close whatever a row opened: one panel at a time, under one row.
    fn close_panels(&self) {
        *self.name_form.lock().unwrap() = None;
        *self.share_next.lock().unwrap() = None;
        *self.panel.lock().unwrap() = None;
    }

    /// *Forget…* on a row: ask under it, saying what Forget does, before
    /// anything is dropped.
    pub fn ask_forget(&self, peer: &str) {
        self.close_panels();
        *self.panel.lock().unwrap() = Some(Panel::Forget(peer.to_string()));
    }

    /// *Edit* on a node row.
    pub fn open_node_edit(&self, node: &str) {
        self.close_panels();
        *self.panel.lock().unwrap() = Some(Panel::NodeEdit { node: node.to_string(), refused: None });
    }

    /// A node was deleted: its Edit, if open, has nothing left to save over.
    pub fn node_removed(&self, node: &str) {
        let mut panel = self.panel.lock().unwrap();
        if matches!(&*panel, Some(Panel::NodeEdit { node: n, .. }) if n == node) {
            *panel = None;
        }
    }

    /// Close the Forget question or the node's Edit.
    pub fn close_panel(&self) {
        *self.panel.lock().unwrap() = None;
    }

    /// ⭐ **Save a node's Edit** — the same op as Add and as `connector add
    /// <peer-id> <addr> …` (`connectors::add_connector`, an upsert by the
    /// node's id that keeps what the node advertised). `value` is
    /// `"{node}\x1f{addr}\x1f{label}\x1f{ice}\x1f{relay}\x1f{user}\x1f{cred}"`.
    /// Refused ⇒ the panel stays open and says why; saved ⇒ it closes and the
    /// node is asked again what it serves, since its address may have moved.
    pub fn save_node_edit(&self, peers: &Peers, value: &str) {
        let mut c = node_edit_from(value);
        let sys = peers.system_peer_id().to_string();
        // The box shows the node's own beside the typed; only the typed is stored.
        let own = crate::adapters::connectivity::connectors::read_connectors(peers, &sys)
            .into_iter()
            .find(|r| r.node_peer_id == c.node_peer_id)
            .map(|r| r.ice_advertised)
            .unwrap_or_default();
        c.ice = crate::adapters::connectivity::connectors::typed_beyond(&c.ice, &own);
        match crate::adapters::connectivity::connectors::add_connector(peers, &sys, &c) {
            Ok(_) => {
                crate::adapters::connectivity::connectors::learn_node_reflectors(peers, &sys, &c);
                self.close_panel();
            }
            Err(why) => {
                *self.panel.lock().unwrap() = Some(Panel::NodeEdit { node: c.node_peer_id, refused: Some(why) });
            }
        }
    }

    /// ⭐ **Ask the native peer to give the peer of a row full access, or take it back**: what this
    /// window's peer holds there, kept current by that peer, and ended at once with every token it gave
    /// (`entity_browser_host_settings::access`, AUDIT-2026-12-17-a). `value` is `"{host}\x1f{peer}"`.
    /// `dirty` redraws on the answer; the row's state is B's marker, read with its ledger.
    pub fn full_access(&self, peers: &Peers, value: &str, take: bool, dirty: crate::adapters::entity::window_watch::DirtyFlag) {
        let Some((host, peer)) = value.split_once('\u{1f}') else { return };
        // The system peer's handle: the peer B's manager grant names.
        let Some(d) = crate::adapters::desktop::device_authorizations::manager_dispatch(peers) else { return };
        *self.full_access.lock().unwrap() =
            Some(if take { FullAccess::Taking(peer.to_string()) } else { FullAccess::Giving(peer.to_string()) });
        let (host, slot, asked, peer) = (host.to_string(), self.full_access.clone(), peer.to_string(), peer.to_string());
        crate::shell::windowing::act::act(
            async move { entity_browser_host_settings::access::set_full_access(&d, &host, &asked, !take).await },
            move |r| {
                if let Err(why) = &r {
                    tracing::warn!(peer = %peer, take, error = %why, "full access: not changed");
                }
                *slot.lock().unwrap() = Some(match r {
                    Ok(()) if take => FullAccess::Taken(peer),
                    Ok(()) => FullAccess::Given(peer),
                    Err(why) => FullAccess::Failed(peer, why),
                });
                dirty.mark();
            },
        );
    }

    pub fn close_full_access(&self) {
        *self.full_access.lock().unwrap() = None;
    }

    // -- Name it, share, ignore (`REFERENCE-CONNECTIONS-UI` §5, Q7) --

    /// Open the *name it* question on `peer`.
    pub fn ask_name(&self, peer: &str, then_share: bool) {
        self.close_panels();
        *self.name_form.lock().unwrap() = Some(NameAsk { peer: peer.to_string(), then_share, refused: false });
    }

    /// **Share… on a row.** A named peer goes straight to the next step; a peer
    /// nobody has named is asked for a name first (Q7 step 1), because the
    /// name is the person's confirmation of who they are sharing with.
    pub fn share(&self, peers: &Peers, peer: &str) {
        if crate::adapters::connectivity::connections::read_name(peers, peer).is_some() {
            self.close_panels();
            *self.share_next.lock().unwrap() = Some(peer.to_string());
        } else {
            self.ask_name(peer, true);
        }
    }

    /// Save the name the form collected. `value` is `"{peer}\x1f{name}"`, so a
    /// press names the peer the form was drawn for.
    pub fn save_name(&self, peers: &Peers, value: &str) {
        let Some((peer, name)) = value.split_once('\u{1f}') else { return };
        let then_share = self.name_form.lock().unwrap().as_ref().is_some_and(|a| a.peer == peer && a.then_share);
        match save_name_step(name, then_share) {
            NameStep::Refuse => {
                if let Some(ask) = self.name_form.lock().unwrap().as_mut() {
                    ask.refused = true;
                }
            }
            NameStep::Save { then_share } => {
                let w = crate::adapters::connectivity::connections::ConnectionsWriter::new(peers);
                w.set_name(peer, name);
                if then_share {
                    // Saved, so Files offers them as someone to share with: its
                    // list is the saved peers (`folder_sharing`'s candidates).
                    w.add(peer);
                    *self.share_next.lock().unwrap() = Some(peer.to_string());
                }
                *self.name_form.lock().unwrap() = None;
            }
        }
    }

    pub fn close_name(&self) {
        *self.name_form.lock().unwrap() = None;
    }

    /// Fold or unfold Setup, and record it (`B-266`). A press before any
    /// render opens it.
    pub fn toggle_setup(&self, peers: &Peers) {
        let open = {
            let mut folds = self.folds.lock().unwrap();
            let open = !folds.setup.unwrap_or(false);
            folds.setup = Some(open);
            open
        };
        self.inner.lock().unwrap().setup = Some(open);
        self.persist_state(peers);
    }


    pub fn close_share_next(&self) {
        *self.share_next.lock().unwrap() = None;
    }

    // -- Find peers here --

    /// Shared handle to the find state, so the async add can move it on.
    pub fn find_handle(&self) -> Arc<Mutex<Option<FindPeers>>> {
        self.find.clone()
    }

    /// One frame of a *Find peers here* press: once the node it added is the one
    /// in force, start a lobby meet there. Returns `true` when the visible state
    /// moved.
    pub fn pump_find(&self, peers: &Peers) -> bool {
        let (addr, node, frames_left) = match self.find.lock().ok().and_then(|f| f.clone()) {
            Some(FindPeers::Switching { addr, node, frames_left }) => (addr, node, frames_left),
            _ => return false,
        };
        let sys = peers.system_peer_id().to_string();
        let in_force = crate::adapters::connectivity::connectors::node_in_force(peers, &sys).map(|c| c.node_peer_id);
        let next = match find_step(&node, in_force.as_deref(), frames_left) {
            FindStep::Wait => {
                if let Ok(mut f) = self.find.lock() {
                    *f = Some(FindPeers::Switching { addr, node, frames_left: frames_left - 1 });
                }
                return false;
            }
            FindStep::GiveUp => FindPeers::Failed {
                reason: crate::i18n::t("peerconn.find_not_in_use", &[("addr", &addr)]),
                addr,
            },
            FindStep::StartMeet => match self.start_meet(peers, crate::adapters::connectivity::rendezvous::Mode::Lobby) {
                Ok(()) => {
                    // A started meet clears the last refusal; its reach warning
                    // is derived at render (see `render_output`), never kept.
                    self.set_meet_notice(None);
                    FindPeers::Meeting { addr, node }
                }
                Err(reason) => FindPeers::Failed { addr, reason },
            },
        };
        if let Ok(mut f) = self.find.lock() {
            *f = Some(next);
        }
        true
    }

    // -- Meet (crate::adapters::connectivity::rendezvous) --

    /// Start a search at `mode` through the selected connector. Replaces any
    /// previous one — a second press means "look for this instead".
    ///
    /// The connector comes from the **system** peer's registry (deployment
    /// infrastructure) while the search runs from this window's **bound** peer:
    /// that is the peer whose pool carries the calls, and whose id we announce,
    /// so it is the identity a counterpart comes away with.
    pub fn start_meet(&self, peers: &Peers, mode: crate::adapters::connectivity::rendezvous::Mode) -> Result<(), String> {
        let sys = peers.system_peer_id().to_string();
        // `node_in_force`, not `selected_connector` — see `render_output`'s note:
        // a URL- or build-provisioned session has a working establisher and no
        // registry row, and asking for a row refused the meet.
        let node = crate::adapters::connectivity::connectors::node_in_force(peers, &sys)
            .ok_or_else(|| crate::i18n::t("peerconn.meet_needs_connector", &[]))?;
        let session = crate::adapters::connectivity::rendezvous::MeetSession::start(&self.peer_id, node, mode);
        if let Ok(mut slot) = self.meet.lock() {
            *slot = Some(session);
        }
        Ok(())
    }

    /// Publish (or clear) the meet form's refusal. `None` clears.
    pub fn set_meet_notice(&self, notice: Option<(String, bool)>) {
        if let Ok(mut slot) = self.meet_notice.lock() {
            *slot = notice.map(|(text, is_error)| {
                crate::shell::views::peer_connections::output::ConnectorNotice { text, is_error }
            });
        }
    }

    /// End the search, keeping what it found.
    pub fn stop_meet(&self) {
        if let Ok(slot) = self.meet.lock() {
            if let Some(s) = slot.as_ref() {
                s.stop();
            }
        }
    }

    /// One frame of progress for a running meet. Called from the window's
    /// `tick` — the frame loop is where the `&Peers` a round trip needs exists.
    ///
    /// Returns `true` when the visible status changed, so the caller can mark
    /// the window dirty: a meet writes nothing to the tree, so nothing else
    /// would ever repaint it.
    pub fn pump_meet(&self, peers: &Peers) -> bool {
        let Ok(mut slot) = self.meet.lock() else { return false };
        let Some(session) = slot.as_mut() else { return false };
        session.pump(peers);
        // **Meeting someone IS the intent to talk to them**, so it is where the
        // reach keeper learns its targets — and this window is where a user
        // actually meets, the Shell verb being the developer surface.
        //
        // This was in the Shell's identical loop, with a comment explaining it
        // is load-bearing, and NOT here. The cost is invisible and asymmetric:
        // a browser peer has no listener, so being reachable is an activity it
        // performs. A side that only *serves* — offers a file and waits —
        // dispatches nothing, is therefore never present at the rendezvous, and
        // the puller's offer deposits meet zero collects. So meeting through
        // the GUI left you unreachable while meeting through the Shell did not,
        // and the file gates all drive the Shell.
        //
        // `reach_keeper` is idempotent per `(local, remote)`, so re-registering
        // every pump costs an enum compare once the peer reads `Connected`.
        let status = session.status();
        for found in &status.found {
            crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, &found.peer_id);
            // While the meet runs, the peers it found are in a window; it
            // closes two minutes after the meet settles (`reach_window`, B-272).
            if !status.phase.is_settled() {
                crate::adapters::connectivity::reach_window::arm(&found.peer_id);
            }
        }
        // Ask the session, do NOT diff the status around the pump: nearly every
        // change lands in a spawned round trip *between* frames, so a diff sees
        // before == after and reports "nothing happened". That is precisely how
        // a meet whose dial had already failed kept rendering "Searching…"
        // (e2e Phase 14.7).
        session.take_changed()
    }

    /// Shared handle to the `Check` outcome, so the async `advertise` landing
    /// off-frame can publish into the next render.
    pub fn connector_notice_handle(
        &self,
    ) -> Arc<Mutex<Option<crate::shell::views::peer_connections::output::ConnectorNotice>>> {
        self.connector_notice.clone()
    }

    /// Shared handle to the Add outcome, which lands off-frame like `Check`'s.
    pub fn add_notice_handle(
        &self,
    ) -> Arc<Mutex<Option<crate::shell::views::peer_connections::output::ConnectorNotice>>> {
        self.add_notice.clone()
    }

    #[cfg(test)]
    pub fn state_snapshot(&self) -> PeerConnectionsState {
        self.inner.lock().unwrap().clone()
    }
}

pub(crate) use crate::base::addr::rewrite_for_browser;

/// The rendezvous-node list: the registry's rows, plus the node this session is
/// actually using when that is not one of them.
///
/// # Why this is a free function
///
/// The interesting case is **unreachable from `make test` through the model**:
/// `node_in_force` synthesizes a node from URL/build provisioning only on
/// wasm32, and its native shadow is exactly `selected_connector` — so on native
/// `in_force` is always already a row and the insertion below never runs. Pure
/// and separate, the rule is testable everywhere; the same native-shadow split
/// `WebRtcProvisioning` uses against the worker wire types.
///
/// What can be wrong here is the *position*, the *flags*, and whether a node
/// gets listed twice — none of it observable from inside a render.
pub(crate) fn connector_rows(
    registry: Vec<crate::adapters::connectivity::connectors::Connector>,
    selected: Option<&str>,
    in_force: Option<&crate::adapters::connectivity::connectors::Connector>,
    armed_from_list: bool,
) -> Vec<super::output::ConnectorRow> {
    use super::output::{ConnectorRow, ConnectorSource};
    let mut rows: Vec<ConnectorRow> = registry
        .into_iter()
        .map(|c| ConnectorRow {
            short_pid: crate::shell::views::short_pid(&c.node_peer_id),
            selected: Some(c.node_peer_id.as_str()) == selected,
            serves: crate::adapters::connectivity::connectors::NodeServes::of(&c),
            node_peer_id: c.node_peer_id,
            node_addr: c.node_addr,
            label: c.label,
            source: ConnectorSource::Registry,
            ice_typed: c.ice,
            relay: c.relay,
            relay_username: c.relay_username,
            relay_credential: c.relay_credential,
        })
        .collect();
    // **The node in force is listed even when it is not a row.** A session
    // provisioned by the served link (or by `make pair-serve`) rendezvous
    // through a node the registry has never heard of, so this list used to
    // render its empty state beside a Meet card that was working — a feature
    // sitting next to an empty list of the thing it supposedly requires.
    let Some(c) = in_force else { return rows };
    if rows.iter().any(|r| r.node_peer_id == c.node_peer_id) {
        // Already a row. Listing it twice would be the opposite bug: the same
        // node offering Use and Remove in one line and not in the next.
        return rows;
    }
    rows.insert(
        0,
        ConnectorRow {
            short_pid: crate::shell::views::short_pid(&c.node_peer_id),
            // In force IS in use. `selected` asks which node this session
            // rendezvous through, and for this row that is true by construction
            // — it is where the answer came from.
            selected: true,
            node_peer_id: c.node_peer_id.clone(),
            node_addr: c.node_addr.clone(),
            label: c.label.clone(),
            // Not a row, yet armed from the person's list: the row was deleted.
            source: if armed_from_list { ConnectorSource::Deleted } else { ConnectorSource::Session },
            serves: crate::adapters::connectivity::connectors::NodeServes::of(c),
            ice_typed: c.ice.clone(),
            relay: c.relay.clone(),
            relay_username: c.relay_username.clone(),
            relay_credential: c.relay_credential.clone(),
        },
    );
    rows
}

/// *Name…*'s starting value: what the person calls the peer, else **the name it gives itself, offered**
/// (`B-441`; the FEED profile draft's R-P1: a self-name enters a name of the person's only when they
/// confirm it in this field, never on arrival).
pub fn named_or_offered(peers: &Peers, peer: &str) -> String {
    crate::adapters::connectivity::connections::read_name(peers, peer)
        .or_else(|| crate::adapters::connectivity::self_names::self_name_of(peers, peer))
        .unwrap_or_default()
}

#[cfg(test)]
mod connector_row_tests {
    use super::connector_rows;
    use crate::adapters::connectivity::connectors::Connector;
    use crate::shell::views::peer_connections::output::ConnectorSource;

    fn node(id: &str, addr: &str) -> Connector {
        Connector {
            node_peer_id: id.to_string(),
            node_addr: addr.to_string(),
            label: String::new(),
            ice: String::new(),
            ice_advertised: String::new(),
            relay: String::new(),
            relay_username: String::new(),
            relay_credential: String::new(),
        }
    }

    /// **A working Meet must not sit above an empty list of the thing it uses.**
    ///
    /// A browser that arrived by the link this desktop serves is provisioned
    /// before boot and never writes a registry row — the ordinary case, and the
    /// whole point of the served URL. The list rendered "no rendezvous nodes
    /// yet" underneath a Meet card that was rendezvousing fine.
    #[test]
    fn the_node_this_session_uses_is_listed_even_with_an_empty_registry() {
        let live = node("2KFromTheLink", "ws://192.168.1.10:4041");
        let rows = connector_rows(Vec::new(), None, Some(&live), false);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].node_peer_id, "2KFromTheLink");
        assert_eq!(rows[0].source, ConnectorSource::Session);
        assert!(rows[0].selected, "in force IS in use");
    }

    /// It leads, because it is the one being used — and the registry rows keep
    /// their own selection flags around it.
    #[test]
    fn the_session_node_comes_first_and_does_not_disturb_the_rows_below() {
        let live = node("2KFromTheLink", "ws://a:1");
        let rows = connector_rows(
            vec![node("2KAlice", "ws://b:2"), node("2KBob", "ws://c:3")],
            Some("2KBob"),
            Some(&live),
            false,
        );
        assert_eq!(
            rows.iter().map(|r| r.node_peer_id.as_str()).collect::<Vec<_>>(),
            ["2KFromTheLink", "2KAlice", "2KBob"],
        );
        assert!(!rows[1].selected);
        assert!(rows[2].selected, "the registry's own selection survives");
        assert_eq!(rows[1].source, ConnectorSource::Registry);
    }

    /// **The opposite bug, and the reason the guard is a membership test rather
    /// than "did we synthesize".** A node the user added AND is using is one
    /// row, not two — the duplicate would offer Use and Remove on one line and
    /// withhold both on the next, for the same node.
    #[test]
    fn a_node_that_is_both_stored_and_in_force_is_listed_once() {
        let live = node("2KAlice", "ws://b:2");
        let rows = connector_rows(vec![node("2KAlice", "ws://b:2")], Some("2KAlice"), Some(&live), false);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].source, ConnectorSource::Registry, "removable, as it should be");
        assert!(rows[0].selected);
    }

    /// No provisioning at all is the honest empty list — the empty state must
    /// still be reachable, or the card can never say "add one".
    #[test]
    fn nothing_in_force_and_nothing_stored_is_an_empty_list() {
        assert!(connector_rows(Vec::new(), None, None, false).is_empty());
    }

    /// `B-411`, operator 12-19 (d): Delete removed the row, the running session
    /// stayed armed at the node, and the row came back saying *from the link you
    /// opened* with no Delete on it — a Delete that looked like it did nothing.
    #[test]
    fn a_deleted_node_still_in_use_says_it_was_deleted_not_that_a_link_named_it() {
        let live = node("2KDeleted", "ws://a:1");
        let rows = connector_rows(Vec::new(), None, Some(&live), true);
        assert_eq!(rows[0].source, ConnectorSource::Deleted);
        let rows = connector_rows(Vec::new(), None, Some(&live), false);
        assert_eq!(rows[0].source, ConnectorSource::Session);
    }

    #[test]
    fn deleting_a_node_closes_its_edit_and_only_its_edit() {
        let model = super::PeerConnectionsModel::new(7, "2KMe".to_string());
        model.open_node_edit("2KOther");
        model.node_removed("2KGone");
        assert!(matches!(&*model.panel.lock().unwrap(), Some(super::Panel::NodeEdit { .. })), "another node's Edit closed");
        model.open_node_edit("2KGone");
        model.node_removed("2KGone");
        assert!(model.panel.lock().unwrap().is_none(), "the deleted node's Edit stayed open");
    }
}

/// Where a row sorts by what it is (`B-422`): native access first, then a browser peer, then one not read yet.
pub fn native_rank(capability: Option<&crate::adapters::connectivity::peer_rosters::Roster>) -> u8 {
    use crate::adapters::connectivity::peer_rosters::{PeerClass, Roster};
    match capability {
        Some(Roster::Known(c)) if c.class == PeerClass::Native => 0,
        Some(Roster::Known(_)) => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::connectivity::connections::ConnectionsWriter;

    #[test]
    fn known_peers_surface_the_remembered_registry_with_reconnect_addr() {
        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        // A real PeerID: the reconnect address now resolves from the kernel's
        // route entity, whose path segment derives from the identity hash.
        let remote = entity_crypto::Keypair::generate().peer_id().to_string();
        ConnectionsWriter::new(&peers).add(&remote);
        crate::adapters::connectivity::transport_profiles::publish_dialed(
            &peers.primary_dispatch_handle().expect("Direct writer handle"),
            &pid,
            &remote,
            "ws://10.0.0.9:4041",
            None,
        );

        let model = PeerConnectionsModel::new(7, pid);
        let out = model.render_output(
            &peers,
            &crate::adapters::connectivity::dial_markers::DialMarkers::new(),
            &crate::adapters::runtime::connect_attempt::ConnectAttempt::new(),
            false,
        );

        assert_eq!(out.known_peers.len(), 1, "the remembered peer surfaces");
        assert_eq!(out.known_peers[0].remote_pid, remote);
        assert_eq!(
            out.known_peers[0].addr, "ws://10.0.0.9:4041",
            "one-tap reconnect reads its address from the route, not the row"
        );
    }

    /// The system backend must NOT be filtered out of the device list.
    ///
    /// It used to be, as "infrastructure managed elsewhere". The cost was that
    /// a manual connect to the backend's address succeeded, wrote its registry
    /// row, and had the row filtered straight back out — the user's own action
    /// produced no visible change anywhere, which is indistinguishable from a
    /// dead button. Being auto-connected is not a reason to be invisible.
    #[test]
    fn the_system_backend_is_shown_like_any_other_device() {
        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        let backend = "REMOTE_SYSTEM_BACKEND";
        ConnectionsWriter::new(&peers).add(backend);

        let model = PeerConnectionsModel::new(7, pid);
        let out = model.render_output(
            &peers,
            &crate::adapters::connectivity::dial_markers::DialMarkers::new(),
            &crate::adapters::runtime::connect_attempt::ConnectAttempt::new(),
            false,
        );

        assert!(
            out.known_peers.iter().any(|k| k.remote_pid == backend),
            "the system backend must appear in the device list — it was filtered \
             out before, which silently swallowed the result of a manual connect \
             to it. Got: {:?}",
            out.known_peers.iter().map(|k| &k.remote_pid).collect::<Vec<_>>()
        );
    }

    /// ⭐ **What a peer is, by what it serves** (`B-422`): a row carries what the peer
    /// said it serves, and shows nothing before it said; native peers sort ahead of browser peers, then the unread.
    #[test]
    fn a_row_carries_what_the_peer_serves_and_native_peers_come_first() {
        use crate::adapters::connectivity::peer_rosters::{self, Capabilities, PeerClass, Roster};
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        let pid = peers.system_peer_id().to_string();
        let backend = "2KNativeRosterRow".to_string();
        peers.register_backend_peer_primary(backend.clone(), None, vec!["ws://192.168.68.56:4041".to_string()]);
        let model = PeerConnectionsModel::new(7, pid);
        let render = || {
            model.render_output(
                &peers,
                &crate::adapters::connectivity::dial_markers::DialMarkers::new(),
                &crate::adapters::runtime::connect_attempt::ConnectAttempt::new(),
                false,
            )
        };
        let row = |out: &PeerConnectionsOutput| out.known_peers.iter().find(|k| k.remote_pid == backend).cloned();
        assert_eq!(row(&render()).expect("the row").capability, None, "not read yet: no class, never a guess");

        let native = Capabilities {
            class: PeerClass::Native,
            disk: true,
            terminal: false,
            builds: false,
            meeting_point: true,
            keeps_folders: true,
            handlers: 40,
        };
        peer_rosters::global().set(&backend, Roster::Known(native.clone()), 1.0);
        assert_eq!(row(&render()).expect("the row").capability, Some(Roster::Known(native.clone())));

        let browser = Roster::Known(Capabilities { class: PeerClass::Browser, disk: false, meeting_point: false, keeps_folders: false, ..native.clone() });
        let mut ranks = [Some(&browser), None, Some(&Roster::Known(native))].map(native_rank);
        ranks.sort();
        assert_eq!(ranks, [0, 1, 2], "native, then a browser peer, then one not read");
    }

    /// A reachable backend shows up **without any remembered-registry row**.
    ///
    /// This is the path that actually matters on the desktop, and the one the
    /// old code could not produce. `connections::add` runs only on a MANUAL
    /// connect or the shell verb; the boot auto-connect goes through
    /// `maintain-peer`, which writes no registry row. So on a machine whose
    /// system backend is up and connected, the registry is empty and the device
    /// list rendered nothing at all — the user sees an empty window while the
    /// link is fine. Metadata + the kernel read-model is what knows.
    #[test]
    fn a_reachable_backend_appears_even_with_an_empty_registry() {
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        let pid = peers.system_peer_id().to_string();
        let backend = "2KBackendNoRegistryRow".to_string();
        // A backend peer as the Tauri IPC path registers it: its own SDK (so it
        // classifies Remote) and a listen address (so it is dialable).
        peers.register_backend_peer_primary(
            backend.clone(),
            Some(crate::shell::views::system_overview::model::SYSTEM_BACKEND_LABEL.to_string()),
            vec!["ws://192.168.68.55:4041".to_string()],
        );

        let model = PeerConnectionsModel::new(7, pid);
        let out = model.render_output(
            &peers,
            &crate::adapters::connectivity::dial_markers::DialMarkers::new(),
            &crate::adapters::runtime::connect_attempt::ConnectAttempt::new(),
            false,
        );

        let row = out
            .known_peers
            .iter()
            .find(|k| k.remote_pid == backend)
            .unwrap_or_else(|| {
                panic!(
                    "the system backend is up and reachable but rendered NO device row \
                     (the registry is empty because auto-connect writes none). Got: {:?}",
                    out.known_peers.iter().map(|k| &k.remote_pid).collect::<Vec<_>>()
                )
            });
        assert_eq!(
            row.addr, "ws://192.168.68.55:4041",
            "the row must carry a dialable address, or its Reconnect button can't work"
        );
        assert!(
            !row.forgettable,
            "a metadata-derived row has no registry entry, so Forget would remove \
             nothing and the row would survive the click — the renderer must not \
             offer it. A visible no-op is the same disease as the silent Connect."
        );
    }

    /// ⭐⭐ **`B-376`: a managed peer reached with no address — B, from a
    /// browser paired with it over WebRTC — shows its Requests**, and the list
    /// is the banner's count (`AP83`). Until 12-13 (e) the Requests were read
    /// only for a peer with a listen address, so this peer's were counted by
    /// the banner and shown nowhere.
    #[tokio::test]
    async fn a_managed_peer_with_no_address_shows_the_requests_the_banner_counts() {
        use crate::adapters::desktop::backend_auth::BackendAuthObservation;
        use crate::adapters::desktop::peer_auth::{AuthState, PeerAuthRow};
        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        let b = "2KDeskOverWebRtc";
        assert!(peers.peer_metadata(b).is_none(), "the precondition: nothing gives this peer an address");
        let waiting = |hex: &str| PeerAuthRow { peer_id: hex.into(), state: AuthState::Pending, live: true, ..Default::default() };
        peers.seed_write(
            &pid,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &pid, b),
            BackendAuthObservation::ok(b, vec![waiting("aa"), waiting("bb")]).to_entity(),
        );
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let attempt = crate::adapters::runtime::connect_attempt::ConnectAttempt::new();
        let model = PeerConnectionsModel::new(7, pid.clone());
        let out = model.render_output(&peers, &dials, &attempt, false);
        let shown: Vec<&str> = out.requests.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(shown, ["aa", "bb"], "a managed peer with no address had its Requests counted and not shown");
        assert_eq!(
            out.requests.len(),
            crate::adapters::desktop::device_authorizations::pending_total(&peers, &pid),
            "Connections shows a different list from the one the banner counts"
        );
    }

    /// ⭐ `B-434`: one managed computer the probe could not read is named, with its own reason, and the one that
    /// answered keeps its Requests. It was one slot, so the last failure stood for the whole card, unnamed.
    #[tokio::test]
    async fn a_computer_that_could_not_be_read_is_named_and_the_others_still_show() {
        use crate::adapters::desktop::backend_auth::BackendAuthObservation;
        use crate::adapters::desktop::peer_auth::{AuthState, PeerAuthRow};
        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        let (up, gone) = ("2KDeskThatAnswers", "2KLaptopThatIsGone");
        let at = |b: &str| crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &pid, b);
        let waiting = PeerAuthRow { peer_id: "aa".into(), state: AuthState::Pending, live: true, ..Default::default() };
        peers.seed_write(&pid, at(up), BackendAuthObservation::ok(up, vec![waiting]).to_entity());
        peers.seed_write(
            &pid,
            at(gone),
            BackendAuthObservation::failed(gone, "cannot read backend authorizations — the backend link isn't ready (x)")
                .to_entity(),
        );
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let attempt = crate::adapters::runtime::connect_attempt::ConnectAttempt::new();
        let out = PeerConnectionsModel::new(7, pid.clone()).render_output(&peers, &dials, &attempt, false);
        assert_eq!(
            out.requests_errors,
            [super::super::output::DevicesError {
                computer: crate::shell::views::display_name(&peers, gone),
                why: "cannot read backend authorizations — the backend link isn't ready (x)".into(),
            }],
            "the failing computer, by name, and only it"
        );
        assert_eq!(out.requests.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["aa"], "the other's Requests still show");
    }

    /// ⭐ `B-266`: what the person folded comes back on a reload — and the
    /// first render's own guess about Setup is never recorded as their choice.
    #[tokio::test]
    async fn the_folds_you_pressed_come_back_on_a_reload() {
        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let attempt = crate::adapters::runtime::connect_attempt::ConnectAttempt::new();
        let mut model = PeerConnectionsModel::new(7, pid.clone());
        model.initialize(&peers);
        let first = model.render_output(&peers, &dials, &attempt, false);
        assert!(model.inner.lock().unwrap().setup.is_none(), "the first render's guess is not a press");
        model.toggle_setup(&peers);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;

        let mut again = PeerConnectionsModel::new(7, pid);
        again.initialize(&peers);
        let out = again.render_output(&peers, &dials, &attempt, false);
        assert_eq!(out.setup_open, !first.setup_open, "Setup's fold did not come back");
    }

    /// The connect outcome reaches the render output, so the window can report
    /// what the button did. Without this the action is silent in BOTH
    /// directions — the reported bug.
    #[test]
    fn the_last_connect_outcome_reaches_the_output() {
        use crate::adapters::runtime::connect_attempt::{ConnectAttempt, ConnectOutcome};

        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        let model = PeerConnectionsModel::new(7, pid);
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();

        // Nothing pressed yet ⇒ nothing claimed.
        let attempt = ConnectAttempt::new();
        assert_eq!(
            model.render_output(&peers, &dials, &attempt, false).last_attempt,
            None,
            "an untouched window must not assert an outcome it never had"
        );

        // A failure carries its reason all the way to the renderer.
        attempt.set_failed("ws://10.0.0.9:4041", "connection refused");
        assert_eq!(
            model.render_output(&peers, &dials, &attempt, false).last_attempt,
            Some((
                "ws://10.0.0.9:4041".to_string(),
                ConnectOutcome::Failed("connection refused".to_string())
            ))
        );

        // …and so does a success, which is the case that used to vanish.
        attempt.set_connected("ws://192.168.68.55:4041", "system-backend");
        assert_eq!(
            model.render_output(&peers, &dials, &attempt, false).last_attempt,
            Some((
                "ws://192.168.68.55:4041".to_string(),
                ConnectOutcome::Connected("system-backend".to_string())
            ))
        );
    }

    /// A meet with no connector selected refuses **where the user can see it**,
    /// rather than starting a search that can never reach a node.
    #[test]
    fn meet_without_a_connector_is_refused_not_started() {
        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        let model = PeerConnectionsModel::new(7, pid);

        let refused = model.start_meet(&peers, crate::adapters::connectivity::rendezvous::Mode::Tag("chess".into()));
        assert!(refused.is_err(), "no connector ⇒ no search");

        let out = model.render_output(
            &peers,
            &crate::adapters::connectivity::dial_markers::DialMarkers::new(),
            &crate::adapters::runtime::connect_attempt::ConnectAttempt::new(),
            false,
        );
        assert!(!out.meet.has_connector, "the form says why it can't run");
        assert!(out.meet.status.is_none(), "and no search is claimed to be running");
    }

    /// **A meet change that lands between frames still wakes the window.**
    ///
    /// A meet writes nothing to the tree, so the only thing that repaints this
    /// window is `pump_meet` returning `true`. Nearly every change lands in a
    /// *spawned* round trip — between pumps — so a `pump_meet` that diffed the
    /// status before and after its own `pump` call saw them equal and reported
    /// "nothing happened". The window then kept rendering "Searching…" for a
    /// meet whose dial had already failed, indefinitely. e2e Phase 14.7 caught
    /// it; this is the native gate that keeps it caught.
    ///
    /// Written as: on the frame the search settles, `pump_meet` must have said
    /// so. Revert to the diff and it fails on exactly that.
    #[tokio::test]
    async fn a_meet_outcome_that_lands_between_frames_still_wakes_the_window() {
        use crate::adapters::connectivity::connectors::{self, Connector};
        use crate::adapters::connectivity::rendezvous::Mode;
        use entity_peer::transport::{MemoryConnector, MemoryTransportRegistry};

        let registry = MemoryTransportRegistry::new();
        let peers =
            Peers::new_direct_with_connector(std::sync::Arc::new(MemoryConnector::new(registry)));
        let pid = peers.primary_peer_id().to_string();
        let sys = peers.system_peer_id().to_string();
        // A node nobody is listening on: the dial fails, and it fails inside a
        // spawned future — which is the whole point.
        let ghost = Connector {
            node_peer_id: "2KNobodyHome".to_string(),
            node_addr: "memory://2KNobodyHome".to_string(),
            label: String::new(),
            ice: String::new(),
            ice_advertised: String::new(),
            relay: String::new(),
            relay_username: String::new(),
            relay_credential: String::new(),
        };
        connectors::add_connector(&peers, &sys, &ghost).expect("add");
        // Both halves need waiting on: `select_connector` refuses until the
        // row it names is readable, and the selection it then writes is itself
        // a dispatched write. Polling for the readable end covers both.
        for _ in 0..400 {
            let _ = connectors::select_connector(&peers, &sys, "2KNobodyHome");
            if connectors::selected_connector(&peers, &sys).is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        let model = PeerConnectionsModel::new(7, pid);
        model.start_meet(&peers, Mode::Tag("chess".into())).expect("a connector is selected");

        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let attempt = crate::adapters::runtime::connect_attempt::ConnectAttempt::new();
        let mut said_so = None;
        for _ in 0..2000 {
            let changed = model.pump_meet(&peers);
            let settled = model
                .render_output(&peers, &dials, &attempt, false)
                .meet
                .status
                .is_some_and(|s| !s.searching);
            if settled {
                said_so = Some(changed);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }

        assert_eq!(
            said_so,
            Some(true),
            "the meet settled and the pump reported no change — nothing would have \
             repainted the window, and it would still be showing 'Searching…'"
        );
    }

    /// The panel reports the peer a real meet found, and knows whether it is
    /// already remembered — the flag that decides whether `Remember` is offered
    /// at all. A button that would change nothing visible is a dead button.
    #[tokio::test]
    async fn the_meet_panel_reports_what_the_search_found() {
        use crate::adapters::connectivity::connectors::{self, Connector};
        use crate::adapters::connectivity::rendezvous::{MeetSession, Mode};
        use entity_peer::transport::{MemoryConnector, MemoryTransportRegistry};

        let registry = MemoryTransportRegistry::new();
        let (node_pid, node) =
            connectors::tests::spawn_signaling_node(registry.clone(), "pool-seven");
        let row = Connector {
            node_peer_id: node_pid.clone(),
            node_addr: format!("memory://{node_pid}"),
            label: String::new(),
            ice: String::new(),
            ice_advertised: String::new(),
            relay: String::new(),
            relay_username: String::new(),
            relay_credential: String::new(),
        };

        let peers = Peers::new_direct_with_connector(std::sync::Arc::new(MemoryConnector::new(
            registry.clone(),
        )));
        let pid = peers.primary_peer_id().to_string();
        let sys = peers.system_peer_id().to_string();
        connectors::add_connector(&peers, &sys, &row).expect("add");
        for _ in 0..400 {
            let _ = connectors::select_connector(&peers, &sys, &node_pid);
            if connectors::selected_connector(&peers, &sys).is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        let other = Peers::new_direct_with_connector(std::sync::Arc::new(MemoryConnector::new(
            registry.clone(),
        )));
        let other_pid = other.primary_peer_id().to_string();
        let mut other_session =
            MeetSession::start(&other_pid, row.clone(), Mode::Tag("chess".into()));
        tokio::task::yield_now().await;

        let model = PeerConnectionsModel::new(7, pid);
        model.start_meet(&peers, Mode::Tag("chess".into())).expect("a connector is selected");

        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let attempt = crate::adapters::runtime::connect_attempt::ConnectAttempt::new();
        let render = || model.render_output(&peers, &dials, &attempt, false);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut row_seen = false;
        while std::time::Instant::now() < deadline && !row_seen {
            for _ in 0..40 {
                model.pump_meet(&peers);
                other_session.pump(&other);
            }
            row_seen = render()
                .meet
                .status
                .is_some_and(|s| s.found.iter().any(|f| f.peer_id == other_pid));
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(row_seen, "the panel never showed the peer the meet found");

        // **Meeting through the GUI must make us reachable, exactly as meeting
        // through the Shell does.** A browser peer has no listener, so presence
        // is an activity it performs; a side that only serves (offers a file
        // and waits) dispatches nothing and is never at the rendezvous, so the
        // other side's offer deposits meet zero collects. This window is where
        // a user actually meets — the Shell verb is the developer surface, and
        // it was the only one registering the intent.
        //
        // Asserted on the keeper rather than on a rendered row because the
        // symptom has no pixels: everything *looks* met, and the failure only
        // appears later as a transfer that never starts.
        assert!(
            crate::adapters::connectivity::reach_keeper::global().targets().contains(&other_pid),
            "a meet through the window registered no reach intent, so this peer \
             is discoverable and unreachable — the asymmetry that made offers \
             work from the Shell and hang from the GUI. targets: {:?}",
            crate::adapters::connectivity::reach_keeper::global().targets()
        );

        let out = render();
        let found = out.meet.status.unwrap();
        let peer = found.found.iter().find(|f| f.peer_id == other_pid).unwrap();
        assert!(
            !peer.remembered,
            "a meet remembers nothing on its own — the user decides who to keep"
        );

        // Once remembered, the row must stop offering Remember.
        crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers).add(&other_pid);
        let mut flipped = false;
        for _ in 0..200 {
            if render()
                .meet
                .status
                .is_some_and(|s| s.found.iter().any(|f| f.peer_id == other_pid && f.remembered))
            {
                flipped = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(flipped, "a remembered peer's row still offered Remember");

        node.abort();
    }

    // (The device-authorization projection tests moved with the surface to
    // `views::system_overview::model`.)
}

/// Generate an SVG for the given QR payload. Pure utility — used by
/// the renderer.
pub fn generate_qr_svg(payload: &str) -> String {
    match qrcode::QrCode::new(payload.as_bytes()) {
        Ok(code) => code
            .render::<qrcode::render::svg::Color>()
            .quiet_zone(true)
            .dark_color(qrcode::render::svg::Color("#000000"))
            .light_color(qrcode::render::svg::Color("#ffffff"))
            .build(),
        // Not escaped: the value is a catalog string, not user input, and this
        // module compiles on native too — `dom::util::escape_html` is wasm-only.
        Err(_) => format!("<p>{}</p>", crate::i18n::t("peerconn.qr_failed", &[])),
    }
}

/// **Why a peer you meet may not be able to reach back.**
///
/// A meet hands a stranger this window's peer id. Discovery runs over the
/// websocket to the rendezvous node and succeeds without a §6.5 establisher;
/// the *connect back* cannot even be attempted without one. So a meet with no
/// establisher leaves the counterpart holding an id that silently never
/// connects — worth saying at the moment of meeting.
///
/// **There are four outcomes and the surface used to state one of them for all
/// of them (AP40).** The message said *"switch this window to your main peer"*,
/// which is the right advice for exactly one cause and actively misdirecting for
/// the other two — a fresh profile (a private window, a first visit) has no
/// rendezvous node at boot, so it is already on its main peer and is told to
/// move to it.
///
/// **Why `NeedsReload` is a state at all, rather than something we just fix.**
/// The establisher is a **constructor argument** — `Peers::new_direct_idb_with_establish`
/// takes the seam because it must be captured before the peer's `PeerShared`
/// clones do, and there is no `&mut Peer` on this arm. So a rendezvous node
/// chosen *after* the tab loaded cannot be installed into the running peer, and
/// the honest thing is to say the reload is what applies it. That is also why
/// this matters more than it looks: `provisioning` resolves from URL → the
/// localStorage selection mirror → the build knob, all read at boot, so **every
/// first session on a fresh profile is unreachable until one reload.**
///
/// Pure and native-tested; the caller gathers the three facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetReach {
    /// A §6.5 establisher is installed on this window's peer — meets are
    /// two-way and nothing needs saying.
    Reachable,
    /// **This engine has no `RTCPeerConnection`.** Outranks everything below,
    /// because no amount of rendezvous configuration can help: the Linux Tauri
    /// WebView (WebKitGTK) ships without the bindings compiled in — measured on
    /// Debian 2.50.6 and Fedora 43 2.50.5, both with `MediaStream` present and
    /// `RTCPeerConnection` undefined — so a desktop window is a rendezvous
    /// *node* and a websocket peer, never a WebRTC peer.
    ///
    /// It is listed first for the reason `src-tauri`'s own note gives about why
    /// this cost three sessions to find: *"nothing fails loudly, and the half
    /// that keeps working is the half you look at"* — `meet` is an ordinary
    /// websocket call, so two devices pair and appear fine, then every
    /// establishment fails in both directions for a reason no surface mentioned.
    /// `readiness`'s `webrtc-api` row was right the whole time and nobody was
    /// pointed at it.
    NoWebRtcApi,
    /// This window is bound to a peer that is not the primary. The establisher
    /// is primary-only, so no amount of rendezvous configuration helps here;
    /// the fix really is to meet from the main peer.
    NotThisPeer,
    /// The primary, with a rendezvous node available **now** but not at boot —
    /// the user selected a connector during this session. One reload applies it.
    NeedsReload,
    /// The primary, and no rendezvous node is configured at all. Nothing to
    /// reload into; a connector has to be added first.
    NoNode,
}

impl MeetReach {
    /// Does the user need to be told anything?
    #[cfg_attr(not(test), allow(dead_code))] // only its variant-sweep test reads it today
    pub fn warrants_notice(self) -> bool {
        !matches!(self, MeetReach::Reachable)
    }

    /// The catalog key for this outcome, or `None` when there is nothing to say.
    ///
    /// A key per outcome rather than one string with a suffix: two outcomes
    /// rendered alike lose the distinction they exist to carry, and the whole
    /// defect here was one sentence standing in for three situations.
    pub fn message_key(self) -> Option<&'static str> {
        match self {
            MeetReach::Reachable => None,
            MeetReach::NoWebRtcApi => Some("peerconn.meet_no_webrtc_api"),
            MeetReach::NotThisPeer => Some("peerconn.meet_no_establisher"),
            MeetReach::NeedsReload => Some("peerconn.meet_needs_reload"),
            MeetReach::NoNode => Some("peerconn.meet_no_node"),
        }
    }
}

/// Gather the three facts and classify — the one expression both meet surfaces
/// use (the Peer Connections window and the Shell's `meet` verb).
///
/// Shared rather than duplicated because it had already been written twice, in
/// two files, with the same single-cause mistake in both — which is the shape
/// AP44 names: a rule stated as *"and also warn here"* is right the day it lands
/// and decays at the next call site.
///
/// **`node_available` is answered differently per arm, deliberately.** On wasm it
/// is *what a reload would resolve* — `resolve_provisioning_quietly`, the one
/// expression of URL > selection mirror > build knob — so a session booted with
/// `?webrtc_node=…` is never told to reload for a selection a reload will keep
/// ignoring. On native there is no URL and no mirror, so it is the durable
/// selection, which is the same question minus the two sources native cannot
/// have.
pub fn meet_reach_for(peers: &Peers, window_peer: &str) -> MeetReach {
    #[cfg(target_arch = "wasm32")]
    let node_available =
        crate::adapters::connectivity::connectors::resolve_provisioning_quietly(&crate::base::webrtc::webrtc_url_query()).is_some();
    #[cfg(not(target_arch = "wasm32"))]
    let node_available = {
        let sys = peers.system_peer_id().to_string();
        crate::adapters::connectivity::connectors::selected_connector(peers, &sys).is_some()
    };

    // Feature-detect the constructor rather than construct one — the same probe
    // and the same reason as `readiness`: a construction attempt throws in one
    // engine and returns a crippled object in another, and the question is only
    // whether the API is there. Native has no window; the arm is covered by
    // `meet_reach`'s own tests, which is why the decision is pure.
    #[cfg(target_arch = "wasm32")]
    let engine_has_webrtc = web_sys::window()
        .map(|w| {
            js_sys::Reflect::get(
                w.as_ref(),
                &wasm_bindgen::JsValue::from_str("RTCPeerConnection"),
            )
            .map(|v| v.is_function())
            .unwrap_or(false)
        })
        .unwrap_or(true);
    #[cfg(not(target_arch = "wasm32"))]
    let engine_has_webrtc = true;

    meet_reach_with_engine(
        engine_has_webrtc,
        peers.peer_has_webrtc(window_peer),
        window_peer == peers.primary_peer_id(),
        node_available,
    )
}

/// [`meet_reach`] plus the engine question, which outranks everything.
///
/// Split so the three-argument form stays the shape the existing tests and
/// callers use, and so the engine arm is gated on its own.
pub fn meet_reach_with_engine(
    engine_has_webrtc: bool,
    has_establisher: bool,
    is_primary: bool,
    node_available: bool,
) -> MeetReach {
    if !engine_has_webrtc {
        return MeetReach::NoWebRtcApi;
    }
    meet_reach(has_establisher, is_primary, node_available)
}

/// Classify a meet's reachability. See [`MeetReach`].
///
/// Order matters and is the whole content: an installed establisher settles it;
/// otherwise a non-primary peer cannot be helped by configuration, so that
/// outcome outranks both node cases.
pub fn meet_reach(has_establisher: bool, is_primary: bool, node_available: bool) -> MeetReach {
    if has_establisher {
        return MeetReach::Reachable;
    }
    if !is_primary {
        return MeetReach::NotThisPeer;
    }
    if node_available {
        return MeetReach::NeedsReload;
    }
    MeetReach::NoNode
}

#[cfg(test)]
mod meet_reach_tests {
    use super::*;

    /// An installed establisher settles it whatever else is true — otherwise a
    /// working session could be told to reload.
    #[test]
    fn an_installed_establisher_is_reachable_however_it_got_there() {
        for is_primary in [true, false] {
            for node in [true, false] {
                assert_eq!(meet_reach(true, is_primary, node), MeetReach::Reachable);
            }
        }
    }

    /// **The regression this exists to prevent.** A fresh profile — a private
    /// window, a first visit — is on its main peer with no node at boot, and was
    /// told to switch to the peer it is already on.
    #[test]
    fn a_fresh_profile_on_its_main_peer_is_not_told_to_switch_peers() {
        assert_eq!(meet_reach(false, true, false), MeetReach::NoNode);
        assert_eq!(meet_reach(false, true, true), MeetReach::NeedsReload);
        assert_ne!(
            meet_reach(false, true, false),
            MeetReach::NotThisPeer,
            "the primary peer must never be told to switch to the primary peer"
        );
    }

    /// A node chosen after boot and no node at all are different situations
    /// with different next actions — reload versus add one (AP40).
    #[test]
    fn a_node_selected_this_session_is_a_reload_not_a_missing_node() {
        assert_eq!(meet_reach(false, true, true), MeetReach::NeedsReload);
        assert_eq!(meet_reach(false, true, false), MeetReach::NoNode);
    }

    /// A non-primary peer cannot be repaired by configuration, so it outranks
    /// both node cases — telling that user to reload would be a promise the
    /// app cannot keep.
    #[test]
    fn a_non_primary_peer_is_not_offered_a_reload_that_would_not_help_it() {
        assert_eq!(meet_reach(false, false, true), MeetReach::NotThisPeer);
        assert_eq!(meet_reach(false, false, false), MeetReach::NotThisPeer);
    }

    /// Every outcome has its own word, and the count is asserted so a fifth
    /// cannot quietly reuse one.
    #[test]
    fn every_outcome_has_its_own_message_and_only_one_is_silent() {
        let all = [
            MeetReach::Reachable,
            MeetReach::NoWebRtcApi,
            MeetReach::NotThisPeer,
            MeetReach::NeedsReload,
            MeetReach::NoNode,
        ];
        let keys: std::collections::BTreeSet<&str> =
            all.iter().filter_map(|r| r.message_key()).collect();
        assert_eq!(keys.len(), 4, "four distinct messages, one per non-clear outcome");
        assert_eq!(
            all.iter().filter(|r| r.warrants_notice()).count(),
            4,
            "only Reachable is silent"
        );
    }

    /// **An engine with no `RTCPeerConnection` outranks every other cause**, and
    /// this is the arm that matters on the Linux desktop: WebKitGTK ships
    /// without the bindings, so a Tauri window can hold a perfectly good
    /// rendezvous node, report `peer_has_webrtc`, and still never establish
    /// anything. Telling that user to add a connector or reload sends them to
    /// fix something that is not broken — the misdirection this whole enum
    /// exists to stop, one row further out.
    #[test]
    fn an_engine_without_webrtc_outranks_every_configuration_answer() {
        for has_est in [true, false] {
            for is_primary in [true, false] {
                for node in [true, false] {
                    assert_eq!(
                        meet_reach_with_engine(false, has_est, is_primary, node),
                        MeetReach::NoWebRtcApi,
                        "no engine support is not fixable by configuration"
                    );
                }
            }
        }
    }

    /// …and it must not fire on an engine that HAS the API, or every browser
    /// gets a desktop-only message. One bit apart from the test above.
    #[test]
    fn an_engine_with_webrtc_falls_through_to_the_configuration_answers() {
        assert_eq!(meet_reach_with_engine(true, true, true, true), MeetReach::Reachable);
        assert_eq!(meet_reach_with_engine(true, false, true, false), MeetReach::NoNode);
        assert_eq!(meet_reach_with_engine(true, false, true, true), MeetReach::NeedsReload);
        assert_eq!(meet_reach_with_engine(true, false, false, true), MeetReach::NotThisPeer);
    }
}

/// *Find peers here* — the one decision in the flow that is not somebody
/// else's function: when to start the meet.
#[cfg(test)]
mod find_peers_tests {
    use super::{find_step, FindStep};

    /// The node we added is in force: start. This must win even on the last
    /// frame, or a selection that lands exactly at the deadline is reported as
    /// a failure the user can see working.
    #[test]
    fn the_node_in_force_starts_the_meet_even_on_the_last_frame() {
        assert_eq!(find_step("2KNode", Some("2KNode"), 5), FindStep::StartMeet);
        assert_eq!(find_step("2KNode", Some("2KNode"), 0), FindStep::StartMeet);
    }

    /// **A different node in force is not a reason to start.** Starting would
    /// run the lobby meet at a node the user did not type — the silent version
    /// of the failure this button exists to remove.
    #[test]
    fn a_different_node_in_force_waits_and_then_gives_up() {
        assert_eq!(find_step("2KNode", Some("2KOther"), 5), FindStep::Wait);
        assert_eq!(find_step("2KNode", None, 5), FindStep::Wait);
        assert_eq!(find_step("2KNode", Some("2KOther"), 0), FindStep::GiveUp);
        assert_eq!(find_step("2KNode", None, 0), FindStep::GiveUp);
    }
}

#[cfg(test)]
mod find_shown_tests {
    use super::{find_shown, FindPeers};
    use crate::shell::views::peer_connections::output::{MeetStatusRow, TimeLeft};

    fn meet(searching: bool) -> MeetStatusRow {
        MeetStatusRow {
            mode_name: "lobby".into(),
            mode_input: String::new(),
            searching,
            error: None,
            time_left: TimeLeft::from_remaining_ms(60_000, searching),
            found: Vec::new(),
        }
    }

    fn meeting() -> Option<FindPeers> {
        Some(FindPeers::Meeting { addr: "ws://h:4041".into(), node: "n".into() })
    }

    /// The operator pressed *Find peers here* every time because the green
    /// *Looking for peers…* line never went away (11-30 (f)). It is shown only
    /// while the meet it started is still searching.
    #[test]
    fn looking_for_peers_is_shown_only_while_the_search_runs() {
        assert_eq!(find_shown(meeting(), Some(&meet(true)), None), meeting());
        assert_eq!(
            find_shown(meeting(), Some(&meet(false)), None),
            Some(FindPeers::Ended { addr: "ws://h:4041".into() })
        );
        assert_eq!(
            find_shown(meeting(), None, None),
            Some(FindPeers::Ended { addr: "ws://h:4041".into() }),
            "a meet that is gone is not running"
        );
    }

    /// After a reload nothing was pressed, and the node is still in force: the
    /// card says so, instead of nothing (which read as *press again*).
    #[test]
    fn after_a_reload_the_card_says_nothing_needs_pressing() {
        assert_eq!(
            find_shown(None, None, Some("ws://h:4041")),
            Some(FindPeers::Ready { addr: "ws://h:4041".into() })
        );
        assert_eq!(find_shown(None, None, None), None, "no node, nothing to say");
    }
}

#[cfg(test)]
mod connections_list_tests {
    use super::*;

    /// §2: the name you gave wins, then the declared label, then kind and a
    /// short id. ⛔ **Never the full key**, and a blank name is no name.
    #[test]
    fn a_row_is_labelled_by_its_name_then_its_label_then_a_short_id_never_the_key() {
        let pid = "2KabcdefghijklmnopqrstuvwxyzABCDEFGH";
        assert_eq!(row_label(Some("Ana"), Some("Firefox tab"), Some("x.org"), Some("laptop"), pid), "Ana");
        assert_eq!(row_label(Some("  "), Some("Firefox tab"), Some("x.org"), Some("laptop"), pid), "Firefox tab");
        assert_eq!(row_label(None, None, Some("x.org"), Some("laptop"), pid), "x.org ✓", "a registry's name before its own");
        assert_eq!(row_label(None, None, None, Some("laptop"), pid), crate::shell::views::self_named("laptop", pid), "B-450: the self-name, with its key");
        let short = row_label(None, None, None, Some("  "), pid);
        assert!(!short.contains(pid), "the full peer id is on the row: {short}");
        assert!(short.contains(&crate::shell::views::short_pid(pid)), "{short}");
    }

    /// §3: a group is never inferred. Only the desktop's own peer, inside the
    /// desktop, is *this device*; a person is a name somebody gave.
    #[test]
    fn a_row_is_this_device_only_when_known_and_a_person_only_when_named() {
        assert_eq!(group_of(Some("Ana"), true), RowGroup::ThisDevice);
        assert_eq!(group_of(Some(" Ana "), false), RowGroup::Person("Ana".into()));
        assert_eq!(group_of(Some(""), false), RowGroup::NotNamed);
        assert_eq!(group_of(None, false), RowGroup::NotNamed);
    }

    /// ⭐⭐ **Q7 step 1: no share to a peer nobody has named.** On the way to a
    /// share an empty name is refused; a plain rename may clear one.
    #[test]
    fn sharing_with_a_peer_nobody_named_asks_for_a_name_and_refuses_an_empty_one() {
        assert_eq!(save_name_step("", true), NameStep::Refuse);
        assert_eq!(save_name_step("   ", true), NameStep::Refuse);
        assert_eq!(save_name_step("Ana", true), NameStep::Save { then_share: true });
        assert_eq!(save_name_step("", false), NameStep::Save { then_share: false });
    }

    /// The window's own path through it: Share… on an unnamed peer opens the
    /// question, not the share; naming it saves the peer (so Files lists them)
    /// and moves on to the share; Share… on a named peer goes straight there.
    #[tokio::test]
    async fn share_on_an_unnamed_peer_names_it_saves_it_and_then_shares() {
        let peers = Peers::new_direct();
        let model = PeerConnectionsModel::new(1, peers.default_peer_id().to_string());
        let pid = "2KAnaPeerId";

        model.share(&peers, pid);
        let ask = model.name_form.lock().unwrap().clone().expect("Share… on an unnamed peer must ask for a name");
        assert!(ask.then_share);
        assert!(model.share_next.lock().unwrap().is_none(), "it went to the share before the peer was named");

        model.save_name(&peers, &format!("{pid}\u{1f} "));
        assert!(model.name_form.lock().unwrap().as_ref().is_some_and(|a| a.refused), "an empty name was accepted");
        assert!(model.share_next.lock().unwrap().is_none());

        model.save_name(&peers, &format!("{pid}\u{1f}Ana"));
        tokio::task::yield_now().await;
        assert!(model.name_form.lock().unwrap().is_none());
        assert_eq!(model.share_next.lock().unwrap().as_deref(), Some(pid));
        assert_eq!(crate::adapters::connectivity::connections::read_name(&peers, pid).as_deref(), Some("Ana"));
        assert!(
            crate::adapters::connectivity::connections::read_connections(&peers).iter().any(|c| c.remote_pid == pid),
            "the named peer is not saved, so Files would not offer them to share with"
        );

        model.close_share_next();
        model.share(&peers, pid);
        assert!(model.name_form.lock().unwrap().is_none(), "a named peer was asked for a name again");
        assert_eq!(model.share_next.lock().unwrap().as_deref(), Some(pid));
    }

    /// ⭐ **One order everywhere**: the app-wide `display_name` puts the
    /// person's name before the label a peer carries, as this window does, so
    /// Chat, Files and Connections call the desktop's B the same thing.
    #[tokio::test]
    async fn the_name_you_gave_beats_the_label_a_peer_carries_everywhere() {
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        peers.register_backend_peer_primary("2KDesk".to_string(), Some("system-backend".to_string()), vec!["ws://127.0.0.1:4042".to_string()]);
        assert_eq!(crate::shell::views::display_name(&peers, "2KDesk"), "system-backend", "control: the carried label");
        crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers).set_name("2KDesk", "Home desktop");
        tokio::task::yield_now().await;
        assert_eq!(crate::shell::views::display_name(&peers, "2KDesk"), "Home desktop");
        assert_eq!(row_label(Some("Home desktop"), Some("system-backend"), None, None, "2KDesk"), "Home desktop");
    }

    /// ⭐ S10 (operator 12-19): *Forget…* asks first, saying what it keeps, and a
    /// row opens one panel at a time — opening another closes the last.
    #[tokio::test]
    async fn forget_asks_first_and_a_row_opens_one_panel_at_a_time() {
        let peers = Peers::new_direct();
        let model = PeerConnectionsModel::new(1, peers.default_peer_id().to_string());
        let (dials, attempt) = (crate::adapters::connectivity::dial_markers::DialMarkers::new(), crate::adapters::runtime::connect_attempt::ConnectAttempt::new());
        let pid = "2KAnaPeerId";
        let w = crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers);
        w.add(pid);
        w.set_name(pid, "Ana");
        tokio::task::yield_now().await;

        model.ask_forget(pid);
        let ask = model.render_output(&peers, &dials, &attempt, false).forget_ask.expect("Forget… must ask before it drops anything");
        assert_eq!(ask.display, "Ana");
        assert!(ask.named, "the name Forget keeps is not said");
        assert!(!ask.connected);

        model.ask_name(pid, false);
        assert!(model.render_output(&peers, &dials, &attempt, false).forget_ask.is_none(), "two panels open at once");
        model.ask_forget(pid);
        assert!(model.name_form.lock().unwrap().is_none(), "two panels open at once");

        // A question about a row that is gone is not asked.
        model.ask_forget("2KNobody");
        assert!(model.render_output(&peers, &dials, &attempt, false).forget_ask.is_none());
    }

    /// ⭐ A node's Edit is the same op as Add (`add_connector`): a refusal keeps
    /// the panel open with its reason; a save closes it and lands the typed half.
    #[tokio::test]
    async fn a_node_edit_is_refused_in_place_or_saved_over_the_same_row() {
        use crate::adapters::connectivity::connectors::{add_connector, read_connectors, Connector};
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let model = PeerConnectionsModel::new(1, sys.clone());
        let (dials, attempt) = (crate::adapters::connectivity::dial_markers::DialMarkers::new(), crate::adapters::runtime::connect_attempt::ConnectAttempt::new());
        let row = Connector {
            node_peer_id: "2KNode".into(),
            node_addr: "ws://node:1".into(),
            label: String::new(),
            ice: String::new(),
            ice_advertised: String::new(),
            relay: String::new(),
            relay_username: String::new(),
            relay_credential: String::new(),
        };
        add_connector(&peers, &sys, &row).unwrap();
        for _ in 0..200 {
            if !read_connectors(&peers, &sys).is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        model.open_node_edit("2KNode");
        let pack = |addr: &str, label: &str, ice: &str| ["2KNode", addr, label, ice, "", "", ""].join("\u{1f}");
        model.save_node_edit(&peers, &pack("ws://node:1", "home", "not-a-stun-uri"));
        let edit = model.render_output(&peers, &dials, &attempt, false).node_edit.expect("a refused edit closed its panel");
        assert!(edit.refused.is_some(), "the refusal is not said where it was typed");

        model.save_node_edit(&peers, &pack("ws://node:2", "home", "stun:mine:3478"));
        assert!(model.render_output(&peers, &dials, &attempt, false).node_edit.is_none(), "a saved edit stayed open");
        for _ in 0..200 {
            if read_connectors(&peers, &sys).iter().any(|c| c.label == "home") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let saved = read_connectors(&peers, &sys);
        assert_eq!(saved.len(), 1, "an edit made a second row instead of saving over the first");
        assert_eq!((saved[0].node_addr.as_str(), saved[0].label.as_str(), saved[0].ice.as_str()), ("ws://node:2", "home", "stun:mine:3478"));
    }
}
