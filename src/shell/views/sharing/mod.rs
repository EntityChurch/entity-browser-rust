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
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            description: "What this peer has shared, with whom, and how to take it back", // i18n-ignore — dead_code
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
                Box::new(window)
            },
        }
    }

    /// Project every published share into a row. Pure over `(shares, owner)` —
    /// the tree read is the caller's.
    pub fn rows_of(shares: Vec<Share>, owner: &str) -> Vec<ShareRow> {
        let mut rows: Vec<ShareRow> = shares
            .into_iter()
            .map(|share| {
                let kind = classify(&share, owner);
                let grants = share.grants(owner);
                let may_watch = grants
                    .iter()
                    .any(|g| g.handlers.include.iter().any(|h| h == "system/subscription"));
                let audience = audience_of(&share.audience);
                // *It may notify us* is the derived delivery callback, and it
                // is authored for **named peers only** — see
                // `share::union_delivery_callback`. Deriving the display from
                // the same two facts the authoring derives from is what keeps
                // the row true: a publication may be polled by anyone and
                // followed by nobody.
                let may_notify = may_watch && matches!(audience, AudienceView::Peers(_));
                ShareRow {
                    id: share.id(),
                    title: share.title.clone(),
                    kind,
                    target: match &share.target {
                        ShareTarget::Blob(h) => h.to_hex(),
                        ShareTarget::Prefix(p) => p.clone(),
                    },
                    audience,
                    may_watch,
                    may_notify,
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

    #[allow(dead_code)] // called from the WASM render path
    pub fn render_output(&self, peers: &Peers) -> SharingOutput {
        SharingOutput {
            rows: Self::rows_of(crate::domain::share::read_own_shares(peers, &self.peer_id), &self.peer_id),
            notice: self.notice.borrow().clone(),
        }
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
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            *self.notice.borrow_mut() = Some(crate::i18n::t("sharing.err_unrouted", &[]));
            return;
        };
        let shares = crate::domain::share::read_own_shares(peers, &self.peer_id);
        // Which policy keys the take-back narrows: what the answer is read from.
        let taken = shares.iter().find(|s| s.id() == share_id);
        let keys = taken.map(|s| crate::domain::share::policy_keys(&s.audience)).unwrap_or_default();
        let publication = taken.is_some_and(|s| matches!(s.audience, Audience::Public));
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
        // ⛔ Said from the tree, never on the row (`B-176` item 4): until every
        // revoke has answered a connected grantee still reads, so the line is
        // at most *no new access* until then. The render follows it.
        let row_path = crate::app_paths::share_path(crate::app_paths::APP_ID, &self.peer_id, share_id);
        *self.share_ack.borrow_mut() = Some(crate::shell::monitor::save_ack::ShareAck::new(
            &self.peer_id,
            row_path,
            keys,
            true,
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

fn audience_of(audience: &Audience) -> AudienceView {
    match audience {
        Audience::Public => AudienceView::Anyone,
        Audience::Direct(members) if members.is_empty() => AudienceView::NobodyYet,
        Audience::Direct(members) => AudienceView::Peers(
            members
                .iter()
                .map(|m| PeerView {
                    label: crate::shell::views::short_pid(&m.grantee),
                    peer_id: m.grantee.clone(),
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
        if event.as_str() == TAKE_BACK_EVENT {
            self.take_back(peers, value);
        }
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
            versions: false, // F-12: the person's act; default NO
            copy_of: None,
            unsettled: false,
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
        assert!(!rows[0].may_notify, "nobody to notify us");

        let public = prefix_share(&format!("/{ME}/sites/blog/"), Audience::Public);
        let rows = SharingWindow::rows_of(vec![public], ME);
        assert_eq!(rows[0].audience, AudienceView::Anyone);
    }

    /// ⛔⛔ **The *may notify us* column is the disclosure of `K-25`'s cost**,
    /// and it has to match what `share::union_delivery_callback` authors: named
    /// peers get the delivery callback, a publication never does.
    #[test]
    fn only_a_named_peers_row_says_it_may_notify_us() {
        let to_peer = prefix_share(
            &format!("/{ME}/app/chat/ROOM/messages/"),
            Audience::Direct(vec![AudienceMember::direct("ALICE", T)]),
        );
        let rows = SharingWindow::rows_of(vec![to_peer.clone()], ME);
        assert!(rows[0].may_watch, "a share carries a watch (A-130)");
        assert!(rows[0].may_notify, "and a named peer may deliver to us (K-25)");
        // The authoring side agrees — same two facts, one rule.
        let entries = crate::domain::share::policy_entries(&[to_peer], ME, &[]);
        let (_, grants) = &entries[0];
        assert!(grants.contains(&crate::domain::share::delivery_callback_grant()));

        let public = prefix_share(&format!("/{ME}/app/feed/"), Audience::Public);
        let rows = SharingWindow::rows_of(vec![public.clone()], ME);
        assert!(rows[0].may_watch, "anyone granted a read may also watch");
        assert!(
            !rows[0].may_notify,
            "⛔ a publication is polled by anyone and followed by nobody"
        );
        let entries = crate::domain::share::policy_entries(&[public], ME, &[]);
        let (_, grants) = &entries[0];
        assert!(!grants.contains(&crate::domain::share::delivery_callback_grant()));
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

    /// The take-back label follows the ACT, not the mechanism: three verbs,
    /// because *stop offering a file*, *stop listing what I offer* and *stop
    /// sharing a thing* are three different sentences to a person.
    #[test]
    fn the_take_back_verb_follows_the_kind() {
        assert_eq!(ShareKind::File.take_back_key(), "sharing.stop_offering");
        assert_eq!(ShareKind::OfferList.take_back_key(), "sharing.stop_listing");
        assert_eq!(ShareKind::Conversation.take_back_key(), "sharing.stop_sharing");
    }
}
