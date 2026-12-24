//! ⭐⭐ **How anything notifies — the standard pattern** (toolset model §6b item 4, operator 12-18 (d): *"we need to
//! get the basic setup so windows and different stuff knows how to notify … a standard pattern"*).
//!
//! A producer calls [`raise`] with a [`Raise`]: a kind, a key, a title, a sentence and where opening it goes. A
//! record lands at `/{system}/app/entity-browser/notices/{kind}/{key}` (`entity_sdk_notices::records`). The same key raised
//! again is the same record, counted. A producer retracts one with [`delete`] when the thing stops being true. **A producer never
//! touches the DOM**: the drop-down under the bell (`shell::dom::notice_bell`) and the Notifications window render
//! from the records, and the person's acts on them ([`delete`] — *Clear* —, [`clear_all`], [`mark_all_seen`]) go
//! through the SDK's
//! ops (`entity_sdk_notices::ops`) here, by `act` — the same ops B, a CLI and a test call.
//!
//! ⭐⭐ **Adding something that notifies — the whole recipe** (§6b item 4, §6c):
//! 1. **Its kind**: a row in the SDK's `records::KINDS` (its id and its default delivery — count it, list it only,
//!    or off), and its two words in [`kind_text`] (what Settings → Notifications calls it, and a hint). A test holds
//!    every kind to having both.
//! 2. **Its producer**: a type implementing [`Producer`] in `notices/` — what it subscribes ([`Producer::start`])
//!    and one look ([`Producer::scan`]), which raises and retracts through [`Scan`]. Then one line in
//!    [`producers`]. Nothing else: the person's per-kind choice is applied inside the SDK's `raise`, the bell, the
//!    drop-down, the window and Settings' rows read the records and [`rec::KINDS`], and *Open* goes where
//!    [`Opens`] says.
//! 3. **A window that shows the place** raises nothing about it: [`Scan::on_screen`] says what is open, and a raise
//!    made while it is on screen is already seen.
//!
//! [`Notices`] is the app-lifetime half: it holds the subscription every read below needs on the Worker arm (D27 —
//! the drop-down is not a window, so no window's watch covers it), runs the producers, and redraws the drop-down
//! when a record changes. The producers: **a chat message to me** (`notices/chat.rs`, §6b item 5), **a peer
//! connected / disconnected** (`notices/connections.rs`, §6c) and **a folder shared with me** (`notices/shares.rs`).
//!
//! ⛔ **Where these live and why**: records are the system peer's, as Settings is (`D29`: what the person expects
//! back lives in the tree, so a reload keeps *seen*, *dismissed* and the history). The page's own two events (a
//! newer build, a stalled page) are about THIS page and stay DOM-only in the drop-down (§6b item 3).

mod chat;
mod connections;
mod shares;

use std::collections::BTreeSet;

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
pub use crate::base::notice_record::{Delivery, NoticeRecord, Opens, Raise};
use crate::base::notice_record as rec;
use crate::shell::windowing::act::act;
pub use entity_sdk_notices::ops;

/// How often the producers look, when nothing they watch said it changed. The watch wakes them sooner.
const SCAN_MS: f64 = 2_000.0;

/// The one writer every act below rides — the system peer's dispatch handle (`None` before a store routes it).
fn writer(peers: &Peers, system: &str) -> Option<crate::adapters::entity::dispatch_handle::DispatchHandle> {
    handle(peers, system)
}

/// A local peer's dispatch handle, for a write or a producer's remote read — `None`, said, before a store routes it.
fn handle(peers: &Peers, peer: &str) -> Option<crate::adapters::entity::dispatch_handle::DispatchHandle> {
    let d = peers.dispatch_handle(peer);
    if d.is_none() {
        tracing::warn!(peer, "notices: no dispatch handle for this peer yet; nothing is done");
    }
    d
}

/// Log what an op answered (D13: a refused write is said, never silent).
fn said(what: &'static str) -> impl FnOnce(Result<(), ops::Refused>) {
    move |r| {
        if let Err(e) = r {
            tracing::warn!(op = what, error = %e, "notices: refused");
        }
    }
}

/// ⭐ **Raise a notification** — the one call a producer makes (§6b item 4): the SDK's op
/// (`entity_sdk_notices::ops::raise`), over what is there, so the same `kind`/`key` raised twice is one record with a
/// count of two. The person's choice for the kind is applied inside the op; with none made, the kind's default from
/// [`rec::KINDS`].
pub fn raise(peers: &Peers, system: &str, r: Raise) {
    let Some(d) = writer(peers, system) else { return };
    let (system, now) = (system.to_string(), crate::base::clock::now_ms() as u64);
    let default = rec::default_delivery(&r.kind);
    act(async move { ops::raise(&d, &system, r, default, now).await }, said("raise"));
}

/// ⭐ **The person chooses how a kind reaches them** (§6 item 5) — Settings → Notifications' rows.
pub fn set_delivery(peers: &Peers, system: &str, kind: &str, choice: Delivery) {
    let Some(d) = writer(peers, system) else { return };
    let (system, kind) = (system.to_string(), kind.to_string());
    act(async move { ops::set_delivery(&d, &system, &kind, choice).await }, said("set_delivery"));
}

/// How `kind` reaches the person now: their choice, or the kind's default. ⚠ A synchronous read, answered on the
/// Worker arm under [`Notices`]' subscription of the whole notices prefix (and a Settings window's own of
/// [`rec::delivery_prefix`]).
pub fn delivery(peers: &Peers, system: &str, kind: &str) -> Delivery {
    rec::delivery_path(system, kind)
        .and_then(|at| peers.get_entity(system, &at))
        .as_ref()
        .and_then(rec::delivery_from_entity)
        .unwrap_or_else(|| rec::default_delivery(kind))
}

/// ⭐ **A kind's words** — what Settings → Notifications calls it and the hint under it, as i18n keys. Every kind in
/// [`rec::KINDS`] has a row here (`every_kind_has_its_words`); a kind with none is not offered as a setting.
pub fn kind_text(kind: &str) -> Option<(&'static str, &'static str)> {
    match kind {
        rec::KIND_CHAT => Some(("notice.kind.chat", "notice.kind.chat.hint")),
        rec::KIND_PEER_CONNECTED => Some(("notice.kind.peer_connected", "notice.kind.peer_connected.hint")),
        rec::KIND_PEER_DISCONNECTED => Some(("notice.kind.peer_disconnected", "notice.kind.peer_disconnected.hint")),
        rec::KIND_SHARED_WITH_ME => Some(("notice.kind.shared_with_me", "notice.kind.shared_with_me.hint")),
        _ => None,
    }
}

/// The i18n key of a delivery choice's label.
pub fn delivery_label_key(d: Delivery) -> &'static str {
    match d {
        Delivery::Count => "notice.delivery.count",
        Delivery::ListOnly => "notice.delivery.list",
        Delivery::Off => "notice.delivery.off",
    }
}

/// What is open on screen, for a producer to ask (§6b item 4: *a window does not notify about what it is
/// showing*): each open window's type and the peers it is talking to.
#[derive(Debug, Default, Clone)]
pub struct OnScreen(pub Vec<(&'static str, Vec<String>)>);

impl OnScreen {
    /// A window of this type is open.
    pub fn showing(&self, type_name: &str) -> bool {
        self.0.iter().any(|(t, _)| *t == type_name)
    }

    /// A window of this type is open on this peer.
    pub fn showing_peer(&self, type_name: &str, peer: &str) -> bool {
        self.0.iter().any(|(t, remotes)| *t == type_name && remotes.iter().any(|p| p == peer))
    }
}

/// ⭐ **What a producer is handed on each look** — the reads, the subscription to widen, what is on screen, and the
/// two writes it may make.
pub struct Scan<'a> {
    pub peers: &'a Peers,
    pub system: &'a str,
    /// The app-wide subscription (D27): a producer that finds a new place to read (a conversation kept since boot,
    /// a peer created since) subscribes it here before it reads it.
    pub watch: &'a mut WindowWatch,
    pub on_screen: &'a OnScreen,
}

impl Scan<'_> {
    /// Raise one ([`raise`]).
    pub fn raise(&self, r: Raise) {
        raise(self.peers, self.system, r);
    }

    /// **Retract** one: the thing it was about stopped being true (§6 item 6). Nothing when it is not there.
    pub fn retract(&self, kind: &str, key: &str) {
        delete(self.peers, self.system, vec![(kind.to_string(), key.to_string())]);
    }
}

/// ⭐ **Something that notifies** (§6b item 4). It never touches the DOM, never reads a delivery setting, and keeps
/// only what it needs to tell new from old — in the tree when a reload must not re-tell it (chat's mark), in memory
/// when a reload's first look is quiet anyway (connections).
pub trait Producer {
    /// For the log.
    fn name(&self) -> &'static str;
    /// Subscribe what it reads (D27), once, at boot.
    fn start(&mut self, peers: &Peers, system: &str, watch: &mut WindowWatch);
    /// One look: raise what is new, retract what stopped being true. **The first look is quiet** (§6 item 2).
    fn scan(&mut self, cx: &mut Scan<'_>);
}

/// ⭐ **Every producer — the one list a new one joins.**
fn producers() -> Vec<Box<dyn Producer>> {
    vec![
        Box::new(chat::ChatMessages::default()),
        Box::new(connections::Connections::default()),
        Box::new(shares::SharedWithMe::default()),
    ]
}

/// ⭐ **Gone** — the person's *Clear* (and *Open*, which is done with it), and a producer's **retract** when the thing it was about stopped
/// being true (an offer answered elsewhere, §6 item 6).
pub fn delete(peers: &Peers, system: &str, addresses: Vec<ops::Address>) {
    let Some(d) = writer(peers, system) else { return };
    let system = system.to_string();
    act(async move { ops::delete(&d, &system, &addresses).await }, said("delete"));
}

/// Seen: opened, or its place is on screen.
pub fn mark_seen(peers: &Peers, system: &str, addresses: Vec<ops::Address>) {
    let Some(d) = writer(peers, system) else { return };
    let system = system.to_string();
    act(async move { ops::mark_seen(&d, &system, &addresses).await }, said("mark_seen"));
}

/// Every new record the person is shown is seen (the drop-down opened, *Mark all as read*): the bell's mark goes,
/// the entries stay. Only what was read here — a record that lands meanwhile stays new.
pub fn mark_all_seen(peers: &Peers, system: &str) {
    let new: Vec<ops::Address> =
        read_all(peers, system).into_iter().filter(NoticeRecord::is_new).map(|r| (r.kind, r.key)).collect();
    if !new.is_empty() {
        mark_seen(peers, system, new);
    }
}

/// ⭐ ***Clear all*** (operator 12-19 (f)): every notification read here goes. One act, as on every phone and
/// desktop — there is no *dismissed* state kept in between.
pub fn clear_all(peers: &Peers, system: &str) {
    let gone: Vec<ops::Address> = read_all(peers, system).into_iter().map(|r| (r.kind, r.key)).collect();
    if !gone.is_empty() {
        delete(peers, system, gone);
    }
}

/// A producer's mark (§6b item 5), written whole.
pub(super) fn set_mark(peers: &Peers, system: &str, kind: &'static str, key: String, keys: BTreeSet<String>) {
    let Some(d) = writer(peers, system) else { return };
    let system = system.to_string();
    act(async move { ops::set_mark(&d, &system, kind, &key, keys).await }, said("set_mark"));
}

/// One record, if it is there.
pub fn read_one(peers: &Peers, system: &str, kind: &str, key: &str) -> Option<NoticeRecord> {
    let path = rec::record_path(system, kind, key)?;
    peers.get_entity(system, &path).as_ref().and_then(NoticeRecord::from_entity)
}

/// Every record, newest first. ⚠ A synchronous read: on the Worker arm it answers only under a subscription, which
/// [`Notices`] holds for the app's life and the Notifications window holds for its own.
pub fn read_all(peers: &Peers, system: &str) -> Vec<NoticeRecord> {
    let mut out: Vec<NoticeRecord> = peers
        .tree_listing(system, &rec::notices_prefix(system))
        .into_iter()
        .filter(|e| rec::is_record_path(system, &e.path))
        .filter_map(|e| peers.get_entity(system, &e.path))
        .filter_map(|e| NoticeRecord::from_entity(&e))
        .collect();
    rec::newest_first(&mut out);
    out
}

/// The app-lifetime half: the subscription, the producers, the drop-down's redraw.
pub struct Notices {
    system: String,
    /// ⛔ D27: the notices prefix and whatever each producer subscribes (`Producer::start`, and as it finds more) —
    /// from boot, so the synchronous reads here answer on the Worker arm whatever window is open.
    watch: WindowWatch,
    producers: Vec<Box<dyn Producer>>,
    last_scan_ms: f64,
    /// The drop-down as last drawn, so an unchanged list is not a DOM rewrite.
    drawn: Option<String>,
    /// When the drop-down was last opened: a record raised before then is drawn as seen while its `seen` write is in
    /// flight, so the bell's mark does not flicker back.
    seen_through_ms: u64,
    /// Each record's `(count, at_ms)` at the last draw — what tells an **arrival** (a new record, or one raised
    /// again) from a redraw, for the pop-up. `None` before the first draw: what is there at boot pops nothing up.
    last_drawn: Option<std::collections::HashMap<(String, String), (u64, u64)>>,
}

impl Notices {
    pub fn new(peers: &Peers) -> Self {
        let system = peers.system_peer_id().to_string();
        let mut watch = WindowWatch::new();
        peers.watch_prefix(&mut watch, &system, rec::notices_prefix(&system));
        let mut producers = producers();
        for p in &mut producers {
            p.start(peers, &system, &mut watch);
        }
        tracing::info!(
            system = %system,
            producers = ?producers.iter().map(|p| p.name()).collect::<Vec<_>>(),
            "notices: the app-wide notifier is watching"
        );
        Self {
            system,
            watch,
            producers,
            last_scan_ms: f64::NEG_INFINITY,
            drawn: None,
            seen_through_ms: 0,
            last_drawn: None,
        }
    }

    pub fn system(&self) -> &str {
        &self.system
    }

    /// The drop-down was opened now.
    pub fn opened(&mut self, peers: &Peers) {
        self.seen_through_ms = crate::base::clock::now_ms() as u64;
        mark_all_seen(peers, &self.system);
        self.drawn = None;
    }

    /// Every frame: run the producers when due or woken, and say whether the records may have changed (the caller
    /// redraws the drop-down). `on_screen` is what is open (§6b item 4: a window does not notify about what it is
    /// showing).
    ///
    /// ⛔ **A scan is a redraw too, not only a wake** (12-18 (f), e2e red after a reload): the first read at boot can
    /// answer before the store is readable (the Direct arm's warm boot), and a record that was already there never
    /// wakes the watch again — so a drop-down drawn only on a wake stayed empty for good. The redraw is fingerprinted
    /// ([`Self::take_changed`]), so a scan with nothing new touches no DOM.
    pub fn tick(&mut self, peers: &Peers, now_ms: f64, on_screen: &OnScreen) -> bool {
        let woke = self.watch.take_dirty();
        let due = woke || now_ms - self.last_scan_ms >= SCAN_MS;
        if due {
            self.last_scan_ms = now_ms;
            self.scan(peers, on_screen);
            self.keep_history_bounded(peers);
        }
        due
    }

    /// One look by every producer.
    pub fn scan(&mut self, peers: &Peers, on_screen: &OnScreen) {
        let mut cx = Scan { peers, system: &self.system, watch: &mut self.watch, on_screen };
        for p in &mut self.producers {
            p.scan(&mut cx);
        }
    }

    /// D9: the history is bounded ([`rec::HISTORY_CAP`]); past it the oldest go. ⭐ A record an earlier build marked
    /// *dismissed* is a cleared one now (12-19 (f): no state between *there* and *gone*), so it goes too.
    fn keep_history_bounded(&self, peers: &Peers) {
        let all = read_all(peers, &self.system);
        let mut gone = rec::over_cap(&all);
        gone.extend(all.into_iter().filter(|r| r.dismissed).map(|r| (r.kind, r.key)));
        gone.sort();
        gone.dedup();
        if !gone.is_empty() {
            delete(peers, &self.system, gone);
        }
    }

    /// The records to draw in the drop-down, when they changed since the last draw (`None`: unchanged). A record
    /// raised before the drop-down was last opened is drawn seen while its `seen` write is in flight.
    pub fn take_changed(&mut self, peers: &Peers) -> Option<Vec<NoticeRecord>> {
        let mut records = read_all(peers, &self.system);
        for r in &mut records {
            if r.at_ms <= self.seen_through_ms {
                r.seen = true;
            }
        }
        let print = format!("{records:?}");
        if self.drawn.as_deref() == Some(print.as_str()) {
            return None;
        }
        self.drawn = Some(print);
        Some(records)
    }

    /// ⭐ **What arrived since the last draw** — a record that is new to the bell (not seen) and is either not drawn
    /// before or raised again since (its count or time moved). Nothing on the first draw: boot is quiet (§6 item 2).
    /// Kept pure so a native test holds it; the pop-up is [`Self::draw`]'s.
    pub fn arrivals(&mut self, records: &[NoticeRecord]) -> Vec<NoticeRecord> {
        let now: std::collections::HashMap<(String, String), (u64, u64)> =
            records.iter().map(|r| ((r.kind.clone(), r.key.clone()), (r.count, r.at_ms))).collect();
        let before = self.last_drawn.replace(now);
        let Some(before) = before else { return Vec::new() };
        records
            .iter()
            .filter(|r| r.is_new())
            .filter(|r| before.get(&(r.kind.clone(), r.key.clone())).is_none_or(|was| *was != (r.count, r.at_ms)))
            .cloned()
            .collect()
    }

    /// Redraw the drop-down's records when they changed, and pop up what arrived when *Pop-ups* is on.
    #[cfg(target_arch = "wasm32")]
    pub fn draw(&mut self, peers: &Peers) {
        if let Some(records) = self.take_changed(peers) {
            let records: Vec<NoticeRecord> = records.into_iter().filter(|r| !r.dismissed).collect();
            crate::shell::dom::notice_bell::draw(&records);
            let arrived = self.arrivals(&records);
            if crate::shell::dom::top_bar_prefs::popups_on() {
                for r in &arrived {
                    crate::shell::dom::notice_bell::pop_up(r);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use entity_sdk_convention::app_paths::{conversation_keeps_prefix, CONVENTION_NS};

    fn chat_open_with(peer: &str) -> OnScreen {
        OnScreen(vec![(crate::shell::views::chat::TYPE_NAME, vec![peer.to_string()])])
    }

    async fn settle() {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }

    /// ⭐ The chat producer end to end on a real store (Direct): a kept conversation's history is quiet, a message
    /// that arrives after the first look is one record that counts, and a second one is the same record, counted.
    /// The member's message lands the way delivery lands it: at the author's path, in this peer's store, through the
    /// dispatched write (the tree handler takes only a well-formed peer id as the leading segment).
    #[tokio::test]
    async fn a_message_to_me_is_one_record_and_history_never_notifies() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = Peers::new_direct().primary_peer_id().to_string();
        let conv = "conv1";
        let keep = format!("{}{conv}/{other}", conversation_keeps_prefix(CONVENTION_NS, &me));
        peers.dispatch_write(&me, keep, entity_sdk_chat::keep::keep_entity().unwrap());
        let arrive = |body: &str, at: u64| {
            let e = entity_sdk_chat::records::ChatMessage::new(other.clone(), conv, body, at).to_entity();
            let path = entity_sdk_chat::records::message_path(&other, conv, &e.content_hash.to_string());
            peers.dispatch_write(&me, path, e);
        };
        arrive("old history", 1);
        settle().await;
        let mut n = Notices::new(&peers);
        n.scan(&peers, &OnScreen::default());
        settle().await;
        assert!(read_all(&peers, &me).is_empty(), "history never notifies");

        arrive("hello there", 2);
        settle().await;
        n.scan(&peers, &OnScreen::default());
        settle().await;
        let all = read_all(&peers, &me);
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!((all[0].count, all[0].body.as_str(), all[0].is_new()), (1, "hello there", true));
        assert_eq!(all[0].opens, Opens::Chat { peer: other.clone() });

        // The drop-down draws it once; an unchanged list is not drawn again.
        assert_eq!(n.take_changed(&peers).map(|r| r.len()), Some(1));
        assert!(n.take_changed(&peers).is_none(), "an unchanged list is redrawn");

        // Scanning again finds nothing new: no second count.
        n.scan(&peers, &OnScreen::default());
        settle().await;
        assert_eq!(read_all(&peers, &me)[0].count, 1);

        // A second message while Chat shows the conversation: the same record, counted, already seen.
        arrive("second one", 3);
        settle().await;
        n.scan(&peers, &chat_open_with(&other));
        settle().await;
        let all = read_all(&peers, &me);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].count, all[0].body.as_str(), all[0].is_new()), (2, "second one", false));

        // A fresh notifier (a reload) reads the mark from the tree: still nothing new.
        let mut again = Notices::new(&peers);
        again.scan(&peers, &OnScreen::default());
        settle().await;
        assert_eq!(read_all(&peers, &me)[0].count, 2, "a reload does not count the same message again");
    }

    #[tokio::test]
    async fn clear_clear_all_and_seen_are_writes_over_the_record() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let r = |key: &str| Raise {
            kind: "test".into(),
            key: key.into(),
            title: "T".into(),
            body: "B".into(),
            opens: Opens::Nothing,
            count: 1,
            seen: false,
        };
        raise(&peers, &me, r("a"));
        raise(&peers, &me, r("b"));
        settle().await;
        assert_eq!(read_all(&peers, &me).len(), 2);
        // The op guards its address: a key that is not one path segment is refused, and nothing is written.
        let d = peers.dispatch_handle(&me).unwrap();
        assert!(matches!(ops::raise(&d, &me, r("not/one"), Delivery::Count, 1).await, Err(ops::Refused::NotAnAddress(_))));
        mark_all_seen(&peers, &me);
        settle().await;
        assert!(read_all(&peers, &me).iter().all(|r| !r.is_new()));
        // *Clear* is one act: the record is gone.
        delete(&peers, &me, vec![("test".into(), "a".into())]);
        settle().await;
        assert!(read_one(&peers, &me, "test", "a").is_none());
        // *Clear all* takes the rest.
        raise(&peers, &me, r("c"));
        settle().await;
        clear_all(&peers, &me);
        settle().await;
        assert!(read_all(&peers, &me).is_empty());
    }

    /// ⭐ **The person's choice for a kind is applied to every raise** (§6 item 5): off raises nothing, listed only
    /// raises it seen, and the default is the kind's own (chat counts; a peer's disconnect is off until asked for).
    #[tokio::test]
    async fn a_kinds_delivery_is_the_persons_and_its_default_is_the_kinds() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let r = |kind: &str, key: &str| Raise {
            kind: kind.into(),
            key: key.into(),
            title: "T".into(),
            body: "B".into(),
            opens: Opens::Nothing,
            count: 1,
            seen: false,
        };
        assert_eq!(delivery(&peers, &me, rec::KIND_CHAT), Delivery::Count);
        assert_eq!(delivery(&peers, &me, rec::KIND_PEER_DISCONNECTED), Delivery::Off, "verbose is opt-in");
        raise(&peers, &me, r(rec::KIND_PEER_DISCONNECTED, "p1"));
        raise(&peers, &me, r(rec::KIND_PEER_CONNECTED, "p1"));
        settle().await;
        assert!(read_one(&peers, &me, rec::KIND_PEER_DISCONNECTED, "p1").is_none(), "off by default: not raised");
        let listed = read_one(&peers, &me, rec::KIND_PEER_CONNECTED, "p1").expect("listed by default");
        assert!(!listed.is_new(), "listed only: never on the bell");

        set_delivery(&peers, &me, rec::KIND_CHAT, Delivery::Off);
        set_delivery(&peers, &me, rec::KIND_PEER_DISCONNECTED, Delivery::Count);
        settle().await;
        assert_eq!(delivery(&peers, &me, rec::KIND_CHAT), Delivery::Off);
        raise(&peers, &me, r(rec::KIND_CHAT, "c1"));
        raise(&peers, &me, r(rec::KIND_PEER_DISCONNECTED, "p2"));
        settle().await;
        assert!(read_one(&peers, &me, rec::KIND_CHAT, "c1").is_none(), "the person turned chat off");
        assert!(read_one(&peers, &me, rec::KIND_PEER_DISCONNECTED, "p2").unwrap().is_new(), "the person opted in");
        // A choice is never a record: the history holds the two raised.
        assert_eq!(read_all(&peers, &me).len(), 2);
    }

    /// ⭐ **What pops up** (12-19 (f)): nothing at boot; then a new record, or one raised again (its count moved),
    /// while it is new to the bell — never a redraw, never one already seen (listed only, or looked at).
    #[tokio::test]
    async fn an_arrival_is_a_new_or_re_raised_unseen_record_and_boot_is_quiet() {
        let peers = Peers::new_direct();
        let mut n = Notices::new(&peers);
        let rec = |key: &str, count: u64, seen: bool| {
            let mut r = NoticeRecord::raised(
                None,
                &Raise { kind: "chat".into(), key: key.into(), title: "T".into(), body: "B".into(), opens: Opens::Nothing, count: 1, seen },
                10,
            );
            r.count = count;
            r
        };
        assert!(n.arrivals(&[rec("a", 1, false)]).is_empty(), "boot pops up what was already there");
        assert!(n.arrivals(&[rec("a", 1, false)]).is_empty(), "a redraw is not an arrival");
        let got = n.arrivals(&[rec("a", 2, false), rec("b", 1, false), rec("c", 1, true)]);
        let keys: Vec<&str> = got.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, vec!["a", "b"], "re-raised and new arrive; a seen one does not");
    }

    /// A record an earlier build marked *dismissed* is a cleared one: the notifier deletes it.
    #[tokio::test]
    async fn a_dismissed_record_from_an_earlier_build_is_cleared() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let r = Raise { kind: "test".into(), key: "old".into(), title: "T".into(), body: "B".into(), opens: Opens::Nothing, count: 1, seen: false };
        raise(&peers, &me, r);
        settle().await;
        let d = peers.dispatch_handle(&me).unwrap();
        ops::dismiss(&d, &me, &[("test".into(), "old".into())]).await.unwrap();
        settle().await;
        assert!(read_one(&peers, &me, "test", "old").unwrap().dismissed);
        let n = Notices::new(&peers);
        n.keep_history_bounded(&peers);
        settle().await;
        assert!(read_one(&peers, &me, "test", "old").is_none(), "a dismissed record is still kept");
    }

    /// Every kind the SDK knows is offered in Settings with its words, and every word is in the catalogue.
    #[test]
    fn every_kind_has_its_words() {
        for (kind, _) in rec::KINDS {
            let (label, hint) = kind_text(kind).unwrap_or_else(|| panic!("{kind} has no words in kind_text"));
            for key in [label, hint] {
                assert!(crate::i18n::EN.iter().any(|(k, _)| *k == key), "{key} is not in the catalogue");
            }
        }
        for d in Delivery::ALL {
            assert!(crate::i18n::EN.iter().any(|(k, _)| *k == delivery_label_key(d)));
        }
    }
}
