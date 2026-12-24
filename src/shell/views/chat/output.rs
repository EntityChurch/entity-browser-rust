//! Chat window render output — the model→DOM handoff shape (pure data, no
//! `web_sys`, so `render_output` stays native-testable).

/// Everything the DOM layer needs to paint one frame of the Chat window.
pub struct ChatOutput {
    /// A room's name (its title, else who else is in it); `None` on a 1:1 or the picker.
    pub title: Option<String>,
    /// The rooms this peer holds, each a way into it, down the side (`B-415`).
    pub rooms: Vec<RoomRow>,
    /// The *New group* form, as the window holds it.
    pub group: GroupForm,
    /// The active conversation id (the immutable genesis content-hash; the
    /// slice-2 default is the local `self` conversation).
    pub conversation_id: String,
    /// Messages oldest-first: the newest page of them (`crate::shell::views::paging`).
    pub messages: Vec<ChatMessageView>,
    /// How many older messages are not drawn: what *More* above them says (`0`: none).
    pub earlier: usize,
    /// Whether a real (multi-peer) conversation is bound. When false the window
    /// is on the default single-peer `self` scratch and offers the start-a-chat
    /// picker.
    pub bound: bool,
    /// Connected peers you can chat 1:1 with, down the side, bound or not.
    /// Empty ⇒ the "connect a peer first" hint.
    pub startable: Vec<StartablePeer>,
    /// Can we actually reach the people in this conversation? One row per
    /// **other** participant (never ourselves), in the model's participant
    /// order. **Empty while unbound** — the default self-conversation has no
    /// remote, so there is nothing for a connection status to be *about*, and a
    /// chip there would invent a relationship the user never created.
    ///
    /// The status is the kernel read-model resolved through
    /// [`conn_display`](crate::adapters::connectivity::peer_liveness::conn_display) — the same
    /// vocabulary and the same authority Peer Connections renders (S4: one
    /// status, one home). Chat does **not** derive liveness of its own; a
    /// second opinion here would be the `connection_health` mirror disease in a
    /// new window.
    pub reachability: Vec<ParticipantReach>,
    /// The peer this window speaks as — who does the reaching when the person
    /// presses *Reconnect* beside a participant (`Action::ReachPeer`).
    pub local_peer: String,
    /// The likely *reason* nothing here is reachable: this window's own peer
    /// installs no §6.5 WebRTC establisher, so a counterpart met through
    /// rendezvous can find us but has no way to reach back (AP22 — discovery
    /// and reachability are independent, and only one of them fails loudly).
    ///
    /// Set only when it is both **true and relevant**: the conversation is
    /// bound, we have no establisher, and no participant is currently
    /// reachable. An establisher is irrelevant to a peer we already reach over
    /// a WebSocket, and a standing warning next to a working conversation is
    /// the kind users learn to ignore.
    pub no_establisher: bool,
    /// **Which** sentence [`Self::no_establisher`] says — the meet panel's
    /// `MeetReach` reason, so a fresh profile on its main peer is told to choose
    /// a rendezvous node, not *"switch this window to your main peer"* (the
    /// misdirection `MeetReach` removed from the meet panel and chat kept,
    /// 12-18). A catalog key; meaningful only when `no_establisher`.
    pub no_establisher_key: &'static str,
    /// *Why* nothing here is reachable, when our own ICE agent's gathered
    /// candidates can say (`crate::adapters::connectivity::reachability`). `None` renders nothing.
    ///
    /// Subordinate to the state above, never a replacement for it: the chips
    /// keep saying **whether**, this adds **why**, and it is the difference
    /// between "that peer is not connected" and "this network needs a relay".
    ///
    /// Same relevance rule as [`Self::no_establisher`] — set only when the
    /// conversation is bound and nothing is currently reachable. It is also
    /// naturally exclusive with it: no establisher means no negotiation ever
    /// ran, so there is no verdict to carry. That is asserted rather than
    /// assumed (`no_establisher_and_a_network_verdict_are_never_both_shown`).
    pub reachability_advice: Option<crate::adapters::connectivity::reachability::Reachability>,
    /// ⛔ The person took this conversation's share back (in Sharing), so the
    /// other side cannot read what is written here. The window says so and
    /// offers *share again*; opening the chat does not re-grant it (`B-193` R7).
    pub taken_back: bool,
}

/// One other participant's reachability, as the header paints it.
pub struct ParticipantReach {
    /// Who to reach when *Reconnect* is pressed beside this participant.
    pub peer_id: String,
    /// Display label (`views::display_name`) — never the raw id.
    pub label: String,
    /// Kernel-authoritative status, dial-hint layered in only where the kernel
    /// is silent. `Unknown` renders as a quiet dash, never a guess.
    pub status: crate::adapters::connectivity::peer_liveness::ConnDisplay,
}

/// A connected peer offered in the start-a-chat picker.
pub struct StartablePeer {
    pub peer_id: String,
    pub name: String,
    /// The 1:1 with them (`wellknown_one_to_one_id`), so the side marks the one open.
    pub conversation_id: String,
}

/// One message as the view needs it — the model's [`ChatMessage`] projected
/// with a `mine` flag so the renderer can style own-vs-other without re-deriving
/// authorship.
///
/// [`ChatMessage`]: super::model::ChatMessage
pub struct ChatMessageView {
    /// The authoritative author peer-id (the path authority, not the body field).
    // The renderer groups a run of one author by it (never by the label, which two peers can share).
    pub author: String,
    /// Human-friendly byline: the author's label if known, else a short id
    /// (`views::display_name`). What the renderer paints — never the raw id.
    pub author_label: String,
    pub body: String,
    pub mine: bool,
}

/// A room offered in the picker.
pub struct RoomRow {
    pub conversation_id: String,
    pub label: String,
}

/// The *New group* form: the window's working copy until *Create* (D29: nothing in it is a person's
/// until the room is held).
#[derive(Default)]
pub struct GroupForm {
    /// Shown.
    pub open: bool,
    /// The connected peers picked so far.
    pub picked: Vec<String>,
    /// What the last *Create* or *Open* is doing or did, as a catalog key: in flight, or why it did not
    /// happen. `None` says nothing.
    pub note: Option<&'static str>,
}
