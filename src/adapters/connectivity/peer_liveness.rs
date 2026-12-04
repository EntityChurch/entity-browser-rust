//! Peer liveness — the subscribed connection-liveness facet of the unified
//! Peer read-model (Piece A of `DESIGN-CONNECTIVITY-UX-2026-08-09`; P2/§F2 of
//! `DESIGN-BROWSER-CONNECTIVITY-WEBRTC-AND-LIVENESS`).
//!
//! Projects the **kernel-owned** reactive liveness surface —
//! `system/peer/status/{remote_hex}` (EXTENSION-NETWORK Amendment 12 §A3): the
//! 3-state `connected` / `suspect` / `disconnected` + a transition `reason` —
//! into an app read-model. This replaced the event-sourced connection-health
//! mirror (now deleted): instead of the app *writing* the liveness it guesses
//! from connect attempts, it **subscribes** the liveness the kernel already
//! observes — including the reactive keepalive-miss disconnect the app never
//! saw. No mirror, no write path (the substrate rule: subscribe, don't poll; no
//! fourth parallel store — AP12 / D1 / D8).
//!
//! **Join key.** The status entity *body* carries the remote's Base58 `peer_id`
//! ([`PeerStatusData::peer_id`], distinct from the hex path segment), so this
//! read-model keys by the same Base58 `remote_pid` as the [`crate::adapters::connectivity::connections`]
//! registry — a direct join for the unified `Peer` object later.
//!
//! **Worker-arm rule.** A caller MUST `watch_prefix(peer_status_prefix(vantage))`
//! for each vantage it reads, or the Worker-arm cache mirror is unseeded and the
//! read is empty (same cache-seeding rule as every other subscribed surface).

use entity_entity::Entity;
use entity_peer::peer_status::{
    PeerStatusData, PEER_STATUS_CONNECTED, PEER_STATUS_DISCONNECTED, PEER_STATUS_SUSPECT,
    TYPE_PEER_STATUS,
};

use crate::adapters::entity::peers::Peers;

/// The 3-state kernel liveness, projected (plus `Unknown` for "no status entity
/// yet"). The app's old `Connecting` (dial-in-progress) is **not** a kernel
/// state — it is a local, in-flight fact the connect action owns, layered on top
/// at render time, never mirrored here. Calm display vocabulary
/// (`DESIGN-CONNECTIVITY-UX §4c`) lives in [`PeerLiveness::label`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveStatus {
    /// No `system/peer/status` entity for this remote yet.
    #[default]
    Unknown,
    Connected,
    /// Transient failure — renders "Reconnecting…", never red (§4c).
    Suspect,
    Disconnected,
}

impl LiveStatus {
    fn from_kernel(status: &str) -> Self {
        match status {
            PEER_STATUS_CONNECTED => LiveStatus::Connected,
            PEER_STATUS_SUSPECT => LiveStatus::Suspect,
            PEER_STATUS_DISCONNECTED => LiveStatus::Disconnected,
            // MUST-ignore-unknown: a forward-compat status value we don't know
            // reads as Unknown rather than crashing the projection.
            _ => LiveStatus::Unknown,
        }
    }

    /// Whether the connection is live enough to dispatch over right now.
    pub fn is_connected(self) -> bool {
        matches!(self, LiveStatus::Connected)
    }

    /// Rank for merging the same remote seen from multiple local vantages —
    /// the most-alive view wins.
    fn rank(self) -> u8 {
        match self {
            LiveStatus::Connected => 3,
            LiveStatus::Suspect => 2,
            LiveStatus::Disconnected => 1,
            LiveStatus::Unknown => 0,
        }
    }
}

/// One remote peer's liveness, projected from its kernel status entity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PeerLiveness {
    /// Remote Base58 `peer_id` (from the entity body) — the join key.
    pub remote_pid: String,
    pub status: LiveStatus,
    /// Kernel transition reason (`keepalive-miss`, `transport-error`,
    /// `retry-exhausted`, …). Present on a demotion, absent on `connected`.
    pub reason: Option<String>,
    /// ms since epoch, last message received — a snapshot taken at a transition
    /// write, never a cadence refresh.
    pub last_seen: Option<u64>,
    /// ms since epoch the current failure episode began; absent ⇒ not failing.
    pub failing_since: Option<u64>,
    /// ms since epoch the kernel wrote this `connected`; absent on older writers.
    pub connected_at: Option<u64>,
}

impl PeerLiveness {
    /// Decode a `system/peer/status` entity into a read-model row. `None` on a
    /// type / CBOR mismatch — a malformed entity is skipped, never a panic.
    pub fn from_status_entity(entity: &Entity) -> Option<Self> {
        let d = PeerStatusData::from_entity(entity).ok()?;
        Some(Self {
            remote_pid: d.peer_id,
            status: LiveStatus::from_kernel(&d.status),
            reason: d.reason,
            last_seen: d.last_seen,
            failing_since: d.failing_since,
            connected_at: d.connected_at,
        })
    }

    /// Calm, non-alarming display label (`DESIGN-CONNECTIVITY-UX §4c`). The
    /// failure reason is surfaced only on a real disconnect; colour / severity
    /// is the renderer's job (Piece C) — this is the vocabulary.
    pub fn label(&self) -> String {
        match self.status {
            LiveStatus::Connected => "Connected".to_string(),
            LiveStatus::Suspect => "Reconnecting…".to_string(),
            LiveStatus::Disconnected => match &self.reason {
                Some(r) => format!("Offline · {r}"),
                None => "Offline".to_string(),
            },
            LiveStatus::Unknown => "—".to_string(),
        }
    }
}

/// The fully-qualified tree prefix where `vantage_pid`'s view of remote-peer
/// liveness lives: `/{vantage}/system/peer/status/`. Watch this (per vantage)
/// to seed the Worker-arm cache and repaint on a kernel transition.
pub fn peer_status_prefix(vantage_pid: &str) -> String {
    format!("/{vantage_pid}/{TYPE_PEER_STATUS}/")
}

/// Subscribe `watch` to the kernel liveness surface for **every local vantage**
/// — the one call any surface that shows connection state owes, before it shows
/// any.
///
/// **Why this is a function and not a paragraph.** Forgetting it fails in the
/// worst available way: on the Worker arm (the default) a tree read hits a cache
/// mirror fed only for subscribed prefixes, so an unsubscribed reader gets
/// `Unknown` forever — it compiles, renders, and quietly shows a dash next to a
/// peer that is plainly working. The watch is also the *wake* signal, so without
/// it a surface keeps painting `Connected` through a real drop until something
/// unrelated dirties the frame. Neither symptom points at the missing
/// subscription. Three windows hand-rolled this loop before it became a call.
///
/// **Every vantage, not just "ours."** [`read_peer_liveness_all`] merges every
/// local peer's view and picks the most-alive one, so watching a subset makes
/// that read *silently partial* rather than merely narrow — a remote reachable
/// only through another local peer reads as unknown.
///
/// Call it once at window construction, alongside the window's own prefixes. It
/// does not cover peers created *later* — see the note on
/// [`read_peer_liveness_all`]'s callers; a window opened before a peer exists
/// will not see that peer's vantage until it is rebuilt. That is a standing
/// limitation of construction-time subscription, shared by every window here,
/// and not introduced by this helper.
pub fn watch_all_vantages(peers: &Peers, watch: &mut crate::adapters::entity::window_watch::WindowWatch) {
    for vantage in peers.peer_ids() {
        peers.watch_prefix(watch, &vantage, peer_status_prefix(&vantage));
    }
}

/// **A `connected` written before this page started is not a connection.**
///
/// `system/peer/status` is durable, and the kernel writes it only on a
/// transition — so after a reload it can still say `connected` about a pool that
/// died with the previous page, and nothing resets it at start (a gap the kernel
/// seat logged as a spec ambiguity, `SPEC-AMBIGUITIES` §3.13). Reading that row
/// as live was not only a wrong chip: `reach_keeper` skips a connected peer and
/// `connectors::reach_node` skips a connected node, so the recovery for exactly
/// that peer was switched off, which is part of why a long-running pair did not
/// come back after a reload (handoff 2026-09-15-a §4 H4).
///
/// So a `connected` row whose `connected_at` predates `page_started_ms` reads as
/// `Suspect` ("Reconnecting…"), with `reason` saying why. **Only for a vantage
/// that lives in this page** (`in_page`): a desktop backend peer is a separate
/// process that survives a WebView reload with its connections intact. A row
/// with no `connected_at` is left alone — absence is not evidence of age.
pub fn demote_if_from_before(mut row: PeerLiveness, in_page: bool, page_started_ms: f64) -> PeerLiveness {
    if in_page
        && row.status == LiveStatus::Connected
        && row.connected_at.is_some_and(|at| (at as f64) < page_started_ms)
    {
        row.status = LiveStatus::Suspect;
        row.reason = Some("from-before-reload".to_string()); // i18n-ignore — kernel-style reason token
    }
    row
}

/// When this page started, in ms since the epoch — `performance.timeOrigin`.
/// Native has no page, so nothing is from before it.
fn page_started_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.time_origin())
            .unwrap_or(0.0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}

/// Read `vantage_pid`'s view of every remote peer's liveness from the kernel
/// status surface. Rows sorted by `remote_pid`. Empty when nothing is connected
/// — or, in the Worker arm, when the prefix wasn't watched. A `connected` from
/// before this page started reads as `Suspect` ([`demote_if_from_before`]).
pub fn read_peer_liveness(peers: &Peers, vantage_pid: &str) -> Vec<PeerLiveness> {
    let in_page = peers.has_peer_context(vantage_pid);
    let started = page_started_ms();
    let prefix = peer_status_prefix(vantage_pid);
    let mut entries = peers.tree_listing(vantage_pid, &prefix);
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
        .into_iter()
        .filter_map(|entry| {
            // One level under the prefix — `{prefix}{remote_hex}`. Skip empties
            // / any deeper path (defensive; the surface never nests).
            let seg = entry.path.strip_prefix(&prefix)?;
            if seg.is_empty() || seg.contains('/') {
                return None;
            }
            let e = peers.get_entity(vantage_pid, &entry.path)?;
            PeerLiveness::from_status_entity(&e).map(|row| demote_if_from_before(row, in_page, started))
        })
        .collect()
}

/// Merge every LOCAL peer's view of remote liveness into one read-model, keyed
/// by `remote_pid` — the app's unified "is this peer live" answer regardless of
/// which local peer holds the connection. When a remote appears under more than
/// one vantage, the most-alive view wins (Connected > Suspect > Disconnected),
/// tie-broken by the freshest `last_seen`. Rows sorted by `remote_pid`.
///
/// Callers must have watched each vantage's [`peer_status_prefix`] — use
/// [`watch_all_vantages`], which is that rule as a call rather than as prose.
pub fn read_peer_liveness_all(peers: &Peers) -> Vec<PeerLiveness> {
    use std::collections::BTreeMap;
    let mut best: BTreeMap<String, PeerLiveness> = BTreeMap::new();
    for vantage in peers.peer_ids() {
        for row in read_peer_liveness(peers, &vantage) {
            match best.get(&row.remote_pid) {
                Some(existing) if !supersedes(&row, existing) => {}
                _ => {
                    best.insert(row.remote_pid.clone(), row);
                }
            }
        }
    }
    best.into_values().collect()
}

/// Does `candidate` represent a more-authoritative liveness than `current`?
fn supersedes(candidate: &PeerLiveness, current: &PeerLiveness) -> bool {
    match candidate.status.rank().cmp(&current.status.rank()) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => candidate.last_seen >= current.last_seen,
    }
}

/// Look up one remote's merged liveness, `Unknown` if it has no status entity.
pub fn liveness_of(peers: &Peers, remote_pid: &str) -> LiveStatus {
    read_peer_liveness_all(peers)
        .into_iter()
        .find(|r| r.remote_pid == remote_pid)
        .map(|r| r.status)
        .unwrap_or_default()
}

/// The one connection-status vocabulary every window renders (`§4c`) — the
/// kernel read-model's [`LiveStatus`] resolved against the **app-owned**
/// `dialing` transient the kernel does not model (a dial in progress, before
/// any `system/peer/status` exists). Native-safe (the DOM chip maps from it in
/// `dom/components.rs`); centralised here so Peer Connections and System
/// Overview cannot drift apart (the §4c "one shared vocabulary" rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnDisplay {
    /// No kernel status and not dialing — paired but no current signal.
    #[default]
    Unknown,
    /// A live kernel connection (`connected`).
    Connected,
    /// The app is actively dialing; the kernel has written no status yet. Its
    /// home is the in-memory dial marker (`crate::adapters::connectivity::dial_markers`) — the kernel
    /// has no dialing state (Amendment 12 ruling D).
    Dialing,
    /// Kernel `suspect` — a transient failure, auto-recovering (never red, §4c).
    Reconnecting,
    /// Kernel `disconnected` — the drop the old mirror used to miss.
    Offline,
}

/// The app-owned dial transient the kernel does not model — layered in only when
/// the kernel is silent (no `system/peer/status` yet). Its home is the in-memory
/// dial marker ([`crate::adapters::connectivity::dial_markers::DialMarkers`]); `peer_liveness` stays
/// independent of it — the caller supplies the hint at render time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialHint {
    /// No app dial state — defer entirely to the kernel.
    #[default]
    None,
    /// A dial is in progress (no handshake yet).
    Dialing,
    /// A dial was attempted and gave up without ever connecting (so the kernel
    /// wrote no status — this is the app's own "couldn't reach it" knowledge).
    Failed,
}

/// Resolve the kernel liveness against the app-owned dial transient into the one
/// display vocabulary. **The read-model is authoritative** — a real
/// `connected`/`suspect`/`disconnected` always wins, which is what fixes the
/// stale-"Connected" lie (`BUGLOG-2026-07-14`); the [`DialHint`] only speaks when
/// the kernel is silent (`Unknown` — no status entity yet, e.g. mid-dial or a
/// never-established peer).
pub fn conn_display(status: LiveStatus, hint: DialHint) -> ConnDisplay {
    match status {
        LiveStatus::Connected => ConnDisplay::Connected,
        LiveStatus::Suspect => ConnDisplay::Reconnecting,
        LiveStatus::Disconnected => ConnDisplay::Offline,
        LiveStatus::Unknown => match hint {
            DialHint::Dialing => ConnDisplay::Dialing,
            DialHint::Failed => ConnDisplay::Offline,
            DialHint::None => ConnDisplay::Unknown,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use entity_peer::peer_status::{
        PEER_STATUS_REASON_KEEPALIVE_MISS, PEER_STATUS_REASON_TRANSPORT_ERROR,
    };

    fn status_entity(peer_id: &str, status: &str, reason: Option<&str>) -> Entity {
        let mut d = PeerStatusData::bare(peer_id, status);
        d.reason = reason.map(|s| s.to_string());
        d.last_seen = Some(1_000);
        d.to_entity()
    }

    #[test]
    fn decodes_connected() {
        let e = status_entity("REMOTE_B", PEER_STATUS_CONNECTED, None);
        let row = PeerLiveness::from_status_entity(&e).expect("decodes");
        assert_eq!(row.remote_pid, "REMOTE_B");
        assert_eq!(row.status, LiveStatus::Connected);
        assert_eq!(row.reason, None);
        assert_eq!(row.label(), "Connected");
    }

    #[test]
    fn decodes_disconnected_with_keepalive_miss() {
        // The exact reactive mid-session-death signal the app never had before.
        let e = status_entity(
            "REMOTE_B",
            PEER_STATUS_DISCONNECTED,
            Some(PEER_STATUS_REASON_KEEPALIVE_MISS),
        );
        let row = PeerLiveness::from_status_entity(&e).expect("decodes");
        assert_eq!(row.status, LiveStatus::Disconnected);
        assert_eq!(row.reason.as_deref(), Some("keepalive-miss"));
        assert_eq!(row.label(), "Offline · keepalive-miss");
    }

    #[test]
    fn decodes_suspect() {
        let e = status_entity(
            "REMOTE_B",
            PEER_STATUS_SUSPECT,
            Some(PEER_STATUS_REASON_TRANSPORT_ERROR),
        );
        let row = PeerLiveness::from_status_entity(&e).unwrap();
        assert_eq!(row.status, LiveStatus::Suspect);
        assert_eq!(row.label(), "Reconnecting…");
    }

    #[test]
    fn unknown_status_value_projects_unknown() {
        let e = status_entity("REMOTE_B", "some-future-state", None);
        let row = PeerLiveness::from_status_entity(&e).unwrap();
        assert_eq!(row.status, LiveStatus::Unknown);
    }

    #[test]
    fn wrong_type_entity_is_skipped() {
        // Valid CBOR body (empty map, 0xa0), wrong entity_type — the type check
        // in `from_entity` rejects it before the body is even parsed.
        let e = Entity::new("app/entity-browser/connection", vec![0xa0]).unwrap();
        assert!(PeerLiveness::from_status_entity(&e).is_none());
    }

    #[test]
    fn prefix_is_fully_qualified() {
        assert_eq!(peer_status_prefix("PID"), "/PID/system/peer/status/");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn reads_liveness_from_seeded_tree() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let ctx = peers.test_seed_ctx(&pid);
        let prefix = peer_status_prefix(&pid);

        // Seed two kernel status entities directly (L0), as the kernel would.
        ctx.store()
            .put_async(
                &format!("{prefix}aa01"),
                status_entity("REMOTE_A", PEER_STATUS_CONNECTED, None),
            )
            .await
            .expect("seed write");
        ctx.store()
            .put_async(
                &format!("{prefix}bb02"),
                status_entity(
                    "REMOTE_B",
                    PEER_STATUS_DISCONNECTED,
                    Some(PEER_STATUS_REASON_KEEPALIVE_MISS),
                ),
            )
            .await
            .expect("seed write");

        let rows = read_peer_liveness(&peers, &pid);
        assert_eq!(rows.len(), 2, "both status entities read back");
        // Sorted by path (aa01 < bb02).
        assert_eq!(rows[0].remote_pid, "REMOTE_A");
        assert_eq!(rows[0].status, LiveStatus::Connected);
        assert_eq!(rows[1].remote_pid, "REMOTE_B");
        assert_eq!(rows[1].status, LiveStatus::Disconnected);
        assert_eq!(rows[1].reason.as_deref(), Some("keepalive-miss"));

        assert_eq!(liveness_of(&peers, "REMOTE_A"), LiveStatus::Connected);
        assert_eq!(liveness_of(&peers, "REMOTE_B"), LiveStatus::Disconnected);
        assert_eq!(liveness_of(&peers, "NEVER_SEEN"), LiveStatus::Unknown);
    }

    /// The app-tier reactive loop the live UI depends on: a kernel-written
    /// mid-session disconnect (keepalive-miss) both **wakes** the subscribed
    /// window and is **surfaced** by the read-model — the disconnect the app
    /// never wrote itself. (The real-transport drop → kernel write half is
    /// proven upstream by `a12_keepalive_miss_escalates_to_disconnected`; this
    /// closes the app-side half deterministically, no keepalive-timing flake.)
    #[tokio::test]
    async fn subscription_wakes_and_read_model_sees_a_disconnect() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let ctx = peers.test_seed_ctx(&pid);
        let prefix = peer_status_prefix(&pid);

        // The window subscribes the kernel status surface (as Peer Connections
        // now does).
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        watch.subscribe_prefix(ctx, prefix.clone());
        watch.take_dirty(); // clear the initial dirty

        // First: connected.
        ctx.store()
            .put_async(
                &format!("{prefix}bb02"),
                status_entity("REMOTE_B", PEER_STATUS_CONNECTED, None),
            )
            .await
            .expect("seed write");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(watch.take_dirty(), "connect wakes the subscribed window");
        assert_eq!(liveness_of(&peers, "REMOTE_B"), LiveStatus::Connected);

        // Then: the kernel demotes the peer on a keepalive miss.
        ctx.store()
            .put_async(
                &format!("{prefix}bb02"),
                status_entity(
                    "REMOTE_B",
                    PEER_STATUS_DISCONNECTED,
                    Some(PEER_STATUS_REASON_KEEPALIVE_MISS),
                ),
            )
            .await
            .expect("seed write");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(
            watch.take_dirty(),
            "a kernel disconnect must reactively wake the subscribed window"
        );
        assert_eq!(
            liveness_of(&peers, "REMOTE_B"),
            LiveStatus::Disconnected,
            "the read-model surfaces the disconnect the app never wrote itself"
        );
    }

    #[test]
    fn conn_display_read_model_is_authoritative_over_the_dial_hint() {
        // A real kernel state always wins over the app dial transient — the whole
        // point (a stale "dialing/connected" must never mask a kernel disconnect).
        assert_eq!(
            conn_display(LiveStatus::Connected, DialHint::Dialing),
            ConnDisplay::Connected
        );
        assert_eq!(
            conn_display(LiveStatus::Disconnected, DialHint::Dialing),
            ConnDisplay::Offline,
            "a kernel disconnect wins over a stale dialing hint"
        );
        assert_eq!(
            conn_display(LiveStatus::Suspect, DialHint::None),
            ConnDisplay::Reconnecting
        );
    }

    #[test]
    fn conn_display_dial_hint_speaks_only_when_the_kernel_is_silent() {
        // Unknown (no status entity yet) → the app transient fills in.
        assert_eq!(
            conn_display(LiveStatus::Unknown, DialHint::Dialing),
            ConnDisplay::Dialing
        );
        assert_eq!(
            conn_display(LiveStatus::Unknown, DialHint::Failed),
            ConnDisplay::Offline,
            "a dial that never connected is app-owned Offline, not a blank dash"
        );
        assert_eq!(
            conn_display(LiveStatus::Unknown, DialHint::None),
            ConnDisplay::Unknown
        );
    }

    #[test]
    fn merge_prefers_most_alive_across_vantages() {
        // Same remote seen Disconnected from one vantage, Connected from another
        // → the merged answer is Connected (most-alive wins).
        let disc = PeerLiveness {
            remote_pid: "R".into(),
            status: LiveStatus::Disconnected,
            reason: Some("keepalive-miss".into()),
            last_seen: Some(10),
            failing_since: Some(10),
            connected_at: None,
        };
        let conn = PeerLiveness {
            remote_pid: "R".into(),
            status: LiveStatus::Connected,
            reason: None,
            last_seen: Some(20),
            failing_since: None,
            connected_at: Some(20),
        };
        assert!(supersedes(&conn, &disc));
        assert!(!supersedes(&disc, &conn));
    }

    #[test]
    fn a_connected_from_before_this_page_is_not_a_connection() {
        let row = |connected_at| PeerLiveness {
            remote_pid: "R".into(),
            status: LiveStatus::Connected,
            reason: None,
            last_seen: connected_at,
            failing_since: None,
            connected_at,
        };
        let started = 1_000.0;
        let before = demote_if_from_before(row(Some(999)), true, started);
        assert_eq!(before.status, LiveStatus::Suspect, "a pool that died with the last page is not live");
        assert_eq!(before.reason.as_deref(), Some("from-before-reload"));
        assert_eq!(demote_if_from_before(row(Some(1_000)), true, started).status, LiveStatus::Connected, "made in this page");
        assert_eq!(demote_if_from_before(row(Some(999)), false, started).status, LiveStatus::Connected,
            "a desktop backend is its own process and keeps its connections across a WebView reload");
        assert_eq!(demote_if_from_before(row(None), true, started).status, LiveStatus::Connected, "no stamp is not evidence of age");
        let mut disc = row(Some(1));
        disc.status = LiveStatus::Disconnected;
        assert_eq!(demote_if_from_before(disc, true, started).status, LiveStatus::Disconnected, "only `connected` is second-guessed");
    }
}
