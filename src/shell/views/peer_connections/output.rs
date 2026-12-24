//! Renderer-neutral output for the Peer Connections window.

use crate::adapters::desktop::peer_display::PeerDisplay;
use crate::shell::windowing::window::WindowId;

#[derive(Debug, Clone)]
pub struct PeerConnectionsOutput {
    pub window_id: WindowId,
    /// Info about this window's bound peer.
    pub bound_peer: BoundPeerInfo,
    /// Peers we've connected to before — the remembered-peer registry
    /// (`connections.rs`), enriched with a reconnect address. Since we have
    /// no disconnect signal yet (§D9) this is a *known-peers history*, not a
    /// live list — the honest framing from `DESIGN-CROSS-DEVICE-FILE-TRANSFER
    /// §13.2`. Supersedes the old plain "connected" id list.
    pub known_peers: Vec<KnownPeer>,
    /// Initial value for the manual address input.
    pub address_input_initial: String,
    /// Outcome of the last manual Connect press — `(address, outcome)`, `None`
    /// when nothing has been tried this session. Rendered in the Connect card so
    /// the action reports itself; without this, both a failed dial and a
    /// successful one that produced no visible row looked identical to "the
    /// button did nothing" (`crate::adapters::runtime::connect_attempt`).
    pub last_attempt: Option<(String, crate::adapters::runtime::connect_attempt::ConnectOutcome)>,
    /// QR pairing payload — `{ws_addr}|{peer_id}` for a peer that can
    /// actually be reached here (the system's Tauri-managed backend
    /// listener). `None` when nothing
    /// here listens: the QR *display* is hidden (a `no-listener` QR is
    /// useless) while the *scanner* stays available. See the Peer
    /// Connections renderer's `render_qr_section`.
    pub qr_payload: Option<String>,
    /// The **connector registry** — signaling nodes this peer may rendezvous
    /// through, and which one is selected (`crate::adapters::connectivity::connectors`). Same list the
    /// `connector` shell verb prints; this window is its localized surface.
    pub connectors: Vec<ConnectorRow>,
    /// The selection is not what this session is running on — reload to apply.
    ///
    /// Not a hint rendered next to every Use button: that would be permanent
    /// furniture, and the user cannot tell a standing caption from a live one.
    /// This is a *state*, true only while the choice is genuinely pending, and
    /// it clears itself on the reload that applies it.
    pub connector_reload_pending: bool,
    /// Result of the last `Check` press (`advertise()`), or `None`. Like
    /// [`Self::last_attempt`], this exists so the action reports itself —
    /// asking a node what it serves and showing nothing is the dead-button
    /// disease Phase 14.5 exists to catch.
    pub connector_notice: Option<ConnectorNotice>,
    /// **Meet at a name** — the `lobby` / `tag` / `secret` rendezvous modes
    /// (`crate::adapters::connectivity::rendezvous`). The same operations the `meet` shell verb
    /// exposes; this window is their localized surface.
    pub meet: MeetPanel,
    /// Where the last *Find peers here* press has got to, or `None` before the
    /// first one. Rendered in the Connect card beside the button.
    pub find: Option<super::model::FindPeers>,
    /// ⭐ **Requests** (`REFERENCE-CONNECTIONS-UI` §5): connections to this
    /// desktop that see nothing and that nobody has answered — the list the
    /// banner counts (`device_authorizations::requests`). Empty off the desktop.
    pub requests: Vec<RequestRow>,
    /// The desktop could not be asked who is connected, in its own words. Shown
    /// in place of the Requests, because an unreadable list is not an empty one.
    pub requests_error: Option<String>,
    /// The *name it* question, open on one peer (Q7 step 1).
    pub name_form: Option<NameForm>,
    /// After naming a peer in order to share with it: the next step, said once.
    pub share_next: Option<ShareNext>,
    /// ⭐ **Every peer a managed native peer says it gave full access** — B's markers, read with its
    /// ledger, whoever the peer is to this window (named, saved, or neither). The one list *Take back*
    /// is pressed from (AUDIT-2026-12-17-a): a browser given full access stopped being a Request and,
    /// unnamed, had no row anywhere — nothing said it held full access, and nothing could end it.
    pub full_access_holders: Vec<RequestRow>,
    /// Where the last *Give full access* press has got to.
    pub full_access: Option<FullAccess>,
    /// How that peer is shown (`views::display_name`), never its key.
    pub full_access_name: String,
    /// Is Setup unfolded? Decided once per window, then only by the person
    /// (`PeerConnectionsModel`'s folds).
    pub setup_open: bool,
    /// Setup's one line while folded: the meeting point in force.
    pub setup_summary: Option<String>,
    /// **Connected to this desktop before**: unanswered connections the desktop
    /// is not connected to now (`device_authorizations::earlier`). Listed, never
    /// counted. Empty off the desktop.
    pub earlier: Vec<RequestRow>,
    /// Is that list unfolded? Folded until the person presses it.
    pub earlier_open: bool,
}

/// Which part of the list a known row sits in (`REFERENCE-CONNECTIONS-UI` §3).
/// Never inferred from an address or timing: *this device* is only what the
/// app knows for certain, and a *person* is only a name somebody gave (§2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowGroup {
    /// The desktop app's own peer, seen from its own window.
    ThisDevice,
    /// Named by the person: a **known peer**. Rows with the same name are one
    /// person's. (Shown as *Known peers*, not *People*: a name says you know the
    /// peer, not that it is a person — operator, 11-30 (i).)
    Person(String),
    /// Met, and not named yet.
    NotNamed,
}

/// One Requests row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRow {
    /// The key the desktop reports the connection under; what Ignore records.
    pub key: String,
    /// The native peer it connected to: the peer *Give full access* writes the grant on.
    pub host: String,
    /// Its peer id, once the desktop's session record has been read. Until then
    /// the row cannot be named or shared with, and says it is checking.
    pub remote_pid: Option<String>,
    /// §2's label: kind and a short id. Never the full key.
    pub label: String,
}

/// ⭐ **Name it first** (`REFERENCE-CONNECTIONS-UI` §10 Q7, step 1): the
/// question asked before the first share to a peer nobody has named, and the
/// form behind every row's *Name…*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameForm {
    pub peer: String,
    /// The short id, to compare with what the other screen shows.
    pub short: String,
    /// The name it has now, if any, as the field's starting value.
    pub current: String,
    /// Asked on the way to a share: naming is then required, and the next step
    /// is the share.
    pub then_share: bool,
    /// The last press was refused because the name was empty.
    pub refused: bool,
}

/// A *Give full access* press (operator 12-15), by the peer it was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FullAccess {
    Giving(String),
    Given(String),
    Taking(String),
    Taken(String),
    Failed(String, String),
}

/// The step after naming a peer to share with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareNext {
    pub peer: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct BoundPeerInfo {
    /// Full peer-id of this window's bound peer — the peer outbound
    /// connections are made *from* (`Action::ConnectPeer`). Not just
    /// `short_pid`, which is display-truncated.
    pub peer_id: String,
    pub kind: PeerDisplay,
}

#[derive(Debug, Clone)]
pub struct BackendPeer {
    pub peer_id: String,
    pub display: String,
    /// Connect targets, with browser-side rewriting applied (loopback /
    /// wildcard hosts substituted with the page's hostname).
    pub connect_addresses: Vec<String>,
}

/// A remembered peer — one row in the "Known Peers" section. Reconnect
/// dials [`addr`](Self::addr) (empty for legacy pre-enrichment entries → no
/// reconnect button, just presence).
#[derive(Debug, Clone)]
pub struct KnownPeer {
    pub remote_pid: String,
    pub display: String,
    /// Saved reconnect address; empty for legacy entries.
    pub addr: String,
    /// Display status in the one §4c vocabulary — the KERNEL liveness read-model
    /// ([`crate::adapters::connectivity::peer_liveness`], the reactive `system/peer/status` surface)
    /// resolved against the app-owned dialing transient. This is what fixes the
    /// stale-"Connected" lie: a real mid-session drop the old mirror missed now
    /// surfaces as Offline/Reconnecting.
    pub status: crate::adapters::connectivity::peer_liveness::ConnDisplay,
    /// Whether "Forget" means anything for this row.
    ///
    /// `true` for a remembered-registry row — Forget drops the entry and the row
    /// goes away. `false` for a row derived from live peer metadata (the
    /// auto-provisioned system backend), where there is no registry entry to
    /// drop: Forget would remove nothing, the row would stay, and the button
    /// would be a visible no-op. A dead button is the same disease as the silent
    /// Connect, so the renderer omits it rather than offering it.
    pub forgettable: bool,
    /// The desktop app's own peer (B): native, so **no WebRTC** — it is
    /// reached at its address and nowhere else. Said on the row, because the
    /// operator could not tell (11-30 (f)), and a WebRTC-shaped failure to
    /// reach it would otherwise read as a fault.
    pub by_address_only: bool,
    /// The name the person gave it, if any.
    pub name: Option<String>,
    /// Where on the list it sits.
    pub group: RowGroup,
    /// Connected to this desktop with nothing shared with it (§5's words).
    pub sees_nothing: bool,
    /// ⭐ **The managed peer (B) this peer has connected to**, by B's own session records, so
    /// *Give full access* is offered on its row and not only on a Request (operator 12-15 (b): a
    /// browser already on the list, reached or named, had no button anywhere). `None` when it has
    /// never connected to a peer this app manages.
    pub full_access_host: Option<String>,
    /// ⭐ **B says it gave this peer full access** (its marker, read with the rows): the row says so
    /// and offers *Take back* instead of *Give* (AUDIT-2026-12-17-a).
    pub full_access_held: bool,
    /// The native peer serves a terminal now, by its own settings record: what the hint may promise
    /// (`AP83`: the button said *the terminal* on a peer that served none, 12-17).
    pub full_access_terminal: bool,
}

/// One row of the connector registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorRow {
    pub node_peer_id: String,
    /// Display-truncated id, matching every other peer row in this window.
    pub short_pid: String,
    pub node_addr: String,
    pub label: String,
    /// Is this the node provisioning will use? At most one row is selected —
    /// the selection is a single entity, not a per-row flag, so "exactly one"
    /// cannot drift.
    pub selected: bool,
    /// Where this row came from, which decides what may be done to it.
    pub source: ConnectorSource,
}

/// Where a listed node came from.
///
/// The distinction exists because **the node a session rendezvous through is
/// not always a row in the registry**: provisioning resolves URL query >
/// selected connector > build knob, and only the middle one writes anything
/// durable. So a browser that arrived by the link this desktop serves — the
/// ordinary case, and the whole point of the served URL — had a working
/// establisher, a working Meet, and a list that said *"no rendezvous nodes
/// yet"* directly underneath. A working feature beside an empty list of the
/// thing it supposedly requires reads as a bug in whichever half you look at
/// second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorSource {
    /// A durable row the user added. Selectable, removable.
    Registry,
    /// Synthesized from the provisioning in force ([`crate::adapters::connectivity::connectors::node_in_force`]).
    ///
    /// Rendered, and deliberately offered **no** Use or Remove: there is no
    /// stored row to reselect or delete, so both buttons would be visible
    /// no-ops — the dead-button disease this window has fixed twice. `Check`
    /// stays, because asking a node what it serves is a question about the node
    /// and not about the row.
    Session,
}

/// The Meet section: the form's preconditions plus whatever search is running.
#[derive(Debug, Clone, Default)]
pub struct MeetPanel {
    /// Is a connector selected to meet through? Without one the form has
    /// nowhere to go, and saying so beats a button that fails.
    pub has_connector: bool,
    /// Display id of the node a meet would use.
    pub node_short: String,
    /// The search in progress or just finished — `None` before the first press.
    pub status: Option<MeetStatusRow>,
    /// A refusal from the last Meet press (an input the mode won't take, no
    /// connector). Its own slot rather than the connector notice: a message
    /// about the meet form belongs in the meet card, next to the button that
    /// caused it.
    pub notice: Option<ConnectorNotice>,
}

/// A running (or settled) meet, flattened for the renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetStatusRow {
    /// The upstream mode tag (`tag` / `secret` / `lobby`) — the renderer maps it
    /// to a **localized** word rather than showing the protocol's English one.
    pub mode_name: String,
    /// The user's input, already safe to display: empty for a `secret` (never
    /// echoed) and for `lobby` (its input belongs to the node).
    pub mode_input: String,
    /// `true` while still searching; the renderer shows progress rather than a
    /// result.
    pub searching: bool,
    /// Set when the meet stopped early, with the reason.
    pub error: Option<String>,
    /// How much longer the search will run, already reduced to the coarse shape
    /// a person is shown. Coarse on purpose — see [`TimeLeft`].
    pub time_left: TimeLeft,
    pub found: Vec<MeetFoundRow>,
}

/// How long a running search has left, at the granularity it is **spoken** in.
///
/// Coarse, and that is the feature. The surface this replaced rendered the raw
/// poll counter — a number climbing toward 60 with no stated meaning — and it
/// was reported, in those words, as stressful to watch. A person waiting for a
/// friend to press a button needs to know *roughly how long this goes on for*,
/// which is a sentence, not a gauge.
///
/// Two consequences of being coarse, both deliberate: the phrase changes at most
/// once a minute, so it does not flicker and it does not need its own repaint
/// (`MeetSession::pump` marks the window on every poll, which is far finer); and
/// a renderer cannot accidentally reintroduce a live-ticking number, because the
/// seconds never reach it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeLeft {
    /// Roughly this many minutes — never `0`, which is [`Self::UnderAMinute`].
    Minutes(u64),
    /// Under a minute. Said as a phrase rather than a number: a countdown from
    /// 59 is the shape being removed.
    UnderAMinute,
    /// Not searching. Distinct from "no time left" — a settled meet has an
    /// outcome to report and no clock to show at all.
    NotSearching,
}

impl TimeLeft {
    /// Round to the nearest minute, with anything under a minute said in words.
    ///
    /// Nearest rather than ceiling: at 90 s "about 2 min" is the honest word and
    /// ceiling would say it at 61 s too.
    pub fn from_remaining_ms(remaining_ms: u64, searching: bool) -> Self {
        if !searching {
            return Self::NotSearching;
        }
        if remaining_ms < 60_000 {
            return Self::UnderAMinute;
        }
        Self::Minutes((remaining_ms + 30_000) / 60_000)
    }
}

/// One peer a meet turned up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetFoundRow {
    pub peer_id: String,
    pub short_pid: String,
    /// Did the message carrying this id verify against its claimed signer? An
    /// unverified id is not a lie we can detect at rendezvous — it is checked at
    /// the handshake — but the user should see which is which.
    pub verified: bool,
    /// Already in the remembered-peer registry, so `Remember` would be a
    /// visible no-op and the renderer omits it.
    pub remembered: bool,
}

/// Outcome of a `Check` (`advertise()`) press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorNotice {
    pub text: String,
    pub is_error: bool,
}

#[cfg(test)]
mod time_left_tests {
    use super::TimeLeft;

    /// The three outcomes stay apart, and **`NotSearching` is not a zero**: a
    /// settled meet has a result to report and no clock at all, which is a
    /// different sentence from "it is nearly over".
    #[test]
    fn a_settled_meet_has_no_clock_rather_than_a_clock_at_zero() {
        assert_eq!(TimeLeft::from_remaining_ms(0, false), TimeLeft::NotSearching);
        assert_eq!(
            TimeLeft::from_remaining_ms(90_000, false),
            TimeLeft::NotSearching,
            "a stopped search does not resume being a countdown because the clock says so"
        );
        assert_eq!(TimeLeft::from_remaining_ms(0, true), TimeLeft::UnderAMinute);
    }

    /// Rounding is to the **nearest** minute, and nothing under a minute is ever
    /// said as a number — a countdown through 59, 58, 57 is the exact shape this
    /// type exists to remove.
    #[test]
    fn the_phrase_is_coarse_and_never_counts_seconds() {
        assert_eq!(TimeLeft::from_remaining_ms(120_000, true), TimeLeft::Minutes(2));
        assert_eq!(TimeLeft::from_remaining_ms(119_000, true), TimeLeft::Minutes(2));
        assert_eq!(TimeLeft::from_remaining_ms(90_000, true), TimeLeft::Minutes(2));
        assert_eq!(
            TimeLeft::from_remaining_ms(61_000, true),
            TimeLeft::Minutes(1),
            "ceiling would say 'about 2 min' with 61 seconds to go"
        );
        assert_eq!(TimeLeft::from_remaining_ms(60_000, true), TimeLeft::Minutes(1));
        for ms in [59_999u64, 30_000, 1_000, 1] {
            assert_eq!(
                TimeLeft::from_remaining_ms(ms, true),
                TimeLeft::UnderAMinute,
                "{ms}ms must be a phrase, not a number"
            );
        }
    }

    /// A whole window, sampled: the phrase only ever moves **downward**, so the
    /// line can never read as time being added back.
    #[test]
    fn the_phrase_never_goes_back_up() {
        let mut last = u64::MAX;
        let mut ms = crate::adapters::connectivity::rendezvous::SEARCH_WINDOW.as_millis() as u64;
        while ms > 0 {
            if let TimeLeft::Minutes(n) = TimeLeft::from_remaining_ms(ms, true) {
                assert!(n <= last, "{n} min at {ms}ms follows {last} min");
                assert!(n > 0, "a zero-minute reading must be the under-a-minute phrase");
                last = n;
            }
            ms = ms.saturating_sub(937); // a prime-ish step, so no boundary is skipped by luck
        }
    }
}
