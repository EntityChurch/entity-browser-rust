//! Chat data model — the Chat window's model over the `app/chat` L5 format convention.
//!
//! ⭐ **The records are the SDK's** (`entity_sdk_chat::records`, `-09-h` step 3): the message, the
//! conversation genesis, the membership op, the roster fold and `send`, re-exported below. What stays
//! here is the window's: the bound peer and conversation, the read of the §1.4 union, the partner
//! rule, and the render output.
//!
//! The paths use the shared `app/chat/` **convention** namespace — NOT browser's own
//! `app/entity-browser/` workspace — so any chat client that follows the convention interoperates.

use std::collections::HashSet;

pub use entity_sdk_chat::records::*;

use crate::adapters::entity::peers::Peers;


/// The slice-2 default conversation — a peer's own local scratch conversation,
/// so the window is useful standalone (compose → see your messages) before a
/// delivered multi-peer conversation is bound. It has a single participant (the
/// bound peer) and a fixed, non-content-addressed id, so it never collides with
/// a real genesis hash (which is a `content-hash` string, §2).
pub const DEFAULT_CONVERSATION: &str = "self";

/// Could this peer ever hold up its end of a conversation?
///
/// # Why the picker cannot just list every connection
///
/// A conversation is a set of per-author logs and delivery is a direct
/// `tree:get` at the counterpart — so a peer that never authors a message
/// produces a chat that looks live and is a **monologue**. The system backend is
/// exactly that: `grep -i chat src-tauri/src/*.rs` returns nothing, it has no
/// `app/chat` writer and never will. Listing it invited the operator to chat
/// with it, and two browsers each doing so saw only their own messages — the
/// *"isolated chats"* reported on 2026-08-21, which is a picker defect wearing a
/// delivery defect's clothes.
///
/// # What this actually knows, which is less than it sounds
///
/// **A listen address means a native process.** Browsers cannot bind a socket,
/// so a peer we hold a listening address for is running the `entity-peer`
/// binary — and no native peer in this ecosystem ships a chat app today. That is
/// the whole inference, and it is structural rather than a name match: keying on
/// the `system-backend` label would offer a user-created native backend instead,
/// which is the same lie one peer along.
///
/// **It is a heuristic about a capability we cannot query**, and it fails in one
/// direction on purpose: a native peer that *did* grow a chat app would be
/// wrongly hidden, which costs a listing. The other direction costs a person a
/// conversation with a wall. Closing it properly needs a capability probe —
/// "does this peer serve `app/chat`" — which nothing in the protocol answers
/// today, and which is the honest ask.
fn can_participate_in_chat(peers: &Peers, peer_id: &str) -> bool {
    peers
        .peer_metadata(peer_id)
        .map(|m| m.listen_addresses.iter().all(|a| a.trim().is_empty()))
        .unwrap_or(true) // No local metadata at all = a peer we met. Browsers chat.
}

/// The Chat window's model — the bound peer + the active conversation + the
/// in-progress compose draft. State that must survive a page reload (which
/// conversation) is structural and belongs in the tree; the messages
/// themselves ARE the tree, so this model holds no message copies — it reads
/// them live (subscription-driven) on each render.
pub struct ChatModel {
    peer_id: String,
    conversation_id: String,
    /// Every participant whose messages compose this conversation's view (§1.4
    /// union). The bound `peer_id` is always a member of its own view. For the
    /// default self-conversation this is just `[peer_id]`; a delivered 1:1
    /// genesis has both peers.
    participants: Vec<String>,
    /// A room's title (its genesis's, CHAT §2); `None` for a 1:1, the scratch, or an untitled room.
    title: Option<String>,
    /// Bound to a room (`B-415`) rather than a 1:1.
    room: bool,
    /// The room is the lobby room (CHAT §6a): its roster is the fold of the ops this peer holds, so it
    /// grows while the window is open ([`Self::with_lobby`]).
    lobby: bool,
}

impl ChatModel {
    /// The default single-peer self-conversation (slice 2 behavior): one
    /// participant (the bound peer), the fixed [`DEFAULT_CONVERSATION`] id.
    pub fn new(peer_id: String) -> Self {
        Self {
            conversation_id: DEFAULT_CONVERSATION.to_string(),
            participants: vec![peer_id.clone()],
            peer_id,
            title: None,
            room: false,
            lobby: false,
        }
    }

    /// Bind a real (delivered) conversation: its genesis `conversation_id` and
    /// the participant roster (§2). The bound peer is always a participant of
    /// its own view, so it is folded in if the roster omits it — the union then
    /// covers our own complete namespace plus every other participant's cached
    /// copies (§1.4).
    pub fn with_conversation(
        peer_id: String,
        conversation_id: String,
        participants: Vec<String>,
    ) -> Self {
        // Dedup the roster (order-preserving) and fold in the bound peer. A
        // self-bind (`other == peer_id`) would otherwise yield `[me, me]`, whose
        // duplicate prefix makes the §1.4 union list every message twice; the
        // dedup collapses it to a single-participant self-view.
        let mut deduped: Vec<String> = Vec::with_capacity(participants.len() + 1);
        for p in participants {
            if !deduped.contains(&p) {
                deduped.push(p);
            }
        }
        if !deduped.iter().any(|p| p == &peer_id) {
            deduped.push(peer_id.clone());
        }
        Self {
            peer_id,
            conversation_id,
            participants: deduped,
            title: None,
            room: false,
            lobby: false,
        }
    }

    /// Bind a room this peer holds (`B-415`): its genesis roster, and its title.
    pub fn with_room(peer_id: String, conversation_id: String, room: &Conversation) -> Self {
        Self {
            title: room.title.clone(),
            room: true,
            ..Self::with_conversation(peer_id, conversation_id, room.initial_participants.clone())
        }
    }

    /// Bind the lobby room (`B-415`, CHAT §6a): its computed id, and the roster this peer holds now
    /// (`entity_sdk_chat::lobby::roster`). The window rebinds when the roster grows.
    pub fn with_lobby(peer_id: String, roster: Vec<String>) -> Self {
        Self {
            title: Some(crate::i18n::t("chat.lobby_room", &[])),
            room: true,
            lobby: true,
            ..Self::with_conversation(peer_id, entity_sdk_chat::lobby::lobby_room_id(), roster)
        }
    }

    /// Is the window on the lobby room?
    pub fn is_lobby(&self) -> bool {
        self.lobby
    }

    /// Is the window on a room (not a 1:1, not the scratch)?
    pub fn is_room(&self) -> bool {
        self.room
    }

    /// The active conversation id.
    pub fn conversation_id(&self) -> &str {
        &self.conversation_id
    }

    /// Everyone in the conversation, this peer included.
    pub fn participants(&self) -> &[String] {
        &self.participants
    }

    /// The per-participant subscribe/list prefixes composing this conversation's
    /// view — one `/{participant}/app/chat/{conv}/messages/` per participant, all
    /// read from the BOUND peer's own store: our complete namespace plus the
    /// cached copies delivery lands under each other participant's prefix (§1.4).
    ///
    /// **Worker-mode load-bearing (AGENTS.md):** the window MUST subscribe
    /// exactly these prefixes — on the Worker arm `tree_listing`/`get_entity`
    /// only see prefixes the window has subscribed, so an unsubscribed
    /// participant's messages read as silently absent and the union drops them.
    pub fn subscription_prefixes(&self) -> Vec<String> {
        self.participants
            .iter()
            .map(|p| conversation_messages_prefix(p, &self.conversation_id))
            .collect()
    }

    /// Load the conversation's messages, oldest-first (by author send time —
    /// display order only, not a causal authority, §4.3). The §1.4 union: every
    /// participant's messages, each read from the bound peer's own store (ours
    /// complete; others as delivered under their prefix). Foreign/garbage
    /// entities under any prefix are skipped by `from_entity`.
    pub fn load_messages(&self, peers: &Peers) -> Vec<ChatMessage> {
        // Collect (content-hash, message). The content hash is the message
        // identity AND the stable, non-forgeable tiebreak for the display sort.
        let mut collected: Vec<(String, ChatMessage)> = Vec::new();
        // Content-addressed paths are the message identity — dedup across
        // prefixes so a roster that (defensively) still overlaps never yields the
        // same message twice.
        let mut seen_paths: HashSet<String> = HashSet::new();
        for participant in &self.participants {
            let prefix = conversation_messages_prefix(participant, &self.conversation_id);
            for entry in peers.tree_listing(&self.peer_id, &prefix) {
                if !seen_paths.insert(entry.path.clone()) {
                    continue;
                }
                if let Some(ent) = peers.get_entity(&self.peer_id, &entry.path) {
                    if let Some(mut m) = ChatMessage::from_entity(&ent) {
                        // Defence (B7): a message whose body-declared
                        // conversation_id disagrees with the prefix it was found
                        // under is cache-poison / malformed — drop it. The path
                        // already scopes the conversation; the body must agree.
                        if m.conversation_id != self.conversation_id {
                            continue;
                        }
                        // Authorship authority is the PATH — the participant
                        // namespace the message was authored into / delivered
                        // under — NOT the self-declared body `author` field, which
                        // a peer could forge to impersonate another participant
                        // (and flip the `mine` flag). Stamp the trusted author; a
                        // body that disagreed was a spoof attempt and is
                        // overridden, never trusted.
                        m.author = participant.clone();
                        collected.push((ent.content_hash.to_string(), m));
                    }
                }
            }
        }
        // Oldest-first by author send time (a display heuristic, §4.3), tiebroken
        // by content hash — stable and observation-independent, unlike the body
        // text this used to tiebreak on (B4: two equal-`sent_at` messages ordered
        // by their text is meaningless and lets a crafted body pin position).
        collected.sort_by(|a, b| a.1.sent_at.cmp(&b.1.sent_at).then_with(|| a.0.cmp(&b.0)));
        collected.into_iter().map(|(_, m)| m).collect()
    }

    /// Author + write a message into the bound peer's namespace, keyed by its
    /// content hash (immutable, idempotent). No-op on empty/whitespace. Returns
    /// whether a write was dispatched — the messages subscription re-renders
    /// when it lands, so the caller need not force a repaint. (Compose-draft
    /// clearing is the DOM atom's job via `ctx.drafts`, not the model's.)
    pub fn send(&self, peers: &Peers, body: &str) -> bool {
        // The message is the SDK's (`entity_sdk_chat::records::compose_signed`: trimmed, clamped, keyed
        // by its own hash, and signed at its author's pointer, CHAT §3 — a reader at a holder takes no
        // message its author did not sign); the writes are the window's dispatched road, message first.
        // A peer this profile holds no key for still writes, unsigned (a 1:1 reads its author directly).
        let writes = match crate::domain::feed::feed_compose::authoring_keypair(&self.peer_id) {
            Some(signer) => entity_sdk_chat::records::compose_signed(&signer, &self.conversation_id, body, now_ms()),
            None => compose(&self.peer_id, &self.conversation_id, body, now_ms()).map(|w| vec![w]),
        };
        let Some(writes) = writes else {
            return false;
        };
        for (path, entity) in writes {
            peers.dispatch_write(&self.peer_id, path, entity);
        }
        true
    }

    /// Build the render output — the message list (with a `mine` flag per
    /// message) + the live draft. Pure data (no `web_sys`), so it is
    /// native-testable and the DOM layer stays a thin projector.
    pub fn render_output(
        &self,
        peers: &Peers,
        dials: &crate::adapters::connectivity::dial_markers::DialMarkers,
    ) -> super::output::ChatOutput {
        use super::output::{ChatMessageView, ChatOutput, ParticipantReach, StartablePeer};
        let me = self.peer_id.as_str();
        let messages = self
            .load_messages(peers)
            .into_iter()
            .map(|m| ChatMessageView {
                mine: m.author == me,
                author_label: crate::shell::views::display_name(peers, &m.author),
                author: m.author,
                body: m.body,
            })
            .collect();
        // "Bound" = a real conversation (a content-hash id), not the default
        // single-peer scratch. Only then do we hide the start-a-chat picker.
        let bound = self.conversation_id != DEFAULT_CONVERSATION;
        // ⭐ The people down the side, bound or not (12-21 (o)): picking one switches to the 1:1 with
        // them. Listed only while bound to the picker, the window forced a *leave* between two chats.
        let startable = crate::adapters::connectivity::connections::read_connections(peers)
            .into_iter()
            .filter(|c| can_participate_in_chat(peers, &c.remote_pid))
            .map(|c| StartablePeer {
                name: crate::shell::views::display_name(peers, &c.remote_pid),
                conversation_id: wellknown_one_to_one_id(me, &c.remote_pid),
                peer_id: c.remote_pid,
            })
            .collect::<Vec<StartablePeer>>();
        // The 1:1 open is in the list even when that person is not connected now (a pasted id, a
        // conversation restored), so the side always marks where the person is.
        let mut startable = startable;
        if bound && !self.room && !self.is_lobby() {
            for other in self.participants.iter().filter(|p| p.as_str() != me) {
                if !startable.iter().any(|s| &s.peer_id == other) {
                    startable.push(StartablePeer {
                        name: crate::shell::views::display_name(peers, other),
                        conversation_id: self.conversation_id.clone(),
                        peer_id: other.clone(),
                    });
                }
            }
        }
        // Reachability of everyone *else* in the conversation. Unbound means the
        // self-conversation, whose only participant is us — so this stays empty
        // and the header paints no chip.
        //
        // The kernel read-model is the authority; the in-memory dial marker
        // contributes only the transient the kernel deliberately does not model
        // (a dial in flight, or one that gave up before ever connecting), and
        // only while the kernel is silent. Identical resolution to Peer
        // Connections — deliberately, so the two windows can never disagree
        // about the same link.
        let reachability: Vec<ParticipantReach> = if bound {
            self.participants
                .iter()
                .filter(|p| p.as_str() != me)
                .map(|p| ParticipantReach {
                    label: crate::shell::views::display_name(peers, p),
                    status: crate::adapters::connectivity::peer_liveness::conn_display(
                        crate::adapters::connectivity::peer_liveness::liveness_of(peers, p),
                        dials.hint(p),
                    ),
                    peer_id: p.clone(),
                })
                .collect()
        } else {
            Vec::new()
        };

        // The reason line, and only when it is the *live* reason: we install no
        // establisher AND nothing here is currently reachable. `peer_has_webrtc`
        // answers for the window's own bound peer on both arms — which is the
        // peer that matters, because `ChatDelivery` dispatches as `self.peer_id`
        // and that is the id a counterpart came away with from a `meet`.
        let nothing_reachable = !reachability
            .iter()
            .any(|r| r.status == crate::adapters::connectivity::peer_liveness::ConnDisplay::Connected);
        let no_establisher = bound && nothing_reachable && !peers.peer_has_webrtc(me);
        // The meet panel's reason, one table for both (`REFERENCE-CONNECTIONS-UI` §1).
        let no_establisher_key = if no_establisher {
            use crate::shell::views::peer_connections::model::{meet_reach_for, MeetReach};
            match meet_reach_for(peers, me) {
                MeetReach::NotThisPeer | MeetReach::Reachable => "chat.no_establisher",
                other => other.message_key().unwrap_or("chat.no_establisher"),
            }
        } else {
            "chat.no_establisher"
        };

        // Why, when our own ICE agent can say. Same relevance rule as the line
        // above — bound, and nothing currently reachable — because a diagnosis
        // beside a working conversation is the kind of notice users learn to
        // ignore, and the WebRTC gates assert twice a run that we raise no false
        // unreachable note. `verdict_for` is `Unknown` (non-advisory) for any
        // peer whose negotiation has not actually failed, so the guard against
        // speaking mid-establishment lives in the classifier, not here.
        let reachability_advice = crate::adapters::connectivity::reachability::advice_for_conversation(
            bound,
            nothing_reachable,
            reachability
                .iter()
                .map(|r| crate::adapters::connectivity::reachability::verdict_for(&r.peer_id)),
        );

        // ⛔ `B-193` R7: the person stopped sharing this conversation, so the
        // other side cannot read what is written here. Said, never re-granted
        // behind their back.
        let taken_back = bound
            && self.participants.iter().filter(|p| p.as_str() != me).any(|other| {
                crate::domain::share::conversation::taken_back(&peers.folder_peer(me), &self.conversation_id, other)
            });

        // The rooms this peer holds, down the side (`B-415`), bound or not (12-21 (o)). The lobby room
        // first, once joined (the app joins it by default, `shell::app::lobby_room`).
        let rooms = {
            let port = peers.folder_peer(me);
            let lobby_id = entity_sdk_chat::lobby::lobby_room_id();
            entity_sdk_chat::lobby::joined(&port, me, &lobby_id)
                .then(|| super::output::RoomRow {
                    label: crate::i18n::t("chat.lobby_room", &[]),
                    conversation_id: lobby_id,
                })
                .into_iter()
                .chain(entity_sdk_chat::room::held_rooms(&port, me).into_iter().map(|(conversation_id, room)| {
                    super::output::RoomRow {
                        label: room_label(peers, me, &room),
                        conversation_id,
                    }
                }))
                .collect()
        };
        let title = self.room.then(|| {
            self.title.clone().unwrap_or_else(|| {
                crate::i18n::t("chat.group_with", &[("names", &others_named(peers, me, &self.participants))])
            })
        });

        ChatOutput {
            title,
            rooms,
            group: Default::default(),
            local_peer: me.to_string(),
            conversation_id: self.conversation_id.clone(),
            messages,
            earlier: 0,
            bound,
            startable,
            reachability,
            no_establisher,
            no_establisher_key,
            reachability_advice,
            taken_back,
        }
    }
}

/// What a room is called in a list: its title, else who else is in it.
fn room_label(peers: &Peers, me: &str, room: &Conversation) -> String {
    room.title.clone().unwrap_or_else(|| {
        crate::i18n::t("chat.group_with", &[("names", &others_named(peers, me, &room.initial_participants))])
    })
}

/// The other members' display names, in roster order.
fn others_named(peers: &Peers, me: &str, members: &[String]) -> String {
    members
        .iter()
        .filter(|p| p.as_str() != me)
        .map(|p| crate::shell::views::display_name(peers, p))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn flush_writes() {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }

    /// **A peer that cannot author a message must not be offered as someone to
    /// talk to.** The system backend has no chat app, so a conversation with it
    /// is a monologue that looks live — which is what "isolated chats" was.
    ///
    /// The predicate is exercised directly rather than through `render_output`,
    /// because `startable` is built from the `connections` registry and seeding
    /// that needs a dispatched write plus a settle; what is under test is the
    /// rule, and routing it through two async round-trips would mostly test
    /// those.
    #[test]
    fn a_peer_with_a_listener_is_not_offered_as_a_chat_partner() {
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());

        // A peer we met: no local metadata at all. Browsers chat.
        assert!(
            can_participate_in_chat(&peers, "2KaBrowserPeerWeMet"),
            "a met peer must stay offered — this is the case the picker is FOR",
        );

        // A native backend: registered locally, and holding a listening address,
        // which is the structural tell (a browser cannot bind a socket).
        let backend = "2KaNativeBackend";
        peers.sdk_mut_primary().set_metadata(
            backend,
            entity_sdk::sdk::PeerMetadata {
                label: Some("system-backend".into()),
                persisted: true,
                listen_addresses: vec!["ws://192.168.1.10:4041".into()],
            },
        );
        assert!(
            !can_participate_in_chat(&peers, backend),
            "a native peer runs no chat app; offering it invites a monologue",
        );

        // A registered peer with NO listener is still a chat candidate — the
        // rule is about being a native process, not about being known to us.
        let hosted = "2KaHostedBrowserPeer";
        peers.sdk_mut_primary().set_metadata(
            hosted,
            entity_sdk::sdk::PeerMetadata {
                label: Some("my other tab".into()),
                persisted: true,
                listen_addresses: vec![],
            },
        );
        assert!(can_participate_in_chat(&peers, hosted));
    }

    #[tokio::test]
    async fn send_then_load_round_trips_through_the_tree() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ChatModel::new(pid.clone());

        assert!(model.send(&peers, "first"));
        assert!(model.send(&peers, "second"));
        // Empty/whitespace is a no-op, not a blank message.
        assert!(!model.send(&peers, "   "));
        flush_writes().await;

        let msgs = model.load_messages(&peers);
        assert_eq!(msgs.len(), 2, "two real messages landed");
        assert!(msgs.iter().all(|m| m.author == pid), "authored under us");
        let bodies: Vec<&str> = msgs.iter().map(|m| m.body.as_str()).collect();
        assert!(bodies.contains(&"first") && bodies.contains(&"second"));
    }

    #[tokio::test]
    async fn render_output_flags_our_own_messages_as_mine() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ChatModel::new(pid);
        model.send(&peers, "hi");
        flush_writes().await;

        let out = model.render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert_eq!(out.conversation_id, DEFAULT_CONVERSATION);
        assert_eq!(out.messages.len(), 1);
        assert!(out.messages[0].mine, "our own message is flagged mine");
        assert_eq!(out.messages[0].body, "hi");
    }

    #[tokio::test]
    async fn union_view_merges_our_messages_with_a_delivered_peers() {
        // The §1.4 union read side: our own complete messages PLUS another
        // participant's messages, cached under their prefix in OUR store — which
        // is exactly what the delivery layer (a later slice) lands there. Here we
        // seed the "delivered" copy directly to prove the read/merge is
        // delivery-ready without needing the transport yet.
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        // A real, valid-format peer id (46-char Base58) for the other
        // participant — the tree handler validates the leading path segment, so
        // the cached-copy path must carry a well-formed peer id. Borrow a fresh
        // peer's id purely as that string.
        let other = Peers::new_direct().primary_peer_id().to_string();
        let conv = "conv-genesis-hash".to_string();

        let model =
            ChatModel::with_conversation(me.clone(), conv.clone(), vec![me.clone(), other.clone()]);

        // Our own message goes through the normal send path (our namespace).
        assert!(model.send(&peers, "hi from me"));

        // The peer's message: authored by `other`, cached under `other`'s prefix
        // in our store (the shape delivery produces). content-hash keyed, so it
        // is idempotent even if delivered twice.
        let their_msg = ChatMessage::new(other.clone(), conv.clone(), "hi from bob", 5);
        let their_entity = their_msg.to_entity();
        let their_path = message_path(&other, &conv, &their_entity.content_hash.to_string());
        // Land the cached copy through the SAME L1 write path a real delivery
        // uses, so the sync read mirror reflects it — an L0 `put_entity` bypasses
        // the notifying index the read path observes. The leading segment must be
        // a well-formed peer id (the tree handler validates it), which is why
        // `other` is a real 46-char id, not a placeholder.
        peers.dispatch_write(&me, their_path, their_entity);

        flush_writes().await;

        let out = model.render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert_eq!(out.messages.len(), 2, "both participants' messages appear");
        let mine: Vec<&str> = out
            .messages
            .iter()
            .filter(|m| m.mine)
            .map(|m| m.body.as_str())
            .collect();
        let theirs: Vec<&str> = out
            .messages
            .iter()
            .filter(|m| !m.mine)
            .map(|m| m.body.as_str())
            .collect();
        assert_eq!(mine, vec!["hi from me"], "our own flagged mine");
        assert_eq!(theirs, vec!["hi from bob"], "the peer's flagged not-mine");
    }

    #[tokio::test]
    async fn self_bind_does_not_duplicate_messages() {
        // Binding a 1:1 with your OWN id yields participants `[me, me]` before
        // dedup; the §1.4 union would then list every message twice.
        // `with_conversation` must collapse the roster, and `load_messages` must
        // dedup by content-addressed path — so a self-conversation shows each
        // message exactly once. (Audit finding B3.)
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let conv = "self-conv-hash".to_string();

        let model =
            ChatModel::with_conversation(me.clone(), conv.clone(), vec![me.clone(), me.clone()]);
        assert_eq!(
            model.subscription_prefixes().len(),
            1,
            "self-bind collapses to a single participant/prefix"
        );

        assert!(model.send(&peers, "just me"));
        flush_writes().await;

        let out = model.render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert_eq!(
            out.messages.len(),
            1,
            "the message appears exactly once, not duplicated"
        );
        assert_eq!(out.messages[0].body, "just me");
        assert!(out.messages[0].mine);
    }

    #[tokio::test]
    async fn authorship_is_the_path_authority_not_the_forged_body_field() {
        // A malicious participant authors a message under their OWN prefix but
        // sets the body `author` field to US, to spoof it as our own message.
        // The union read must attribute by the PATH authority (the prefix owner),
        // never the body field — so it renders as theirs, not `mine`. (Audit B2.)
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = Peers::new_direct().primary_peer_id().to_string();
        let conv = "conv-spoof-hash".to_string();
        let model =
            ChatModel::with_conversation(me.clone(), conv.clone(), vec![me.clone(), other.clone()]);

        // Forge: body author = `me`, but the entity is cached under `other`'s
        // prefix (the shape a hostile peer's delivered log would take).
        let forged = ChatMessage::new(me.clone(), conv.clone(), "you said this", 7);
        let entity = forged.to_entity();
        let path = message_path(&other, &conv, &entity.content_hash.to_string());
        peers.dispatch_write(&me, path, entity);
        flush_writes().await;

        let out = model.render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert_eq!(out.messages.len(), 1);
        assert_eq!(
            out.messages[0].author, other,
            "attributed to the path owner, not the forged body `author`"
        );
        assert!(
            !out.messages[0].mine,
            "a forged `author=me` under another peer's prefix is NOT mine"
        );
    }

    #[tokio::test]
    async fn union_view_merges_three_authors_in_a_room() {
        // A 3-person room: our own messages + two other participants' messages,
        // each cached under its author's prefix in our store (what delivery
        // lands). Proves the union scales past 1:1 with correct mine-vs-others.
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let bob = Peers::new_direct().primary_peer_id().to_string();
        let carol = Peers::new_direct().primary_peer_id().to_string();
        let conv = "room-genesis-hash".to_string();

        let model = ChatModel::with_conversation(
            me.clone(),
            conv.clone(),
            vec![me.clone(), bob.clone(), carol.clone()],
        );

        assert!(model.send(&peers, "hi from me"));
        for (author, body, at) in [(&bob, "hi from bob", 5u64), (&carol, "hi from carol", 6)] {
            let ent = ChatMessage::new(author.clone(), conv.clone(), body, at).to_entity();
            let path = message_path(author, &conv, &ent.content_hash.to_string());
            peers.dispatch_write(&me, path, ent);
        }
        flush_writes().await;

        let out = model.render_output(&peers, &crate::adapters::connectivity::dial_markers::DialMarkers::new());
        assert_eq!(out.messages.len(), 3, "all three authors' messages appear");
        let mine: Vec<&str> = out
            .messages
            .iter()
            .filter(|m| m.mine)
            .map(|m| m.body.as_str())
            .collect();
        assert_eq!(mine, vec!["hi from me"], "only our own is mine");
        let others: Vec<&str> = out
            .messages
            .iter()
            .filter(|m| !m.mine)
            .map(|m| m.body.as_str())
            .collect();
        assert!(others.contains(&"hi from bob") && others.contains(&"hi from carol"));
    }

    #[test]
    fn subscription_prefixes_cover_every_participant() {
        let model = ChatModel::with_conversation(
            "2KMe".into(),
            "conv1".into(),
            vec!["2KMe".into(), "2KOther".into()],
        );
        let prefixes = model.subscription_prefixes();
        assert_eq!(
            prefixes,
            vec![
                "/2KMe/app/chat/conv1/messages/".to_string(),
                "/2KOther/app/chat/conv1/messages/".to_string(),
            ],
            "one prefix per participant, exactly what load_messages reads"
        );

        // The bound peer is always in its own view even if the roster omits it.
        let folded = ChatModel::with_conversation("2KMe".into(), "c".into(), vec!["2KOther".into()]);
        assert!(folded
            .subscription_prefixes()
            .contains(&"/2KMe/app/chat/c/messages/".to_string()));
    }
}
