//! **Sharing** — *who can see this, and how do I take it back.*
//!
//! The capability surface for the shares this peer publishes. Until this window
//! existed, **nothing in the product read the shares prefix at all**: a share
//! was written by the act that published it, read by the reconcile that authors
//! the policy (`share::ShareSync`), and visible to a person **nowhere**. So the
//! product authored standing cross-peer grants a person could neither see nor
//! revoke — which is the thing we have refused to ship since `B-9`, met from
//! the other side.
//!
//! ## What it is, and the three honest limits
//!
//! Each row is one `share::Share`, projected by [`output`] into *what · who ·
//! what they may do · take it back*. Three things it deliberately does **not**
//! claim:
//!
//! 1. ⛔ **It shows the share RECORDS, not the policy table.** The records are
//!    what we intend; the table is what the kernel enforces, and the reconcile
//!    between them is asynchronous. Reading the table back is `B-105` — and it
//!    is the measurement nobody has taken in a browser.
//! 2. ⛔ **It is not every grant this host authors.** The device-level
//!    *Authorize* gate writes grants on a **backend** peer's table
//!    (`backend_auth`), and those live in Peer Connections. The footer says so;
//!    a surface implying completeness it does not have is `AP83`'s shape.
//! 3. ⛔ **Taking a share back does not unpublish bytes.** Content is
//!    hash-addressed, so a peer holding a content id can still fetch it. Every
//!    verb here says *stop sharing*, never *delete*.
//!
//! ## Why a window and not a card
//!
//! *Who can see this* is asked about the whole peer, not about one file: a
//! person wants the answer in one place, with one list, and a single place to
//! take something back. The per-file view of the same fact belongs in the Files
//! window and is the row beside it, not instead of it.

use crate::adapters::entity::dispatch_ext::DispatchExt;

pub mod output;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowScope, WindowType, WindowView};

use crate::domain::share::{Audience, Share, ShareTarget};
use crate::adapters::entity::window_watch::WindowWatch;
use output::{AudienceView, PeerView, ShareKind, ShareRow, SharingOutput};

use std::cell::RefCell;
use std::rc::Rc;

/// The window's identity key. Display goes through `window.sharing`.
pub const TYPE_NAME: &str = "Sharing"; // i18n-ignore — identity key

/// Take a share back. Value is `share::Share::id`.
pub const TAKE_BACK_EVENT: &str = "sharing_take_back";
/// Take full access back (`DESIGN-2026-12-21-b` §4). Value is `"{host}\x1f{peer_id}"`.
pub const FULL_ACCESS_TAKE_EVENT: &str = "sharing_full_access_take";
/// Dismiss what the last *Take back* said.
pub const FULL_ACCESS_DISMISS_EVENT: &str = "sharing_full_access_dismiss";

pub struct SharingWindow {
    peer_id: String,
    watch: WindowWatch,
    /// What just happened, for one render. **Session-only on purpose** — a
    /// notice is about the click, not about the peer, so persisting it would
    /// show a person the outcome of an act from a previous session
    /// (`B-50`'s lesson in the other direction: this is not a user *choice*).
    notice: Rc<RefCell<Option<String>>>,
    /// A take-back being answered from the tree (`B-176` item 4).
    share_ack: RefCell<Option<crate::shell::monitor::save_ack::ShareAck>>,
    /// What the last full-access *Take back* did, and whether it failed. Session-only: it is about the click.
    full_access_notice: Rc<RefCell<Option<(String, bool)>>>,
}

/// [`SharingWindow`]'s notice line, where a take-back is answered once the
/// permission has changed (`B-176` item 4).
struct SharingSlot {
    notice: Rc<RefCell<Option<String>>>,
    dirty: crate::adapters::entity::window_watch::DirtyFlag,
}

impl crate::shell::monitor::save_ack::NoticeSlot for SharingSlot {
    fn key(&self) -> usize {
        Rc::as_ptr(&self.notice) as *const () as usize
    }
    fn current(&self) -> Option<String> {
        self.notice.borrow().clone()
    }
    fn show(&self, text: String, _is_error: bool) {
        *self.notice.borrow_mut() = Some(text);
        self.dirty.mark();
    }
}

impl SharingWindow {
    pub fn new(peer_id: String) -> Self {
        Self {
            peer_id,
            watch: WindowWatch::new(),
            notice: Rc::new(RefCell::new(None)),
            share_ack: RefCell::new(None),
            full_access_notice: Rc::new(RefCell::new(None)),
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: WindowScope::Peer,
            create: |_id, peer_id, pm| {
                let mut window = SharingWindow::new(peer_id.to_string());
                // ⚠ **Its own subscription, even though `share::ShareSync`
                // already holds one** (`D27`): coverage belongs to the live
                // subscription set, and a window whose read depends on another
                // component's subscription is correct only until that component
                // moves. The duplicate costs one rebuild on a write we render
                // anyway.
                pm.watch_prefix(
                    &mut window.watch,
                    peer_id,
                    crate::app_paths::shares_prefix(crate::app_paths::APP_ID, peer_id),
                );
                // What a take-back's answer is read from (`ShareAck`).
                for prefix in crate::domain::share::status_watch_prefixes(peer_id) {
                    pm.watch_prefix(&mut window.watch, peer_id, prefix);
                }
                // ⭐ `D27` for a folder member's sync line (`B-232` item 6): who
                // this peer syncs each folder with, and what the last sync found.
                pm.watch_prefix(&mut window.watch, peer_id, crate::domain::files::folder_sync::members_prefix(peer_id));
                pm.watch_prefix(&mut window.watch, peer_id, crate::domain::files::folder_sync::status_prefix(peer_id));
                // …and the names the person gave them (`B-232` item 7), on the
                // system peer whichever peer this window is bound to.
                let sys_pid = pm.system_peer_id().to_string();
                pm.watch_prefix(&mut window.watch, &sys_pid, crate::app_paths::peer_names_prefix(crate::app_paths::APP_ID, &sys_pid));
                // ⭐ `D27` for *Full access*: each managed computer's ledger mirror, where its markers land.
                pm.watch_prefix(&mut window.watch, &sys_pid, crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys_pid));
                Box::new(window)
            },
        }
    }

    /// Project every published share into a row. Pure over `(shares, owner)` —
    /// the tree read is the caller's.
    pub fn rows_of(shares: Vec<Share>, owner: &str) -> Vec<ShareRow> {
        Self::rows_named(shares, owner, &|pid| crate::shell::views::short_pid(pid), &|_, _| None)
    }

    /// [`Self::rows_of`], naming each person by `name` and reading a folder
    /// member's sync from `sync(folder, peer)` — the page's are
    /// `views::display_name` and the member records, so a person reads the
    /// same name and the same line here as on their row in the File Manager
    /// (`B-232` item 6).
    pub fn rows_named(
        shares: Vec<Share>,
        owner: &str,
        name: &dyn Fn(&str) -> String,
        sync: &dyn Fn(&str, &str) -> Option<Option<crate::domain::files::folder_sync::Status>>,
    ) -> Vec<ShareRow> {
        let mut rows: Vec<ShareRow> = shares
            .into_iter()
            .map(|share| {
                let kind = classify(&share, owner);
                let grants = share.grants(owner);
                let may_watch = grants
                    .iter()
                    .any(|g| g.handlers.include.iter().any(|h| h == "system/subscription"));
                let folder = match (&share.target, kind) {
                    (ShareTarget::Prefix(p), ShareKind::Folder) => {
                        crate::domain::share::person_folder_id(p, owner).map(str::to_string)
                    }
                    _ => None,
                };
                let audience = audience_of(&share.audience, folder.as_deref(), name, sync);
                ShareRow {
                    id: share.id(),
                    title: share.title.clone(),
                    kind,
                    target: match &share.target {
                        ShareTarget::Blob(h) => h.to_hex(),
                        ShareTarget::Prefix(p) => p.clone(),
                    },
                    audience,
                    folder,
                    may_watch,
                    created_at: share.created_at,
                }
            })
            .collect();
        // Newest first: a person comes to this window after an act, and the act
        // they just performed is the one they are looking for. (`read_own_shares`
        // sorts by title, which is the right order for a list you are reading
        // and the wrong one for a list you are auditing.)
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.title.cmp(&b.title)));
        rows
    }

    pub fn render_output(&self, peers: &Peers) -> SharingOutput {
        let me = self.peer_id.as_str();
        let members = crate::domain::files::folder_sync::members(peers, me);
        SharingOutput {
            peer_id: self.peer_id.clone(),
            rows: Self::rows_named(
                crate::domain::share::read_own_shares(peers, me),
                me,
                &|pid| crate::shell::views::display_name(peers, pid),
                &|folder, pid| {
                    members
                        .iter()
                        .any(|(f, r)| f == folder && r == pid)
                        .then(|| crate::domain::files::folder_sync::status(peers, me, folder, pid))
                },
            ),
            notice: self.notice.borrow().clone(),
            full_access: Self::full_access_rows(peers),
            full_access_notice: self.full_access_notice.borrow().clone(),
        }
    }

    /// Who holds full access, in the words Connections' rows used (`row_label`), and on which computer.
    fn full_access_rows(peers: &Peers) -> Vec<output::FullAccessRow> {
        let sys = peers.system_peer_id().to_string();
        crate::adapters::desktop::device_authorizations::full_access_holders(peers, &sys)
            .into_iter()
            .map(|h| output::FullAccessRow {
                peer: h
                    .remote_pid
                    .as_deref()
                    .map(|pid| {
                        crate::shell::views::peer_connections::model::row_label(
                            crate::adapters::connectivity::connections::read_name(peers, pid).as_deref(),
                            None,
                            crate::shell::registry_names::registry_name_of(peers, pid).as_deref(),
                            crate::adapters::connectivity::self_names::self_name_of(peers, pid).as_deref(),
                            pid,
                        )
                    })
                    .unwrap_or_else(|| crate::i18n::t("peerconn.request_checking", &[])),
                on: crate::shell::views::display_name(peers, &h.host),
                take: h.remote_pid.map(|pid| format!("{}\u{1f}{pid}", h.host)),
            })
            .collect()
    }

    /// *Take back* full access: B's own op, then what it answered, said here.
    fn take_full_access(&self, peers: &Peers, value: &str) {
        let Some((host, peer)) = value.split_once('\u{1f}') else { return };
        let Some(d) = crate::adapters::desktop::device_authorizations::manager_dispatch(peers) else { return };
        let name = crate::shell::views::display_name(peers, peer);
        *self.full_access_notice.borrow_mut() =
            Some((crate::i18n::t("peerconn.full_access_taking", &[("peer", &name)]), false));
        let (host, peer, slot, dirty) = (host.to_string(), peer.to_string(), self.full_access_notice.clone(), self.watch.flag());
        crate::shell::windowing::act::act(
            async move { entity_browser_host_settings::access::set_full_access(&d, &host, &peer, false).await },
            move |r| {
                *slot.borrow_mut() = Some(match r {
                    Ok(()) => (crate::i18n::t("peerconn.full_access_taken", &[("peer", &name)]), false),
                    Err(why) => (crate::i18n::t("peerconn.full_access_failed", &[("peer", &name), ("why", &why)]), true),
                });
                dirty.mark();
            },
        );
    }

    /// Take one share back: withdraw the record, and — for a file — the offer
    /// manifest and the offer-list share with it.
    ///
    /// ⛔ **A file row MUST go through `file_offer::withdraw_offer_fully`.**
    /// Dropping only the share would leave the offer still listed on our tree
    /// while its grant disappeared: a row every peer can see and no peer can
    /// read, which is worse than either state alone and is what a person would
    /// read as a bug in our product rather than as their own act.
    fn take_back(&self, peers: &Peers, share_id: &str) {
        let Some(writer) = peers.dispatch_handle(&self.peer_id) else {
            *self.notice.borrow_mut() = Some(crate::i18n::t("sharing.err_unrouted", &[]));
            return;
        };
        let shares = crate::domain::share::read_own_shares(peers, &self.peer_id);
        // Which policy keys the take-back narrows: what the answer is read from.
        let taken = shares.iter().find(|s| s.id() == share_id);
        let keys = taken.map(|s| crate::domain::share::policy_keys(&s.audience)).unwrap_or_default();
        let publication = taken.is_some_and(|s| matches!(s.audience, Audience::Public));
        // ⭐ A folder share taken back here ends the syncing it carried: the member
        // records the File Manager wrote beside it go too (`B-216` item 1).
        let members: Vec<String> = taken
            .and_then(|s| match &s.target {
                crate::domain::share::ShareTarget::Prefix(p) => crate::domain::share::person_folder_id(p, &self.peer_id).map(|folder| {
                    s.grantees().into_iter().map(|r| entity_sdk_files::members::member_path(&self.peer_id, folder, r)).collect()
                }),
                _ => None,
            })
            .unwrap_or_default();
        let rows = Self::rows_of(shares, &self.peer_id);
        let Some(row) = rows.iter().find(|r| r.id == share_id) else {
            // The row is gone — another surface took it back, or the mirror has
            // not seeded. Either way: say nothing happened rather than write a
            // removal for a share we cannot describe.
            *self.notice.borrow_mut() = Some(crate::i18n::t("sharing.err_gone", &[]));
            return;
        };
        // The save mark goes before the writes, so the answer covers them.
        let written = peers.written_so_far(&self.peer_id);
        match row.kind {
            ShareKind::File => {
                crate::domain::files::file_offer::withdraw_offer_fully(peers, &writer, &self.peer_id, share_id)
            }
            _ => crate::domain::share::withdraw_share(&writer, &self.peer_id, share_id),
        }
        for path in members {
            writer.remove_detached(path);
        }
        // ⛔ Said from the tree, never on the row (`B-176` item 4): until every
        // revoke has answered a connected grantee still reads, so the line is
        // at most *no new access* until then. The render follows it.
        let row_path = crate::app_paths::share_path(crate::app_paths::APP_ID, &self.peer_id, share_id);
        *self.share_ack.borrow_mut() = Some(crate::shell::monitor::save_ack::ShareAck::new(
            &self.peer_id,
            row_path,
            keys,
            crate::shell::monitor::save_ack::ShareEffect::Withdraw,
            publication,
            row.title.clone(),
            String::new(),
            written.again(),
        ));
        self.watch.flag().mark();
    }
}

/// Which well-known thing this share points at.
///
/// ⚠ **Prefix order matters where prefixes nest.** The offer list is tested
/// before the generic app-namespace arms because it *is* one of them; a reorder
/// that put a broader arm first would relabel it and the only symptom would be
/// a wrong word on a button.
pub fn classify(share: &Share, owner: &str) -> ShareKind {
    let prefix = match &share.target {
        ShareTarget::Blob(_) => return ShareKind::File,
        ShareTarget::Prefix(p) => p.as_str(),
    };
    let app = crate::app_paths::APP_ID;
    if prefix == crate::app_paths::offers_prefix(app, owner) {
        return ShareKind::OfferList;
    }
    if prefix.starts_with(&format!("/{owner}/app/chat/")) {
        return ShareKind::Conversation;
    }
    // One expression of the feed's coordinate, shared with the share that
    // authors it (`crate::domain::share::Share::feed`, `B-110`).
    if prefix.starts_with(&crate::domain::feed::feed_prefix(owner)) {
        return ShareKind::Feed;
    }
    if prefix.starts_with(&format!("/{owner}/sites/")) {
        return ShareKind::Site;
    }
    // `APP-CONVENTION-FILES` F-1: a folder is `files/{id}/`. **The folders
    // exist now** (`B-106` steps 1–2, 2026-11-10: the person's files are at the
    // convention's address and the Files window makes them) — what no product
    // act authors yet is a *share* of one, so this arm is still the
    // forward-looking one and the first shared folder lands here with no change
    // to this window.
    //
    // ⚠ The sentence here used to say *"our person's files live under this
    // app's namespace, which §4.2a forbids"*, and that half is retired rather
    // than still true — `AP89`.
    if prefix.starts_with(&format!("/{owner}/files/")) {
        return ShareKind::Folder;
    }
    ShareKind::Subtree
}

/// `folder`: the share is this folder's, so each member's role is shown, and a
/// member this peer syncs with carries their sync line.
fn audience_of(
    audience: &Audience,
    folder: Option<&str>,
    name: &dyn Fn(&str) -> String,
    sync: &dyn Fn(&str, &str) -> Option<Option<crate::domain::files::folder_sync::Status>>,
) -> AudienceView {
    match audience {
        Audience::Public => AudienceView::Anyone,
        a if a.is_self_only() => AudienceView::NobodyYet,
        Audience::Direct(members) => AudienceView::Peers(
            members
                .iter()
                .map(|m| {
                    let label = name(&m.grantee);
                    // `Some(None)`: a member record and no sync yet; `None`: no
                    // member record, so this person does not sync with us.
                    let sync = folder.and_then(|f| sync(f, &m.grantee)).map(|status| crate::shell::views::files::output::MemberSync {
                        peer_id: m.grantee.clone(),
                        name: label.clone(),
                        status,
                    });
                    PeerView { label, peer_id: m.grantee.clone(), can_edit: folder.map(|_| m.versions), sync }
                })
                .collect(),
        ),
    }
}

impl WindowView for SharingWindow {
    fn title(&self) -> String {
        crate::i18n::window_title(TYPE_NAME)
    }

    fn type_name(&self) -> &'static str {
        TYPE_NAME
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { event, value, .. } = action else {
            return;
        };
        match event.as_str() {
            TAKE_BACK_EVENT => self.take_back(peers, value),
            FULL_ACCESS_TAKE_EVENT => {
                self.take_full_access(peers, value);
                self.watch.mark_dirty();
            }
            FULL_ACCESS_DISMISS_EVENT => {
                *self.full_access_notice.borrow_mut() = None;
                self.watch.mark_dirty();
            }
            _ => {}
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
        let finished = self.share_ack.borrow().as_ref().is_some_and(|ack| {
            ack.follow(peers, SharingSlot { notice: self.notice.clone(), dirty: self.watch.flag() })
        });
        if finished {
            *self.share_ack.borrow_mut() = None;
        }
        let output = self.render_output(peers);
        crate::shell::dom::sharing::render(container, &output, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::share::{Audience, AudienceMember, ShareTarget};
    use entity_hash::Hash;

    const ME: &str = "MEPID";
    const T: u64 = 1_760_000_000_000;

    fn prefix_share(prefix: &str, audience: Audience) -> Share {
        Share {
            title: "x".into(),
            target: ShareTarget::Prefix(prefix.to_string()),
            audience,
            note: None,
            created_at: T,
            size: None,
            from: ME.into(),
            unsettled: false,
            settled_at: None,
        }
    }

    /// ⭐ Every kind a share can be classified as, from the prefix the product
    /// actually writes — so a path helper that moves is caught here rather than
    /// by a person reading the wrong word on a button.
    #[test]
    fn every_well_known_prefix_classifies_to_its_own_kind() {
        let app = crate::app_paths::APP_ID;
        let cases: Vec<(String, ShareKind)> = vec![
            (crate::app_paths::offers_prefix(app, ME), ShareKind::OfferList),
            (
                crate::shell::views::chat::model::conversation_messages_prefix(ME, "ROOM"),
                ShareKind::Conversation,
            ),
            (format!("/{ME}/app/feed/"), ShareKind::Feed),
            (format!("/{ME}/sites/blog/"), ShareKind::Site),
            (format!("/{ME}/files/abc123/"), ShareKind::Folder),
            (format!("/{ME}/something/else/"), ShareKind::Subtree),
        ];
        for (prefix, want) in cases {
            let got = classify(&prefix_share(&prefix, Audience::Public), ME);
            assert_eq!(got, want, "{prefix} classified as {got:?}");
        }
        // And a blob is a file whatever else is true of it.
        let blob = Share {
            target: ShareTarget::Blob(Hash::compute("system/content/blob", b"bytes")),
            ..prefix_share("/x/", Audience::Public)
        };
        assert_eq!(classify(&blob, ME), ShareKind::File);
    }

    /// ⛔⛔ **The row a person reads must keep *nobody yet* and *anyone*
    /// apart** — `SHARE-7`. Folding them is the one display bug in this window
    /// that would misreport a person's privacy, in both directions.
    #[test]
    fn an_empty_audience_reads_as_nobody_not_as_anyone() {
        let authored = prefix_share(&format!("/{ME}/sites/blog/"), Audience::self_only());
        let rows = SharingWindow::rows_of(vec![authored], ME);
        assert_eq!(rows[0].audience, AudienceView::NobodyYet);

        let public = prefix_share(&format!("/{ME}/sites/blog/"), Audience::Public);
        let rows = SharingWindow::rows_of(vec![public], ME);
        assert_eq!(rows[0].audience, AudienceView::Anyone);
    }

    #[test]
    fn rows_are_newest_first() {
        let mut old = prefix_share(&format!("/{ME}/sites/a/"), Audience::Public);
        old.created_at = T;
        old.title = "older".into();
        let mut new = prefix_share(&format!("/{ME}/sites/b/"), Audience::Public);
        new.created_at = T + 1000;
        new.title = "newer".into();
        let rows = SharingWindow::rows_of(vec![old, new], ME);
        assert_eq!(rows[0].title, "newer");
    }

    /// ⭐ `B-216` item 1: **the Sharing window's take-back of a folder share
    /// ends the syncing it carried** — the member record for each grantee goes,
    /// and a member record of another folder stays. Driven through the window's
    /// own action, so a refactor of `take_back` cannot drop it unseen.
    #[tokio::test]
    async fn taking_a_folder_share_back_here_removes_its_member_records_and_only_its() {
        use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
        use entity_sdk_files::members::{member_entity, member_path};
        let registry = entity_peer::transport::MemoryTransportRegistry::new();
        let (peers, me, serve) = spawn_peer_on_registry(registry.clone());
        let (_other_peers, them, serve_them) = spawn_peer_on_registry(registry);
        tokio::task::yield_now().await;
        let d = peers.dispatch_handle(&me).expect("routed");
        let taken = crate::domain::files::person_files::create_folder(&d, "Trip").await.expect("a folder").id;
        let kept = crate::domain::files::person_files::create_folder(&d, "Other").await.expect("a folder").id;
        let share = Share::folder(&me, &taken, "Trip", vec![AudienceMember::direct(&them, T)], T).with_versions(true);
        let writer = peers.dispatch_handle(&me).expect("a writer");
        crate::domain::share::publish_share(&writer, &me, &share).expect("encodes");
        for folder in [&taken, &kept] {
            d.put(member_path(&me, folder, &them), member_entity()).await.expect("a member record");
        }
        let members = || crate::domain::files::folder_sync::members(&peers, &me);
        for _ in 0..50 {
            if crate::domain::share::read_own_shares(&peers, &me).iter().any(|s| s.id() == share.id()) {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert_eq!(members().len(), 2, "control: both member records are written");

        let mut window = SharingWindow::new(me.clone());
        window.handle_action(&Action::WindowEvent { window_id: 1, event: TAKE_BACK_EVENT.into(), value: share.id() }, &peers);
        let mut left = members();
        for _ in 0..50 {
            left = members();
            if left.len() < 2 {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert_eq!(left, vec![(kept.clone(), them.clone())], "the take-back left {left:?}");
        serve.abort();
        serve_them.abort();
    }

    /// ⭐ `B-227` slice 3: **the owner's ledger shows each person's role** —
    /// two members of one folder, one of each, read from their own entries;
    /// and a kind with no roles shows none.
    #[test]
    fn a_folder_row_names_each_persons_role_and_other_kinds_name_none() {
        let mut edit = AudienceMember::direct("ANA", T);
        edit.versions = true;
        let folder = Share::folder(ME, "f0", "Trip", vec![edit.clone(), AudienceMember::direct("BOB", T)], T);
        let rows = SharingWindow::rows_of(vec![folder], ME);
        let AudienceView::Peers(peers) = &rows[0].audience else { panic!("a folder shared with two: {:?}", rows[0].audience) };
        let roles: Vec<(&str, Option<bool>)> = peers.iter().map(|p| (p.peer_id.as_str(), p.can_edit)).collect();
        assert_eq!(roles, vec![("ANA", Some(true)), ("BOB", Some(false))]);

        let site = prefix_share(&format!("/{ME}/sites/blog/"), Audience::Direct(vec![edit]));
        let rows = SharingWindow::rows_of(vec![site], ME);
        let AudienceView::Peers(peers) = &rows[0].audience else { panic!() };
        assert_eq!(peers[0].can_edit, None, "a site has no roles");
    }

    /// The take-back label follows the ACT, not the mechanism: three verbs,
    /// because *stop offering a file*, *stop listing what I offer* and *stop
    /// sharing a thing* are three different sentences to a person.
    #[test]
    fn the_take_back_verb_follows_the_kind() {
        assert_eq!(ShareKind::File.take_back_key(), "sharing.stop_offering");
        assert_eq!(ShareKind::OfferList.take_back_key(), "sharing.stop_listing");
        assert_eq!(ShareKind::Conversation.take_back_key(), "sharing.stop_sharing");
        // A folder's take-back ends every member's access: the File Manager's
        // words for the same act (`B-232` item 6).
        assert_eq!(ShareKind::Folder.take_back_key(), "files.stop_sharing_everyone");
    }

    /// ⭐ `B-232` item 6: **the same people, by the same names, with the same
    /// sync line, as the File Manager's rows** — and the row knows its folder,
    /// so its title can open it. A viewer has no sync line; a member with a
    /// record and no sync yet says so.
    #[test]
    fn a_folder_row_names_people_carries_their_sync_and_knows_its_folder() {
        let mut edit = AudienceMember::direct("ANA", T);
        edit.versions = true;
        let folder = Share::folder(ME, "f0", "Trip", vec![edit, AudienceMember::direct("BOB", T)], T);
        let name = |pid: &str| match pid {
            "ANA" => "Ana".to_string(),
            other => other.to_lowercase(),
        };
        let sync = |f: &str, pid: &str| (f == "f0" && pid == "ANA").then_some(None);
        let rows = SharingWindow::rows_named(vec![folder], ME, &name, &sync);
        assert_eq!(rows[0].folder.as_deref(), Some("f0"));
        let AudienceView::Peers(people) = &rows[0].audience else { panic!("{:?}", rows[0].audience) };
        let seen: Vec<(&str, Option<&str>)> =
            people.iter().map(|p| (p.label.as_str(), p.sync.as_ref().map(|m| m.state()))).collect();
        assert_eq!(seen, vec![("Ana", Some("none")), ("bob", None)]);

        let site = prefix_share(&format!("/{ME}/sites/blog/"), Audience::Public);
        assert_eq!(SharingWindow::rows_named(vec![site], ME, &name, &sync)[0].folder, None);
    }
}
