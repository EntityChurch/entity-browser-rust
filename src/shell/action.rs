//! Actions — the Controller in MVC.
//!
//! The DOM renderer produces `Action` values. The app processes
//! them to mutate state.

use crate::shell::windowing::window::WindowId;

/// Actions produced by renderers.
#[derive(Debug, Clone)]
pub enum Action {
    // -- Window management --
    /// Spawn a new window of the given type name, optionally bound to a specific
    /// peer, optionally **aimed at an address**.
    ///
    /// The three fields are three different facts and the middle one used to do
    /// two jobs. `peer_id` is the store the window READS; `target` is the subject
    /// it is looking at, and they are usually different peers —
    /// `views/registry_browser/output.rs:open_target` narrates the shipped bug
    /// that came of conflating them. `target: None` is the ordinary open (the
    /// command palette, a taskbar button): nothing was named, so nothing is
    /// aimed, and a window that invented a subject here would be `app_source`'s
    /// guess (AP54) with a new door.
    ///
    /// See [`crate::domain::open_target`] for which viewer an address routes to, and
    /// [`crate::shell::windowing::window::WindowView::aim`] for what a viewer does with one.
    SpawnWindow {
        type_name: &'static str,
        peer_id: Option<String>,
        target: Option<crate::base::entity_ref::EntityRef>,
    },
    /// Close a specific window instance.
    CloseWindow(WindowId),
    /// Show an open window of this type, or open one on the primary peer.
    OpenWindow { type_name: &'static str },
    /// Open the Entity Tree (the open one, or a new one on the primary peer)
    /// with `path` selected — "where is this in the tree?" from any window
    /// that lists entities under another name (the File Manager's files).
    RevealInEntityTree { path: String },
    /// ⭐ **The notification centre** (toolset model §6b) — the person's acts on one record, by its address
    /// (`base::notice_record`), from the drop-down or the Notifications window. App-level: the record is the
    /// system peer's, and the drop-down is no window.
    /// Go to the place it is about (§6 item 6), and clear it — opening a notification is done with it, as on every
    /// phone and desktop.
    NoticeOpen { kind: String, key: String },
    /// *Clear*: the notification is gone (operator 12-19 (f): one act, never *dismiss* then *delete*).
    NoticeClear { kind: String, key: String },
    /// *Clear all*, from the drop-down or the Notifications window.
    NoticesClearAll,
    /// Every record is seen: the drop-down was opened.
    NoticesAllSeen,
    /// The bell's mode, by its key (`BellMode::key`), from the drop-down's switch (Settings writes it itself).
    SetNoticeBell(String),
    /// *Pop-ups* on or off, from the drop-down's switch (Settings writes it itself).
    SetNoticePopups(bool),
    /// Bring a window into view: restore any OTHER maximized window and scroll
    /// this one's section into view. Changes no tree state.
    ShowWindow(WindowId),
    /// **Alt+] / Alt+[** (`crate::shell::keyboard`): show the next (or the
    /// previous) window in the taskbar's order, wrapping, starting from the
    /// window that holds focus. In a slot layout only windows already on a desk
    /// are stepped through, so a key press never rearranges a saved layout.
    StepWindow { forward: bool },
    /// Maximize a window into the full-screen surface, or restore it if it is
    /// already the maximized one (reframe §4-B Surfaces, one-deep).
    ToggleMaximizeWindow(WindowId),
    /// Remember a height for this window's size key (`None` forgets it, so the
    /// window goes back to its default). Changes no window state and marks
    /// nothing dirty — see `crate::shell::windowing::window_size`.
    SetWindowSize(WindowId, Option<crate::shell::windowing::window_size::SizePref>),
    /// Remember a WIDTH for this window's size key — the scrolling row's axis
    /// (`None` forgets it, so the window goes back to the layout's own width).
    /// Twin of [`Action::SetWindowSize`], and separate because the two axes are
    /// remembered and forgotten independently: a person who dragged a height in
    /// the column has not said anything about the width.
    SetWindowWidth(WindowId, Option<u32>),
    /// Choose the tiled mode's named arrangement (`crate::shell::windowing::tiling`).
    ///
    /// An **app-tier** action and not a Settings-window one, because the
    /// taskbar's arrangement button is the fast path and there is usually no
    /// Settings window open when it is pressed. Both surfaces write the same
    /// stored value, so whichever you used last is what the other one shows.
    SetTilePreset(crate::shell::windowing::tiling::TilePreset),
    /// **Reset window layout** (`B-44`): one home desk, undivided, nothing
    /// maximized — and **nothing closed**; every open window is placed again by
    /// the ordinary rule. App-tier because the layout is the renderer's working
    /// copy and the app's record (`crate::shell::windowing::window_layout`), and
    /// Settings, which offers it, owns neither.
    ResetWindowLayout,

    // -- Per-window actions (targeted by window ID) --
    /// Navigate to a tree path in a specific window.
    Navigate(WindowId, String),
    /// Go up one level in a specific window.
    NavigateUp(WindowId),
    /// Toggle the expanded state of a tree group at `path` in the
    /// Entity Tree window. Panel-local action (Stage A).
    EntityTreeToggleExpand(WindowId, String),
    /// Set a consumer panel's selection source (wire form: `none` /
    /// `app` / `panel:{id}`). Panel-local; persists in window state.
    SetSelectionSource(WindowId, String),

    // -- Peer operations (async, handled by app with runtime) --
    /// Connect to a remote peer at a WebSocket address. `peer_id` is the
    /// originating window's bound local peer — the outbound connection is
    /// established from *that* peer's SDK (and the post-connect type fetch
    /// routes through it), not the primary's. A Peer-scoped window can be
    /// bound to a non-primary peer, so defaulting to primary here was a
    /// reachable peer-scoping bug (AP2 / D15).
    /// `expect`: the peer a **Reconnect** was pressed on; `None` for a typed
    /// Connect. See `connect_attempt::DialPlan` for why the two differ.
    ConnectPeer { peer_id: String, addr: String, expect: Option<String> },
    /// Try to reach a peer that has no address (met, then WebRTC) for two
    /// minutes — *Reconnect* on a row or a chat with no address to dial
    /// (`reach_window`, B-272). `local` is the peer that does the reaching.
    /// `fresh`: the row is connected and the person asked for a new link —
    /// the pooled one is evicted first, so the reach is a real one
    /// (operator 12-19: *"there's no reconnect button when they're connected"*).
    ReachPeer { local: String, remote: String, fresh: bool },
    /// Forget a remembered connection — drop its known-devices row so a stale /
    /// dead backend stops cluttering the list. `remote_pid` is the entry to
    /// remove from the connections registry (+ its health mirror).
    ForgetConnection { remote_pid: String },
    /// Execute a handler operation. `peer_id` is the originating
    /// window's bound local peer — the op routes against *that* peer's
    /// SDK, not the primary's (a console can be bound to a non-primary
    /// backend peer via the command palette). For a genuinely-remote
    /// target the producer rewrites `handler_uri` to
    /// `entity://{remote}/...` and it resolves through `peer_id`'s
    /// connection pool; a bare URI (e.g. "system/tree") runs against
    /// `peer_id`'s own tree.
    /// params: optional entity to send as handler params (defaults to system/empty).
    Execute {
        peer_id: String,
        handler_uri: String,
        operation: String,
        resource: Option<String>,
        params: Option<entity_entity::Entity>,
    },
    /// Pull the file a File Transfer row points at, whatever kind of peer is
    /// serving it, and materialize it onto this device.
    ///
    /// The [`PullPlan`] is decided in `views::file_transfer::model` — the DOM
    /// carries it verbatim and knows nothing about how the far side stores
    /// files. That split is the whole point: a native peer serves a real
    /// directory through `host/filesystem`, a browser serves what its user offered
    /// through `system/content` + a manifest, and the *window* must not grow a
    /// "which kind of peer is this?" branch.
    PullFile {
        /// Dispatch origin (the bound local peer).
        peer_id: String,
        /// The peer serving the file.
        target: String,
        plan: PullPlan,
        /// Keep the pulled bytes in My files (`crate::domain::files::user_files`) instead of
        /// handing them to the browser as a download.
        keep: bool,
    },
    /// Push a file from *this* device up to a (typically remote) peer's
    /// writable share via `host/filesystem:write`. The browser file picker
    /// supplies `bytes` + `filename`; the handler chunks the bytes and
    /// writes the file to the peer's disk. `peer_id` is the dispatch
    /// origin; `handler_uri` the remote `entity://{target}/host/filesystem`;
    /// `path` the destination (`host/filesystem/shared/{filename}`).
    UploadFile {
        peer_id: String,
        handler_uri: String,
        path: String,
        bytes: Vec<u8>,
        /// The File Transfer window that initiated the upload — so a verified
        /// success can re-list its share (S5 write-refresh): the app enqueues a
        /// `ft_refresh` WindowEvent for this window once the write lands. The
        /// user never manually refreshes a change the app just caused.
        window_id: crate::shell::windowing::window::WindowId,
    },
    /// Offer a file **from** this device: chunk it, ingest it into this peer's
    /// own `system/content`, and publish a manifest so any peer that lists our
    /// offers can pull it (`crate::domain::files::file_offer`).
    ///
    /// Deliberately **untargeted**, and that is the difference from
    /// [`UploadFile`](Action::UploadFile). An upload pushes bytes into one
    /// peer's writable share and needs a write grant there; an offer publishes
    /// on *our* side and needs nothing from anyone — whoever we are willing to
    /// be read by can fetch it. It is also the only "send" a browser↔browser
    /// pair has, since neither end mounts a `host/filesystem` share.
    OfferFile {
        /// The local peer that will serve it — the id a counterpart pulls from.
        peer_id: String,
        filename: String,
        bytes: Vec<u8>,
    },
    /// Stop listing one of our own offers (remove its manifest). The bytes stay
    /// fetchable by content id to anyone who already has it — see
    /// [`crate::domain::files::file_offer::withdraw_offer`], which is why this is worded as
    /// "stop offering" everywhere and never as "delete".
    WithdrawOffer {
        peer_id: String,
        /// Hex of the blob hash — the manifest's path segment.
        offer_id: String,
        /// Only so the result line can name the file rather than a hash.
        filename: String,
    },
    /// Save one of our own offers to this device as a browser download — the
    /// way a file an app handed the host (`x-file`) leaves a phone. The bytes
    /// are read from our own `system/content` ([`crate::domain::files::file_offer::read_own_offer`]),
    /// so no peer and no connection is involved.
    SaveOwnOffer {
        peer_id: String,
        /// Hex of the blob hash — the manifest's path segment.
        offer_id: String,
        /// The download's file name.
        filename: String,
    },
    /// Save a privately kept file to this device — an app's (`crate::domain::files::kept_files`)
    /// or one of My files (`crate::domain::files::user_files`).
    SaveKeptFile {
        peer_id: String,
        /// Hex of the blob hash — the kept file's path segment.
        file_id: String,
        filename: String,
        /// Which private store holds the bytes.
        store: crate::domain::files::user_files::PrivateStore,
    },
    /// Share a privately kept file: offer it to peers. The ONLY way a private
    /// file becomes an offer (field report 2026-09-14: keeping one used to offer
    /// it).
    OfferKeptFile {
        peer_id: String,
        file_id: String,
        filename: String,
        store: crate::domain::files::user_files::PrivateStore,
    },

    /// Run an L1 query via the typed `ctx.query()` helper
    /// (SDK-OPERATIONS §5.1). Carries the prebuilt
    /// `system/query/expression` entity from the calling window.
    /// `peer_id` is the originating window's bound peer (see
    /// [`Action::Execute`] re: non-primary binding).
    Query {
        peer_id: String,
        expression: entity_entity::Entity,
    },
    /// Run an L1 count via the typed `ctx.count()` helper
    /// (SDK-EXTENSION-OPERATIONS §6, `count` op). Same expression shape
    /// as [`Action::Query`]; `peer_id` likewise the bound window peer.
    Count {
        peer_id: String,
        expression: entity_entity::Entity,
    },

    // -- Generic window event (system routes by ID, window interprets) --
    /// Window-specific event. The system routes by window_id, the window's
    /// handle_action interprets the event name and value to update its state.
    WindowEvent {
        window_id: WindowId,
        event: String,
        value: String,
    },

    // -- Content Site (Site Mode) --
    /// Navigate a Content Site window to a link target. `target` is a
    /// raw entity-native link string as written in markdown / a nav
    /// entry (`./about`, `site:id/page`, `entity://peer/...`); the
    /// window's model classifies + resolves it. External links never
    /// reach here — the renderer leaves those as real anchors.
    SiteNavigate { window_id: WindowId, target: String },

    /// Navigate the Site Mode **overlay** (the app-level surface, not a
    /// window) to a link target. Same target grammar as [`SiteNavigate`];
    /// dispatched by the overlay's nav/menu and in-page links. External
    /// links never reach here.
    SiteOverlayNavigate { target: String },

    /// **A page link that names an address, not a page** (`B-472`,
    /// `content_site::page_link`): `entity+ref://…`, or this app's own
    /// `{base}/?open=…` form. The click only spots it; the app decides with the
    /// origin registry in hand — navigate the surface, open the window in
    /// front, hand it to the browser, or say why not. `window_id` is the
    /// Site Browser window that was clicked; `None` is the overlay.
    FollowPageLink { window_id: Option<WindowId>, href: String },

    /// Go back to the previous location in a Content Site **window**'s
    /// in-session navigation history (the back affordance). No-op at the
    /// start of history.
    SiteBack { window_id: WindowId },

    /// Open a site from a site-aware window's directory rail at its root
    /// page. `peer` empty = an owned site on the window's bound peer; a
    /// non-empty `peer` = a cached foreign site (resolved from my store).
    SiteOpen { window_id: WindowId, peer: String, site: String },

    /// Toggle the bookmark flag for a site in a site-aware window's
    /// directory (owned or cached). `peer` empty = owned/bound peer.
    SiteBookmarkToggle { window_id: WindowId, peer: String, site: String },

    /// Toggle "keep offline" (full page caching, O3) for a cached site in a
    /// site-aware window's directory. `peer` empty = owned/bound peer.
    SiteKeepToggle { window_id: WindowId, peer: String, site: String },

    /// Set the directory rail's view filter (My / All / External) in a
    /// site-aware window. `filter` is a `RailFilter` wire token. Session-only.
    SiteRailFilter { window_id: WindowId, filter: String },

    /// Go back in the Site Mode **overlay**'s navigation history.
    SiteOverlayBack,

    /// Toggle the Site Mode overlay (`#site-layer`) on/off — flips the
    /// container between the content-site overlay and the entity-browser
    /// chrome. Dispatched by the always-on status-bar toggle button.
    /// Pure app-surface switch; no peer/window scope.
    ToggleSiteMode,

    // -- Peer lifecycle --
    /// Create a new local peer in a specific host/persistence mode —
    /// the single create path (the older mode-less `CreatePeer` was
    /// removed; it was an unproduced dead twin of `Frontend`).
    /// `Frontend` = hosted on the primary SDK; `BackendMemory` /
    /// `BackendOpfs` lazy-spawn a dedicated Worker SDK.
    CreatePeerWithMode {
        label: Option<String>,
        mode: crate::base::peer_mode::PeerMode,
    },
    /// Create a backend peer via Tauri IPC (native peer in Tauri process).
    CreateBackendPeer { label: Option<String> },
    /// Start a stopped backend peer (boot Peer + WS listener).
    StartBackendPeer(String),
    /// Stop a running backend peer (keep persisted identity).
    StopBackendPeer(String),
    /// Delete a local peer by ID (cannot delete the default peer).
    /// Works for both WASM and backend peers.
    DeletePeer(String),
    /// Update a peer's metadata label. `peer_id` is resolved via
    /// the multi-SDK router, so backend peers rename through their
    /// own worker SDK. Empty `label` clears it.
    RenamePeer { peer_id: String, label: Option<String> },

    /// Clear the shared event log.
    ClearEventLog,

    // -- Chat actions (app/chat window) --
    /// User sent a chat message (Enter in the compose box). `body` is the raw
    /// composed text; the Chat window authors it into the tree.
    ChatSend { window_id: WindowId, body: String },
    /// User picked a connected peer to start a 1:1 chat with. The Chat window
    /// binds the well-known 1:1 conversation with `peer_id`, subscribes to their
    /// message log, and starts delivery.
    ChatStartWith { window_id: WindowId, peer_id: String },
    /// User left the bound conversation: the window returns to the default
    /// single-peer scratch and offers the start-a-chat picker again.
    ///
    /// This exists because **binding was one-way**. The picker renders only
    /// while unbound, so the first peer you chatted with was the only peer that
    /// window could ever talk to — the escape was to open another Chat window,
    /// which is how it was reported. Leaving is not a disconnection: it drops
    /// the delivery pipeline and the maintain intent (the release sweep sees
    /// `maintained_remotes` go empty and releases with reason `idle`, which
    /// leaves the connection up), and it deletes nothing — the messages stay in
    /// the tree and re-binding the same peer shows them again.
    ChatLeave { window_id: WindowId },
    /// Share the bound conversation again, after the person took it back in
    /// Sharing (`B-193` R7) — the only road back, since opening the chat no
    /// longer re-grants it.
    ChatShareAgain { window_id: WindowId },

    // -- The command palette (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §4b) --
    /// Run a line the person chose in the palette, through the palette's own `ShellModel`: the same registry
    /// and dispatcher as a Shell window's line. Consent was asked in the palette, by the effect class.
    PaletteRun { line: String },
    /// The palette opened: read its peer's composition (`composition::Bindings`) and hand the binding paths back,
    /// so an entry whose handler that peer lacks is marked (§4b). Never a refusal: the need is the addressed peer's.
    PaletteOpened,
    /// ⭐ **Open in Shell** (operator 12-21): show the session the palette runs in, with every line run there and
    /// its history — the Shell window showing it, or a new Shell, which takes it. `line`, when given, waits at its
    /// prompt: a palette line that runs only in a Shell.
    OpenInShell { line: Option<String> },

    // -- Shell actions (entity-shell window) --
    /// User pressed Enter in the shell prompt. `line` is the raw input.
    ShellSubmit { window_id: WindowId, line: String },
    /// Up arrow — recall the previous history entry into the input.
    /// `current` carries the live input value so we can save the
    /// in-progress draft before starting a history walk (and restore
    /// it on ArrowDown past the bottom). The shell window is the only
    /// consumer; other windows ignore.
    ShellHistoryPrev { window_id: WindowId, current: String },
    /// Down arrow — recall the next history entry (or restore draft).
    ShellHistoryNext { window_id: WindowId, current: String },
    /// Tab key — request completion against the current input.
    ShellTabComplete { window_id: WindowId, partial: String },
    /// Ctrl-L (or `clear` verb) — wipe scrollback for this shell.
    ShellClear(WindowId),
    /// Install a `tail <prefix>` subscription on a shell window. The
    /// model can't reach the WindowWatch directly so it routes the
    /// install request through this action — the controller installs
    /// the subscription on `self.watch` with a callback that writes
    /// scrollback rows on each change event.
    ShellTail { window_id: WindowId, prefix: String },
}

/// How to fetch one file from a transfer target — the **only** place the two
/// kinds of serving peer differ, decided once in the File Transfer model.
///
/// A native peer mounts a real directory and serves it through `host/filesystem`;
/// a browser peer has no filesystem to mount and serves what its user *offered*
/// through `system/content` (hash-addressed, chunked) plus a manifest that gives
/// the hash a filename. Same list, same rows, same Pull button — different
/// answer from the peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullPlan {
    /// A file in the target's `host/filesystem` share: `read` at this tree path.
    Share { path: String, filename: String },
    /// A file the target **offered**: walk the blob's closure over
    /// `system/content:get` (`crate::domain::files::file_offer::pull_offer`).
    Offer { blob_hex: String, filename: String },
}

impl PullPlan {
    /// The name to save the pulled bytes under.
    pub fn filename(&self) -> &str {
        match self {
            PullPlan::Share { filename, .. } | PullPlan::Offer { filename, .. } => filename,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_variants_constructible() {
        let _ = Action::SpawnWindow { type_name: "Entity Tree", peer_id: None, target: None };
        let _ = Action::CloseWindow(1);
        let _ = Action::Navigate(1, "docs/test".into());
        let _ = Action::NavigateUp(1);
    }
}
