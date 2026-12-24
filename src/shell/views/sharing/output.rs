//! Renderer-neutral output for the **Sharing** window — *who can see this?*
//!
//! One row per share this peer has published ([`crate::domain::share::read_own_shares`]),
//! projected into the four things a person asks about a grant: **what** it is,
//! **who** holds it, **what they may do** with it, and **how to take it back.**
//!
//! ⛔ **Every field here is derived from a share record, never from a policy
//! table read.** The two are not the same claim: the records are what we
//! *intend*, the table is what the kernel *enforces*, and the reconcile between
//! them is asynchronous (`share::ShareSync`). A surface that showed the records
//! while implying it had read the table would be the shape `AP83` names — a
//! surface that counts and one that shows, disagreeing. ⇒ the window says *this
//! is what you have shared*, and `B-105` is the row that adds *and here is what
//! your peer's policy table actually holds*.

/// What kind of thing a share points at, in a person's words.
///
/// Derived from the target (`share::ShareTarget`) and — for a prefix — from the
/// **well-known prefixes of this app**. ⚠ A kind is a *presentation* fact: it
/// decides a label and a verb, never an authority. The grant is the authority
/// and the prefix is just where the thing lives (`AP57`, `B-9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareKind {
    /// A single file, by content hash — one of this peer's offers.
    File,
    /// The offer *list* itself: *peers may see what I am offering* (`B-102`).
    OfferList,
    /// One side of a conversation — the messages we write in one room.
    Conversation,
    /// A content site we publish.
    Site,
    /// Our feed.
    Feed,
    /// A folder of the person's files (`APP-CONVENTION-FILES` `files/{id}/`).
    Folder,
    /// A tree prefix we have no better word for. **Shown with its path** — a
    /// surface that cannot name what it shares must at least not hide it.
    Subtree,
}

impl ShareKind {
    /// The i18n key for this kind's label.
    pub fn label_key(&self) -> &'static str {
        match self {
            ShareKind::File => "sharing.kind_file",
            ShareKind::OfferList => "sharing.kind_offer_list",
            ShareKind::Conversation => "sharing.kind_conversation",
            ShareKind::Site => "sharing.kind_site",
            ShareKind::Feed => "sharing.kind_feed",
            ShareKind::Folder => "sharing.kind_folder",
            ShareKind::Subtree => "sharing.kind_subtree",
        }
    }

    /// The i18n key for the take-back button. *Stop offering* for a file,
    /// *stop listing* for the list, *stop sharing* for everything else — the
    /// three say different things to a person and the copy follows the act.
    pub fn take_back_key(&self) -> &'static str {
        match self {
            ShareKind::File => "sharing.stop_offering",
            ShareKind::OfferList => "sharing.stop_listing",
            // The same words as the File Manager's, for the same act: a
            // folder's share ends every member's access at once.
            ShareKind::Folder => "files.stop_sharing_everyone",
            _ => "sharing.stop_sharing",
        }
    }
}

/// Who holds a share.
///
/// ⛔ **`NobodyYet` is NOT `Anyone`**, and keeping them apart is the whole
/// reason this is an enum: `APP-CONVENTION-SHARE` §2.2 makes an empty audience
/// *an authored share with no members yet*, and `SHARE-7` is the vector that
/// makes reading it as public fail loudly. A surface that folded the two would
/// tell a person their private draft is world-readable, or the reverse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudienceView {
    /// A publication: anyone who can reach this peer. No audience exists, and
    /// §2.5 forbids implying we know who fetched it.
    Anyone,
    /// A record naming peers, each with its own policy entry and minted token.
    Peers(Vec<PeerView>),
    /// Authored, handed to nobody.
    NobodyYet,
}

/// One audience member, as a person reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerView {
    /// The person's own label for the peer where we have one, else a short id.
    pub label: String,
    /// The full peer id — shown in monospace, because it is the thing a person
    /// compares when it matters.
    pub peer_id: String,
    /// ⭐ **Their role, for a folder** (`B-227` slice 3, `DESIGN-2026-11-29-a`
    /// §4(f)): `Some(true)` *Can edit*, `Some(false)` *Can view* — read from
    /// the member's own entry, the field the grants are derived from (`AP82`).
    /// `None` for every other kind, which has no roles.
    pub can_edit: Option<bool>,
    /// ⭐ How syncing with them stands, for a folder member this peer syncs
    /// with — the same line, in the same words, as their row in the File
    /// Manager (`B-232` item 6). `None` for a viewer and for every other kind.
    pub sync: Option<crate::shell::views::files::output::MemberSync>,
}

/// One row of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareRow {
    /// `share::Share::id` — the take-back handle.
    pub id: String,
    pub title: String,
    pub kind: ShareKind,
    /// The target in full: a path for a prefix share, the content hash for a
    /// blob. Always shown for [`ShareKind::Subtree`], available for the rest.
    pub target: String,
    pub audience: AudienceView,
    /// The person's folder this share is of (`files/{id}/`) — the row's title
    /// links to it, where each person's own acts are. `None` for other kinds.
    pub folder: Option<String>,
    /// The share carries a `system/subscription` entry, so the holder may
    /// **watch** and not merely read (`A-130`).
    pub may_watch: bool,
    /// ms since epoch, our clock, as the record carries it.
    pub created_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharingOutput {
    /// The peer whose shares these are — what a folder link opens on.
    pub peer_id: String,
    pub rows: Vec<ShareRow>,
    /// Set after a take-back, so the surface says what happened rather than
    /// only showing a row disappear.
    pub notice: Option<String>,
    /// ⭐ **Full access** (`DESIGN-2026-12-21-b` §4): who a computer you manage says holds it.
    pub full_access: Vec<FullAccessRow>,
    /// What the last *Take back* did: the words, and whether it failed. Session-only, like `notice`.
    pub full_access_notice: Option<(String, bool)>,
}

/// One holder of full access on one computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullAccessRow {
    /// Who holds it: the name you gave, else its short id; *checking* until B's record is read.
    pub peer: String,
    /// The computer that gave it.
    pub on: String,
    /// `"{host}\x1f{peer_id}"` for *Take back*; `None` until the holder's peer id is known.
    pub take: Option<String>,
}
