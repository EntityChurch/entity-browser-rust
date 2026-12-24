//! Chat — the `app/chat` L5 format convention (arch DRAFT
//! `PROPOSAL-APP-CONVENTION-CHAT.md`), the connectivity proof-point app.
//!
//! Shipped so far: the **data layer** (`model`) — message + conversation-genesis
//! entity shapes, the `app/chat/` path convention, and the §1.4 **union read**
//! (`load_messages` merges every participant's messages, `subscription_prefixes`
//! drives one watch per participant); and the **window** — compose, send, live
//! list. Still ahead (the delivery slice): populating other participants' cached
//! copies — subscription over INBOX/RELAY, then the live P2P upgrade over the
//! §6.5 WebRTC floor. Until then the shipped surface binds only the single-peer
//! default self-conversation.

pub mod delivery;
pub mod model;
pub mod output;
pub mod view_state;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use crate::adapters::entity::window_watch::WindowWatch;
use delivery::ChatDelivery;
use model::ChatModel;

pub struct ChatWindow {
    window_id: WindowId,
    peer_id: String,
    // Used only on the WASM render path; native sees it via handle_action/tests.
    model: ChatModel,
    watch: WindowWatch,
    /// Cross-peer delivery for a bound conversation. `None` while the window
    /// shows the default single-peer `self` conversation; `Some` once bound to a
    /// 1:1 with another peer (drives subscribe/fetch/cache; `tick` pumps it).
    delivery: Option<ChatDelivery>,
    /// Which conversation is open, as stored (`B-266`): written on every bind
    /// and leave, read back at construction and by the durable hydration.
    view: std::sync::Arc<std::sync::Mutex<view_state::ChatViewState>>,
    /// Did the construction-time read answer (AP41)?
    hydrated: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// A stored conversation not yet bound — the binding needs `&mut self` and
    /// the window's peers, so the first `tick` after a read applies it.
    restore: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl ChatWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            window_id,
            peer_id: peer_id.clone(),
            model: ChatModel::new(peer_id),
            watch: WindowWatch::new(),
            delivery: None,
            view: Default::default(),
            hydrated: Default::default(),
            restore: Default::default(),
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
        *self.restore.lock().unwrap() = Some(st.with.clone());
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
                *r.lock().unwrap() = Some(st.with.clone());
                *v.lock().unwrap() = st;
            },
        )
    }

    /// Record which conversation is open — the person's choice (D29).
    fn persist(&self, peers: &Peers, with: &str) {
        let entity = {
            let mut v = self.view.lock().unwrap();
            v.with = with.to_string();
            v.to_entity()
        };
        // ⛔ Held while the hydration read is out (`B-193` R8); the merge on
        // its return keeps this change.
        if crate::shell::windowing::window_hydration::held(&self.state_path()) {
            return;
        }
        peers.dispatch_write(&self.peer_id, self.state_path(), entity);
    }

    /// The peer this window is bound to, if any.
    fn bound_to(&self) -> Option<&str> {
        self.delivery.as_ref()?;
        self.model.participants().iter().map(String::as_str).find(|p| *p != self.peer_id)
    }

    /// Apply a stored conversation the read produced: bind it, or go back to
    /// the picker. Never re-binds the one already open.
    fn apply_restore(&mut self, peers: &Peers) {
        let Some(with) = self.restore.lock().unwrap().take() else { return };
        if with.is_empty() {
            if self.delivery.is_some() {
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
        #[cfg(target_arch = "wasm32")]
        if let Some(delivery) = &self.delivery {
            delivery.start(peers);
        }
    }

    /// Rebind the window to the well-known 1:1 conversation with `other`: swap
    /// the model to the two-participant union, subscribe the window's watch to
    /// both participants' prefixes (so render reads them and wakes on a delivered
    /// write), and install a fresh [`ChatDelivery`]. Returns the participant list
    /// so the caller can kick off delivery. Shared by the wasm action path and
    /// the awaitable test path.
    fn bind_one_to_one(&mut self, peers: &Peers, other: &str) -> Vec<String> {
        let conversation_id = model::wellknown_one_to_one_id(&self.peer_id, other);
        let participants = vec![self.peer_id.clone(), other.to_string()];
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
        // and the other side's delivery pipeline starts polling and subscribing
        // at bind, not at the first message.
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
        if let Some(writer) = peers.writer_handle_for(&self.peer_id) {
            let (owner, room, other) = (self.peer_id.clone(), conversation_id.clone(), other.to_string());
            let now = crate::domain::share::now_epoch_ms();
            crate::adapters::entity::writer_handle::fence::spawn_tracked(
                crate::domain::share::conversation::apply_default(writer, owner, room, other, now),
            );
        }
        // What `taken_back` reads, subscribed (D27).
        peers.watch_prefix(&mut self.watch, &self.peer_id, crate::app_paths::shares_prefix(crate::app_paths::APP_ID, &self.peer_id));
        peers.watch_prefix(&mut self.watch, &self.peer_id, crate::domain::share::conversation::markers_prefix(&self.peer_id));
        self.model = ChatModel::with_conversation(
            self.peer_id.clone(),
            conversation_id.clone(),
            participants.clone(),
        );
        for prefix in self.model.subscription_prefixes() {
            peers.watch_prefix(&mut self.watch, &self.peer_id, prefix);
        }
        self.delivery = Some(ChatDelivery::new(
            self.peer_id.clone(),
            conversation_id,
            participants.clone(),
        ));
        self.watch.mark_dirty();
        participants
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
        self.delivery = None;
        self.watch.mark_dirty();
    }

    /// Bind + await delivery subscription — the awaitable form used by tests and
    /// any non-frame-loop caller. (The live window binds via `ChatStartWith`,
    /// which spawns the subscribe off the frame loop.)
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub async fn bind_and_subscribe(&mut self, peers: &Peers, other: &str) {
        self.bind_one_to_one(peers, other);
        if let Some(delivery) = &self.delivery {
            delivery.subscribe(peers).await;
        }
    }

    /// The current render projection (message list + `mine` flags + conversation
    /// id) — what the window paints. Pure data, so it is what the native
    /// full-flow test asserts on; `render_dom` projects the same thing to DOM.
    pub fn render_output(
        &self,
        peers: &Peers,
        dials: &crate::adapters::connectivity::dial_markers::DialMarkers,
    ) -> output::ChatOutput {
        self.model.render_output(peers, dials)
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: "Chat", // i18n-ignore — identity key; display via window.chat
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
        match &self.delivery {
            Some(d) => d.remotes().to_vec(),
            None => Vec::new(),
        }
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
            }
            // Bind a 1:1 with the picked peer and start pulling their messages.
            Action::ChatStartWith { window_id, peer_id } if *window_id == self.window_id => {
                self.bind_one_to_one(peers, peer_id);
                self.persist(peers, peer_id);
                self.arm_others();
                // Start reactive delivery off the frame loop (Direct arm; can't
                // await here). `tick` pumps the pipeline each frame — and its
                // poll is what carries delivery on the Worker arm, where
                // subscribe is unavailable.
                #[cfg(target_arch = "wasm32")]
                if let Some(delivery) = &self.delivery {
                    delivery.start(peers);
                }
            }
            // Back to the picker. Binding used to be one-way — this window could
            // talk to exactly one peer for the rest of its life.
            Action::ChatLeave { window_id } if *window_id == self.window_id => {
                self.unbind();
                self.persist(peers, "");
            }
            Action::ChatShareAgain { window_id } if *window_id == self.window_id => {
                let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
                let me = self.peer_id.clone();
                let room = self.model.conversation_id().to_string();
                for other in self.model.participants().iter().filter(|p| **p != me) {
                    crate::adapters::entity::writer_handle::fence::spawn_tracked(crate::domain::share::conversation::publish(
                        writer.clone(),
                        me.clone(),
                        room.clone(),
                        other.clone(),
                        crate::domain::share::now_epoch_ms(),
                    ));
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self, peers: &Peers) {
        self.apply_restore(peers);
        // Drain the delivery pipeline: spawn fetches for newly-notified messages,
        // cache completed ones into our store (which wakes render via the watch).
        if let Some(delivery) = &mut self.delivery {
            delivery.pump(peers);
        }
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
        win.bind_and_subscribe(&peers, &other).await;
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
        win.bind_and_subscribe(&peers, &other).await;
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
        win.bind_and_subscribe(&peers, &alice).await;
        win.handle_action(&Action::ChatSend { window_id: 7, body: "for alice".into() }, &peers);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let with_alice = win.render_output(&peers, &dials).conversation_id;

        // Leave, then start with somebody else — the flow the missing button
        // made impossible without opening a second window.
        win.handle_action(&Action::ChatLeave { window_id: 7 }, &peers);
        win.bind_and_subscribe(&peers, &bob).await;
        let out = win.render_output(&peers, &dials);
        assert_ne!(out.conversation_id, with_alice, "a different pair, a different conversation");
        assert!(
            out.messages.is_empty(),
            "alice's messages do not leak into bob's conversation: {:?}",
            out.messages.iter().map(|m| m.body.clone()).collect::<Vec<_>>()
        );

        // ...and going back finds the history where it was left.
        win.handle_action(&Action::ChatLeave { window_id: 7 }, &peers);
        win.bind_and_subscribe(&peers, &alice).await;
        let out = win.render_output(&peers, &dials);
        assert_eq!(out.conversation_id, with_alice);
        assert_eq!(
            out.messages.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(),
            vec!["for alice"],
            "leaving a conversation deletes nothing"
        );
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
        win.bind_and_subscribe(&peers, &other).await;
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
}
