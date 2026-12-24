//! Chat — the `app/chat` L5 format convention (arch DRAFT
//! `PROPOSAL-APP-CONVENTION-CHAT.md`), the connectivity proof-point app.
//!
//! Shipped so far: the **data layer** (`model`) — message + conversation-genesis
//! entity shapes, the `app/chat/` path convention, and the §1.4 **union read**
//! (`load_messages` merges every participant's messages, `subscription_prefixes`
//! drives one watch per participant); and the **window** — compose, send, live
//! list.
//!
//! ⭐ **The window only asks** (`B-294`, `DESIGN-2026-12-10-e` S3). The other members' messages arrive
//! by the conversation kind's pass, which the peer's duty runs on every host whatever window is open
//! (`entity_sdk_chat::kept`), brought forward by the kind's doorbell when a member writes
//! (`entity_sdk_exchange::doorbell`, every kind's). The window raises the conversation's subjects when it is opened
//! (`Trigger::Need`) and when a message is sent (`Trigger::Person`), and holds no delivery of its own,
//! on either arm: since worker protocol v21 (S4) the doorbell's remote subscribe crosses the worker
//! boundary too, and the 5 Hz poll that lived in `delivery.rs` is gone.

pub mod model;
pub mod output;
pub mod view_state;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use entity_sdk_chat::records::Conversation;
use entity_sdk_chat::room;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::windowing::act::act;
use model::ChatModel;

/// The window type's identity key — what a notification that opens Chat names (`shell::app::notices`).
pub const TYPE_NAME: &str = "Chat"; // i18n-ignore — identity key

/// Where a room is addressed under a member: `/app/chat/{conversation_id}`, the directory its genesis
/// and that member's messages sit in (`entity_sdk_chat::room`). An invitation's *Open* aims here.
pub const ROOM_SEGMENT: &str = "/app/chat"; // i18n-ignore — an address

/// The *New group* form and the room list, as window events (`B-415`).
pub const GROUP_FORM_EVENT: &str = "chat_group_form"; // i18n-ignore — event: show or hide the form
pub const GROUP_PICK_EVENT: &str = "chat_group_pick"; // i18n-ignore — event: value is a peer id, toggled
pub const GROUP_CREATE_EVENT: &str = "chat_group_create"; // i18n-ignore — event: value is the title typed
pub const ROOM_OPEN_EVENT: &str = "chat_room_open"; // i18n-ignore — event: value is a held room's id
/// Draw an earlier page of the conversation (12-21: *"almost anything that's not paged needs to be
/// paged"*). `value`: the conversation's id.
pub const EARLIER_EVENT: &str = "chat_earlier"; // i18n-ignore — event: value is the conversation id
/// The title field's draft key.
pub const GROUP_TITLE_FIELD: &str = "chat-group-title"; // i18n-ignore — a draft key

/// A room held or joined off the frame: bound at the next tick, or the catalog key of why not.
type Landed = Rc<RefCell<Option<Result<(String, Conversation), &'static str>>>>;

pub struct ChatWindow {
    window_id: WindowId,
    peer_id: String,
    // Used only on the WASM render path; native sees it via handle_action/tests.
    model: ChatModel,
    watch: WindowWatch,
    /// Which conversation is open, as stored (`B-266`): written on every bind
    /// and leave, read back at construction and by the durable hydration.
    view: std::sync::Arc<std::sync::Mutex<view_state::ChatViewState>>,
    /// Did the construction-time read answer (AP41)?
    hydrated: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// A stored conversation not yet bound — the binding needs `&mut self` and
    /// the window's peers, so the first `tick` after a read applies it.
    restore: std::sync::Arc<std::sync::Mutex<Option<view_state::ChatViewState>>>,
    /// The *New group* form (`B-415`): shown, and who is picked. A working copy until *Create*.
    form_open: bool,
    picked: Vec<String>,
    /// What the last *Create* or *Open* of a room is doing or did (a catalog key).
    note: Option<&'static str>,
    /// A room held or joined off the frame, for the next tick to bind.
    landed: Landed,
    /// Held rooms whose genesis prefix the watch covers (the list reads it, D27).
    watched_rooms: HashSet<String>,
    /// The lobby room's holders this peer follows, read at bind: whom [`Self::ask`] asks the duty about.
    lobby_holders: Vec<String>,
    /// The lobby room's roster binding is watched (the list's *joined* reads it, D27).
    watched_lobby: bool,
    /// How much of each conversation is drawn, by its id: the newest page, then *More* draws
    /// earlier ones. A conversation only grows, and every message was drawn on every render.
    pages: crate::shell::views::paging::Pages,
}

impl ChatWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            window_id,
            peer_id: peer_id.clone(),
            model: ChatModel::new(peer_id),
            watch: WindowWatch::new(),
            view: Default::default(),
            hydrated: Default::default(),
            restore: Default::default(),
            form_open: false,
            picked: Vec::new(),
            note: None,
            landed: Default::default(),
            watched_rooms: HashSet::new(),
            lobby_holders: Vec::new(),
            watched_lobby: false,
            pages: Default::default(),
        }
    }

    fn state_path(&self) -> String {
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &self.peer_id, self.window_id)
    }

    /// The cold read. Authoritative on Direct; the durable hydration corrects
    /// the arms where it is not (AP41).
    fn initialize(&mut self, peers: &Peers) {
        let Some(e) = peers.get_entity(&self.peer_id, &self.state_path()).filter(|e| e.entity_type == view_state::STATE_TYPE) else {
            return;
        };
        let st = view_state::ChatViewState::from_entity(&e);
        self.hydrated.store(true, std::sync::atomic::Ordering::SeqCst);
        *self.restore.lock().unwrap() = Some(st.clone());
        *self.view.lock().unwrap() = st;
    }

    fn hydration_job(&self, peers: &Peers) -> Option<impl std::future::Future<Output = crate::shell::windowing::window::Hydration> + 'static> {
        let (w, s, v, r) = (self.view.clone(), self.view.clone(), self.view.clone(), self.restore.clone());
        crate::shell::windowing::window_hydration::durable_hydration_job(
            peers,
            &self.peer_id,
            self.state_path(),
            view_state::STATE_TYPE,
            self.hydrated.clone(),
            move || w.lock().unwrap().to_entity().data,
            move || s.lock().unwrap().to_entity(),
            move |e| {
                let st = view_state::ChatViewState::from_entity(e);
                *r.lock().unwrap() = Some(st.clone());
                *v.lock().unwrap() = st;
            },
        )
    }

    /// Record which conversation is open — the person's choice (D29): the peer of a 1:1, or a room's
    /// id; both empty for the picker.
    fn persist(&self, peers: &Peers, with: &str, room: &str) {
        let entity = {
            let mut v = self.view.lock().unwrap();
            v.with = with.to_string();
            v.room = room.to_string();
            v.to_entity()
        };
        // ⛔ Held while the hydration read is out (`B-193` R8); the merge on
        // its return keeps this change.
        if crate::shell::windowing::window_hydration::held(&self.state_path()) {
            return;
        }
        peers.dispatch_write(&self.peer_id, self.state_path(), entity);
    }

    /// The peer this window's 1:1 is with, if it is on one.
    fn bound_to(&self) -> Option<&str> {
        if self.model.is_room() {
            return None;
        }
        self.model.participants().iter().map(String::as_str).find(|p| *p != self.peer_id)
    }

    /// The room this window is on, if any.
    fn bound_room(&self) -> Option<&str> {
        self.model.is_room().then(|| self.model.conversation_id())
    }

    /// The window's one road to its own peer's writer: every verb it runs goes through `act` with it.
    fn writer(&self, peers: &Peers) -> Option<DispatchHandle> {
        peers.dispatch_handle(&self.peer_id)
    }

    /// ⭐ **Ask the duty for a pass over every other member's side of the open conversation**, now
    /// (`peer_duties::raise`): the window's whole part in delivery.
    fn ask(&self, trigger: entity_sdk::exchange::Trigger) {
        if self.model.conversation_id() == model::DEFAULT_CONVERSATION {
            return;
        }
        let conversation = self.model.conversation_id();
        if self.model.is_lobby() {
            // The lobby room is kept from the holders this peer follows, not from each member (CHAT §6a.3).
            for holder in &self.lobby_holders {
                crate::domain::peer_duties::raise(&self.peer_id, entity_sdk_chat::lobby::follow_subject(conversation, holder), trigger);
            }
            return;
        }
        for other in self.model.participants().iter().filter(|p| **p != self.peer_id) {
            crate::domain::peer_duties::raise(&self.peer_id, entity_sdk_chat::kept::conversation_subject(conversation, other), trigger);
        }
    }

    /// Apply a stored conversation the read produced: bind it, or go back to
    /// the picker. Never re-binds the one already open.
    fn apply_restore(&mut self, peers: &Peers) {
        let Some(st) = self.restore.lock().unwrap().take() else { return };
        if !st.room.is_empty() {
            if self.bound_room() == Some(st.room.as_str()) {
                return;
            }
            // A room is bound from the genesis this peer holds; one not held (yet) leaves the picker.
            if !self.open_held(peers, &st.room.clone()) {
                tracing::info!(room = %st.room, "chat: the stored room is not held here; the picker stays");
            }
            self.arm_others();
            return;
        }
        let with = st.with;
        if with.is_empty() {
            if self.bound_to().is_some() || self.bound_room().is_some() {
                self.unbind();
            }
            return;
        }
        if self.bound_to() == Some(with.as_str()) {
            return;
        }
        self.bind_one_to_one(peers, &with);
        // A reload IS a drop, seen from this side: the other person's session
        // saw the link go and opened its one window (`reach_window::observe`);
        // this one never saw it live, so without this the two windows never
        // overlap and the chat stays silent. ONE window, as for any drop — not a
        // standing retry (B-272; found by the 12-03 (i) review).
        self.arm_others();
    }

    /// Rebind the window to the well-known 1:1 conversation with `other`: swap
    /// the model to the two-participant union, subscribe the window's watch to
    /// both participants' prefixes (so render reads them and wakes on a held
    /// write), and ask the duty for the other member's side ([`Self::ask`]).
    /// Returns the participant list.
    pub(crate) fn bind_one_to_one(&mut self, peers: &Peers, other: &str) -> Vec<String> {
        let conversation_id = model::wellknown_one_to_one_id(&self.peer_id, other);
        let participants = vec![self.peer_id.clone(), other.to_string()];
        // ⭐ **Talking to somebody is intent to reach them** (`B-415`), as being shown a peer's files is
        // (`file_transfer`): the keeper's intent is what remembers a peer it reached as one of the
        // person's connections, and a lobby room is granted to and followed from exactly those.
        // Measured 12-20 (e) in three browsers: a 1:1 bound over WebRTC opened its channel and wrote no
        // connection, so every lobby default applied over `admitted = 0` and the room stayed on each
        // author. ⛔ Here, and not in `arm_others`: a room's members include peers this one never met,
        // and an intent there would dial them.
        crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, other);
        // ⭐⭐ **Talking to somebody grants them read of our side of the room**
        // — and before this nothing in the product authored it, so chat between
        // two peers was dark under enforcement in both directions
        // (`403 capability_denied` on `system/subscription:subscribe`, four
        // gates, measured at the `I-1` bump).
        //
        // A conversation is **two shares, one each way**: each side publishes
        // *you may read and watch the messages I write here* over its own
        // messages prefix. The grant itself is the reconcile's
        // (`share::ShareSync`) — this is a write, which is all a publish is.
        //
        // ⚠ **`bind` is the authoring moment, not `send`.** A person who opens a
        // conversation and types nothing has still said *I am talking to you*,
        // and the other side's duty starts asking for our side (its doorbell
        // subscribes under this share) at bind, not at the first message.
        //
        // ⛔ **Once per conversation** (`B-193` R7). It re-published on every
        // bind, so a share the person took back in Sharing came back the next
        // time the chat was opened. Now the default is applied once and a
        // take-back stands; the window says so and offers *share again*.
        //
        // ⚠⚠ **An already-open connection does not see it.**
        // `assemble_inbound_grants` unions the matched policy entry at
        // **authenticate** time, so a peer connected before this write needs a
        // re-handshake. That is a product behaviour, not a test artefact —
        // `B-104`.
        if let Some(writer) = self.writer(peers) {
            let (owner, room, other) = (self.peer_id.clone(), conversation_id.clone(), other.to_string());
            let now = crate::domain::share::now_epoch_ms();
            act(crate::domain::share::conversation::apply_default(writer, owner, room, other, now), said("apply_default")); // i18n-ignore — a log field
        }
        self.bind(peers, ChatModel::with_conversation(self.peer_id.clone(), conversation_id, participants.clone()));
        participants
    }

    /// Open the room `id` names if this peer holds it — the lobby room once joined, or a room's genesis held
    /// here. `false` when it holds neither.
    fn open_held(&mut self, peers: &Peers, id: &str) -> bool {
        let port = peers.folder_peer(&self.peer_id);
        if id == entity_sdk_chat::lobby::lobby_room_id() {
            if !entity_sdk_chat::lobby::joined(&port, &self.peer_id, id) {
                return false;
            }
            self.bind_lobby(peers);
            return true;
        }
        match room::held(&port, &self.peer_id, id) {
            Some(r) => {
                self.bind_room(peers, id.to_string(), &r);
                true
            }
            None => false,
        }
    }

    /// ⭐ Bind the lobby room (`B-415`, CHAT §6a): the roster this peer holds, its binding watched so the
    /// window rebinds as members arrive ([`Self::follow_roster`]), and the holders it follows, which
    /// [`Self::ask`] asks the duty about.
    pub(crate) fn bind_lobby(&mut self, peers: &Peers) {
        self.form_open = false;
        self.picked.clear();
        self.note = None;
        let id = entity_sdk_chat::lobby::lobby_room_id();
        let port = peers.folder_peer(&self.peer_id);
        peers.watch_prefix(&mut self.watch, &self.peer_id, entity_sdk_chat::lobby::roster_prefix(&self.peer_id, &id));
        let follows = entity_sdk_convention::app_paths::named_room_follows_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, &self.peer_id);
        peers.watch_prefix(&mut self.watch, &self.peer_id, follows.clone());
        let mine = format!("{follows}{id}/");
        self.lobby_holders = peers
            .tree_listing(&self.peer_id, &mine)
            .into_iter()
            .filter_map(|e| e.path.strip_prefix(&mine).map(str::to_string))
            .filter(|h| !h.is_empty() && !h.contains('/'))
            .collect();
        let roster = entity_sdk_chat::lobby::roster(&port, &self.peer_id, &id);
        self.bind(peers, ChatModel::with_lobby(self.peer_id.clone(), roster));
    }

    /// The lobby room's roster grows while it is open: rebind when the roster this peer holds is not the
    /// one the window is bound to.
    fn follow_roster(&mut self, peers: &Peers) {
        if !self.model.is_lobby() {
            return;
        }
        let id = self.model.conversation_id().to_string();
        let mut now = entity_sdk_chat::lobby::roster(&peers.folder_peer(&self.peer_id), &self.peer_id, &id);
        if !now.contains(&self.peer_id) {
            now.push(self.peer_id.clone());
        }
        let mut bound = self.model.participants().to_vec();
        now.sort();
        bound.sort();
        if now != bound {
            self.bind_lobby(peers);
        }
    }

    /// Bind a room this peer holds (`B-415`): its default (shares and keeps) was applied when it was
    /// held, so this only points the window at it.
    pub(crate) fn bind_room(&mut self, peers: &Peers, conversation_id: String, room: &Conversation) {
        self.form_open = false;
        self.picked.clear();
        self.note = None;
        self.bind(peers, ChatModel::with_room(self.peer_id.clone(), conversation_id, room));
    }

    /// Point the window at `model`'s conversation: subscribe what its render reads (every
    /// participant's messages, and what `taken_back` reads, D27) and ask the duty for the others' sides.
    fn bind(&mut self, peers: &Peers, model: ChatModel) {
        // What `taken_back` reads, subscribed (D27).
        peers.watch_prefix(&mut self.watch, &self.peer_id, crate::app_paths::shares_prefix(crate::app_paths::APP_ID, &self.peer_id));
        peers.watch_prefix(&mut self.watch, &self.peer_id, crate::domain::share::conversation::markers_prefix(&self.peer_id));
        self.model = model;
        for prefix in self.model.subscription_prefixes() {
            peers.watch_prefix(&mut self.watch, &self.peer_id, prefix);
        }
        // Opening the conversation is a need: its pass may dial (the keep record this bind writes is a
        // declaration change too, which runs its own; a raise before the keep exists is dropped).
        self.ask(entity_sdk::exchange::Trigger::Need);
        self.watch.mark_dirty();
    }

    /// Watch every held room's genesis, so the picker's room list renders what is held (D27: the
    /// Worker arm's reads answer only subscribed prefixes). The keeps prefix is watched at creation.
    fn watch_rooms(&mut self, peers: &Peers) {
        if !self.watched_lobby {
            self.watched_lobby = true;
            let id = entity_sdk_chat::lobby::lobby_room_id();
            peers.watch_prefix(&mut self.watch, &self.peer_id, entity_sdk_chat::lobby::roster_prefix(&self.peer_id, &id));
        }
        let keeps = entity_sdk_convention::app_paths::conversation_keeps_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, &self.peer_id);
        for entry in peers.tree_listing(&self.peer_id, &keeps) {
            let Some((id, _)) = entry.path.strip_prefix(&keeps).and_then(|r| r.split_once('/')) else { continue };
            if self.watched_rooms.insert(id.to_string()) {
                peers.watch_prefix(&mut self.watch, &self.peer_id, room::genesis_prefix(&self.peer_id, id));
            }
        }
    }

    /// Bind what a *Create* or an *Open* brought back, or say why it did not.
    fn take_landed(&mut self, peers: &Peers) {
        let Some(landed) = self.landed.borrow_mut().take() else { return };
        match landed {
            Ok((id, r)) => {
                self.bind_room(peers, id.clone(), &r);
                self.persist(peers, "", &id);
                self.arm_others();
            }
            Err(key) => {
                self.note = Some(key);
                self.watch.mark_dirty();
            }
        }
    }

    /// *Create* in the *New group* form: the room, held here (`room::hold`), then opened.
    fn create_group(&mut self, peers: &Peers, title: &str) {
        if self.picked.is_empty() {
            self.note = Some("chat.group_needs_member");
            return;
        }
        let Some(writer) = self.writer(peers) else {
            self.note = Some("chat.group_not_created");
            return;
        };
        let now = crate::domain::share::now_epoch_ms();
        let genesis = Conversation::room(self.peer_id.clone(), self.picked.clone(), now).titled(title);
        let landed = self.landed.clone();
        let wanted = genesis.clone();
        self.note = Some("chat.group_opening");
        act(room::hold(writer, self.peer_id.clone(), genesis, now), move |r| {
            *landed.borrow_mut() = Some(match r {
                Ok(id) => Ok((id, wanted)),
                Err(why) => {
                    tracing::warn!(?why, "chat: the group was not created");
                    Err("chat.group_not_created")
                }
            });
        });
    }

    /// Open a room somebody shared: joined (`room::join`) off the frame, then bound.
    fn join_room(&mut self, peers: &Peers, from: &str, id: &str) {
        let Some(writer) = self.writer(peers) else {
            self.note = Some("chat.group_not_joined");
            return;
        };
        let landed = self.landed.clone();
        let conversation = id.to_string();
        self.note = Some("chat.group_opening");
        act(
            room::join(writer, from.to_string(), self.peer_id.clone(), id.to_string(), crate::domain::share::now_epoch_ms()),
            move |r| {
                *landed.borrow_mut() = Some(match r {
                    Ok(room) => Ok((conversation, room)),
                    Err(why) => {
                        tracing::warn!(?why, "chat: the group could not be joined");
                        Err("chat.group_not_joined")
                    }
                });
            },
        );
    }

    /// Open a two-minute reach window toward every other participant — the
    /// person acted in this conversation (`reach_window`, B-272).
    fn arm_others(&self) {
        for other in self.model.participants().iter().filter(|p| **p != self.peer_id) {
            crate::adapters::connectivity::reach_window::arm(other);
        }
    }

    /// Return the window to the default single-peer scratch, dropping the
    /// delivery pipeline for the conversation it was bound to.
    ///
    /// **Leaving is not disconnecting, and not deleting.** The messages stay
    /// where they are (re-binding the same peer shows the whole history again),
    /// and the connection stays up — `maintained_remotes` going empty is what
    /// the app's release sweep reads, and it releases with reason `idle`, which
    /// stops the auto-reconnect machinery without hanging up on a peer the user
    /// may still be using in another window.
    ///
    /// The subscriptions `bind_one_to_one` added stay registered. They cost a
    /// rebuild on a write we no longer render, which is wasteful and never
    /// wrong; dropping them needs a per-prefix unsubscribe `WindowWatch` does
    /// not have, and inventing one to save a repaint is the wrong trade.
    fn unbind(&mut self) {
        self.model = ChatModel::new(self.peer_id.clone());
        self.note = None;
        self.watch.mark_dirty();
    }

    /// The current render projection (message list + `mine` flags + conversation
    /// id) — what the window paints. Pure data, so it is what the native
    /// full-flow test asserts on; `render_dom` projects the same thing to DOM.
    pub fn render_output(
        &self,
        peers: &Peers,
        dials: &crate::adapters::connectivity::dial_markers::DialMarkers,
    ) -> output::ChatOutput {
        let mut out = self.model.render_output(peers, dials);
        out.group = output::GroupForm { open: self.form_open, picked: self.picked.clone(), note: self.note };
        // The newest page: what is not drawn is the oldest, counted for *More* above the rest.
        let (_, left) = self.pages.page(&out.conversation_id, out.messages.len());
        out.messages.drain(..left);
        out.earlier = left;
        out
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::Peer,
            create: |id, peer_id, pm| {
                let mut window = ChatWindow::new(id, peer_id.to_string());
                window.initialize(pm);
                // Subscribe EACH participant's message prefix (§1.4 union), all
                // under the bound peer's own store — ours plus the cached copies
                // delivery lands under each other participant's prefix. Must
                // match exactly what `load_messages` reads, or the Worker arm's
                // subscribed-prefix-only cache drops a participant's messages.
                for prefix in window.model.subscription_prefixes() {
                    pm.watch_prefix(&mut window.watch, &window.peer_id, prefix);
                }
                // ⭐⭐ The CONNECTIONS registry — what the *start a chat* picker
                // is built from (`ChatModel::view`'s `startable`, via
                // `connections::read_connections`, which reads the **system**
                // peer). **This window read it and subscribed nothing covering
                // it** until 2026-10-29.
                //
                // On the Worker arm a sync `tree_listing` answers from the
                // per-prefix cache mirror, which holds only prefixes some
                // `watch_prefix` has primed — so the picker read **empty** and
                // the surface said *"Connect to a peer (Peer Connections) to
                // start a chat"* to somebody who already had one. ⚠ That copy
                // is doubly unfortunate: it is false, and it names the window
                // whose presence *accidentally fixes it* — `Peer Connections`,
                // `System Overview`, `Execute Console` and `File Transfer` all
                // subscribe this prefix, so whether Chat worked depended on
                // which other window you happened to have open.
                //
                // Same call, same peer and the same reason as those four; the
                // one next door spells the rationale out at length. Found by
                // the `audit-worker-reads` lamp in the whole-app sweep
                // (`AUDIT-2026-10-29-c`), as the one uncovered read of eight
                // that does not self-heal.
                //
                // ⚠ Ungated on purpose: a connection appearing or going away
                // *should* re-render the picker, and this window holds no
                // iframe and no untracked input, so a rebuild costs nothing
                // (the composer is a draft-tracked `text_input`).
                {
                    let sys_pid = pm.system_peer_id().to_string();
                    pm.watch_prefix(
                        &mut window.watch,
                        &sys_pid,
                        crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys_pid),
                    );
                }
                // The kernel liveness surface the header's reachability chips
                // render from. Every surface that shows connection state owes
                // this call; the reasons it is load-bearing (and silent when
                // missed) live on the helper.
                crate::adapters::connectivity::peer_liveness::watch_all_vantages(pm, &mut window.watch);
                // The room list reads the keeps, then each room's genesis (`watch_rooms`).
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    entity_sdk_convention::app_paths::conversation_keeps_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, &window.peer_id),
                );
                window.watch_rooms(pm);
                Box::new(window)
            },
        }
    }
}

impl WindowView for ChatWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("Chat") // i18n-ignore — lookup key, falls back to "Chat"
    }

    fn type_name(&self) -> &'static str {
        "Chat" // i18n-ignore — stable type identifier, not UI text
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    /// A bound conversation's remote participants. Empty while the window shows
    /// the default self-conversation (no remote, nothing to maintain) — binding
    /// a 1:1 is the deliberate user act that makes the relationship worth
    /// keeping alive across a drop.
    fn maintained_remotes(&self) -> Vec<String> {
        self.model.participants().iter().filter(|p| **p != self.peer_id).cloned().collect()
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    fn hydrate_durable(&self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        crate::shell::windowing::window_hydration::spawn_hydration(self.hydration_job(_peers));
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        match action {
            // The compose draft is tracked in the DOM atom (`ctx.drafts`), so the
            // send just authors into the tree; the messages subscription
            // re-renders when the write lands — no manual dirty flag.
            Action::ChatSend { window_id, body } if *window_id == self.window_id => {
                self.model.send(peers, body);
                // Sending is asking to reach them: two minutes of trying
                // (`reach_window`, B-272). A restored conversation gets one
                // window at restore (a reload is a drop), and nothing after.
                self.arm_others();
                // The person acted: a pass over their side now, which may dial.
                if self.bound_to().is_some() {
                    self.ask(entity_sdk::exchange::Trigger::Person);
                }
            }
            // Bind a 1:1 with the picked peer and start pulling their messages.
            Action::ChatStartWith { window_id, peer_id } if *window_id == self.window_id => {
                self.bind_one_to_one(peers, peer_id);
                self.persist(peers, peer_id, "");
                self.arm_others();
            }
            // Back to the picker. Binding used to be one-way — this window could
            // talk to exactly one peer for the rest of its life.
            Action::ChatLeave { window_id } if *window_id == self.window_id => {
                self.unbind();
                self.persist(peers, "", "");
            }
            Action::ChatShareAgain { window_id } if *window_id == self.window_id => {
                let Some(writer) = self.writer(peers) else { return };
                let me = self.peer_id.clone();
                let room = self.model.conversation_id().to_string();
                for other in self.model.participants().iter().filter(|p| **p != me) {
                    act(
                        crate::domain::share::conversation::publish(
                            writer.clone(),
                            me.clone(),
                            room.clone(),
                            other.clone(),
                            crate::domain::share::now_epoch_ms(),
                        ),
                        |shared| {
                            if !shared {
                                tracing::warn!("chat: share again was refused");
                            }
                        },
                    );
                }
            }
            // ⭐ The *New group* form and the room list (`B-415`).
            Action::WindowEvent { window_id, event, value } if *window_id == self.window_id => match event.as_str() {
                EARLIER_EVENT => {
                    self.pages.more(value);
                    self.watch.mark_dirty();
                }
                GROUP_FORM_EVENT => {
                    self.form_open = !self.form_open;
                    self.note = None;
                    self.watch.mark_dirty();
                }
                GROUP_PICK_EVENT => {
                    match self.picked.iter().position(|p| p == value) {
                        Some(at) => {
                            self.picked.remove(at);
                        }
                        None => self.picked.push(value.clone()),
                    }
                    self.note = None;
                    self.watch.mark_dirty();
                }
                GROUP_CREATE_EVENT => {
                    self.create_group(peers, value);
                    self.watch.mark_dirty();
                }
                ROOM_OPEN_EVENT => {
                    if self.open_held(peers, value) {
                        self.persist(peers, "", value);
                        self.arm_others();
                    } else {
                        tracing::warn!(room = %value, "chat: open of a room not held here");
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn tick(&mut self, peers: &Peers) {
        self.apply_restore(peers);
        self.take_landed(peers);
        self.watch_rooms(peers);
        self.follow_roster(peers);
    }

    /// ⭐ **An invitation's *Open*** (`B-415`): the window aimed at a room under a member,
    /// `{member}/app/chat/{conversation_id}`. A room held here opens at once; one somebody shared is
    /// joined first (`room::join`), and opens when that lands.
    fn aim(&mut self, target: &crate::base::entity_ref::EntityRef, peers: &Peers) -> crate::shell::windowing::window::Aim {
        use crate::shell::windowing::window::Aim;
        let Some(id) = crate::domain::open_target::payload(target, ROOM_SEGMENT) else {
            return Aim::NotMine;
        };
        let id = id.trim_end_matches('/');
        if id.is_empty() || id.contains('/') {
            // An `Aim` detail is a D13 log field, never a label.
            return Aim::Unusable("names no conversation id"); // i18n-ignore
        }
        if self.open_held(peers, id) {
            self.persist(peers, "", id);
            self.arm_others();
            return Aim::Aimed;
        }
        if target.peer() == self.peer_id {
            return Aim::Unusable("this peer holds no such room"); // i18n-ignore
        }
        self.join_room(peers, target.peer(), id);
        self.watch.mark_dirty();
        Aim::Aimed
    }

    /// `B-270`: audited 12-05 (c) — no closure in its render reads or writes an
    /// element it captured (the chrome and the helpers it reaches included).
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
    ) {
        let output = self.render_output(peers, &ctx.dial_markers);
        crate::shell::dom::chat::render(container, &output, ctx);
    }
}

/// Log a verb's `false` (D13: a refused write is said, never silent).
fn said(what: &'static str) -> impl FnOnce(bool) {
    move |ok| {
        if !ok {
            tracing::warn!(what, "chat: refused or not completed");
        }
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// ⭐ `B-266`: the conversation a Chat window has open comes back on a
    /// window rebuilt at the same id — what a reload does.
    #[tokio::test]
    async fn the_open_conversation_comes_back_on_a_reload() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let wt = ChatWindow::window_type();
        let mut view = (wt.create)(7, &pid, &peers);
        view.handle_action(&Action::ChatStartWith { window_id: 7, peer_id: "PEER_B".into() }, &peers);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert_eq!(view.maintained_remotes(), vec!["PEER_B".to_string()]);

        let mut again = (wt.create)(7, &pid, &peers);
        assert!(again.maintained_remotes().is_empty(), "bound only once the frame runs");
        again.tick(&peers);
        assert_eq!(again.maintained_remotes(), vec!["PEER_B".to_string()], "the reload lost the conversation");

        // Leaving is recorded too: back to the picker after the next reload.
        again.handle_action(&Action::ChatLeave { window_id: 7 }, &peers);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let mut third = (wt.create)(7, &pid, &peers);
        third.tick(&peers);
        assert!(third.maintained_remotes().is_empty(), "a conversation left came back");
    }

    #[tokio::test]
    async fn chat_send_action_writes_a_message() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let wt = ChatWindow::window_type();
        let mut view = (wt.create)(7, &pid, &peers);

        view.handle_action(
            &Action::ChatSend {
                window_id: 7,
                body: "hello from the window".into(),
            },
            &peers,
        );
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;

        let prefix = model::conversation_messages_prefix(&pid, model::DEFAULT_CONVERSATION);
        let listed = peers.tree_listing(&pid, &prefix);
        assert_eq!(listed.len(), 1, "the window's ChatSend wrote one message");
    }

    #[tokio::test]
    async fn chat_send_ignores_other_windows() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let wt = ChatWindow::window_type();
        let mut view = (wt.create)(7, &pid, &peers);

        // A ChatSend addressed to a different window_id must be ignored.
        view.handle_action(
            &Action::ChatSend {
                window_id: 999,
                body: "not for us".into(),
            },
            &peers,
        );
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;

        let prefix = model::conversation_messages_prefix(&pid, model::DEFAULT_CONVERSATION);
        assert!(peers.tree_listing(&pid, &prefix).is_empty());
    }

    /// **Binding used to be one-way.** The start picker renders only while
    /// unbound, so the first peer a window chatted with was the only peer it
    /// could ever reach — the escape was to open a second Chat window, and that
    /// is how it was reported from a real two-device run.
    ///
    /// Three claims, because the button's wording makes all three: the picker
    /// comes back, the maintain intent is withdrawn (the release sweep reads
    /// `maintained_remotes`, so an intent left standing keeps re-dialing a
    /// conversation nobody is in), and a leave addressed at a *different*
    /// window leaves this one alone.
    #[tokio::test]
    async fn leaving_a_conversation_returns_the_window_to_the_picker() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // A real 46-char id — the tree handler validates the leading segment.
        let other = Peers::new_direct().primary_peer_id().to_string();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();

        let mut win = ChatWindow::new(7, pid.clone());
        win.bind_one_to_one(&peers, &other);
        assert!(win.render_output(&peers, &dials).bound);
        assert_eq!(win.maintained_remotes(), vec![other.clone()]);

        win.handle_action(&Action::ChatLeave { window_id: 7 }, &peers);

        let out = win.render_output(&peers, &dials);
        assert!(!out.bound, "back on the default scratch, so the picker renders again");
        assert_eq!(out.conversation_id, model::DEFAULT_CONVERSATION);
        assert!(
            win.maintained_remotes().is_empty(),
            "the release sweep reads this — an intent left standing keeps a \
             conversation nobody is in alive"
        );

        // A leave meant for another window must not unbind this one.
        win.bind_one_to_one(&peers, &other);
        win.handle_action(&Action::ChatLeave { window_id: 999 }, &peers);
        assert!(win.render_output(&peers, &dials).bound);
    }

    /// **Leaving is not deleting**, which is the other half of the button's
    /// promise: switch to a second peer and the first conversation's messages
    /// are gone from view, switch back and they are all still there.
    #[tokio::test]
    async fn switching_peers_swaps_the_conversation_and_keeps_both() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let alice = Peers::new_direct().primary_peer_id().to_string();
        let bob = Peers::new_direct().primary_peer_id().to_string();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();

        let mut win = ChatWindow::new(7, pid.clone());
        win.bind_one_to_one(&peers, &alice);
        win.handle_action(&Action::ChatSend { window_id: 7, body: "for alice".into() }, &peers);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let with_alice = win.render_output(&peers, &dials).conversation_id;

        // Leave, then start with somebody else — the flow the missing button
        // made impossible without opening a second window.
        win.handle_action(&Action::ChatLeave { window_id: 7 }, &peers);
        win.bind_one_to_one(&peers, &bob);
        let out = win.render_output(&peers, &dials);
        assert_ne!(out.conversation_id, with_alice, "a different pair, a different conversation");
        assert!(
            out.messages.is_empty(),
            "alice's messages do not leak into bob's conversation: {:?}",
            out.messages.iter().map(|m| m.body.clone()).collect::<Vec<_>>()
        );

        // ...and going back finds the history where it was left.
        win.handle_action(&Action::ChatLeave { window_id: 7 }, &peers);
        win.bind_one_to_one(&peers, &alice);
        let out = win.render_output(&peers, &dials);
        assert_eq!(out.conversation_id, with_alice);
        assert_eq!(
            out.messages.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(),
            vec!["for alice"],
            "leaving a conversation deletes nothing"
        );
    }

    /// ⭐ `B-415`: *New group* holds a room with everyone picked and opens it; after a leave the room is
    /// in the list, opening it from there binds it again, and a reload comes back on it.
    #[tokio::test]
    async fn a_new_group_is_held_opened_listed_and_comes_back_on_a_reload() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let b = Peers::new_direct().primary_peer_id().to_string();
        let c = Peers::new_direct().primary_peer_id().to_string();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let ev = |event: &str, value: &str| Action::WindowEvent { window_id: 7, event: event.into(), value: value.into() };
        let mut win = ChatWindow::new(7, pid.clone());

        win.handle_action(&ev(GROUP_FORM_EVENT, ""), &peers);
        assert!(win.render_output(&peers, &dials).group.open);
        win.handle_action(&ev(GROUP_CREATE_EVENT, "Weekend"), &peers);
        assert_eq!(win.render_output(&peers, &dials).group.note, Some("chat.group_needs_member"), "nobody picked: said");

        for who in [&b, &c, &c, &c] {
            win.handle_action(&ev(GROUP_PICK_EVENT, who), &peers);
        }
        assert_eq!(win.render_output(&peers, &dials).group.picked, vec![b.clone(), c.clone()], "a pick toggles");
        win.handle_action(&ev(GROUP_CREATE_EVENT, "Weekend"), &peers);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        win.tick(&peers);
        let out = win.render_output(&peers, &dials);
        assert!(out.bound, "the room opened once held");
        assert_eq!(out.title.as_deref(), Some("Weekend"));
        let mut remotes = win.maintained_remotes();
        remotes.sort();
        let mut want = vec![b.clone(), c.clone()];
        want.sort();
        assert_eq!(remotes, want, "every other member is the window's to keep reachable");
        let id = out.conversation_id.clone();

        win.handle_action(&Action::ChatLeave { window_id: 7 }, &peers);
        let out = win.render_output(&peers, &dials);
        assert_eq!(
            out.rooms.iter().map(|r| (r.conversation_id.as_str(), r.label.as_str())).collect::<Vec<_>>(),
            vec![(id.as_str(), "Weekend")],
            "a room left is listed to come back to"
        );
        win.handle_action(&ev(ROOM_OPEN_EVENT, &id), &peers);
        assert_eq!(win.render_output(&peers, &dials).conversation_id, id);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;

        let wt = ChatWindow::window_type();
        let mut again = (wt.create)(7, &pid, &peers);
        again.tick(&peers);
        let mut remotes = again.maintained_remotes();
        remotes.sort();
        assert_eq!(remotes, want, "the reload lost the room");
    }

    /// An invitation's *Open* aims the window at `{member}/app/chat/{id}`: a room held here binds at once,
    /// and an address that names no room is refused, never bound.
    #[tokio::test]
    async fn aimed_at_a_room_held_here_it_opens_it() {
        use crate::shell::windowing::window::Aim;
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let b = Peers::new_direct().primary_peer_id().to_string();
        let d = peers.dispatch_handle(&pid).expect("a writer");
        let genesis = Conversation::room(pid.clone(), [b.clone()], 1).titled("Two of us");
        let id = room::hold(d, pid.clone(), genesis, 2).await.expect("held");
        let mut win = ChatWindow::new(7, pid.clone());
        let at = |path: String| crate::base::entity_ref::EntityRef::live(&pid, path);
        assert!(matches!(win.aim(&at(format!("{ROOM_SEGMENT}/a/b")), &peers), Aim::Unusable(_)));
        assert!(matches!(win.aim(&at("/files/x".into()), &peers), Aim::NotMine));
        assert!(matches!(win.aim(&at(format!("{ROOM_SEGMENT}/{id}")), &peers), Aim::Aimed));
        assert_eq!(win.maintained_remotes(), vec![b]);
    }

    /// ⭐ The lobby room (`B-415`, CHAT §6a): once the default joined it, it is listed FIRST, above a held
    /// room, under its own name; opening it binds the computed id and reads the holders this peer follows.
    #[tokio::test]
    async fn the_lobby_room_once_joined_is_listed_first_and_opens_on_its_holders() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let b = Peers::new_direct().primary_peer_id().to_string();
        let dials = crate::adapters::connectivity::dial_markers::DialMarkers::new();
        let mut win = ChatWindow::new(7, pid.clone());
        win.tick(&peers);
        assert!(win.render_output(&peers, &dials).rooms.is_empty(), "not joined: not listed");

        let d = peers.dispatch_handle(&pid).expect("a writer");
        let id = room::hold(d.clone(), pid.clone(), Conversation::room(pid.clone(), [b.clone()], 1).titled("Two of us"), 2)
            .await
            .expect("held");
        let signer = crate::adapters::entity::peers::memory_transport_tests::keypair_of(&peers, &pid);
        let lobby = entity_sdk_chat::lobby::join_granting_and_following(d, &signer, std::slice::from_ref(&b), 3)
            .await
            .expect("the default landed");
        assert_eq!(lobby, entity_sdk_chat::lobby::lobby_room_id());
        win.tick(&peers);
        let out = win.render_output(&peers, &dials);
        assert_eq!(
            out.rooms.iter().map(|r| (r.conversation_id.as_str(), r.label.as_str())).collect::<Vec<_>>(),
            vec![(lobby.as_str(), "Lobby room"), (id.as_str(), "Two of us")],
            "the lobby room first, then the rooms held"
        );

        let ev = Action::WindowEvent { window_id: 7, event: ROOM_OPEN_EVENT.into(), value: lobby.clone() };
        win.handle_action(&ev, &peers);
        let out = win.render_output(&peers, &dials);
        assert!(out.bound && win.model.is_lobby());
        assert_eq!(out.conversation_id, lobby);
        assert_eq!(out.title.as_deref(), Some("Lobby room"));
        assert_eq!(win.lobby_holders, vec![b], "the duty is asked about the holders followed");
    }

    /// The window only offers a remote to `maintain-peer` once the user has
    /// deliberately bound a conversation. An unbound window shows the default
    /// self-conversation — maintaining anything there would either be a
    /// self-maintain (which the handler rejects) or a connection kept alive
    /// that nobody asked for.
    #[tokio::test]
    async fn maintained_remotes_is_empty_until_a_conversation_is_bound() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let wt = ChatWindow::window_type();
        let view = (wt.create)(7, &pid, &peers);

        assert!(
            view.maintained_remotes().is_empty(),
            "an unbound chat window has no remote to keep connected"
        );

        // Bind a 1:1 — now the other participant is what must survive a drop.
        let other = "2KotherPeerIdForTheBoundConversation".to_string();
        let mut win = ChatWindow::new(7, pid.clone());
        win.bind_one_to_one(&peers, &other);
        assert_eq!(
            win.maintained_remotes(),
            vec![other],
            "a bound 1:1 offers exactly the other participant — never ourselves"
        );
        assert!(
            !win.maintained_remotes().contains(&pid),
            "our own peer must never be offered: maintain-peer rejects self-maintain"
        );
    }

    /// ⭐ `B-415`: binding a 1:1 is intent to reach the other person, so the keeper remembers them as a
    /// connection once reached, and the lobby room is granted to and followed from them. Red before
    /// 12-20 (e): three browsers' lobby defaults all applied over `admitted = 0`.
    #[tokio::test]
    async fn binding_a_one_to_one_is_intent_to_reach_the_other() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let other = entity_crypto::Keypair::generate().peer_id().to_string();
        let mut win = ChatWindow::new(7, pid.clone());
        win.bind_one_to_one(&peers, &other);
        assert!(
            crate::adapters::connectivity::reach_keeper::global().targets().contains(&other),
            "a 1:1 bound with {other} registered no intent to reach them"
        );
        crate::adapters::connectivity::reach_keeper::global().forget(&pid, &other);
    }
}
