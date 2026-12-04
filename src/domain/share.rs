//! A **Share** — a titled grant.
//!
//! This module is the executable form of the claim in
//! `DESIGN-SHARE-FOLLOW-AND-THE-GRANT-AS-INTERFACE`: capability, peer
//! management and the extension roster are not three systems to integrate, they
//! are three projections of one tuple —
//!
//! ```text
//! GrantEntry { handlers, operations, resources, peers }
//!              which ext  which verb  what       who
//! ```
//!
//! A share is a **human title over one grant entry**. `resources` is what is
//! shared; **the audience is the `grantee`, reached through [`policy_key`]** —
//! *not* the grant's `peers` axis, which is the network dimension ("against
//! whose namespace may this be spent"). We had that wrong until arch ruled Q6
//! on 2026-08-17; the trap is that the two things are both informally called a
//! "peer pattern" and V7 §6.2 says so explicitly.
//!
//! It is deliberately **not** a second, softer permission system beside the
//! real one: there is one authority model, and a share is its label. That is
//! why [`Share::grant`] exists and why every audience question routes through
//! [`policy_key`] rather than through a bespoke `is_visible_to` predicate — a
//! predicate would be the second system arriving by the back door.
//!
//! ## Publishing is a write; authoring is a reconcile
//!
//! Two halves that must not be fused, and fusing them is the mistake this
//! module already made once and reverted:
//!
//! - [`publish_share`] / [`withdraw_share`] write (or drop) the manifest. That
//!   is all they do, which is why they are callable from a spawned ingest task.
//! - [`ShareSync`] watches the shares prefix and runs [`reconcile_pass`]: it
//!   re-authors the `system/capability` policy entries the *complete* current
//!   set implies, and for anything withdrawn **revokes the tokens already
//!   issued** under it — narrowing an entry alone ends nothing for a peer
//!   already connected (`B-164`).
//!
//! Authoring needs the whole set (the union rule, [`policy_entries`]), and a
//! withdrawal needs to know what was authored before — so the pass reads the
//! shares **by dispatch** (never the Worker mirror, which can list nothing
//! before its snapshot lands) and keeps what it authored in a **ledger in the
//! tree**, never in a field. A crash at any point is finished by the next
//! boot's pass.
//!
//! ⭐⭐ **ENFORCEMENT IS ON, ON BOTH ARMS, AND THESE GRANTS ARE NO LONGER INERT.**
//! What stood here — *"enforcement is still off … do not read a `Peer` audience
//! as a control today"* — was true when written and is **deleted with the
//! posture it described** (`AP89`), not left standing beside it:
//!   · **`I-1`** (`entity-core-rust` `a46471c`) removed `debug_open_grants: true`
//!     from all four `PeerManager` constructors ⇒ the browser arms enforce.
//!   · **`B-107`** (2026-11-10) inverted the desktop backend's default ⇒ the last
//!     peer in this product that handed out `handlers:["*"]` no longer does.
//!
//! The design bet that paragraph was making paid off exactly as written: the
//! grants were *shaped* to become enforcement, so the cutover **was** a posture
//! flip and not a redesign. ⇒ **A `Peer` audience IS a control now** — and the
//! consequence runs the other way, which is the part to hold on to: an audience
//! this module fails to author is a capability nobody has, so a feature that
//! "worked" before the flip and does not now is this module not being called
//! (`B-102` was exactly that, and `B-110` was — closed 2026-11-10 by
//! [`Share::feed`] and [`crate::domain::feed::feed_disclosure`], which is the act that was
//! missing rather than a mechanism that was).
//!
//! ## Namespace — the TYPE converges, the PATH does not (Q2, ruled)
//!
//! Arch ruled Q2 on 2026-08-17: shares are an **L5 application convention**,
//! and what the convention specifies is a **type vocabulary and no tree path**.
//! So the type tags are `app/share/*` — the cross-impl contract, and the index
//! key for the `type_filter` query that aggregates across peers — while the
//! *path* (`app/entity-browser/shares/`, [`crate::app_paths::share_path`])
//! stays application-local and is nobody else's business.
//!
//! ## The audience model is a TYPE split, not a field value (§2.5, A-5/A-5b)
//!
//! We emitted `app/share/manifest` with a flat body for two months while
//! `APP-CONVENTION-SHARE` §2 declared `app/share/record`; that was the
//! application tier's only `divergent-family` — two seats, **zero tags in
//! common** — and it was ours to fix. Closed 2026-09-10.
//!
//! **It was never a rename.** The body diverged on four axes at once, and
//! shipping the new tag over the old body would have published entities that
//! *claim* to be `app/share/record` and fail to decode at a conformant reader —
//! strictly worse than the honest divergence, because the failure moves from
//! *"we cannot find your shares"* to *"your shares are corrupt"*:
//!
//! | axis | was | is |
//! |---|---|---|
//! | audience | a token string, `"public"` / `"peer:X"` / `"self"` | **the TYPE** ([`SHARE_PUBLICATION_TYPE`]) plus `[* audience-entry]` |
//! | target | flat sibling keys `blob` / `prefix` | one **tagged** union, §2.2 |
//! | provenance | a self-declared `from` field | the **namespace**, §4 |
//! | authorship time | absent | `created_at`, REQUIRED |
//!
//! **A public share is a different type, not an audience value** — and the
//! reason is that every in-field encoding breaks something already
//! load-bearing. The empty array is taken (*authored, no members yet* — which
//! is the **self-only** state, §2.2 / SHARE-7), a sentinel `grantee` makes that
//! field accept a value that is not a peer-id, and a sibling flag leaves two
//! fields able to disagree with no way for the schema to forbid it. §2.4
//! refused the identical move on the identical grounds when it declined to
//! unify `app/share/follow` with `app/feed/follow`.
//!
//! So [`Audience`] has **two** variants, and `Public` and *self-only* are
//! different variants rather than two values of one — SHARE-7 exists because
//! reading an empty audience as public is the intuitive-and-wrong answer, and a
//! type that cannot express the confusion cannot ship it.
//!
//! ## What we deliberately do NOT put on the wire
//!
//! **Only the declared fields are emitted.** V7 §2.6 makes unknown fields
//! MUST-ignore, so extension fields would interoperate — but SHARE-1/SHARE-2
//! assert that *"the record encoding is byte-stable cross-impl"*, and an
//! encoder that always adds a key of its own can never reproduce a joint
//! fixture's bytes. That is `G-PIN-4`'s lesson arriving one convention early:
//! whatever publishes first is the baseline, so publish the declared shape.
//!
//! Three fields left the wire and the first is an improvement, not a cost:
//!
//! - **`from`** — the publisher is the **namespace**. §4 requires a mirrored
//!   share to sit at `/{publisher}/…` verbatim, so the path is a *fact* where a
//!   `from` field is a stranger's *self-declared claim* about their own
//!   identity. [`decode_share`] therefore takes the publisher as an argument.
//! - **`kind`** — `File` / `Site` was derivable from the target tag in every
//!   case we construct, i.e. C15's two-expressions-of-one-fact. Callers match
//!   [`ShareTarget`].
//! - **`size`** — **a stated bound.** A blob share's size is no longer
//!   persisted. It is recoverable (the content store knows the blob's length)
//!   and a surface that wants it must look it up; today's live file-transfer
//!   listing reads `file_offer`'s own manifest, which is untouched.
//!
//! That split is not a compromise, it is the model: V7 §1.4 requires a mirror
//! of a remote peer's data to sit at *their* path verbatim under `/{them}/…`,
//! so a peer mirroring us copies **our** prefix. Path convergence is therefore
//! neither required nor wanted — *"paths are convention; the entity graph is
//! coherence."* (`REVIEW-THE-UNIVERSAL-NAMESPACE-AND-THE-SHAPE-OF-A-SHARE-2026-08-17`.)
//!
//! ## Groups (Q7, ruled — shippable, not yet shipped)
//!
//! [`Audience`] still has no `Group` variant, but the reason has changed. Q7 is
//! **ruled**: check-time resolution is foreclosed (an id-scope is matched as
//! literal identifiers — F40), and the shape is **per-member minted tokens,
//! revoked on leave**. That falls out of what this module already writes: one
//! policy entry per member, each minting a token whose `grantee` is that member.
//! The honestly-open half is the **join** side — a member who joins after
//! authoring gets nothing until someone re-authors — and any surface offering
//! groups must say so rather than imply it away.

#![allow(dead_code)] // site shares + the read-side listing land in the next slice

use entity_capability::{GrantEntry, IdScope, PathScope, POLICY_FALLBACK_SEGMENT};
use entity_ecf::{bytes as ecf_bytes, integer, text, to_ecf, uinteger, Value};
use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::files::file_offer::{FileOffer, NAMESPACE};

/// `app/share/record` — a share **with** an audience (§2.2).
///
/// A counterpart *lists this on our tree*, so like the offer manifest it
/// preceded, this is app-tier state read by strangers — keep the decoder total
/// ([`decode_share`]).
///
/// **`app/share/*`, not `app/entity-browser/share`** — the L5 convention
/// namespace ruled by arch's `PROPOSAL-SHARE-AS-GRANT-AND-THE-AUDIENCE-CARRIER`
/// §2.1, following `app/embed/{media_type}` and `app/site-*`. A cross-impl
/// convention under one app's prefix is the reinvention the applications domain
/// exists to prevent.
///
/// **This is a TYPE tag, not a tree path**, and the distinction is load-bearing:
/// aggregation across peers is a `type_filter` query with no peer filter (the
/// shape `content_site::discovery::list_all_sites` already uses), so the *type*
/// is the cross-peer index key while the *path* stays application-local. Arch's
/// ruling is explicitly a type vocabulary and no tree path — see
/// `REVIEW-THE-UNIVERSAL-NAMESPACE-AND-THE-SHAPE-OF-A-SHARE-2026-08-17` §4.
pub const SHARE_RECORD_TYPE: &str = "app/share/record";

/// `app/share/publication` — a share with **no** audience (§2.5).
///
/// `share-record` minus `audience`, **and nothing else differs**: the audience
/// model is the only axis the split turns on, so it is the only field that
/// moves. Arch corrected their own first CDDL draft here, which had narrowed
/// `target` to a bare `content: content-hash` and would have re-blocked every
/// [`ShareTarget::Prefix`] share we publish.
///
/// **A publication carrying an `audience` field is invalid** and
/// [`decode_share`] refuses it — SHARE-8, and it is a refusal rather than a
/// tolerated extra key precisely because §2.6's MUST-ignore rule would
/// otherwise silently launder the one shape this type exists to exclude.
pub const SHARE_PUBLICATION_TYPE: &str = "app/share/publication";

/// `app/share/audience-entry` — one audience member's binding within a record
/// (§2.3). Carried **inline** in the record's `audience` array as an
/// entity-shaped `{type, data}` map, which is why it has a type tag despite
/// never being stored at a path of its own.
pub const AUDIENCE_ENTRY_TYPE: &str = "app/share/audience-entry";

// ---------------------------------------------------------------------------
// Target / audience
// ---------------------------------------------------------------------------

/// What the share points at, and what the grant is derived from — which is why
/// an unknown target is fatal to a decode where an unknown `via` is not.
///
/// **Tagged, per §2.2's `share-target`** — `{tag: "blob", hash}` /
/// `{tag: "prefix", path}`. The old encoding put `blob` and `prefix` at the top
/// level as sibling keys and inferred the variant from which one was present,
/// which is the untagged ambiguity the CDDL's comment rules out by hand.
///
/// It is deliberately **not** an `entity-ref`: a share is over the sharer's own
/// content on the sharer's own peer, so the authority term is already known and
/// naming it again would be a third place to put the wrong peer
/// (`APP-CONVENTION-REFERENCE` §3.4's implied-authority form, the rung `site:`
/// occupies).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareTarget {
    /// A content blob, by hash. The bytes live in `system/content`; the share
    /// is what gives the hash a filename.
    Blob(Hash),
    /// A tree prefix on our own peer, fully qualified and trailing-slashed.
    Prefix(String),
}

/// How an audience member came to be in the list. **Informative, for UI** —
/// §2.3 is explicit that `"group"` records that a group membership produced
/// this entry *at authoring time* and is **not** resolved at check time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudienceOrigin {
    Direct,
    Group,
}

impl AudienceOrigin {
    pub fn as_token(&self) -> &'static str {
        match self {
            AudienceOrigin::Direct => "direct",
            AudienceOrigin::Group => "group",
        }
    }

    /// `None` for an unrecognised token. Safe to drop because this field
    /// reaches no authority decision — it is a UI hint, and §2.3 closes the
    /// vocabulary at two values. Contrast the target, where an unreadable
    /// variant fails the whole decode.
    pub fn from_token(s: &str) -> Option<Self> {
        match s {
            "direct" => Some(AudienceOrigin::Direct),
            "group" => Some(AudienceOrigin::Group),
            _ => None,
        }
    }
}

/// One audience member — §2.3's `app/share/audience-entry`.
///
/// `grantee` is **the audience**: it matches the minted token's `grantee`, and
/// it is what [`policy_keys`] files the share under. There is no group
/// identifier anywhere in the check path (§3, and both alternatives are
/// foreclosed by landed core text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudienceMember {
    pub grantee: String,
    pub via: Option<AudienceOrigin>,
    /// ms since epoch, authoring peer's clock.
    pub added_at: u64,
}

impl AudienceMember {
    /// A directly-named member.
    pub fn direct(grantee: impl Into<String>, added_at: u64) -> Self {
        AudienceMember {
            grantee: grantee.into(),
            via: Some(AudienceOrigin::Direct),
            added_at,
        }
    }
}

/// Who a share is for — **and which of the two types it is**.
///
/// This is the axis the §2.5 split turns on, so it is not a field on the wire
/// at all: `Public` *is* [`SHARE_PUBLICATION_TYPE`] and `Direct` *is*
/// [`SHARE_RECORD_TYPE`]. An audience reaches the capability layer through
/// [`policy_keys`] and **nowhere else** — never the grant's `peers` axis, which
/// is the network dimension (see [`Share::grant`]), and never an
/// `is_visible_to` predicate, which would be a second authority system arriving
/// by the back door.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// Anyone who can reach us — **`app/share/publication`**. No audience, no
    /// per-member token, pull-only. Today's file offers are all of these.
    ///
    /// **The publisher cannot know who fetched it** and §2.5 forbids an
    /// implementation presenting it as though it can.
    Public,
    /// **`app/share/record`** — the members, in authored order.
    ///
    /// **EMPTY IS SELF-ONLY, NEVER PUBLIC.** §2.2 keeps the empty array's
    /// meaning as *an authored share with no members yet*, and SHARE-7 is the
    /// vector that makes reading it as public fail loudly. That is why `Public`
    /// is a sibling variant rather than a value in here: the confusion the
    /// vector guards against is not expressible in this type.
    Direct(Vec<AudienceMember>),
}

impl Audience {
    // NOTE: there was a `peers_scope()` here, and its removal is the point.
    // It turned an audience into the grant's `peers` axis, which is the
    // network dimension and not an audience carrier at all — see the comment
    // at [`Share::grant`]. Do not reintroduce it: an audience reaches a grant
    // through [`policy_keys`] and nowhere else, exactly as this module's doc
    // says of `is_visible_to`.

    /// Published, handed to nobody — a `record` with an empty audience.
    pub fn self_only() -> Self {
        Audience::Direct(Vec::new())
    }

    /// Exactly one named peer.
    pub fn peer(grantee: impl Into<String>, added_at: u64) -> Self {
        Audience::Direct(vec![AudienceMember::direct(grantee, added_at)])
    }

    /// Authored, with no members yet. **Distinct from [`Audience::Public`]**,
    /// and the whole reason SHARE-7 exists.
    pub fn is_self_only(&self) -> bool {
        matches!(self, Audience::Direct(m) if m.is_empty())
    }

    /// Which of the two type tags this audience is published under.
    pub fn entity_type(&self) -> &'static str {
        match self {
            Audience::Public => SHARE_PUBLICATION_TYPE,
            Audience::Direct(_) => SHARE_RECORD_TYPE,
        }
    }
}

// ---------------------------------------------------------------------------
// The share
// ---------------------------------------------------------------------------

/// One published thing, with a title and an audience.
///
/// **Two fields are not on the wire** and the module doc says why: `from` is
/// read back from the *namespace* rather than trusted from the body, and
/// `size` is no longer persisted at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    /// Human name. For a file this is its filename; for a site, its title.
    /// **Not an identifier** (§2.2) — [`Share::id`] is.
    pub title: String,
    pub target: ShareTarget,
    pub audience: Audience,
    /// Optional human-facing description (§2.2's `? note`). Carried so a
    /// decode/re-encode of another peer's record does not silently drop it.
    pub note: Option<String>,
    /// ms since epoch, sharer's clock. **REQUIRED on the wire**, so it is a
    /// field the caller supplies rather than something the codec invents —
    /// which keeps [`share_entity`] pure and every fixture deterministic.
    /// `EXTENSION-CLOCK` is local state; this is not a coordination point.
    pub created_at: u64,
    /// Size in bytes where meaningful (files). `None` for a prefix share, whose
    /// size is not known without walking it.
    ///
    /// **Not persisted** — see the module doc. A decode always yields `None`;
    /// it survives only in a `Share` built in-process from a
    /// [`crate::domain::files::file_offer::FileOffer`].
    pub size: Option<u64>,
    /// The peer that published it.
    ///
    /// **Read from the namespace, never from the body.** §4 requires a
    /// mirrored share to live at `/{publisher}/…` verbatim, so the path is a
    /// fact about who authored it while a `from` field would be a stranger's
    /// self-declared claim about their own identity. [`decode_share`] takes it
    /// as an argument for exactly that reason.
    pub from: String,
    /// ⭐⭐⭐ **Does this share carry the folder's VERSIONS?** — `FILES` DRAFT 3
    /// **F-12**, and arch's `A-131` ruling (`ROUTING-2026-11-10-d`).
    ///
    /// Reading a folder is `system/tree` + `system/content` **plus the watch**;
    /// **following its versions is a separate grant** — `system/revision`
    /// `fetch` + `fetch-entities` on the prefix — because it discloses every
    /// retained past version **including files the person deleted**, as deep as
    /// the granter's retention goes (`H-1`). **Fetched versions cannot be
    /// recalled.**
    ///
    /// ⛔⛔ **It is a WIRE field and not a host flag, and that is F-12's third
    /// MUST, not our preference:** *"A host's private flag is not an expression
    /// of it, because another peer cannot read it."* One act of the person is
    /// one record, and [`Share::grants`] **derives** the policy entries from it.
    ///
    /// ⚠ **`false` is the fail-closed direction and is ABSENT on the wire.**
    /// A decoder that has never heard of this field reads a share as a *live
    /// view* (F-12's term) rather than inventing a versions grant — and a
    /// `false` we emitted would make *the person said no* and *we cannot tell*
    /// the same bytes, which F-12's disclosure sentence has to be able to
    /// distinguish.
    ///
    /// ⚠ **Provisionally named.** `APP-CONVENTION-SHARE` 0.2.2 has no field for
    /// this; arch asked us to *"name it provisionally, build it, and send us the
    /// shape"*, and it becomes the share convention's amendment. Routed in
    /// `ROUTING-2026-11-10-f` as `history`, **renamed to `versions` the same
    /// day** — `EXTENSION-HISTORY` is a different extension and F-12's own
    /// subject is REVISION's version DAG (`A-139`).
    pub versions: bool,
    /// ⭐ **This folder is the sharer's kept copy of `peer`'s folder `folder`** —
    /// the second direction of a sync (`crate::domain::files::folder_sync`'s *follow back*).
    ///
    /// A follower that keeps a folder shares its copy back to the owner, and
    /// this field is how the owner knows which of **its** folders the copy is
    /// of, since a kept folder has a new id (`B-114`). It is the sharer's
    /// **claim**, and is treated as one: the owner follows it only when the
    /// folder it names is the owner's own and the owner shares that folder
    /// with this sharer **with versions** — the owner's own consent, read from
    /// the owner's own records (`folder_sync::follow_back_for`).
    ///
    /// ⚠ **Provisionally named, like [`Self::versions`] was** — not in
    /// `APP-CONVENTION-SHARE`; routed to arch as an amendment. Absent on the
    /// wire when `None`, and a malformed value decodes to `None`: the
    /// fail-closed reading is *not a copy of anything*, which makes the owner
    /// follow nothing.
    pub copy_of: Option<CopyOf>,
    /// ⭐ **The sharer has conflicts open on this folder** — its head holds
    /// placeholders a person has not settled yet, so a follower must not take it
    /// as settled (`B-136` §3, arch `A-146`).
    ///
    /// `EXTENSION-REVISION` §2.2 makes a conflict peer-local, and a merge version
    /// with open conflicts travels exactly like a settled one: a follower
    /// fast-forwards onto the placeholder and is never told. Until arch rules on
    /// how a version says so, the sharer says it here and a follower holds its
    /// pull while it is set ([`crate::domain::files::folder_sync::sync`]).
    ///
    /// ⚠ **Provisional, like [`Self::copy_of`].** Emitted only when `true`;
    /// absent or anything but `true` decodes to `false` — the hold is a courtesy
    /// a malformed record cannot turn into a stall.
    pub unsettled: bool,
}

/// [`Share::copy_of`]: whose folder a shared folder is the kept copy of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyOf {
    pub peer: String,
    pub folder: String,
}

impl Share {
    /// The path segment this share is published under.
    ///
    /// A blob share keys by **hex of the blob hash** — content-derived, so
    /// re-sharing identical bytes is an idempotent overwrite rather than a
    /// duplicate row (the property today's offers already rely on). A prefix
    /// share keys by a slug of the prefix, for the same reason: re-sharing the
    /// same prefix must land on the same row.
    pub fn id(&self) -> String {
        match &self.target {
            ShareTarget::Blob(h) => h.to_hex(),
            ShareTarget::Prefix(p) => slug(p),
        }
    }

    /// **The interface, executable.** Derive the grant entries this share *is*
    /// — **one per handler**.
    ///
    /// `owner` is our own peer id — the peer whose tree holds both the share
    /// manifest and the thing it points at.
    ///
    /// The scopes are exactly the two reads a puller performs, and they are the
    /// pair buildout item 22 names as uncovered: `system/tree` to find and read
    /// the manifest, `system/content` to fetch the bytes. Read-only by
    /// construction — there is no write operation in the scope and a share must
    /// never grow one, because "share" means "you may read this", and a
    /// stranger writing into our tree is a different feature with a different
    /// name.
    ///
    /// # ⛔⛔ Why ONE ENTRY PER HANDLER, and why that is not a style choice
    ///
    /// This returned a **single** `GrantEntry` naming both handlers until
    /// 2026-11-09, and **that entry authorized nothing the moment enforcement
    /// came on.** The §3 advertisement discipline — *a peer MUST NOT grant
    /// authority it does not advertise it serves* — is applied in
    /// `assemble_inbound_grants` as
    /// `advertised.iter().any(|a| grant_axes_subset(entry, a, …))`, and
    /// `advertised_served_scope` emits **one advertised entry per registered
    /// handler pattern**. So the test asks *is this grant entry a subset of
    /// some SINGLE advertised entry* — and a two-handler entry is a subset of
    /// neither the `system/tree` advertisement nor the `system/content` one.
    /// ⇒ **the whole entry was dropped**, not narrowed, and the share
    /// authorized nothing at all.
    ///
    /// ⚠ **It was invisible for as long as it existed**, because the filter is
    /// skipped under `debug_open_grants` and `PeerManager` set that for every
    /// peer until `entity-core-rust` `a46471c` (`I-1`). The grant was authored,
    /// stored verbatim, echoed back, and gated by four tests — and every read it
    /// was meant to allow was succeeding for a different reason.
    ///
    /// ⭐ **And the split is strictly MORE PRECISE, which is why it is the fix
    /// rather than a workaround.** The old entry granted `system/content:list`
    /// over the share-manifest path and `system/tree:get` over the content
    /// namespace — four combinations, of which two are meaningless. Per-handler
    /// resources say what each handler may actually be asked for.
    ///
    /// ✅ **`K-24` is ANSWERED, and one entry per handler is the CONFORMANT
    /// shape rather than a workaround** (`entity-core-rust`, 2026-11-10). We had
    /// asked whether the kernel's `any()` was the right reading of §3 or whether
    /// the test should be against the **union** of the advertised set. It is
    /// `any()`, and the passage decides it: core §5.6 — *"every child grant must
    /// be covered by **some** parent grant"* — is the four-axis
    /// `scope_subset` attenuation relation, and the 2026-08-05 contents ruling
    /// chose **that** relation for the advertisement filter precisely so the
    /// filter and the capability chain could not diverge.
    ///
    /// ⇒ a union would be a **different relation from attenuation**, and it
    /// would also over-cover: each advertised entry carries **its own** handler's
    /// operations, so a union would cover handler A with handler B's operations.
    /// `entity-core-go` reached the same reading independently — two
    /// implementations on one spec sentence, not a shared bug.
    ///
    /// ⇒ **so there is no pending ruling that could make the old single entry
    /// legal again.** The half of `K-24` they did build is a `warn!` naming any
    /// entry the filter drops, which is what makes the failure mode visible;
    /// the drop itself is correct.
    pub fn grants(&self, owner: &str) -> Vec<GrantEntry> {
        // ── The TREE half: the manifest, the prefix it is discovered in, and
        //    (for a prefix share) the shared subtree itself.
        let mut tree = vec![
            // The manifest itself, so a counterpart can read this row...
            crate::app_paths::share_path(crate::app_paths::APP_ID, owner, &self.id()),
            // ...and list the prefix to discover it in the first place.
            crate::app_paths::shares_prefix(crate::app_paths::APP_ID, owner),
        ];
        if let ShareTarget::Prefix(p) = &self.target {
            // A prefix share grants the subtree — and ONLY the subtree. The
            // `*` is appended to the trailing slash, so `/p/sites/blog/` does
            // not authorize `/p/sites/blog-private/`.
            let p = if p.ends_with('/') { p.clone() } else { format!("{p}/") };
            tree.push(format!("{p}*"));
        }

        // ── The CONTENT half. Content is hash-addressed and served out of the
        //    namespace, so the blob and its chunk closure are reachable through
        //    this one resource, for both target kinds.
        //
        // ⛔⛔ **THE NAMESPACE IS THE SUBJECT'S, NOT A CONSTANT — and it was a
        // constant until 2026-11-10, which would have shipped a folder share
        // that grants the records and not the bytes.** `file_offer::NAMESPACE`
        // ("files") is where an *offer's* bytes are ingested; one of the
        // person's **folders** keeps its bytes in `person_files::NAMESPACE`
        // ("user-files"). A counterpart holding the old grant could list the
        // folder, read every `app/files/file` record, and then take **403** on
        // every `system/content:get` — *"it is shared and none of it opens"*,
        // which reads as corruption rather than as a grant one resource short.
        //
        // ⚠ **Found by writing the gate that asserts the grant names the
        // folder** (`a_folder_share_grants_that_folders_prefix_to_that_peer…`),
        // not by a failing read: no gate here pulls bytes over a folder share
        // yet, so nothing would have gone red.
        //
        // ⛔ **And the namespace's LEAVES, not only the namespace (2026-11-21 (f)).** Since core-rust
        // `5af1adf` (-L, A-67 CONTENT) `system/content:get` admits each hash at its own leaf,
        // `{namespace}/{hex(H)}`, against the caller's grant — and §5.4's exact pattern does not
        // cover a child. With the namespace alone every byte of every share answered *missing*,
        // byte-identical to *not held*: fourteen two-peer rows red, not one of them saying 403.
        // ⚠ Stated bound, unchanged by this: the grant reaches every blob BOUND in that namespace,
        // not only this share's (`B-9`). Before `5af1adf` it reached every blob held at all.
        //
        // ⭐⭐ **`B-189`: one of the person's FOLDERS grants no `system/content`
        // at all.** Its bytes are read through the folder — the files handler's
        // `get-request` on the same prefix the tree half grants — so the grant
        // on the path is the whole of the authority and knowing a hash grants
        // nothing (`crate::domain::files::person_files::handler`). `None` here; the entry is added below.
        //
        // ⛔ **`B-188`: and a subject that keeps no bytes grants none.** A
        // conversation, the feed and a site have no byte of their own in any
        // namespace a remote reader walks, and they granted the offers' one: so
        // the public feed share went on serving a withdrawn offer's bytes to
        // anyone holding its hash (`withdrawal_tests::a_feed_share_reaches_no_bytes_…`).
        let bytes = match (&self.target, self.content_namespace(owner)) {
            (_, Some(ns)) => {
                let ns = format!("/{owner}/system/content/{ns}");
                Some(self.grant_entry("system/content", vec![ns.clone(), format!("{ns}/*")]))
            }
            (ShareTarget::Prefix(p), None) if person_folder_id(p, owner).is_some() => {
                Some(crate::domain::files::person_files::handler::read_grant(p))
            }
            (ShareTarget::Prefix(_), None) => None,
            (ShareTarget::Blob(_), None) => unreachable!("a blob share's bytes are always a namespace's"),
        };

        // ── The SUBSCRIPTION half: *tell me when this changes.*
        //
        // ⭐⭐ **DERIVED from arch's F-11, and it is what makes a share
        // something that can be KEPT CURRENT rather than read once.**
        // `PROPOSAL-APP-CONVENTION-FILES` DRAFT 2 F-11 makes a synced folder a
        // prefix whose version DAG the other side follows, *"standing, by a
        // subscription on the other side's head"* — and a remote subscription
        // dispatches `system/subscription:subscribe` at the **granting** peer
        // (`bindings/sdk/src/subscription.rs`: `entity://{remote}/system/
        // subscription`). A grant naming only `system/tree` and
        // `system/content` cannot authorize it, so **no share could be
        // followed**, only polled.
        //
        // ⚠ **Measured, not reasoned:** every chat gate in
        // `peers::memory_transport_tests` failed `403 capability_denied` on
        // *"capability does not grant access to this handler"* the moment the
        // SDK stopped opening grants (`I-1`), and the handler it names is this
        // one.
        //
        // ⛔ **Why this is not a widening.** `subscribe` over a resource the
        // same grant already permits `get`/`list` on discloses no byte a poller
        // could not have: it changes *when* the reader learns, not *what*. What
        // it does cost is the granter's own work, which is a resource question
        // and the granter's to bound. ⇒ **direction, not ruled** — routed to
        // arch as `A-130`, with the alternative named: a separate *follow*
        // grant, if arch wants *may read* and *may watch* to be two decisions.
        let subscription = match &self.target {
            ShareTarget::Blob(_) => tree.clone(),
            ShareTarget::Prefix(p) => {
                let p = if p.ends_with('/') { p.clone() } else { format!("{p}/") };
                vec![format!("{p}*")]
            }
        };

        // ── The VERSIONS half: *let me follow this folder's version DAG* —
        //    `FILES` DRAFT 3 **F-12**, arch's `A-131` ruling.
        //
        // ⭐⭐⭐ **This is the one grant in this function that discloses bytes
        // the person DELETED**, so it is derived from the record's own field and
        // from nothing else. `revision:fetch` walks the version history from the
        // head and `fetch-entities` serves what those versions name, so a
        // reader holding it can reach **every retained past version of every
        // file**, as deep as this peer's retention goes (`H-1`) — and **what is
        // fetched cannot be recalled.**
        //
        // ⛔ **Absent field ⇒ no entry at all, not an empty one.** An empty
        // entry is how `policy_entries` spells a *withdrawal*, so emitting one
        // here would be a different statement; a share that never granted
        // versions must simply not name the handler.
        //
        // ⚠ **`fetch` + `fetch-entities` and no more.** Not `pull` — that runs
        // at the FOLLOWER's own peer and reaches out, so the granter never
        // dispatches it (`handle_pull`, `entity-core-rust`) — and not `log`,
        // `checkout` or `revert`, which this grant has no reason to authorize.
        // The pair is exactly F-12's realization row.
        //
        // ⚠ A **blob** share has no version DAG to follow (a version is a
        // prefix's), so the field is inert for `ShareTarget::Blob` rather than
        // granting the peer's whole revision surface.
        let versions = match (&self.target, self.versions) {
            (ShareTarget::Prefix(p), true) => {
                let p = if p.ends_with('/') { p.clone() } else { format!("{p}/") };
                Some(format!("{p}*"))
            }
            _ => None,
        };

        let mut out = vec![self.grant_entry("system/tree", tree)];
        out.extend(bytes);
        out.push(self.grant_entry_ops("system/subscription", subscription, &["subscribe", "unsubscribe"]));
        if let Some(resource) = versions {
            out.push(self.grant_entry_ops(
                "system/revision",
                vec![resource],
                &["fetch", "fetch-entities"],
            ));
        }
        out
    }

    /// Which `system/content` namespace **this share's** bytes are in.
    ///
    /// ⛔ **A namespace IS an access boundary** (CONTENT §6.4.1, namespace-scoped:
    /// `get` serves only what `{ns}/{hex(H)}` binds, against the caller's grant
    /// on that leaf) — so this is the whole of what a share's byte grant reaches.
    /// One function, because the alternative is this decision spelled at each
    /// constructor and silently wrong for the next subject somebody adds.
    ///
    /// ⚠ **Deliberately NOT a field on `Share`.** It is derivable from the
    /// target and is not on the wire — a field would be a second copy of a fact
    /// the target already carries, and a decoded share from a counterpart would
    /// have to invent a value for it.
    pub fn content_namespace(&self, owner: &str) -> Option<String> {
        match &self.target {
            // An offer's bytes.
            ShareTarget::Blob(_) => Some(NAMESPACE.to_string()),
            ShareTarget::Prefix(p) => match person_folder_id(p, owner) {
                // ⭐ One of the person's folders: **none.** Its bytes are read
                // through the folder (`crate::domain::files::person_files::handler`, `B-189`).
                Some(_) => None,
                // The offer LIST: its bytes are the offers'.
                None if p.as_str() == crate::app_paths::offers_prefix(crate::app_paths::APP_ID, owner) => {
                    Some(NAMESPACE.to_string())
                }
                // ⛔ Every other prefix — a conversation, a site, the feed —
                // keeps no bytes a remote reader walks, so it names no
                // namespace and [`Share::grants`] grants it no bytes (`B-188`).
                // A subject that gains bytes reads them through its own path,
                // as a folder does, never through a namespace it borrows.
                None => None,
            },
        }
    }

    /// One handler, its own resources, the read pair — see [`Share::grants`]
    /// for why the split is not cosmetic.
    fn grant_entry(&self, handler: &str, resources: Vec<String>) -> GrantEntry {
        self.grant_entry_ops(handler, resources, &["get", "list"])
    }

    /// One handler, its own resources, **its own operations.**
    ///
    /// ⛔ **The operations are a parameter and every value must be a READ.**
    /// `subscribe` is a read (it returns notifications about paths the same
    /// entry already permits `get` on); `get` and `list` are reads. A share
    /// must never carry a mutating operation, because *share* means *you may
    /// read this* — the invariant
    /// `a_grant_is_read_only_and_the_set_names_both_handlers` holds over every
    /// entry this returns, so a new verb added here has to pass it.
    fn grant_entry_ops(&self, handler: &str, resources: Vec<String>, ops: &[&str]) -> GrantEntry {
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![handler.to_string()]),
            resources: PathScope::new(resources),
            operations: IdScope::new(ops.iter().map(|o| o.to_string()).collect()),
            // **`peers` is NOT the audience — it is the network dimension.**
            // V7 §5.2 matches it against
            // `target_peer = extract_peer(execute.data.uri, local_peer_id)` —
            // the peer whose namespace the request *addresses*. For a grant
            // over our own resources that is always `owner`, so populating it
            // with the audience made every named-audience share DENY with a
            // `403` that names nothing (verified: `check_permission`,
            // core-rust `core/capability/src/lib.rs`, defaults this scope to
            // `[local_peer_id]`; the inbound dispatch in
            // `core/peer/src/connection.rs` passes `target_peer = local_pid`).
            //
            // **The audience is carried by the policy key** — see
            // [`policy_key`] — which becomes the `grantee` of the token the
            // capability handler mints (`handle_request` mints with
            // `grantee: author`, and the policy table is keyed on the caller).
            // That is arch's "one minted token per member", produced by the
            // mechanism rather than hand-rolled. Q6, ruled 2026-08-17.
            //
            // Omitted rather than set to `[owner]`: absent means "the local
            // peer", which is exactly right and cannot drift if `owner` is
            // ever threaded differently.
            peers: None,
            constraints: None,
            allowances: None,
        }
    }

    /// Express today's file offer as a share — the generalization, proven by
    /// construction rather than asserted.
    ///
    /// Offers are `Public` because that is what they have always been
    /// (`debug_open_grants`, buildout item 22), so under §2.5 they publish as
    /// **`app/share/publication`**: no audience, no per-member token, pull-only,
    /// which is precisely what an open offer already was.
    ///
    /// `created_at` is a parameter rather than a `Date::now()` inside the
    /// constructor so that the codec has no clock in it and every fixture is
    /// deterministic — the same discipline `published_at` taught us when it made
    /// two runs of one publisher produce different signed heads.
    pub fn from_file_offer(offer: &FileOffer, created_at: u64) -> Self {
        Share {
            title: offer.name.clone(),
            target: ShareTarget::Blob(offer.blob),
            audience: Audience::Public,
            note: None,
            created_at,
            size: Some(offer.size),
            from: offer.from.clone(),
            versions: false, // F-12: the person's act; default NO
            copy_of: None,
            unsettled: false,
        }
    }

    /// ⭐⭐ **The offer LIST, as the share it has always implicitly been**
    /// (`B-102`, decided 2026-11-10).
    ///
    /// # The defect this closes, and why it is not a typo
    ///
    /// A blob share's grants name [`crate::app_paths::share_path`] and
    /// [`crate::app_paths::shares_prefix`] — where the *share manifest* lives.
    /// An offer's manifest lives at [`crate::app_paths::offers_prefix`], and
    /// [`crate::domain::files::file_offer::list_offers`] lists **that**. Two prefixes, one
    /// share: so every per-file share authored by the offer path grants a
    /// counterpart read of a row it has no way to discover, and
    /// `list_offers` against us answered **403** under enforcement.
    ///
    /// ⇒ **this is the product saying the true thing in its own vocabulary:**
    /// *the list of files I am offering is public.* `Audience::Public` is not a
    /// widening — it is what an offer list has been since `debug_open_grants`
    /// (`from_file_offer`'s own note says so) — and it is now **a row a person
    /// can see and take back**, which the implicit version never was.
    ///
    /// One `Prefix` share covers both halves a puller needs: `{offers_prefix}*`
    /// authorizes the listing *and* every manifest under it, and the
    /// `system/content` entry covers the chunk walk (offers and shares already
    /// share one namespace — [`crate::domain::files::file_offer::NAMESPACE`]).
    ///
    /// ⚠ **The narrowing this leaves on the table, named so it is not lost:**
    /// an offer has no audience, so there is no per-peer offer list to grant
    /// per peer. The day an offer gets one, this share stops being `Public` and
    /// becomes one share per audience — and *nothing else changes*, because the
    /// reconcile recomputes the union either way.
    pub fn offer_list(owner: &str, created_at: u64) -> Self {
        Share {
            // i18n-ignore — a wire value, not a label. It travels to a
            // counterpart whose locale is not ours, so translating it at
            // authoring time would bake this session's locale into a published
            // record. A surface that wants to translate it recognises the
            // TARGET (the offers prefix), which is the fact; the title is the
            // fallback a stranger's host shows.
            title: "Offered files".to_string(),
            target: ShareTarget::Prefix(crate::app_paths::offers_prefix(
                crate::app_paths::APP_ID,
                owner,
            )),
            audience: Audience::Public,
            note: None,
            created_at,
            // A prefix share's size is not known without walking it (§2.2).
            size: None,
            from: owner.to_string(),
            // F-12: the person's act, so the default is NO.
            versions: false,
            copy_of: None,
            unsettled: false,
        }
    }

    /// ⭐⭐ **One of the person's FOLDERS, shared with named people** —
    /// `APP-CONVENTION-FILES` F-7's *share* attachment, and the first real
    /// instance of `B-9`'s rule that **privacy is a grant, not a type, a
    /// namespace or a prefix.**
    ///
    /// # Named-audience, because that is what is BUILT — not because a folder may not be public
    ///
    /// ⛔ **The system has no notion that a kind of thing must be public or
    /// must be private.** What a person shares, with whom, and on what terms is
    /// the person's, and the capability system requires nothing of a feed, a
    /// site or a folder (the operator, 2026-11-10: *"it's up to the users what
    /// they wanna share, how they wanna share it, who they wanna share it with,
    /// what their permissions and the capabilities are"*). A default is a
    /// starting position a product applies once and the person can take back;
    /// it is never a statement about what the thing IS.
    ///
    /// So this constructor takes an audience — a list of people, each with
    /// their own policy entry and their own token (§3's per-member model) —
    /// because **that is the attachment that exists.** A folder offered beyond
    /// the people granted it is `APP-CONVENTION-FILES` F-7's **publication**
    /// attachment, which is *"an explicit act, never a side effect of a write"*
    /// (§4.2a), and **we have not built it.** `B-112` owns it. ⇒ the absence of
    /// a public form here is a gap in this product, and a reader of this
    /// function must not take it as a rule about a person's files.
    ///
    /// # Why the whole MEMBER LIST, rather than one share per person
    ///
    /// [`Share::id`] is derived from the target, so every share of one folder
    /// has **one id and one manifest row**. That is not a limitation to work
    /// around — it is §2.2's shape: *the members, in authored order*, and
    /// [`policy_entries`] already turns one record into one grant per member.
    /// ⇒ sharing a folder with a second person **appends**
    /// ([`with_member`]), and stopping with one **removes**
    /// ([`without_member`]), and the reconcile writes an empty entry for the
    /// key that lost its last share — which is what revocation consists of here.
    ///
    /// ⚠ The caller must read the **existing** row first, with an awaited read
    /// (`get_entity_async`), not the synchronous one: on the Worker arm a sync
    /// read answers from a cache mirror that seeds asynchronously (AP41), and a
    /// read-modify-write over a mirror that has not seeded would **silently
    /// un-share the folder with everybody already on the list.**
    ///
    /// `label` is the folder's own label (F-1), which travels with the folder —
    /// so using it as the title is the one thing a counterpart's host can show
    /// that the person would recognise. It is **not** an identifier (§2.2); the
    /// id is the prefix's.
    pub fn folder(
        owner: &str,
        folder_id: &str,
        label: &str,
        members: Vec<AudienceMember>,
        created_at: u64,
    ) -> Self {
        Share {
            title: label.to_string(),
            target: ShareTarget::Prefix(crate::domain::files::person_files::folder_prefix(owner, folder_id)),
            audience: Audience::Direct(members),
            note: None,
            created_at,
            // A prefix share's size is not known without walking it (§2.2).
            size: None,
            from: owner.to_string(),
            // F-12: the person's act, so the default is NO.
            versions: false,
            copy_of: None,
            unsettled: false,
        }
    }

    /// ⭐ **F-12's choice, as the person made it** — does this share carry the
    /// folder's versions?
    ///
    /// ⛔ **A builder rather than a constructor argument, deliberately.** Every
    /// existing caller keeps the fail-closed default, so adding the capability
    /// cannot silently widen a share somebody already wrote — and the calls to
    /// this one function are the complete list a reviewer has to read to find
    /// every surface that can disclose a person's deleted files.
    ///
    /// ⚠ **Between the person's own two devices F-12 makes this a MUST rather
    /// than a choice** — keeping a folder the same *is* following its versions
    /// (F-11). What decides *own device* is the peer the person authorized as
    /// theirs (`B-107`'s dialogue; our `A-133` position), never a string the
    /// sender chose. ⇒ **that caller is not written yet**, which is why this is
    /// a builder and not a policy, and why `B-103` still owns the row.
    pub fn with_versions(&self, versions: bool) -> Share {
        Share { versions, ..self.clone() }
    }

    /// The same share, claiming to be the kept copy of `peer`'s `folder`
    /// ([`Self::copy_of`]).
    pub fn with_copy_of(&self, peer: &str, folder: &str) -> Share {
        Share { copy_of: Some(CopyOf { peer: peer.to_string(), folder: folder.to_string() }), ..self.clone() }
    }

    /// The same share, saying whether the sharer has conflicts open on it
    /// ([`Self::unsettled`]).
    pub fn with_unsettled(&self, unsettled: bool) -> Share {
        Share { unsettled, ..self.clone() }
    }

    /// The id `owner`'s share of its folder `folder_id` is published under —
    /// derived as [`Self::folder`] derives it, so a follower can read the one
    /// record without listing.
    pub fn folder_share_id(owner: &str, folder_id: &str) -> String {
        Share::folder(owner, folder_id, "", Vec::new(), 0).id()
    }

    /// Add a grantee to this share's audience, **idempotently** — the same peer
    /// twice is one member, because `policy_entries` keys by grantee and a
    /// duplicate would author one key twice and say nothing new.
    ///
    /// ⛔ A **publication** has no audience to add to (§2.5: no members, nobody
    /// to enumerate), so this refuses rather than quietly converting one into a
    /// record — the conversion would change the entity *type* on the wire and
    /// narrow who may read it from *anyone* to *this one peer*.
    pub fn with_member(&self, grantee: &str, added_at: u64) -> Result<Share, String> {
        let Audience::Direct(members) = &self.audience else {
            return Err("a publication has no audience to add to (§2.5)".into());
        };
        let mut members = members.clone();
        if !members.iter().any(|m| m.grantee == grantee) {
            members.push(AudienceMember::direct(grantee, added_at));
        }
        Ok(Share { audience: Audience::Direct(members), ..self.clone() })
    }

    /// Remove a grantee. The result may have **no members**, which is
    /// `Audience::is_self_only` — *an authored share with nobody on it*, and
    /// **not** public (`SHARE-7`). A caller that means *stop sharing entirely*
    /// withdraws the row instead.
    pub fn without_member(&self, grantee: &str) -> Result<Share, String> {
        let Audience::Direct(members) = &self.audience else {
            return Err("a publication has no audience to remove from (§2.5)".into());
        };
        let members: Vec<AudienceMember> =
            members.iter().filter(|m| m.grantee != grantee).cloned().collect();
        Ok(Share { audience: Audience::Direct(members), ..self.clone() })
    }

    /// Who this share names, in authored order. Empty for a publication **and**
    /// for a self-only record — the two are different facts and
    /// [`Audience::is_self_only`] is what tells them apart.
    pub fn grantees(&self) -> Vec<&str> {
        match &self.audience {
            Audience::Public => Vec::new(),
            Audience::Direct(members) => members.iter().map(|m| m.grantee.as_str()).collect(),
        }
    }

    /// ⭐⭐ **My feed, public** — the share that makes *follow somebody and read
    /// their posts* work under enforcement (`B-110`, the operator's call on
    /// 2026-11-10).
    ///
    /// # Why `Public`, stated because it is a disclosure default
    ///
    /// A live feed read requires the author to grant the reader the feed prefix;
    /// since `I-1` a peer following another peer's feed gets **403**, and no
    /// product act authored the grant — the only thing that ever did was a test
    /// helper, whose own note says a gate that authors its own grant proves
    /// nothing about the product.
    ///
    /// The three candidates were a per-peer *share my feed*, *implied by
    /// accepting a follow* (which we cannot see: a follow is one-sided and
    /// ungated by design, `B-17`), and this one. **The operator ruled:** a feed
    /// and a content site are *designed to be public browsable*, the capability
    /// system does not require that of them, and which of their things a person
    /// exposes is the person's to decide. ⇒ public is the honest default for a
    /// thing called a feed, and the decision is **a row a person can see and
    /// take back** in the Sharing window, which is what makes shipping a
    /// default safe at all.
    ///
    /// ⛔ **The default is applied ONCE**, and a person who turns it off is not
    /// overruled on the next post — [`crate::domain::feed::feed_disclosure`] owns that, and
    /// *is my feed public* is derived from the share set rather than stored a
    /// second time.
    ///
    /// ⚠ `Audience::Public` files the grant under `default`, the fallback key —
    /// so `SHARE-10`'s hazard applies and is handled where it already is
    /// (`union_request_baseline`): we never write that key narrower than the
    /// deployment already intends.
    pub fn feed(owner: &str, created_at: u64) -> Self {
        Share {
            // i18n-ignore — a wire value, as in `offer_list`: it travels to a
            // counterpart whose locale is not ours. A surface that wants to
            // translate it recognises the TARGET, which is the fact.
            title: "My feed".to_string(),
            target: ShareTarget::Prefix(crate::domain::feed::feed_prefix(owner)),
            audience: Audience::Public,
            note: None,
            created_at,
            // A prefix share's size is not known without walking it (§2.2).
            size: None,
            from: owner.to_string(),
            // F-12: the person's act, so the default is NO.
            versions: false,
            copy_of: None,
            unsettled: false,
        }
    }

    /// ⭐⭐ **One side of a conversation** — the share that makes chat work
    /// between two peers under enforcement.
    ///
    /// A conversation is a set of per-author, append-only message logs
    /// (`views::chat::model`), and each participant reads *the others'* logs out
    /// of the others' trees. So **a conversation is two shares, one each way**,
    /// and this is one of them: *you may read, and watch, the messages I write
    /// in this room.*
    ///
    /// `Audience::peer(other)` rather than `Public` because that is what a 1:1
    /// is: the policy key is the other participant, and nobody else is granted
    /// anything. The watch half comes from [`Share::grants`]' `system/subscription`
    /// entry (`A-130`) — without it the delivery pipeline's `subscribe_at` is
    /// refused `403` and the only road left is the poll.
    ///
    /// ⚠ **The callback half is NOT in here, deliberately** — see
    /// [`delivery_callback_grant`]. *You may ask me for notifications* is a
    /// read and a share expresses it; *you may dispatch `receive` at me* is not
    /// a read of anything, and no share should ever imply it.
    pub fn conversation(owner: &str, conversation_id: &str, other: &str, created_at: u64) -> Self {
        Share {
            // i18n-ignore — a wire value, as in `offer_list`. The room's id is
            // the fact a surface renders from.
            title: format!("conversation {conversation_id}"),
            target: ShareTarget::Prefix(
                crate::app_paths::conversation_messages_prefix(owner, conversation_id),
            ),
            audience: Audience::peer(other.to_string(), created_at),
            note: None,
            created_at,
            size: None,
            from: owner.to_string(),
            // F-12: the person's act, so the default is NO.
            versions: false,
            copy_of: None,
            unsettled: false,
        }
    }

    /// The inverse, where it exists. `None` for anything that is not a blob
    /// share — a site has no single hash and cannot be squeezed into the older
    /// shape, which is precisely why the older shape needed generalizing.
    ///
    /// **`size` is `0` for a decoded share**, because it is no longer on the
    /// wire; this round-trips only a `Share` still holding its in-process
    /// value. A surface needing the real length asks the content store.
    pub fn as_file_offer(&self) -> Option<FileOffer> {
        match &self.target {
            ShareTarget::Blob(h) => Some(FileOffer {
                name: self.title.clone(),
                size: self.size.unwrap_or(0),
                blob: *h,
                from: self.from.clone(),
                source: None,
            }),
            ShareTarget::Prefix(_) => None,
        }
    }
}

/// A tree prefix reduced to one safe path segment. Lowercase; every run of
/// non-alphanumerics collapses to a single hyphen. Same shape as
/// `entity-workbench-go`'s `sanitizeChainSlug`, deliberately — the two need to
/// agree if a share is ever to be named the same way on both sides.
fn slug(prefix: &str) -> String {
    let mut out = String::new();
    let mut last_hyphen = true;
    for c in prefix.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_hyphen = false;
        } else if !last_hyphen {
            out.push('-');
            last_hyphen = true;
        }
    }
    out.trim_matches('-').to_string()
}

// ---------------------------------------------------------------------------
// Manifest codec
// ---------------------------------------------------------------------------

/// Why a share entity could not be read.
///
/// Three facts, kept apart on purpose (AP40). *"That is not a share"* is
/// ordinary — the shares prefix is ours, but a decoder is also the thing a
/// mirrored foreign subtree meets. *"That is a share and its body is broken"*
/// is a publisher bug worth a warning. *"That is a well-formed body its own type
/// forbids"* is the third, and it is the one SHARE-8 exists to make loud:
/// collapsing it into `Malformed` would report a deliberate schema violation as
/// a corrupt byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareDecodeError {
    /// Neither share type.
    NotAShare { entity_type: String },
    /// The right type, but the body is unreadable or a required field is
    /// missing or ill-typed.
    Malformed(&'static str),
    /// The right type, a readable body, and the body contradicts the schema
    /// that type stands for.
    InvalidForType(&'static str),
}

impl std::fmt::Display for ShareDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShareDecodeError::NotAShare { entity_type } => {
                write!(f, "not a share entity: {entity_type}")
            }
            ShareDecodeError::Malformed(what) => write!(f, "malformed share: {what}"),
            ShareDecodeError::InvalidForType(what) => write!(f, "invalid for its type: {what}"),
        }
    }
}

/// §2.2's `share-target`, tagged.
fn target_value(target: &ShareTarget) -> Value {
    match target {
        ShareTarget::Blob(h) => Value::Map(vec![
            (text("tag"), text("blob")),
            // `content-hash = bstr`, SELF-DESCRIBING: `Hash::to_bytes` emits
            // the format-code varint followed by the digest, and the digest
            // length follows the code. Never a fixed 32 bytes — SHARE-5 is the
            // vector, and baking a width re-locks the cage the hash-agility arc
            // removed.
            (text("hash"), ecf_bytes(h.to_bytes())),
        ]),
        ShareTarget::Prefix(p) => Value::Map(vec![
            (text("tag"), text("prefix")),
            (text("path"), text(p.clone())),
        ]),
    }
}

fn decode_target(v: &Value) -> Result<ShareTarget, ShareDecodeError> {
    let map = v
        .as_map()
        .ok_or(ShareDecodeError::Malformed("target is not a map"))?;
    let field = |name: &str| map.iter().find(|(k, _)| k.as_text() == Some(name)).map(|(_, v)| v);
    let tag = field("tag")
        .and_then(|v| v.as_text())
        .ok_or(ShareDecodeError::Malformed("target has no tag"))?;
    match tag {
        "blob" => {
            let bytes = field("hash")
                .and_then(|v| v.as_bytes())
                .ok_or(ShareDecodeError::Malformed("blob target has no hash"))?;
            let hash = Hash::from_bytes(bytes)
                .map_err(|_| ShareDecodeError::Malformed("blob target hash is not a hash"))?;
            Ok(ShareTarget::Blob(hash))
        }
        "prefix" => {
            let path = field("path")
                .and_then(|v| v.as_text())
                .ok_or(ShareDecodeError::Malformed("prefix target has no path"))?;
            Ok(ShareTarget::Prefix(path.to_string()))
        }
        // A tag we do not know is NOT survivable: the target is what the grant
        // is derived from, so rendering a share whose extent we cannot compute
        // would be showing a row we could not honour.
        _ => Err(ShareDecodeError::Malformed("unknown target tag")),
    }
}

/// §2.3's `app/share/audience-entry`, carried inline as an entity-shaped map.
fn audience_entry_value(member: &AudienceMember) -> Value {
    let mut data = vec![(text("grantee"), text(member.grantee.clone()))];
    if let Some(via) = member.via {
        data.push((text("via"), text(via.as_token())));
    }
    data.push((text("added_at"), uinteger(member.added_at)));
    Value::Map(vec![
        (text("type"), text(AUDIENCE_ENTRY_TYPE)),
        (text("data"), Value::Map(data)),
    ])
}

/// One malformed member fails the **whole** record rather than yielding a short
/// audience. A partial audience is not a smaller truth: it either under-reports
/// who was granted access or over-reports it, and both directions author the
/// wrong policy. Same rule the window index already runs on.
fn decode_audience_entry(v: &Value) -> Result<AudienceMember, ShareDecodeError> {
    let outer = v
        .as_map()
        .ok_or(ShareDecodeError::Malformed("audience entry is not a map"))?;
    let field = |m: &[(Value, Value)], name: &str| {
        m.iter().find(|(k, _)| k.as_text() == Some(name)).map(|(_, v)| v.clone())
    };
    let ty = field(outer, "type")
        .and_then(|v| v.as_text().map(str::to_string))
        .ok_or(ShareDecodeError::Malformed("audience entry has no type"))?;
    if ty != AUDIENCE_ENTRY_TYPE {
        return Err(ShareDecodeError::Malformed(
            "audience entry is not an app/share/audience-entry",
        ));
    }
    let data = field(outer, "data")
        .ok_or(ShareDecodeError::Malformed("audience entry has no data"))?;
    let data = data
        .as_map()
        .ok_or(ShareDecodeError::Malformed("audience entry data is not a map"))?;
    let grantee = field(data, "grantee")
        .and_then(|v| v.as_text().map(str::to_string))
        .ok_or(ShareDecodeError::Malformed("audience entry has no grantee"))?;
    if grantee.is_empty() {
        return Err(ShareDecodeError::Malformed("audience entry grantee is empty"));
    }
    let via = field(data, "via")
        .and_then(|v| v.as_text().and_then(AudienceOrigin::from_token));
    let added_at = field(data, "added_at")
        .and_then(|v| v.as_integer())
        .and_then(|i| u64::try_from(i128::from(i)).ok())
        .unwrap_or(0);
    Ok(AudienceMember {
        grantee,
        via,
        added_at,
    })
}

/// Encode a share as its entity — **`app/share/record` or
/// `app/share/publication`, decided by the audience** (§2.5).
///
/// Emits the declared fields and nothing else. See the module doc on why an
/// extension field would be interoperable and still wrong: SHARE-1/SHARE-2
/// assert byte-stability across implementations, and an encoder that always
/// adds a key of its own can never reproduce a joint fixture's bytes.
///
/// `to_ecf` canonicalizes map key order (length, then lexical) and the encoder
/// gets no say, so the order the fields are pushed here is not the order on the
/// wire — and must not be relied on by any test that means to pin the schema.
pub fn share_entity(share: &Share) -> Result<Entity, String> {
    let mut fields = vec![
        (text("title"), text(share.title.clone())),
        (text("target"), target_value(&share.target)),
    ];
    if let Audience::Direct(members) = &share.audience {
        fields.push((
            text("audience"),
            Value::Array(members.iter().map(audience_entry_value).collect()),
        ));
    }
    if let Some(note) = &share.note {
        fields.push((text("note"), text(note.clone())));
    }
    fields.push((text("created_at"), uinteger(share.created_at)));
    // F-12: emitted ONLY when the person granted it. Absent is the fail-closed
    // reading (a live view), and an emitted `false` would collapse *they said
    // no* into *we cannot tell* — see the field's own doc.
    if share.versions {
        fields.push((text("versions"), Value::Bool(true)));
    }
    if let Some(of) = &share.copy_of {
        // ECF order inside: `peer` < `folder` by length.
        fields.push((
            text("copy_of"),
            Value::Map(vec![(text("peer"), text(of.peer.clone())), (text("folder"), text(of.folder.clone()))]),
        ));
    }
    if share.unsettled {
        fields.push((text("unsettled"), Value::Bool(true)));
    }

    Entity::new(share.audience.entity_type(), to_ecf(&Value::Map(fields)))
        .map_err(|e| format!("share entity: {e}"))
}

/// Decode a share entity. A stranger's tree is untrusted input, so this never
/// panics and never half-fills a share.
///
/// **`publisher` comes from the namespace, not the body** — see the module doc.
/// §4 requires a mirrored share to sit at `/{publisher}/…` verbatim, so the
/// caller always has it, and taking it as an argument removes a field a
/// stranger could have lied in.
///
/// Two refusals worth knowing:
///
/// - **A publication carrying an `audience` is refused** (§2.5, SHARE-8). §2.6
///   would otherwise have us skip it silently as an unknown field, which is
///   exactly how the one shape this type exists to exclude would get laundered
///   into an ordinary-looking row.
/// - **An empty `audience` on a record decodes to self-only, never public**
///   (§2.2, SHARE-7). It is the same value the type carries for *authored, no
///   members yet*, and it is the intuitive-and-wrong reading that vector names.
pub fn decode_share(entity: &Entity, publisher: &str) -> Result<Share, ShareDecodeError> {
    let is_publication = match entity.entity_type.as_str() {
        SHARE_RECORD_TYPE => false,
        SHARE_PUBLICATION_TYPE => true,
        other => {
            return Err(ShareDecodeError::NotAShare {
                entity_type: other.to_string(),
            })
        }
    };

    let value: Value = ciborium::from_reader(entity.data.as_slice())
        .map_err(|_| ShareDecodeError::Malformed("body is not CBOR"))?;
    let map = value
        .as_map()
        .ok_or(ShareDecodeError::Malformed("body is not a map"))?;
    let field = |name: &str| map.iter().find(|(k, _)| k.as_text() == Some(name)).map(|(_, v)| v);

    let title = field("title")
        .and_then(|v| v.as_text().map(str::to_string))
        .ok_or(ShareDecodeError::Malformed("no title"))?;
    let target = decode_target(field("target").ok_or(ShareDecodeError::Malformed("no target"))?)?;
    let note = field("note").and_then(|v| v.as_text().map(str::to_string));
    let created_at = field("created_at")
        .and_then(|v| v.as_integer())
        .and_then(|i| u64::try_from(i128::from(i)).ok())
        .ok_or(ShareDecodeError::Malformed("no created_at"))?;

    let audience = match (is_publication, field("audience")) {
        (true, Some(_)) => {
            return Err(ShareDecodeError::InvalidForType(
                "an app/share/publication must not carry an audience",
            ))
        }
        (true, None) => Audience::Public,
        (false, Some(v)) => {
            let items = v
                .as_array()
                .ok_or(ShareDecodeError::Malformed("audience is not an array"))?;
            Audience::Direct(
                items
                    .iter()
                    .map(decode_audience_entry)
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
        // §2.2 lists `audience` as required. An absent one is read as the same
        // state an empty one names — self-only — rather than refused, because
        // the fail-closed direction here is the one that shows the row to
        // nobody, and refusing outright would drop a publisher's own share off
        // their own listing over a field that carries no members either way.
        (false, None) => Audience::self_only(),
    };

    // F-12. ⚠ Absent reads `false`, and so does anything that is not the
    // boolean `true`: a stranger's tree is untrusted input, and the one
    // direction a malformed value must never take is *grant the versions*.
    let versions = field("versions").and_then(|v| v.as_bool()).unwrap_or(false);
    // `copy_of`: a claim, and anything short of both fields is no claim.
    let copy_of = field("copy_of").and_then(|v| v.as_map()).and_then(|m| {
        let get = |k: &str| m.iter().find(|(key, _)| key.as_text() == Some(k)).and_then(|(_, v)| v.as_text());
        match (get("peer"), get("folder")) {
            (Some(peer), Some(folder)) if !peer.is_empty() && !folder.is_empty() => {
                Some(CopyOf { peer: peer.to_string(), folder: folder.to_string() })
            }
            _ => None,
        }
    });

    let unsettled = field("unsettled").and_then(|v| v.as_bool()).unwrap_or(false);

    Ok(Share {
        title,
        target,
        audience,
        note,
        created_at,
        // Never on the wire. See the struct's field docs.
        size: None,
        from: publisher.to_string(),
        versions,
        copy_of,
        unsettled,
    })
}

// ---------------------------------------------------------------------------
// Policy authoring — the union rule
// ---------------------------------------------------------------------------

/// The policy-table keys an audience is filed under — **one per member**, and
/// empty when the audience authorizes nobody.
///
/// **Plural because §3 is plural.** *"A group audience is materialized at
/// authoring time as one `audience-entry` per member, each with its own minted
/// token whose `grantee` is that member"* — so a record with three members
/// implies three policy entries, and the singular version this replaced could
/// only ever express one. There is no group identifier anywhere in the check
/// path, and both alternatives that would put one there are foreclosed by
/// landed core text.
///
/// **Not the same string as the grant's `peers` scope**, and conflating the two
/// is a trap: inside a [`GrantEntry`] a public audience is `peers: ["*"]`, but
/// the *policy path segment* has its own grammar
/// (`extensions/capability::is_valid_peer_pattern` — the literal
/// [`POLICY_FALLBACK_SEGMENT`] `"default"`, a §3.5 invariant-pointer hex, or a
/// Base58 PeerID). `"*"` is **not** a valid segment, so a public share files
/// under `default`, the entry the kernel falls back to for a peer with no
/// entry of its own.
///
/// **A publication still files under `default`, and §2.5 is not contradicted by
/// that.** *"No audience and no grant"* is a statement about the audience
/// model — there is no per-member token and nobody to enumerate — not an
/// instruction to author nothing. On this substrate a read still passes
/// `check_permission`, so `default` is *how* the promise that follows it
/// (*"authorization at fetch is none required, pull-only"*) is delivered:
/// the fallback entry is what makes a stranger holding no token of their own
/// able to fetch. Authoring nothing would leave the bytes unreachable under
/// real enforcement, which is the opposite of what the type means.
///
/// A **self-only** audience returns no keys at all: there is nobody to author a
/// policy for, and writing an entry keyed by our own id would be authorizing
/// ourselves against our own tree.
///
/// ⛔⛔ **A member is keyed by their IDENTITY HASH, not their PeerID, whenever the
/// PeerID derives one** — and this is not a style choice. The kernel reads the
/// hex form first and treats a Base58 entry as the **pre-contact** affordance:
/// on first match after a handshake it re-binds that entry under the hex key
/// and deletes the Base58 one (V7 §3.6 v7.65, `lookup_policy_entry`). So a
/// writer that keys by PeerID authors exactly once: every later change — a
/// second folder, *let them keep it in sync* — lands under a Base58 key the
/// kernel no longer reads, shadowed for good by the hex entry it made from our
/// first write. Measured (`folder_sync::two_peer_tests`): reconcile `200`,
/// renew `Ok`, the renewed grant without the new entry, `revision:fetch` `403`.
///
/// A PeerID that does not derive locally (SHA-256 form, or a test's fake id)
/// keeps the Base58 form, which is what that form exists for.
pub fn policy_keys(audience: &Audience) -> Vec<String> {
    match audience {
        Audience::Public => vec![POLICY_FALLBACK_SEGMENT.to_string()],
        Audience::Direct(members) => members.iter().map(|m| policy_key_for(&m.grantee)).collect(),
    }
}

/// The policy path segment the kernel reads for `peer_id` — see [`policy_keys`].
pub fn policy_key_for(peer_id: &str) -> String {
    entity_crypto::PeerId::from(peer_id).identity_hex_local().unwrap_or_else(|| peer_id.to_string())
}

/// Group every share into the policy entries they collectively imply:
/// `(policy_key, grants)`, sorted by key.
///
/// **This is the whole reason the function exists, and it is a silent-data-loss
/// guard.** `system/capability:configure` writes ONE entry per `peer_pattern`
/// and *replaces* it (`handle_configure` ends in `location_index.set`, storing
/// the params entity as-is). So a naive "author this share's grant" call is
/// last-write-wins: sharing a second file with the same audience would revoke
/// the first, and nothing would report it — the first share's row would still
/// be listed, still look shared, and no longer be readable.
///
/// The entry for a key is therefore the **union of the grants of every share
/// filed under it**, recomputed and rewritten whenever the share set changes —
/// on publish *and* on withdrawal. Callers must pass the complete share set,
/// never a delta.
pub fn policy_entries(
    shares: &[Share],
    owner: &str,
    request_baseline: &[GrantEntry],
) -> Vec<(String, Vec<GrantEntry>)> {
    let mut by_key: std::collections::BTreeMap<String, Vec<GrantEntry>> =
        std::collections::BTreeMap::new();
    for share in shares {
        // One grant per member: a record naming three peers authorizes each of
        // them separately, which is §3's per-member-token model and not a
        // group identifier smuggled into a key.
        for key in policy_keys(&share.audience) {
            by_key.entry(key).or_default().extend(share.grants(owner));
        }
    }
    union_request_baseline(&mut by_key, request_baseline);
    // *If I let you watch, I must let you deliver* — named peers only. See
    // [`union_delivery_callback`] for why the fallback key is excluded.
    union_delivery_callback(&mut by_key);
    by_key.into_iter().collect()
}

/// **`APP-CONVENTION-SHARE` v0.2.1 §2.5's `[SHOULD]`, and it runs in the
/// opposite direction from everything else in this module.**
///
/// Every other rule here is about *granting* — this one is about not silently
/// *revoking* something we never granted.
///
/// `ENTITY-CORE-PROTOCOL` §6.2 makes the **same** `default` entry a **union
/// term** at §4.4's authenticate-response and a **per-peer ceiling** at
/// `system/capability:request`. Both are intended, and §6.2 also says that with
/// **no** entry the request-time flow *"works by skipping the policy ceiling —
/// step 3 only enforces bounds that exist."*
///
/// > **So writing a `default` entry where a deployment had none converts *no
/// > request-time ceiling* into *this request-time ceiling*, for every peer
/// > holding no entry of its own.**
///
/// **The failure is silent in the direction that hides it:** the publication
/// becomes fetchable, so the change looks right, while unrelated `request`s
/// from unlisted peers start failing subset-validation. That is the
/// 13/13 → 7 P/6 F shape the kernel's own comment records, arriving through the
/// fix rather than through the ambiguity. `SHARE-10` is the vector, and **both
/// its halves are required** — a run asserting only *the publication is
/// fetchable* reports success while the regression is live.
///
/// **The rule, stated minimally: if we write the fallback key at all, we must
/// not write it NARROWER than what the deployment already intends to allow.**
/// We do not author the entry when we have nothing to say, because an absent
/// entry is a ceiling of *nothing at all*, which is the safe direction.
///
/// **Nothing supplies a baseline today, and that is measured rather than
/// assumed:** the reconcile ([`reconcile_pass`]) is the only writer of any
/// policy entry on our own peer (`backend_auth` writes to a *backend* peer, keyed by that
/// peer's id, never `default`). A deployment that grows a second writer must
/// thread its intent through here — this is the seam, and the alternative
/// (reading the live entry back before replacing it) is a sync read of a cache
/// mirror on the Worker arm, which is AP41's shape, plus an unanswerable
/// question about which grants in it were ours.
fn union_request_baseline(
    by_key: &mut std::collections::BTreeMap<String, Vec<GrantEntry>>,
    request_baseline: &[GrantEntry],
) {
    if request_baseline.is_empty() {
        return;
    }
    // ONLY when the fallback key is already being written. Authoring it
    // otherwise would install a ceiling on a deployment that had none — the
    // exact defect this function exists to avoid, committed by the guard
    // meant to prevent it.
    let Some(grants) = by_key.get_mut(POLICY_FALLBACK_SEGMENT) else {
        return;
    };
    for entry in request_baseline {
        if !grants.contains(entry) {
            grants.push(entry.clone());
        }
    }
}

/// ⛔⛔ **The handler scope a delivery callback requires — and `*` is not a
/// style choice, it is the measured price of a standing subscription** (`K-25`).
///
/// The deliver URI is `entity://{me}/system/sdk/subs/{nonce}`, and the **nonce
/// is minted inside `subscribe_at`** — after the handshake, while a connection
/// grant is unioned *at* the handshake. The concrete pattern therefore cannot
/// exist when the grant must be written, and
/// `system/sdk/subs/*` is a subset of no *concrete* advertised pattern, so §3's
/// filter drops it wholesale. The bare `*` survives only through
/// `advertisement_covers`' explicit universal-handler carve-out.
///
/// ⭐ **Measured with a control arm in one loop:**
/// `peers::memory_transport_tests::only_a_universal_handler_scope_authorizes_a_delivery_callback`
/// — `["system/sdk/subs/*"]` never delivers, `["*"]` does, one field apart.
pub const DELIVER_CALLBACK_HANDLER_SCOPE: &str = "*";

/// ⛔⛔ **"You may dispatch `receive` at me" — the one grant in this module that
/// is NOT a read, and therefore NOT a share.**
///
/// A remote subscription needs two authorizations in opposite directions:
///
/// 1. the subscriber may **ask** — `system/subscription:subscribe` on the
///    publisher. That is a read, and [`Share::grants`] expresses it (`A-130`).
/// 2. the publisher may **call back** — `receive` at the subscriber's deliver
///    URI. That is not a read of anything, and no share may imply it.
///
/// ⭐ **What this actually costs, stated precisely, because we overstated it
/// once** (the `K-25` packet said *"the price is granting that peer
/// everything"*): the wildcard is on the **handler** axis only. The operation
/// axis is exactly `["receive"]`, so the grant authorizes *delivery* and no
/// other verb. In this product the only registered handler implementing
/// `receive` is the SDK's own subscription deliver point — we register no
/// `system/inbox` and no continuation receive point (grepped, 2026-11-10) — so
/// the reachable set is one handler today while the *grant* is unbounded.
///
/// ⚠ **That gap is the whole risk, and it is a future one:** the day this host
/// registers an inbox or a continuation, this grant widens with no diff and no
/// gate. ⇒ `a_delivery_callback_grant_is_pinned_to_one_OPERATION` asserts the
/// axis counts rather than the contents (`AP88`), and the retirement is
/// upstream: `deliver_token` phases 2+3 (`core/peer/src/lib.rs`), held for
/// `entity-core-go` and `entity-core-py` to land phase 1.
pub fn delivery_callback_grant() -> GrantEntry {
    GrantEntry {
        readable: true,
        handlers: PathScope::new(vec![DELIVER_CALLBACK_HANDLER_SCOPE.to_string()]),
        resources: PathScope::new(vec!["/*/*".to_string()]),
        operations: IdScope::new(vec!["receive".to_string()]),
        peers: None,
        constraints: None,
        allowances: None,
    }
}

/// Union [`delivery_callback_grant`] into every **named peer's** entry that
/// already carries a watch.
///
/// ⭐ **Derived, never configured** — *if I let you watch, I must let you
/// deliver.* The condition is the presence of a `system/subscription` grant in
/// that key's union, which is exactly what [`Share::grants`] adds and exactly
/// what `A-130` asked arch to confirm or split. So if arch splits *may read*
/// from *may watch*, this follows the split for free; a configured flag would
/// have had to be migrated.
///
/// ⛔⛔ **Never for the fallback key, and that is the security line.** A
/// publication's reader is unknown by construction (§2.5), so a `default`
/// callback grant would let **any** peer that reaches us dispatch `receive` at
/// us. ⇒ **a publication can be polled by anyone and followed by nobody**,
/// deliberately. A standing follow is a thing you grant a peer you named.
///
/// ⚠ It is unioned into the **same** entry, because
/// `system/capability:configure` writes one entry per key and *replaces* it —
/// the last-write-wins trap [`policy_entries`] exists to prevent, met one layer
/// up.
fn union_delivery_callback(by_key: &mut std::collections::BTreeMap<String, Vec<GrantEntry>>) {
    let callback = delivery_callback_grant();
    for (key, grants) in by_key.iter_mut() {
        if key == POLICY_FALLBACK_SEGMENT {
            continue;
        }
        let watches = grants
            .iter()
            .any(|g| g.handlers.include.iter().any(|h| h == "system/subscription"));
        if watches && !grants.contains(&callback) {
            grants.push(callback.clone());
        }
    }
}

/// Build the `configure`-op params entity for one policy key. Same body shape
/// as [`crate::adapters::desktop::backend_auth::build_authorize_params`] — a `grants` array plus
/// the `peer_pattern` the writer keys by — but authored on **our own** tree
/// rather than a backend's, which is the half buildout item 22 says is missing.
pub fn build_configure_params(
    policy_key: &str,
    grants: &[GrantEntry],
) -> Result<Entity, String> {
    // Refuses an unreadable grant rather than re-emitting one the granter never
    // signed (§5.2 `grant_readable`, 0.8.3.24). Nothing in this crate decodes a
    // grant — every entry reaching here was built by `ShareRow::grant` or a
    // request baseline, so it is `readable: true` by construction — but the
    // error is propagated, not unwrapped: this function already returns
    // `Result`, and a panic here would be a share dialog that disappears.
    let arr: Vec<Value> = grants
        .iter()
        .map(entity_capability::encode_grant_entry)
        .collect::<Result<_, _>>()
        .map_err(|e| format!("configure params: grant encoding failed: {e}"))?;
    let data = to_ecf(&Value::Map(vec![
        (text("grants"), Value::Array(arr)),
        (text("peer_pattern"), text(policy_key)),
        (text("ttl_ms"), integer(SHARE_TOKEN_TTL_MS as i64)),
    ]));
    Entity::new(entity_types::TYPE_CAP_POLICY_ENTRY, data)
        .map_err(|e| format!("configure params: {e}"))
}

/// How long a token minted from one of our share policy entries may live.
///
/// **This is the withdrawal latency on the `capability:request` path**, and it
/// is the only bound that exists there: V7 §6.2's `request` contract bounds a
/// minted token's `grants` and says nothing about its lifetime, §5.6's
/// child-must-not-outlive-parent rule does not reach a `request`-minted token
/// (it is a fresh root, `parent: null`), and a requester supplies its own
/// `ttl_ms`. So without a policy ceiling a peer whose own capability expires in
/// an hour can mint one valid for ten years — *temporal attenuation is the one
/// dimension a requester can escape*. Arch's
/// `PROPOSAL-CAPABILITY-MINT-TEMPORAL-CEILING-AND-THE-WITHDRAWAL-BOUND`.
///
/// **Honoured by core-py today and by nobody else** — py clamps with
/// `min(caller_expires, now + policy.ttl_ms, now + request.ttl_ms)`
/// (`capability.py`), which is §5.6's ROLE construction generalized; core-go
/// and core-rust do not clamp at all. Emitting it is therefore *free and
/// forward-compatible*: it binds on py now and on the others when they land the
/// ceiling. Emitting nothing binds nothing anywhere.
///
/// **One hour**, because a share is a read grant and re-requesting is cheap: a
/// whole transfer is bounded by `crate::base::bytes::MAX_OFFER_BYTES` (16 MiB) pulled
/// in ~4 MiB batches, so no legitimate operation comes close to the window,
/// while an hour keeps withdrawal latency short on the one path where the empty
/// policy entry cannot act retroactively.
///
/// **Do not quote this number in the UI** until the ceiling is normative — on
/// go and rust it currently bounds nothing, and a UI that promises an hour
/// while the substrate promises forever is the lie this constant exists to
/// avoid making. (`AGENTS.md`, share-withdrawal entry.)
pub const SHARE_TOKEN_TTL_MS: u64 = 60 * 60 * 1000;

/// The policy writes a share-set change implies for `keys` — **one entry per
/// requested key, including keys with no shares left**.
///
/// [`policy_entries`] only yields keys that still have shares, which makes it
/// exactly wrong for a withdrawal: the withdrawn share's key simply disappears
/// from the map, nothing rewrites it, and the stale entry keeps granting access
/// to a thing we just "stopped sharing". Same shape as the listing lesson this
/// repo already paid for — *a listing that only inserts cannot show a
/// withdrawal* (`FsBrowseCache::apply_offers`, which must apply an empty answer
/// too).
///
/// So callers name the affected keys and get a write for each, empty or not. An
/// empty `grants` array is a real, meaningful policy entry: *this peer pattern
/// is granted nothing.*
/// **The withdrawal path is where §2.5's `[SHOULD]` bites hardest, and it is
/// sharper than `SHARE-10` as written.** `SHARE-10` is about *creating* a
/// `default` entry; this function *empties* one, which is the same hazard at
/// full strength — an empty grants array is a ceiling that permits **nothing**,
/// so every unlisted peer's `request` fails subset-validation.
///
/// That is right for a named peer (an empty entry **is** the revocation) and
/// wrong for the fallback segment, where *revoked* and *no ceiling* are
/// different states and only one of them is expressible by writing.
/// [`union_request_baseline`] is what keeps the floor: with a baseline, the
/// last withdrawal writes the baseline rather than nothing.
///
/// **Stated bound, and it is routed rather than decided here:** with **no**
/// baseline the last withdrawal still writes an empty `default`. The correct
/// end state is *no entry at all* — which restores both properties — and
/// `system/capability:configure` has no removal verb, so reaching it is a
/// convention question rather than a call-site fix.
pub fn policy_writes_for(
    shares: &[Share],
    owner: &str,
    keys: &[String],
    request_baseline: &[GrantEntry],
) -> Vec<(String, Vec<GrantEntry>)> {
    let live: std::collections::BTreeMap<String, Vec<GrantEntry>> =
        policy_entries(shares, owner, request_baseline).into_iter().collect();
    let mut out: std::collections::BTreeMap<String, Vec<GrantEntry>> = keys
        .iter()
        .map(|k| (k.clone(), live.get(k).cloned().unwrap_or_default()))
        .collect();
    // Re-apply to the keys the caller named, so a `default` being written
    // EMPTY (every publication withdrawn) still carries the deployment's
    // request baseline. `policy_entries` above cannot do it — with no public
    // shares left, `default` is not one of its keys at all.
    union_request_baseline(&mut out, request_baseline);
    out.into_iter().collect()
}

// ---------------------------------------------------------------------------
// Read / publish / withdraw
// ---------------------------------------------------------------------------

/// Wall-clock ms since the epoch, for [`Share::created_at`].
///
/// Deliberately **not** `app.rs`'s `now_ms`, which is `performance.now()` —
/// milliseconds since navigation start, not since the epoch. §2.2 says *ms
/// since epoch, sharer's clock*, and the two differ by about fifty-five years.
///
/// Same cfg pair as `selection::now_epoch_ms` and `connections::now_epoch_ms`.
/// Three copies of a two-line clock read is not C15's drift risk — there is no
/// rule here to express two ways — but it is the shape that becomes one, so if
/// a fourth appears it should be hoisted rather than copied again.
#[cfg(target_arch = "wasm32")]
pub fn now_epoch_ms() -> u64 {
    js_sys::Date::now() as u64
}

#[cfg(not(target_arch = "wasm32"))]
pub fn now_epoch_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Every share this peer publishes, sorted by title (so the list does not
/// reshuffle under the cursor when one is added — tree order is by content
/// hash, which is effectively random).
///
/// **Worker-arm note:** a caller must subscribe [`crate::app_paths::shares_prefix`]
/// for this to be populated, because a tree read there is a cache mirror seeded
/// only for subscribed prefixes. The monolith cannot catch a missing
/// subscription (every window is open and two subscribe the whole tree), so a
/// surface reading this owes a lone-window test.
pub fn read_own_shares(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Vec<Share> {
    read_own_shares_settled_or_not(peers, peer_id).0
}

/// The share set from the mirror: a share held and not read yet is left out
/// (`B-161`), so this is for render, never for authoring — [`reconcile_pass`]
/// reads by dispatch.
fn read_own_shares_settled_or_not(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> (Vec<Share>, bool) {
    let prefix = crate::app_paths::shares_prefix(crate::app_paths::APP_ID, peer_id);
    let mut settled = true;
    let mut out: Vec<Share> = peers
        .tree_listing(peer_id, &prefix)
        .into_iter()
        .filter_map(|entry| {
            let id = entry.path.strip_prefix(&prefix)?;
            if id.is_empty() || id.contains('/') {
                return None; // one level; defensive — it never nests today
            }
            let entity = match peers.read_for_write(peer_id, &entry.path) {
                crate::adapters::entity::peers::WriteBase::Here(e) => e,
                crate::adapters::entity::peers::WriteBase::Absent => return None, // unbound since the listing
                crate::adapters::entity::peers::WriteBase::NotYet => {
                    settled = false;
                    return None;
                }
            };
            // The publisher is the namespace we just read, which is what makes
            // it a fact rather than a claim (§4).
            match decode_share(&entity, peer_id) {
                Ok(share) => Some(share),
                // Reported rather than swallowed, and the three outcomes stay
                // apart. A share that will not decode is a share whose policy
                // this pass is about to omit — silence here is a grant quietly
                // not authored.
                Err(ShareDecodeError::NotAShare { entity_type }) => {
                    tracing::debug!(
                        path = %entry.path,
                        entity_type = %entity_type,
                        "shares: skipping a non-share entity under the shares prefix"
                    );
                    None
                }
                Err(e) => {
                    tracing::warn!(path = %entry.path, error = %e, "shares: undecodable");
                    None
                }
            }
        })
        .collect();
    out.sort_by(|a, b| a.title.cmp(&b.title).then(a.id().cmp(&b.id())));
    (out, settled)
}

/// Publish a share: write its manifest. **That is all it does** — the grant is
/// authored by [`ShareSync`]'s reconcile, which the manifest write dirties. A
/// surface says *shared* on [`change_status`], read from the tree, not on this
/// (`B-176` item 4).
///
/// The split is deliberate and it is what makes this callable from a spawned
/// ingest task. Authoring needs `&Peers` and the *complete* share set; a write
/// needs neither. Trying to do both here was the version that had to be
/// reverted (it read a possibly-unseeded Worker mirror and authored a union
/// computed from nothing). Publishing is a write; authoring is a reconcile.
pub fn publish_share(
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    share: &Share,
) -> Result<(), String> {
    writer.put(
        crate::app_paths::share_path(crate::app_paths::APP_ID, peer_id, &share.id()),
        share_entity(share)?,
    );
    Ok(())
}

/// Withdraw a share: drop its manifest. As with [`publish_share`], the policy
/// half is the reconcile's — the removal dirties the same prefix, and the next
/// pass ([`reconcile_pass`]) narrows the entry AND revokes every token already
/// issued that carries what was withdrawn (`B-164`). Narrowing alone would not
/// be a withdrawal: a connected grantee's token lives [`SHARE_TOKEN_TTL_MS`].
///
/// ⛔ **This returns when the row is written, which is not when the withdrawal
/// is done**: the revoke lands with the next pass. A surface says what
/// [`WithdrawalNotice::claim`] permits over [`change_status`] (`B-176` item 4),
/// never on this call's return.
///
/// Withdrawal removes the *name* and, once the reconcile lands, the *grant*. It
/// does not unpublish the bytes: content is hash-addressed and `handle_get`
/// serves by hash without consulting the §6.4.2 presence binding, so a peer
/// holding the content id can still fetch it (buildout item 21). The surface
/// must keep saying "stop sharing", never "delete".
pub fn withdraw_share(
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    share_id: &str,
) {
    writer.remove(crate::app_paths::share_path(
        crate::app_paths::APP_ID,
        peer_id,
        share_id,
    ));
}

// ---------------------------------------------------------------------------
// The reconcile — policy authoring AND withdrawal, driven by the shares watch
// ---------------------------------------------------------------------------
//
// ⛔⛔ `B-164`. A withdrawal used to be *drop the row; the next pass writes the
// entry empty*. That ended nothing for a peer already connected: the token it
// was handed at the handshake lives the entry's `ttl_ms` (an hour,
// [`SHARE_TOKEN_TTL_MS`]), and narrowing an entry does not touch a token
// already issued. And the pass that would have written the entry empty knew
// which keys to write from a Rust field that started empty at every boot, so a
// withdrawal followed by a reload before the next pass left the grant standing
// with no end at all.
//
// So a withdrawal is two operations, and the reconcile now does both — and
// keeps what it is doing **in the tree**, never in a field:
//
// 1. **The ledger** — one record per policy key it authored, at
//    [`crate::app_paths::share_policy_ledger_path`]: the grants it wrote, and
//    the grants it is withdrawing and has not yet seen revoked. Written
//    `settled: false` **before** the `configure`, rewritten `settled: true`
//    only after every revoke answered. A crash at any point leaves a record the
//    next boot's pass finishes.
// 2. **The revoke** — every issued token of that key's grantee carrying
//    withdrawn authority ([`entity_sdk::capability::carries_withdrawn_authority`])
//    gets `system/capability:revoke`. A token none of whose grants were
//    withdrawn is not touched; one that also carried a kept grant is revoked
//    whole, and the holder's `connect:renew` mints what policy gives now.
//
// ⛔ **Every read in a pass is a DISPATCHED read**, not the mirror. On the
// Worker arm the mirror can list nothing before its snapshot lands (`B-177`):
// a pass that read the shares from it would conclude every share was withdrawn
// and revoke every grantee's token. A dispatched `system/tree:get` is the store
// on both arms, and a cold body is awaited rather than skipped (`B-161`'s
// partial set cannot happen). The watch is only the trigger.

/// Entity type of a ledger record. App-local: the convention specifies no path
/// and no record for this, and nobody else reads it.
pub const SHARE_POLICY_LEDGER_TYPE: &str = "app/entity-browser/share-policy";

/// What the reconcile authored for one policy key, and what it is withdrawing.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerRecord {
    pub key: String,
    /// The grants the entry was last written as — or is being written as,
    /// while `settled` is false.
    pub grants: Vec<GrantEntry>,
    /// Grants withdrawn from this key whose tokens are not yet all revoked.
    pub withdrawing: Vec<GrantEntry>,
    /// `true` once the entry is written AND every revoke answered.
    pub settled: bool,
    /// Why the last attempt at this key did not complete, while `settled` is
    /// false. A fact in the tree, so every surface (and a reload) reads the
    /// same failure ([`key_status`]). Absent in records written before it.
    pub last_error: Option<String>,
}

fn grants_value(grants: &[GrantEntry]) -> Result<Value, String> {
    grants
        .iter()
        .map(entity_capability::encode_grant_entry)
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
        .map_err(|e| format!("grant encoding failed: {e}"))
}

fn decode_grants(v: Option<&Value>, field: &str) -> Result<Vec<GrantEntry>, String> {
    let Some(Value::Array(items)) = v else {
        return Err(format!("ledger: `{field}` is not an array"));
    };
    items
        .iter()
        .map(|g| entity_capability::decode_grant_entry(g).map_err(|e| format!("ledger: `{field}`: {e}")))
        .collect()
}

/// The ledger record as an entity.
pub fn ledger_entity(rec: &LedgerRecord) -> Result<Entity, String> {
    let mut fields = vec![
        (text("grants"), grants_value(&rec.grants)?),
        (text("key"), text(&rec.key)),
    ];
    if let Some(why) = &rec.last_error {
        fields.push((text("last_error"), text(why)));
    }
    fields.push((text("settled"), Value::Bool(rec.settled)));
    fields.push((text("withdrawing"), grants_value(&rec.withdrawing)?));
    let data = to_ecf(&Value::Map(fields));
    Entity::new(SHARE_POLICY_LEDGER_TYPE, data).map_err(|e| e.to_string())
}

/// ⛔ Strict: a record that does not decode is `Err`. The pass then refuses to
/// act on that key — its grants are a fact it cannot establish (`D27`).
pub fn decode_ledger(entity: &Entity) -> Result<LedgerRecord, String> {
    if entity.entity_type != SHARE_POLICY_LEDGER_TYPE {
        return Err(format!("ledger: not a ledger record: {}", entity.entity_type));
    }
    let v: Value = ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("ledger: {e}"))?;
    let Value::Map(map) = v else {
        return Err("ledger: not a map".into());
    };
    let field = |k: &str| map.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v);
    let key = field("key").and_then(Value::as_text).ok_or("ledger: no `key`")?.to_string();
    let settled = field("settled").and_then(Value::as_bool).ok_or("ledger: no `settled`")?;
    Ok(LedgerRecord {
        key,
        grants: decode_grants(field("grants"), "grants")?,
        withdrawing: decode_grants(field("withdrawing"), "withdrawing")?,
        settled,
        last_error: match field("last_error") {
            None => None,
            Some(v) => Some(v.as_text().ok_or("ledger: `last_error` is not text")?.to_string()),
        },
    })
}

/// Grant identity for set arithmetic: the canonical encoding. Both sides were
/// built by this module's constructors, so equal grants encode equal.
fn grant_id(g: &GrantEntry) -> Vec<u8> {
    entity_capability::encode_grant_entry(g).map(|v| to_ecf(&v)).unwrap_or_default()
}

/// `a` minus `b`, keeping `a`'s order and dropping duplicates.
fn grants_minus(a: &[GrantEntry], b: &[GrantEntry]) -> Vec<GrantEntry> {
    let drop: std::collections::BTreeSet<Vec<u8>> = b.iter().map(grant_id).collect();
    let mut seen = std::collections::BTreeSet::new();
    a.iter()
        .filter(|g| {
            let id = grant_id(g);
            !drop.contains(&id) && seen.insert(id)
        })
        .cloned()
        .collect()
}

fn same_grants(a: &[GrantEntry], b: &[GrantEntry]) -> bool {
    let ids = |g: &[GrantEntry]| g.iter().map(grant_id).collect::<std::collections::BTreeSet<_>>();
    ids(a) == ids(b)
}

/// One key a pass has to bring to its intended state.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyStep {
    pub key: String,
    /// What the entry is written as.
    pub write: Vec<GrantEntry>,
    /// What was withdrawn from it and must be revoked from issued tokens.
    pub withdrawn: Vec<GrantEntry>,
}

/// The policy keys a pass visits: the live ones **and every key in the
/// ledger** — the ledger is what replaced the in-memory "authored last time"
/// set, so a key whose last share was withdrawn before a reload is still found.
///
/// **Stated bound:** an entry with neither a share nor a ledger record is not
/// visited, so a grant left in one is not withdrawn. Only a pre-`B-164` dev
/// profile can hold one (no release before the ledger wrote a share policy
/// entry); visiting every entry under `system/capability/policy/` would make
/// this pass the author of entries other hosts write, which is not ours to take.
pub fn plan_keys(shares: &[Share], ledger: &std::collections::BTreeMap<String, LedgerRecord>) -> Vec<String> {
    let mut keys: std::collections::BTreeSet<String> =
        shares.iter().flat_map(|s| policy_keys(&s.audience)).collect();
    keys.extend(ledger.keys().cloned());
    keys.into_iter().collect()
}

/// ⭐ **The pure half of a pass**: given the complete share set, the ledger and
/// the kernel's entry for each of [`plan_keys`] as read now, which keys need
/// work, and what each is written as and withdraws.
///
/// **What is withdrawn is what the write removes from the entry** — the entry
/// as read immediately before it, with the ledger's `grants` and `withdrawing`
/// (stopping proposal Amendment 1, `SHARE-12`). The ledger alone is not enough:
/// a grant in the entry with no record of being written (a record lost, an
/// entry another host wrote) is replaced by `configure` all the same, and a
/// token carrying it would keep reading (`BR-20d-1`). A key needs work when its
/// entry or its record differs from what the shares ask, when something is
/// withdrawn from it, or when its record is not settled (a pass that a crash or
/// a failure interrupted).
///
/// `established` is whether every share row was read and decoded. When it is
/// not, a step that WITHDRAWS anything is dropped (`D27`: an actor that cannot
/// establish a fact does not act on it — a row it could not read may be the
/// share that still grants this), and a step that only grants proceeds. A key
/// whose **entry** is not established gets no step at all: writing over grants
/// the pass cannot see removes them without revoking them.
pub fn plan_steps(
    shares: &[Share],
    owner: &str,
    ledger: &std::collections::BTreeMap<String, LedgerRecord>,
    entries: &std::collections::BTreeMap<String, Fact<Vec<GrantEntry>>>,
    established: bool,
    request_baseline: &[GrantEntry],
) -> Vec<KeyStep> {
    let keys = plan_keys(shares, ledger);
    let writes = policy_writes_for(shares, owner, &keys, request_baseline);
    writes
        .into_iter()
        .filter_map(|(key, write)| {
            let entry: &[GrantEntry] = match entries.get(&key) {
                Some(Fact::Here(g)) => g,
                Some(Fact::Absent) => &[],
                Some(Fact::Loading) | None => return None,
            };
            let rec = ledger.get(&key);
            let mut had = entry.to_vec();
            had.extend(rec.map(|r| r.grants.clone()).unwrap_or_default());
            had.extend(rec.map(|r| r.withdrawing.clone()).unwrap_or_default());
            let withdrawn = grants_minus(&had, &write);
            let needs = !same_grants(entry, &write)
                || !withdrawn.is_empty()
                || rec.is_some_and(|r| !r.settled || !same_grants(&r.grants, &write));
            if !needs || (!established && !withdrawn.is_empty()) {
                return None;
            }
            Some(KeyStep { key, write, withdrawn })
        })
        .collect()
}

/// What one pass did, for its log line and for a gate's `sync_awaited`. A
/// surface reads [`change_status`] instead: the tree holds what a pass did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PassOutcome {
    /// `(key, configure status)` for every entry written.
    pub wrote: Vec<(String, u32)>,
    /// `(key, tokens revoked)` for every key whose withdrawal completed.
    pub revoked: Vec<(String, usize)>,
    /// `(key, why)` for every step that did not complete; its ledger record
    /// stays unsettled and the next pass resumes it.
    pub failed: Vec<(String, String)>,
    /// A share row was unreadable or undecodable, so no withdrawal was acted on.
    pub unestablished: bool,
}

impl PassOutcome {
    /// Every step completed and nothing was held back.
    pub fn settled(&self) -> bool {
        self.failed.is_empty() && !self.unestablished
    }

}

// ---------------------------------------------------------------------------
// Status — what a surface may say, read from the tree (B-176 item 4)
// ---------------------------------------------------------------------------
//
// `DESIGN-2026-11-20-f-SHARE-STATUS-IS-READ-FROM-THE-TREE-…`. Three facts, all
// in the tree, so the answer is the same on every surface and after a reload:
// the share rows (the person's intent), the ledger record per policy key (what
// the pass is writing and withdrawing, and its last failure), and the kernel's
// own policy entry at `system/capability/policy/{key}`. Nothing here runs a
// pass — `ShareSync` is the only runner — so a surface never races it.

/// One stored fact, as a status reads it. `Loading` is *could not look yet*
/// (a cold body, an unseeded mirror, an unreadable record) — never absence.
#[derive(Debug, Clone, PartialEq)]
pub enum Fact<T> {
    Here(T),
    Absent,
    Loading,
}

/// Where one policy key is, against what the shares ask of it.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyStatus {
    /// A fact it rests on is not read yet.
    Loading,
    /// The entry is not yet what the shares ask for. `failed`: the last attempt's error.
    NotChangedYet { failed: Option<String> },
    /// The entry is written; tokens carrying withdrawn grants are not all revoked.
    Revoking { failed: Option<String> },
    /// The entry is written and nothing is outstanding.
    Settled,
}

/// ⭐ **The pure status of one key.** `shares` is the complete share set (a
/// caller that could not establish it passes nothing and says `Loading`).
pub fn key_status(
    key: &str,
    shares: &[Share],
    owner: &str,
    ledger: &Fact<LedgerRecord>,
    entry: &Fact<Vec<GrantEntry>>,
) -> KeyStatus {
    if matches!(ledger, Fact::Loading) || matches!(entry, Fact::Loading) {
        return KeyStatus::Loading;
    }
    let rec = match ledger {
        Fact::Here(r) => Some(r),
        _ => None,
    };
    let entry: &[GrantEntry] = match entry {
        Fact::Here(g) => g,
        _ => &[],
    };
    let failed = rec.and_then(|r| r.last_error.clone());
    let want = policy_writes_for(shares, owner, &[key.to_string()], &[])
        .into_iter()
        .next()
        .map(|(_, g)| g)
        .unwrap_or_default();
    // The kernel's entry is the fact; the ledger only says what is outstanding.
    if !same_grants(entry, &want) {
        return KeyStatus::NotChangedYet { failed };
    }
    let ledger_map = rec.map(|r| (key.to_string(), r.clone())).into_iter().collect();
    let entry_map = [(key.to_string(), Fact::Here(entry.to_vec()))].into_iter().collect();
    match plan_steps(shares, owner, &ledger_map, &entry_map, true, &[]).into_iter().find(|s| s.key == key) {
        Some(step) if !step.withdrawn.is_empty() => KeyStatus::Revoking { failed },
        _ => KeyStatus::Settled,
    }
}

/// ⭐ **A withdrawal's outcome as a typed value** (stopping-a-share proposal
/// §3.2; field names are `entity-workbench-go`'s `ShareWithdrawalNotice`, so
/// the two hosts' notices line up for `SHARE-6` / `SHARE-11`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WithdrawalNotice {
    /// The member's entry no longer carries the withdrawn grants: no new token.
    pub policy_written: bool,
    /// Every token carrying a withdrawn grant has been revoked, and answered.
    pub delivered_capability_revoked: bool,
    /// Always `false` here: under core -K a `request` token is recorded, and
    /// the withdrawal revokes it with the rest. Kept for the shared shape.
    pub request_minted_outstanding: bool,
    /// An `app/share/publication`: withdrawal UNLISTS (§2.5), it does not retract.
    pub publication: bool,
    /// The last failure, while not complete.
    pub failed: Option<String>,
}

impl WithdrawalNotice {
    /// Over every key the withdrawal touched. `None`: a fact is not read yet.
    pub fn of(statuses: &[KeyStatus], publication: bool) -> Option<Self> {
        if statuses.contains(&KeyStatus::Loading) {
            return None;
        }
        let failed = statuses.iter().find_map(|s| match s {
            KeyStatus::NotChangedYet { failed } | KeyStatus::Revoking { failed } => failed.clone(),
            _ => None,
        });
        Some(Self {
            policy_written: statuses.iter().all(|s| matches!(s, KeyStatus::Revoking { .. } | KeyStatus::Settled)),
            delivered_capability_revoked: statuses.iter().all(|s| *s == KeyStatus::Settled),
            request_minted_outstanding: false,
            publication,
            failed,
        })
    }

    /// Done: nothing more will change what may be said.
    pub fn complete(&self) -> bool {
        self.policy_written && self.delivered_capability_revoked
    }

    /// ⛔ **The strongest sentence the convention permits**, shown verbatim; a
    /// surface never composes its own. *Access ended* only once every revoke
    /// has been answered; until then, at most *no new access* (§3.1).
    pub fn claim(&self, name: &str) -> String {
        use crate::i18n::t;
        match (self.policy_written, self.delivered_capability_revoked, &self.failed) {
            (true, true, _) if self.publication => t("share.unlisted", &[("name", name)]),
            (true, true, _) => t("share.access_ended", &[("name", name)]),
            (true, false, Some(why)) => t("share.no_new_access_failed", &[("name", name), ("why", why)]),
            (true, false, None) => t("share.no_new_access", &[("name", name)]),
            (false, _, Some(why)) => t("share.not_applied", &[("name", name), ("why", why)]),
            (false, _, None) => t("share.applying", &[("name", name)]),
        }
    }
}

/// The status of each of `keys`, read from the tree. `row` is the share row
/// the surface changed: read first, because on the Worker arm a mirror that
/// has not seeded lists no shares at all, and a status built on that empty
/// list would say *access ended* before anything happened (`B-177`).
pub fn change_status(peers: &crate::adapters::entity::peers::Peers, owner: &str, row: &str, keys: &[String]) -> Vec<KeyStatus> {
    use entity_sdk::body_copy::HeldRead;
    let loading = || keys.iter().map(|_| KeyStatus::Loading).collect();
    if matches!(peers.entity_read(owner, row), HeldRead::Loading | HeldRead::Unreadable) {
        return loading();
    }
    let (shares, established) = read_own_shares_settled_or_not(peers, owner);
    if !established {
        return loading();
    }
    let fact = |path: &str| match peers.entity_read(owner, path) {
        HeldRead::Ready(e) => Fact::Here(e),
        HeldRead::NotHeld => Fact::Absent,
        HeldRead::Loading | HeldRead::Unreadable => Fact::Loading,
    };
    fn decoded<T>(f: Fact<Entity>, decode: impl Fn(&Entity) -> Result<T, String>) -> Fact<T> {
        match f {
            Fact::Here(e) => decode(&e).map(Fact::Here).unwrap_or_else(|why| {
                tracing::warn!(error = %why, "share status: a record does not decode; not read as absent");
                Fact::Loading
            }),
            Fact::Absent => Fact::Absent,
            Fact::Loading => Fact::Loading,
        }
    }
    keys.iter()
        .map(|key| {
            let ledger = decoded(
                fact(&crate::app_paths::share_policy_ledger_path(crate::app_paths::APP_ID, owner, key)),
                decode_ledger,
            );
            let entry = decoded(fact(&policy_entry_path(owner, key)), decode_policy_entry_grants);
            key_status(key, &shares, owner, &ledger, &entry)
        })
        .collect()
}

/// What a surface following a share change must subscribe, beside the shares
/// prefix it already watches: the ledger and the kernel's policy entries.
pub fn status_watch_prefixes(owner: &str) -> [String; 2] {
    [
        crate::app_paths::share_policy_ledger_prefix(crate::app_paths::APP_ID, owner),
        format!("/{owner}/system/capability/policy/"),
    ]
}

/// The kernel's policy entry for `key` on `owner` (core §6.2 `configure`).
pub fn policy_entry_path(owner: &str, key: &str) -> String {
    format!("/{owner}/system/capability/policy/{key}")
}

/// The grants of a kernel policy entry (`{peer_pattern, grants}`), through
/// the kernel's own grant decoder. Strict: a body that is not one is `Err`.
pub fn decode_policy_entry_grants(entity: &Entity) -> Result<Vec<GrantEntry>, String> {
    let v: Value = ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("policy entry: {e}"))?;
    let Value::Map(map) = v else {
        return Err("policy entry: not a map".into());
    };
    decode_grants(map.iter().find(|(k, _)| k.as_text() == Some("grants")).map(|(_, v)| v), "grants")
}

/// `system/tree:get` on our own peer, by dispatch. `Ok(None)` is a 404.
async fn get_local(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    path: &str,
) -> Result<Option<Entity>, String> {
    let r = dispatch
        .execute(
            "system/tree".into(),
            "get".into(),
            crate::adapters::entity::remote_read::empty_params(),
            crate::adapters::entity::remote_read::resource_opts(path),
        )
        .await?;
    match r.status {
        200..=299 => Ok(Some(r.result)),
        404 => Ok(None),
        s => Err(format!("get {path}: status {s}")),
    }
}

/// Every entity bound directly under `prefix` on our own peer, by dispatch:
/// the listing (strict — [`entity_sdk::decode_tree_listing`]), then each body.
/// `Err` if any read fails; a child unbound since the listing is skipped.
async fn read_prefix(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    prefix: &str,
) -> Result<Vec<(String, Entity)>, String> {
    let Some(listing) = get_local(dispatch, prefix).await? else {
        return Ok(Vec::new());
    };
    let entries = entity_sdk::decode_tree_listing(&listing).map_err(|e| format!("{prefix}: {e}"))?;
    let mut out = Vec::new();
    for entry in entries.into_iter().filter(|e| e.hash.is_some()) {
        let path = format!("{prefix}{}", entry.name);
        if let Some(entity) = get_local(dispatch, &path).await? {
            out.push((path, entity));
        }
    }
    Ok(out)
}

/// The complete share set by dispatch, and whether every row was established.
async fn read_shares_awaited(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    owner: &str,
) -> Result<(Vec<Share>, bool), String> {
    let prefix = crate::app_paths::shares_prefix(crate::app_paths::APP_ID, owner);
    let mut established = true;
    let mut shares = Vec::new();
    for (path, entity) in read_prefix(dispatch, &prefix).await? {
        match decode_share(&entity, owner) {
            Ok(s) => shares.push(s),
            // Not a share at all (an old build's `app/share/manifest`): it never
            // contributed a grant, so leaving it out withdraws nothing.
            Err(ShareDecodeError::NotAShare { .. }) => {}
            Err(e) => {
                tracing::warn!(path = %path, error = %e, "share policy: a share row is unreadable; withdrawing nothing");
                established = false;
            }
        }
    }
    Ok((shares, established))
}

async fn read_ledger_awaited(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    owner: &str,
) -> Result<std::collections::BTreeMap<String, LedgerRecord>, String> {
    let prefix = crate::app_paths::share_policy_ledger_prefix(crate::app_paths::APP_ID, owner);
    let mut out = std::collections::BTreeMap::new();
    for (path, entity) in read_prefix(dispatch, &prefix).await? {
        let rec = decode_ledger(&entity).map_err(|e| format!("{path}: {e}"))?;
        out.insert(rec.key.clone(), rec);
    }
    Ok(out)
}

/// The kernel's entry for each key, by dispatch, read immediately before the
/// pass plans — what a write would remove is read from here (`BR-20d-1`). An
/// entry that cannot be read or decoded is `Loading`, and its key gets no step.
async fn read_entries_awaited(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    owner: &str,
    keys: &[String],
) -> std::collections::BTreeMap<String, Fact<Vec<GrantEntry>>> {
    let mut out = std::collections::BTreeMap::new();
    for key in keys {
        let fact = match get_local(dispatch, &policy_entry_path(owner, key)).await {
            Ok(None) => Fact::Absent,
            Ok(Some(e)) => decode_policy_entry_grants(&e).map(Fact::Here).unwrap_or_else(|why| {
                tracing::warn!(key = %key, error = %why, "share policy: an entry does not decode; not writing over it");
                Fact::Loading
            }),
            Err(why) => {
                tracing::warn!(key = %key, error = %why, "share policy: an entry is unreadable; not writing over it");
                Fact::Loading
            }
        };
        out.insert(key.clone(), fact);
    }
    out
}

/// Does a token issued to `grantee` belong to policy key `key`? The kernel
/// keys an entry by `hex(identity_hash)`, which is `grantee.to_hex()`; the
/// fallback entry covers anyone. A key that is not in hex form (a PeerID that
/// does not derive locally) cannot be mapped, so it matches every grantee and
/// the withdrawal rule alone decides.
fn token_is_under_key(token: &entity_capability::CapabilityToken, key: &str) -> bool {
    let hex_form = !key.is_empty() && key.bytes().all(|b| b.is_ascii_hexdigit());
    key == POLICY_FALLBACK_SEGMENT || !hex_form || token.grantee.to_hex() == key
}

/// Revoke every live issued token under `key` that carries `withdrawn`
/// authority `kept` does not give. The count revoked, or the first failure.
async fn revoke_withdrawn(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    owner: &str,
    key: &str,
    withdrawn: &[GrantEntry],
    kept: &[GrantEntry],
) -> Result<usize, String> {
    let now = now_epoch_ms();
    let mut revoked = 0;
    // ⛔ `revoke` checks the caller's own grant against the marker it writes
    // (§6.8 row 1), and a local dispatch's principal is `opts.capability` alone:
    // present the owner capability or every revoke is a `403`. Read by dispatch,
    // so it is the same on both arms. The owner acting as itself — an
    // owner-road use (`B-165`'s census).
    let owner_cap = get_local(dispatch, &entity_sdk::capability::owner_capability_path(owner))
        .await?
        .ok_or("the owner capability is not bound; nothing can be revoked")?;
    let as_owner = || entity_handler::ExecuteOptions { capability: Some(owner_cap.clone()), ..Default::default() };
    for (path, entity) in read_prefix(dispatch, &entity_sdk::capability::issued_prefix(owner)).await? {
        let token = entity_capability::CapabilityToken::from_entity(&entity)
            .map_err(|e| format!("{path}: not a token we can judge: {e}"))?;
        if !entity_sdk::capability::is_live_root(&token, now)
            || !token_is_under_key(&token, key)
            || !entity_sdk::capability::carries_withdrawn_authority(&token, withdrawn, kept, owner)
        {
            continue;
        }
        let params = entity_sdk::capability::revoke_params(&entity.content_hash, Some("share withdrawn"))
            .map_err(|e| e.to_string())?;
        let r = dispatch
            .execute("system/capability".into(), "revoke".into(), params, as_owner())
            .await?;
        if r.status >= 300 {
            return Err(format!("revoke {}: status {}", entity.content_hash, r.status));
        }
        revoked += 1;
    }
    Ok(revoked)
}

/// Bring one key to its intended state: ledger (unsettled) → entry → revokes →
/// ledger (settled, or gone if the key grants nothing). Each step is
/// idempotent, so resuming from any of them is the same as running it whole.
async fn apply_step(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    owner: &str,
    step: &KeyStep,
    last_error: Option<String>,
) -> Result<(u32, usize), String> {
    let path = crate::app_paths::share_policy_ledger_path(crate::app_paths::APP_ID, owner, &step.key);
    // A retry keeps the last failure until it succeeds, so a surface does not
    // flicker between *retrying* and *changing* on every attempt.
    let pending = LedgerRecord {
        key: step.key.clone(),
        grants: step.write.clone(),
        withdrawing: step.withdrawn.clone(),
        settled: false,
        last_error,
    };
    dispatch.put(path.clone(), ledger_entity(&pending)?).await?;

    let params = build_configure_params(&step.key, &step.write)?;
    let r = dispatch
        .execute("system/capability".into(), "configure".into(), params, Default::default())
        .await?;
    if r.status >= 300 {
        return Err(format!("configure: status {}", r.status));
    }

    let revoked = if step.withdrawn.is_empty() {
        0
    } else {
        revoke_withdrawn(dispatch, owner, &step.key, &step.withdrawn, &step.write).await?
    };

    if step.write.is_empty() {
        dispatch.remove(path).await?;
    } else {
        let settled = LedgerRecord { withdrawing: Vec::new(), settled: true, last_error: None, ..pending };
        dispatch.put(path, ledger_entity(&settled)?).await?;
    }
    Ok((r.status, revoked))
}

/// The folder id of a `files/{id}/` share target **of `owner`'s**, or `None`
/// for any other prefix.
pub fn person_folder_id<'a>(prefix: &'a str, owner: &str) -> Option<&'a str> {
    let rest = prefix.strip_prefix(&crate::domain::files::person_files::domain_prefix(owner))?;
    let id = rest.split('/').next().filter(|id| !id.is_empty())?;
    crate::domain::files::person_files::valid_folder_id(id).then_some(id)
}

/// ⭐ **One reconcile pass**, awaited: read the shares and the ledger, plan,
/// and apply each step. `Err` only if the pass could not read what it plans
/// from; a step that fails is in [`PassOutcome::failed`] and does not stop the
/// others.
pub async fn reconcile_pass(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    owner: &str,
) -> Result<PassOutcome, String> {
    let (shares, established) = read_shares_awaited(dispatch, owner).await?;
    let ledger = read_ledger_awaited(dispatch, owner).await?;
    let entries = read_entries_awaited(dispatch, owner, &plan_keys(&shares, &ledger)).await;
    let steps = plan_steps(&shares, owner, &ledger, &entries, established, &[]);
    let mut out = PassOutcome { unestablished: !established, ..Default::default() };
    if !steps.is_empty() {
        tracing::debug!(peer = %owner, shares = shares.len(), keys = ?steps.iter().map(|s| &s.key).collect::<Vec<_>>(), "share policy: reconciling");
    }
    for step in &steps {
        let last_error = ledger.get(&step.key).and_then(|r| r.last_error.clone());
        match apply_step(dispatch, owner, step, last_error.clone()).await {
            Ok((status, revoked)) => {
                out.wrote.push((step.key.clone(), status));
                if !step.withdrawn.is_empty() {
                    out.revoked.push((step.key.clone(), revoked));
                }
            }
            Err(e) => {
                tracing::warn!(key = %step.key, error = %e, "share policy: a step did not complete; it resumes on the next pass");
                // The failure goes in the tree, where every surface reads it.
                // Written only when it changed: a ledger write wakes the pass.
                if last_error.as_deref() != Some(e.as_str()) {
                    let rec = LedgerRecord {
                        key: step.key.clone(),
                        grants: step.write.clone(),
                        withdrawing: step.withdrawn.clone(),
                        settled: false,
                        last_error: Some(e.clone()),
                    };
                    let path = crate::app_paths::share_policy_ledger_path(crate::app_paths::APP_ID, owner, &step.key);
                    match ledger_entity(&rec) {
                        Ok(entity) => {
                            if let Err(w) = dispatch.put(path, entity).await {
                                tracing::warn!(key = %step.key, error = %w, "share policy: the failure could not be recorded");
                            }
                        }
                        Err(w) => tracing::warn!(key = %step.key, error = %w, "share policy: the failure could not be encoded"),
                    }
                }
                out.failed.push((step.key.clone(), e));
            }
        }
    }
    Ok(out)
}

/// App-held reconcile: the watch that triggers a pass, and whether one is
/// running. One instance for the app lifetime (D9: that lifetime is the
/// design, not a leak). **It holds no memory of what it authored** — that is
/// the ledger, in the tree (`B-164`).
///
/// **Scope, stated:** one peer — the one whose shares this app publishes. A
/// second local peer publishing its own shares would need its own instance.
pub struct ShareSync {
    watch: crate::adapters::entity::window_watch::WindowWatch,
    peer_id: String,
    /// A pass is in flight; the frame loop does not start a second one.
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl ShareSync {
    /// Subscribe the shares prefix and the ledger. The watch starts dirty, so
    /// the first [`sync`](Self::sync) performs the boot pass — which is what
    /// finishes a withdrawal a crash interrupted.
    pub fn new(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Self {
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        let app = crate::app_paths::APP_ID;
        peers.watch_prefix(&mut watch, peer_id, crate::app_paths::shares_prefix(app, peer_id));
        peers.watch_prefix(&mut watch, peer_id, crate::app_paths::share_policy_ledger_prefix(app, peer_id));
        Self {
            watch,
            peer_id: peer_id.to_string(),
            running: Default::default(),
        }
    }

    /// The frame loop's call: if the shares or the ledger changed and no pass
    /// is running, spawn one. Cheap otherwise. A pass that did not settle is
    /// retried after a pause, so a transient failure does not leave a
    /// withdrawal half done until the next change.
    #[cfg(target_arch = "wasm32")]
    pub fn sync(&mut self, peers: &crate::adapters::entity::peers::Peers) {
        use std::sync::atomic::Ordering;
        if self.running.load(Ordering::Acquire) || !self.watch.take_dirty() {
            return;
        }
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.watch.mark_dirty();
            return;
        };
        self.running.store(true, Ordering::Release);
        let (running, again, owner) = (self.running.clone(), self.watch.flag(), self.peer_id.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let settled = match reconcile_pass(&dispatch, &owner).await {
                Ok(o) => {
                    tracing::debug!(wrote = ?o.wrote, revoked = ?o.revoked, failed = ?o.failed, "share policy: pass");
                    o.settled()
                }
                Err(e) => {
                    tracing::warn!(error = %e, "share policy: the pass could not read what it plans from");
                    false
                }
            };
            if !settled {
                crate::adapters::entity::dispatch_handle::delay_ms(5_000).await;
                again.mark();
            }
            running.store(false, Ordering::Release);
        });
    }

    /// Native: there is no frame loop to spawn onto (`EntityApp` is wasm-only).
    /// A caller with an executor runs [`sync_awaited`](Self::sync_awaited).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sync(&mut self, _peers: &crate::adapters::entity::peers::Peers) {}

    /// ⭐ **The awaited pass**, for a spawned flow or a gate: the product's own
    /// path, so a gate measures what ships instead of a hand-rolled policy.
    /// Runs a pass whether or not the watch is dirty, and consumes the flag.
    ///
    /// ⚠ **Not for the frame loop** — `DispatchHandle`'s rule.
    pub async fn sync_awaited(&mut self, peers: &crate::adapters::entity::peers::Peers) -> PassOutcome {
        let _ = self.watch.take_dirty();
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            return PassOutcome {
                failed: vec![(String::new(), "no dispatch handle for our own peer".into())],
                ..Default::default()
            };
        };
        reconcile_pass(&dispatch, &self.peer_id).await.unwrap_or_else(|e| PassOutcome {
            failed: vec![(String::new(), e)],
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔⛔ `B-161`: the reconcile never authors from a partial share set. Two
    /// shares, one held and not read yet (every share after a boot, since core
    /// step 5 (e)): authoring then would leave the unread one's grant out of
    /// the policy — a revocation nobody asked for. The pass reads by dispatch,
    /// which AWAITS the cold body, so the entry it writes carries both.
    ///
    /// Falsify: read the share set from the mirror (`read_own_shares`); the
    /// entry carries one share's grants.
    #[tokio::test]
    async fn the_policy_is_never_authored_from_a_share_set_still_being_read() {
        let store = std::sync::Arc::new(crate::adapters::entity::writer_handle::tests::WaitsOnceStore::default());
        let (peers, pid) = crate::adapters::entity::peers::Peers::new_direct_over_store(store.clone());
        // A real PeerID: the pass dispatches `configure`, which refuses a key
        // that is not one.
        let reader = entity_crypto::Keypair::generate().peer_id().to_string();
        let reader = reader.as_str();
        let member = || vec![AudienceMember::direct(reader, 1)];
        let read = Share::folder(&pid, "b161-read", "Read at once", member(), 1);
        let cold = Share::folder(&pid, "b161-cold", "Still on disk", member(), 2);
        let path_of = |s: &Share| crate::app_paths::share_path(crate::app_paths::APP_ID, &pid, &s.id());
        let cold_entity = share_entity(&cold).unwrap();
        store.keep_on_medium(cold_entity.content_hash);
        peers.seed_write(&pid, path_of(&read), share_entity(&read).unwrap());
        peers.seed_write(&pid, path_of(&cold), cold_entity);
        assert_eq!(read_own_shares(&peers, &pid).len(), 1, "fixture: the mirror's read leaves the cold share out");

        let outcome = ShareSync::new(&peers, &pid).sync_awaited(&peers).await;
        assert!(outcome.settled(), "{outcome:?}");
        let key = policy_key_for(reader);
        let dispatch = peers.dispatch_handle(&pid).unwrap();
        let ledger = read_ledger_awaited(&dispatch, &pid).await.unwrap();
        let want = policy_writes_for(&[read, cold], &pid, std::slice::from_ref(&key), &[]);
        assert!(
            same_grants(&ledger[&key].grants, &want[0].1),
            "the entry was authored from a partial set: {:?}",
            ledger[&key].grants.len()
        );
    }

    const CREATED: u64 = 1_760_000_000_000;
    const ADDED: u64 = 1_760_000_000_001;
    const ME: &str = "MEPID";

    fn blob_hash() -> Hash {
        Hash::compute("system/content/blob", b"some file bytes")
    }

    /// A public file share — so, an `app/share/publication`.
    fn file_share() -> Share {
        Share {
            title: "notes.txt".to_string(),
            target: ShareTarget::Blob(blob_hash()),
            audience: Audience::Public,
            note: None,
            created_at: CREATED,
            size: Some(4096),
            from: ME.to_string(),
            versions: false, // F-12: the person's act; default NO
            copy_of: None,
            unsettled: false,
        }
    }

    /// A site share to one named peer — so, an `app/share/record`.
    fn site_share() -> Share {
        Share {
            title: "My blog".to_string(),
            target: ShareTarget::Prefix("/MEPID/sites/blog/".to_string()),
            audience: Audience::peer("ALICE", ADDED),
            note: None,
            created_at: CREATED,
            size: None,
            from: ME.to_string(),
            versions: false, // F-12: the person's act; default NO
            copy_of: None,
            unsettled: false,
        }
    }

    /// Build a `{type, data}` entity from `data` field pairs, the way a
    /// stranger's publisher would.
    fn entity_of(ty: &str, data: Vec<(Value, Value)>) -> Entity {
        Entity::new(ty, to_ecf(&Value::Map(data))).expect("entity")
    }

    fn a_target() -> Value {
        Value::Map(vec![
            (text("tag"), text("prefix")),
            (text("path"), text("/P/x/")),
        ])
    }

    #[test]
    fn the_audience_decides_the_type_not_a_field() {
        // The §2.5 split, asserted at the only place it is observable from
        // outside: the entity's own type tag.
        assert_eq!(
            share_entity(&file_share()).expect("encode").entity_type,
            SHARE_PUBLICATION_TYPE,
            "a public share is a publication"
        );
        assert_eq!(
            share_entity(&site_share()).expect("encode").entity_type,
            SHARE_RECORD_TYPE,
            "an audience-bearing share is a record"
        );

        let mut mine = file_share();
        mine.audience = Audience::self_only();
        assert_eq!(
            share_entity(&mine).expect("encode").entity_type,
            SHARE_RECORD_TYPE,
            "self-only is a record with an empty audience, NOT a publication"
        );
    }

    #[test]
    fn a_share_round_trips_through_its_entity() {
        for share in [file_share(), site_share()] {
            let entity = share_entity(&share).expect("encode");
            let back = decode_share(&entity, ME).expect("decode");

            // Every declared field survives...
            assert_eq!(back.title, share.title);
            assert_eq!(back.target, share.target);
            assert_eq!(back.audience, share.audience);
            assert_eq!(back.note, share.note);
            assert_eq!(back.created_at, share.created_at);
            // ...and the publisher comes back, from the namespace.
            assert_eq!(back.from, ME);
        }
    }

    #[test]
    fn a_note_survives_the_round_trip_and_an_absent_one_stays_absent() {
        // `? note` is optional, so an absent note must not come back as
        // `Some("")` — that is a different value and it would render as an
        // empty description rather than none at all.
        let mut noted = site_share();
        noted.note = Some("drafts, not the live site".to_string());
        let back = decode_share(&share_entity(&noted).expect("encode"), ME).expect("decode");
        assert_eq!(back.note.as_deref(), Some("drafts, not the live site"));

        let back = decode_share(&share_entity(&site_share()).expect("encode"), ME).expect("decode");
        assert_eq!(back.note, None);
    }

    #[test]
    fn the_publisher_is_the_namespace_and_never_a_field_in_the_body() {
        // The old encoding carried `from` in the body, which made a stranger's
        // claim about their own identity indistinguishable from a fact. Assert
        // both halves: the field is gone from the wire, and a body that tries
        // to smuggle one back cannot override the namespace.
        let entity = share_entity(&file_share()).expect("encode");
        let value: Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
        let keys: Vec<&str> = value
            .as_map()
            .expect("map")
            .iter()
            .filter_map(|(k, _)| k.as_text())
            .collect();
        assert!(!keys.contains(&"from"), "`from` must not be on the wire: {keys:?}");

        let liar = entity_of(
            SHARE_PUBLICATION_TYPE,
            vec![
                (text("title"), text("x")),
                (text("target"), a_target()),
                (text("created_at"), uinteger(CREATED)),
                (text("from"), text("SOMEONE-ELSE")),
            ],
        );
        let decoded = decode_share(&liar, "REAL-PUBLISHER").expect("decodes");
        assert_eq!(
            decoded.from, "REAL-PUBLISHER",
            "the namespace outranks anything the body says about who wrote it"
        );
    }

    #[test]
    fn only_the_declared_fields_reach_the_wire() {
        // SHARE-1/SHARE-2 assert the record encoding is byte-stable
        // cross-impl, which an encoder that always adds a key of its own can
        // never satisfy. This is the gate on that: the key SET, exactly.
        //
        // Spelled as literals rather than via the module's own constants — a
        // test written in the constants follows a rename and can never catch
        // one, which is the same reason the window-index schema is pinned by
        // literal.
        let publication = share_entity(&file_share()).expect("encode");
        let value: Value = ciborium::from_reader(publication.data.as_slice()).expect("cbor");
        let mut keys: Vec<&str> = value
            .as_map()
            .expect("map")
            .iter()
            .filter_map(|(k, _)| k.as_text())
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["created_at", "target", "title"],
            "a publication carries exactly §2.5's fields — no kind, no from, no size"
        );

        let record = share_entity(&site_share()).expect("encode");
        let value: Value = ciborium::from_reader(record.data.as_slice()).expect("cbor");
        let mut keys: Vec<&str> = value
            .as_map()
            .expect("map")
            .iter()
            .filter_map(|(k, _)| k.as_text())
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["audience", "created_at", "target", "title"],
            "a record is the same plus `audience` — §2.5's 'nothing else differs'"
        );
    }

    #[test]
    fn a_targets_variant_is_carried_by_a_tag_not_inferred_from_which_key_is_present() {
        // §2.2's `share-target` is TAGGED — "no untagged ambiguity". The old
        // encoding put `blob` and `prefix` at the top level as siblings and
        // guessed from which one it found.
        let entity = share_entity(&site_share()).expect("encode");
        let value: Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
        let target = value
            .as_map()
            .expect("map")
            .iter()
            .find(|(k, _)| k.as_text() == Some("target"))
            .map(|(_, v)| v.clone())
            .expect("target");
        let fields: Vec<&str> = target
            .as_map()
            .expect("target is a map")
            .iter()
            .filter_map(|(k, _)| k.as_text())
            .collect();
        assert!(fields.contains(&"tag"), "the target must be tagged: {fields:?}");
        assert!(fields.contains(&"path"), "a prefix target names a path: {fields:?}");

        // And a tag we do not know is fatal, because the target is what the
        // grant is derived from — unlike `via`, which is a UI hint.
        let unknown = entity_of(
            SHARE_PUBLICATION_TYPE,
            vec![
                (text("title"), text("x")),
                (text("created_at"), uinteger(CREATED)),
                (
                    text("target"),
                    Value::Map(vec![
                        (text("tag"), text("hologram")),
                        (text("path"), text("/P/x/")),
                    ]),
                ),
            ],
        );
        assert_eq!(
            decode_share(&unknown, ME),
            Err(ShareDecodeError::Malformed("unknown target tag"))
        );
    }

    #[test]
    fn a_blob_targets_hash_is_self_describing_and_not_a_fixed_width() {
        // SHARE-5. `content-hash = bstr` carries the format code first and the
        // digest length follows from it; a 32-byte assumption re-locks the cage
        // the hash-agility arc removed.
        let entity = share_entity(&file_share()).expect("encode");
        let value: Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
        let target = value
            .as_map()
            .expect("map")
            .iter()
            .find(|(k, _)| k.as_text() == Some("target"))
            .map(|(_, v)| v.clone())
            .expect("target");
        let hash_bytes = target
            .as_map()
            .expect("map")
            .iter()
            .find(|(k, _)| k.as_text() == Some("hash"))
            .and_then(|(_, v)| v.as_bytes())
            .expect("hash bstr")
            .to_vec();
        assert_ne!(
            hash_bytes.len(),
            32,
            "a bare 32-byte digest would mean the format code was dropped"
        );
        assert_eq!(
            Hash::from_bytes(&hash_bytes).expect("round-trips through the format code"),
            blob_hash()
        );
    }

    #[test]
    fn a_wrong_type_or_malformed_body_is_refused_rather_than_panicking() {
        let wrong = entity_of("app/entity-browser/file-offer", vec![]);
        assert_eq!(
            decode_share(&wrong, ME),
            Err(ShareDecodeError::NotAShare {
                entity_type: "app/entity-browser/file-offer".to_string()
            }),
            "not-a-share is its own outcome, not a malformed one"
        );

        // Right type, no target at all — a share pointing at nothing is not a
        // share, and a stranger can write exactly this.
        let targetless = entity_of(
            SHARE_PUBLICATION_TYPE,
            vec![
                (text("title"), text("x")),
                (text("created_at"), uinteger(CREATED)),
            ],
        );
        assert_eq!(
            decode_share(&targetless, ME),
            Err(ShareDecodeError::Malformed("no target"))
        );

        // `created_at` is REQUIRED, so its absence is malformed rather than a
        // silent zero — a share dated 1970 is a fact nobody authored.
        let undated = entity_of(
            SHARE_PUBLICATION_TYPE,
            vec![(text("title"), text("x")), (text("target"), a_target())],
        );
        assert_eq!(
            decode_share(&undated, ME),
            Err(ShareDecodeError::Malformed("no created_at"))
        );
    }

    #[test]
    fn a_publication_carrying_an_audience_is_refused_as_invalid_for_its_type() {
        // SHARE-8, and the reason it must be a REFUSAL: V7 §2.6 makes unknown
        // fields MUST-ignore, so the tolerant reading silently launders the one
        // shape this type exists to exclude into an ordinary-looking row.
        let smuggled = entity_of(
            SHARE_PUBLICATION_TYPE,
            vec![
                (text("title"), text("x")),
                (text("target"), a_target()),
                (text("created_at"), uinteger(CREATED)),
                (
                    text("audience"),
                    Value::Array(vec![audience_entry_value(&AudienceMember::direct(
                        "ALICE", ADDED,
                    ))]),
                ),
            ],
        );
        assert_eq!(
            decode_share(&smuggled, ME),
            Err(ShareDecodeError::InvalidForType(
                "an app/share/publication must not carry an audience"
            )),
            "and it is INVALID-FOR-TYPE, never merged into malformed — a \
             deliberate schema violation is not a corrupt byte"
        );

        // The other half of SHARE-8: a publication of a subtree is ordinary.
        let prefix_publication = entity_of(
            SHARE_PUBLICATION_TYPE,
            vec![
                (text("title"), text("x")),
                (text("target"), a_target()),
                (text("created_at"), uinteger(CREATED)),
            ],
        );
        let decoded = decode_share(&prefix_publication, ME).expect("accepted as ordinary");
        assert_eq!(decoded.audience, Audience::Public);
        assert_eq!(decoded.target, ShareTarget::Prefix("/P/x/".to_string()));
    }

    #[test]
    fn an_empty_audience_is_self_only_and_never_public() {
        // SHARE-7 — the state the split exists to keep distinct, and the
        // intuitive-and-wrong reading this vector is named for.
        let empty = entity_of(
            SHARE_RECORD_TYPE,
            vec![
                (text("title"), text("x")),
                (text("target"), a_target()),
                (text("created_at"), uinteger(CREATED)),
                (text("audience"), Value::Array(vec![])),
            ],
        );
        let decoded = decode_share(&empty, ME).expect("decodes");
        assert!(decoded.audience.is_self_only());
        assert_ne!(
            decoded.audience,
            Audience::Public,
            "an authored share with no members yet is NOT offered to everyone"
        );
        // And the consequence that makes it matter: nobody is authorized.
        assert!(policy_keys(&decoded.audience).is_empty());
    }

    #[test]
    fn a_malformed_audience_member_fails_the_whole_record() {
        // A partial audience is not a smaller truth — it either under-reports
        // or over-reports who was granted access, and both author the wrong
        // policy. Same rule the window index runs on.
        let mixed = entity_of(
            SHARE_RECORD_TYPE,
            vec![
                (text("title"), text("x")),
                (text("target"), a_target()),
                (text("created_at"), uinteger(CREATED)),
                (
                    text("audience"),
                    Value::Array(vec![
                        audience_entry_value(&AudienceMember::direct("ALICE", ADDED)),
                        // Right shape, wrong type tag.
                        Value::Map(vec![
                            (text("type"), text("app/share/record")),
                            (
                                text("data"),
                                Value::Map(vec![(text("grantee"), text("BOB"))]),
                            ),
                        ]),
                    ]),
                ),
            ],
        );
        assert!(
            matches!(decode_share(&mixed, ME), Err(ShareDecodeError::Malformed(_))),
            "one bad member must fail the record, not yield a shorter audience"
        );
    }

    #[test]
    fn an_unknown_via_is_dropped_but_the_member_survives() {
        // The asymmetry against the target tag: `via` is informative-for-UI and
        // reaches no authority decision, so an unreadable one costs a hint.
        // An unreadable target would cost us the extent the grant is built from.
        let entry = Value::Map(vec![
            (text("type"), text(AUDIENCE_ENTRY_TYPE)),
            (
                text("data"),
                Value::Map(vec![
                    (text("grantee"), text("ALICE")),
                    (text("via"), text("telepathy")),
                    (text("added_at"), uinteger(ADDED)),
                ]),
            ),
        ]);
        let e = entity_of(
            SHARE_RECORD_TYPE,
            vec![
                (text("title"), text("x")),
                (text("target"), a_target()),
                (text("created_at"), uinteger(CREATED)),
                (text("audience"), Value::Array(vec![entry])),
            ],
        );
        let decoded = decode_share(&e, ME).expect("decodes");
        let Audience::Direct(members) = &decoded.audience else {
            panic!("expected a record audience");
        };
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].grantee, "ALICE");
        assert_eq!(members[0].via, None, "an unreadable hint is dropped");
        assert_eq!(
            policy_keys(&decoded.audience),
            vec!["ALICE".to_string()],
            "and the member is still authorized — the hint was never the audience"
        );
    }

    #[test]
    fn a_records_audience_authorizes_every_member_separately() {
        // §3: a group audience is materialized as one entry per member, each
        // with its own minted token. The singular `policy_key` this replaced
        // could only ever express one of them.
        let mut share = site_share();
        share.audience = Audience::Direct(vec![
            AudienceMember::direct("ALICE", ADDED),
            AudienceMember::direct("BOB", ADDED),
            AudienceMember {
                grantee: "CAROL".to_string(),
                via: Some(AudienceOrigin::Group),
                added_at: ADDED,
            },
        ]);
        let back = decode_share(&share_entity(&share).expect("encode"), ME).expect("decode");
        assert_eq!(back.audience, share.audience, "all three survive the wire");

        let entries = policy_entries(&[share], ME, &[]);
        let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, vec!["ALICE", "BOB", "CAROL"], "one entry per member");
        for (_, grants) in &entries {
            // **Three + one, and the one is named rather than counted in.**
            // Three handler entries are the share itself (`Share::grants`);
            // the fourth is the derived delivery callback every *named* peer
            // gets because its share carries a watch
            // (`union_delivery_callback`). A count of 4 with no fourth
            // identified would pass on any fourth entry at all.
            assert_eq!(
                grants.len(),
                3,
                "the share's two handler entries (tree, watch: a site keeps no bytes, `B-188`) \
                 plus the derived callback"
            );
            assert_eq!(
                grants.iter().filter(|g| **g == delivery_callback_grant()).count(),
                1,
                "exactly one of them is the delivery callback"
            );
        }
    }

    /// An entity **exactly as the pre-0b build wrote it** — `app/share/manifest`
    /// with a flat body, a `kind` token, an audience token, a `from` field and
    /// sibling `blob`/`prefix` keys.
    ///
    /// Hand-built from literals on purpose. The standing check the `app/site-asset`
    /// arc earned is *decode something a PREVIOUS BUILD wrote before you believe
    /// any gate*, and its root cause was that **every fixture in every gate had
    /// been written by the new encoder**. A fixture produced by calling anything
    /// in this module today would reproduce that hole exactly.
    fn pre_0b_manifest() -> Entity {
        Entity::new(
            "app/share/manifest",
            to_ecf(&Value::Map(vec![
                (text("title"), text("notes.txt")),
                (text("kind"), text("file")),
                (text("audience"), text("public")),
                (text("from"), text(ME)),
                (text("blob"), ecf_bytes(blob_hash().to_bytes())),
                (text("size"), integer(4096)),
            ])),
        )
        .expect("entity")
    }

    #[test]
    fn a_share_written_by_the_previous_build_is_refused_not_silently_emptied() {
        // THE FAILURE THIS RULES OUT is the one the asset audit found: a stale
        // shape decoding to a well-formed value carrying nothing, on the
        // SUCCESS path, indistinguishable from a real empty. Here the old tag
        // is not a share type at all, so it is a refusal — and `NotAShare` is
        // its own outcome, so a log can say which of the three happened.
        assert_eq!(
            decode_share(&pre_0b_manifest(), ME),
            Err(ShareDecodeError::NotAShare {
                entity_type: "app/share/manifest".to_string()
            })
        );

        // DELIBERATELY NO LEGACY READ, and the discriminating question is the
        // asset audit's own: WHICH ARM SERVES THE STALE COPY? Here, none.
        // Nothing in the product decodes a share entity — the read-side listing
        // is the next slice — so an old row is inert rather than stale, and the
        // live file-transfer listing reads `file_offer`'s own manifest, which
        // this change does not touch. Contrast the asset case, where a
        // cache-before-network arm meant a returning visitor could never heal.
        //
        // The cost of a legacy read would be concrete: the retired tag would
        // stay in product code, and `implemented-undeclared app/share/manifest`
        // is exactly the debt this phase exists to pay.
    }

    #[test]
    fn an_old_row_is_skipped_by_the_reconcile_rather_than_authoring_a_wrong_union() {
        // The consequence that matters, since the policy union is the one thing
        // a share entity still drives. An undecodable row contributes NO key,
        // so it cannot widen anyone's access — the fail-closed direction.
        //
        // STATED BOUND, not a claim of cleanliness: the reconcile sweeps only
        // keys its ledger names (`B-164`), so an entry a build before the ledger
        // authored, whose last share went with no pass after it, is not swept.
        assert!(
            decode_share(&pre_0b_manifest(), ME).is_err(),
            "precondition: the old row does not decode"
        );
        assert!(
            policy_entries(&[], ME, &[]).is_empty(),
            "a share set that skipped the old row authors nothing for it"
        );
    }

    /// A stand-in for "what this deployment already intends to allow at
    /// `request`" — deliberately unlike any grant a share produces, so a test
    /// cannot pass by coincidence.
    fn request_baseline() -> Vec<GrantEntry> {
        vec![GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/query".to_string()]),
            resources: PathScope::new(vec!["/MEPID/public/*".to_string()]),
            operations: IdScope::new(vec!["query".to_string()]),
            peers: None,
            constraints: None,
            allowances: None,
        }]
    }

    #[test]
    fn the_fallback_entry_is_never_written_narrower_than_the_deployments_own_intent() {
        // SHARE v0.2.1 §2.5's `[SHOULD]`. The `default` entry is a UNION TERM
        // at §4.4 and a CEILING at `request`, so an entry carrying only the
        // publication's read grants silently narrows what every unlisted peer
        // may request. Both facts have to hold at once, which is why this
        // asserts the publication's grant is STILL there.
        let base = request_baseline();
        let entries = policy_entries(&[file_share()], ME, &base);
        let (key, grants) = entries.iter().find(|(k, _)| k == "default").expect("default written");
        assert_eq!(key, "default");
        assert!(
            grants.contains(&base[0]),
            "the deployment's request baseline must survive: {grants:?}"
        );
        assert!(
            grants.iter().any(|g| g.handlers.include.contains(&"system/content".to_string())),
            "and the publication is still reachable — SHARE-10 needs BOTH halves, and a run \
             asserting only the fetch reports success while the regression is live"
        );
    }

    #[test]
    fn a_named_peers_entry_never_picks_up_the_fallback_baseline() {
        // The baseline is the FALLBACK segment's, because that is the entry
        // §6.2 resolves for a peer with no entry of its own. Unioning it into
        // ALICE's entry would hand a named peer authority the deployment
        // scoped to strangers — a widening, where the whole rule is about not
        // narrowing.
        let entries = policy_entries(&[site_share()], ME, &request_baseline());
        let (key, grants) = &entries[0];
        assert_eq!(key, "ALICE");
        assert!(
            !grants.contains(&request_baseline()[0]),
            "the fallback baseline must not reach a named peer's entry"
        );
    }

    #[test]
    fn withdrawing_the_last_publication_leaves_the_request_path_where_it_found_it() {
        // **The withdrawal path is SHARE-10 at full strength**, and it is
        // sharper than the vector as written: `SHARE-10` is about CREATING a
        // `default` entry, and this EMPTIES one. An empty grants array is a
        // ceiling that permits nothing, so every unlisted peer's `request`
        // fails subset-validation — right for a named peer, where empty IS the
        // revocation, and wrong here.
        let key = POLICY_FALLBACK_SEGMENT.to_string();
        let base = request_baseline();

        let after = policy_writes_for(&[], ME, std::slice::from_ref(&key), &base);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].0, key);
        assert_eq!(
            after[0].1, base,
            "the last publication going must revoke the publication and NOTHING ELSE"
        );

        // **STATED BOUND, pinned rather than hidden.** With no baseline the
        // same withdrawal still writes an empty `default`. The correct end
        // state is *no entry at all* — absent is a ceiling of nothing, which
        // is the safe direction — and `system/capability:configure` has no
        // removal verb, so reaching it is a convention question, routed rather
        // than decided here. This assertion exists so the day it is answered,
        // the answer has a test to change.
        let unmitigated = policy_writes_for(&[], ME, std::slice::from_ref(&key), &[]);
        assert!(
            unmitigated[0].1.is_empty(),
            "today's behaviour, and the reason the baseline matters"
        );
    }

    #[test]
    fn a_shares_size_is_not_persisted_and_the_decode_says_so() {
        // A STATED BOUND, pinned rather than hidden: `size` left the wire so
        // the encoding could be byte-stable cross-impl. A surface that needs a
        // blob's length asks the content store; the live file-transfer listing
        // reads `file_offer`'s own manifest, which is untouched.
        let share = file_share();
        assert_eq!(share.size, Some(4096), "it survives in-process");
        let back = decode_share(&share_entity(&share).expect("encode"), ME).expect("decode");
        assert_eq!(back.size, None, "and it does not survive the wire");
    }

    /// `advertised_served_scope`'s shape, rebuilt here: **one advertised entry
    /// per registered handler pattern**, resources `/*/*`, operations `*`,
    /// `peers` all.
    ///
    /// ⚠ **Duplicated from `core/peer/src/connection.rs` on purpose** — that
    /// function is private to the kernel and takes a live `PeerShared`, and the
    /// property under test is a property of **our grant's shape**, which must
    /// hold without standing up a peer. The two places to keep in step are
    /// named in each other's comments; the end-to-end arm that would catch a
    /// drift between them is `feed_peer`'s live read.
    fn advertised_like_the_kernel(handlers: &[&str]) -> Vec<GrantEntry> {
        handlers
            .iter()
            .map(|h| GrantEntry {
                readable: true,
                handlers: PathScope::new(vec![h.to_string()]),
                resources: PathScope::new(vec!["/*/*".into()]),
                operations: IdScope::new(vec!["*".into()]),
                peers: Some(IdScope::all()),
                constraints: None,
                allowances: None,
            })
            .collect()
    }

    /// ⛔⛔ **THE GATE FOR THE DEFECT THE `I-1` CUTOVER EXPOSED.**
    ///
    /// A share's grants must survive the §3 advertisement filter, and the
    /// filter asks whether each entry is a subset of **one** advertised entry
    /// (`advertisement_covers`: `advertised.iter().any(…)`). A single entry
    /// naming both `system/tree` and `system/content` is a subset of neither
    /// single-handler advertisement, so it was **dropped wholesale** and every
    /// share authorized nothing. See [`Share::grants`].
    ///
    /// ⭐ **This is the assertion the old test could not make**, and the reason
    /// is worth keeping: it asserted
    /// `g.handlers.include.contains("system/tree")` **and**
    /// `contains("system/content")` — i.e. it asserted *precisely the shape
    /// that was broken*, and passed. A gate on a value's contents cannot see a
    /// rule about the value's partitioning (`AP82`'s neighbourhood: the fact
    /// lived in how many entries there were, and nothing looked at that).
    #[test]
    fn every_grant_entry_is_covered_by_a_single_handler_advertisement() {
        let advertised = advertised_like_the_kernel(&[
            "system/tree",
            "system/content",
            "system/subscription",
        ]);
        // A folder's bytes are the files handler's, which the peer advertises
        // once `crate::domain::files::person_files::handler::install` has registered it.
        let with_files = advertised_like_the_kernel(&["system/tree", crate::domain::files::person_files::handler::PATTERN, "system/subscription"]);
        let folder = Share::folder("MEPID", &crate::domain::files::person_files::mint_folder_id(), "F", Vec::new(), 1);
        for g in folder.grants("MEPID") {
            assert!(entity_capability::advertisement_covers(&with_files, &g, "MEPID"), "dropped: {g:?}");
        }
        for share in [file_share(), site_share()] {
            let grants = share.grants("MEPID");
            assert_eq!(
                grants.len(),
                if matches!(share.target, ShareTarget::Blob(_)) { 3 } else { 2 },
                "one entry per handler — a share reads the tree, reads the content store if \
                 its subject keeps bytes (a site does not, `B-188`), and is WATCHABLE (`system/subscription`, which is what lets it be kept \
                 current rather than polled)"
            );
            for g in &grants {
                assert_eq!(
                    g.handlers.include.len(),
                    1,
                    "an entry naming {} handlers is a subset of no single advertisement and \
                     is DROPPED by `assemble_inbound_grants`, silently: {:?}",
                    g.handlers.include.len(),
                    g.handlers.include
                );
                assert!(
                    entity_capability::advertisement_covers(&advertised, g, "MEPID"),
                    "the §3 advertisement filter drops this entry, so the share authorizes \
                     nothing: {:?}",
                    g
                );
            }
        }
    }

    /// ⚠ **Read-only is asserted as an ALLOW-LIST, not as a deny-list of five
    /// verbs.** The old version of this test required every entry to carry
    /// `get` **and** `list`, which stopped being the right question the moment
    /// a third entry carried `subscribe` instead — and a deny-list of
    /// `["put", "write", "remove", "ingest", "*"]` is satisfied by any verb
    /// nobody thought to list. The property that must hold is *every operation
    /// in every entry is a read*, so the gate enumerates the reads and refuses
    /// anything else, including a verb invented tomorrow.
    #[test]
    fn a_grant_is_read_only_and_the_set_names_every_handler_it_needs() {
        /// Every operation a share may carry, and why each is a read.
        const READS: &[&str] = &[
            "get",         // one entity
            "list",        // the names under a prefix
            "subscribe",   // tell me when one of those changes
            "unsubscribe", // stop telling me
            "fetch",       // a folder's versions, when the person said so (F-12)
            "fetch-entities",
            "get-request", // the bytes of a file at a path this share lets you get (`B-189`)
        ];
        // ⛔ F-6's gate (`crate::domain::files::person_files::handler`'s module doc): **a folder share
        // takes no write.** The files handler trusts the record bound at a path;
        // a share that let its reader bind one could name another folder's blob.
        let folder = Share::folder("MEPID", &crate::domain::files::person_files::mint_folder_id(), "F", Vec::new(), 1).with_versions(true);
        for g in folder.grants("MEPID") {
            for op in &g.operations.include {
                assert!(READS.contains(&op.as_str()), "a FOLDER share granted {op:?} on {:?}", g.handlers.include);
            }
        }
        let grants = file_share().grants("MEPID");
        let handlers: Vec<&String> = grants.iter().flat_map(|g| &g.handlers.include).collect();
        for needed in ["system/tree", "system/content", "system/subscription"] {
            assert!(
                handlers.contains(&&needed.to_string()),
                "a share must name {needed}: {handlers:?}"
            );
        }
        // The tree half still carries the read pair — the thing a puller does.
        let tree = grants
            .iter()
            .find(|g| g.handlers.include == vec!["system/tree".to_string()])
            .expect("a tree entry");
        assert!(tree.operations.include.contains(&"get".to_string()));
        assert!(tree.operations.include.contains(&"list".to_string()));

        for g in &grants {
            assert!(!g.operations.include.is_empty(), "an entry granting no operation is dead");
            for op in &g.operations.include {
                assert!(
                    READS.contains(&op.as_str()),
                    "a share granted {op:?} on {:?} — sharing is READING. If this is a new \
                     read verb, add it to READS with the sentence that says why it is one; \
                     if it mutates, it does not belong in a share",
                    g.handlers.include
                );
            }
        }
    }

    /// ⛔⛔ **`B-102`, as the two halves of one finding:** a per-file offer
    /// share does **not** name the prefix the live listing reads, and the offer
    /// LIST share does.
    ///
    /// `file_offer::list_offers` dispatches `system/tree:list` at
    /// `offers_prefix`. A blob share's tree resources are the *share manifest*
    /// and the *shares* prefix — a different subtree — so for as long as the
    /// offer path published only the per-file row, an authorized reader had no
    /// authorized way to discover one offer. Invisible before `I-1` (the
    /// advertisement filter and the whole check are skipped under
    /// `debug_open_grants`) and a flat `403` after it.
    #[test]
    fn a_blob_share_does_not_authorize_the_offer_listing_and_the_list_share_does() {
        let offers = crate::app_paths::offers_prefix(crate::app_paths::APP_ID, ME);

        let per_file = file_share().grants(ME);
        let per_file_tree: Vec<String> = per_file
            .iter()
            .filter(|g| g.handlers.include == vec!["system/tree".to_string()])
            .flat_map(|g| g.resources.include.clone())
            .collect();
        assert!(
            !per_file_tree.iter().any(|r| r.starts_with(&offers)),
            "⛔ the defect: a blob share names {per_file_tree:?}, none of it under {offers}"
        );

        let list = Share::offer_list(ME, CREATED);
        assert_eq!(
            list.audience,
            Audience::Public,
            "an offer list has no audience — that is what an offer has always been"
        );
        let list_tree: Vec<String> = list
            .grants(ME)
            .iter()
            .filter(|g| g.handlers.include == vec!["system/tree".to_string()])
            .flat_map(|g| g.resources.include.clone())
            .collect();
        assert!(
            list_tree.contains(&format!("{offers}*")),
            "the list share must name the listing prefix: {list_tree:?}"
        );
        // One share covers the listing AND every manifest under it, because the
        // `*` hangs off the trailing slash. That `{prefix}*` also authorizes a
        // `list` AT `{prefix}` is the kernel's scope semantics, and it is
        // measured end to end rather than asserted here — the three
        // `peers::memory_transport_tests` offer gates go through this exact
        // share via `publish_and_reconcile`.
        let one_offer = crate::app_paths::offer_path(crate::app_paths::APP_ID, ME, "deadbeef");
        assert!(
            one_offer.starts_with(&offers),
            "an offer manifest lives under the prefix the grant names"
        );
    }

    /// ⛔⛔ **The delivery callback's axes, asserted as COUNTS** — `AP88`.
    ///
    /// The `K-25` packet called this *"granting that peer everything"*, and
    /// that was an overstatement we have since corrected: the wildcard is on
    /// the **handler** axis, and the operation axis is exactly one verb. The
    /// difference is the whole risk assessment, so it is a gate and not a
    /// sentence: a future edit that adds a second operation here changes what a
    /// standing follow costs a person.
    #[test]
    fn a_delivery_callback_grant_is_pinned_to_one_operation() {
        let g = delivery_callback_grant();
        assert_eq!(
            g.operations.include,
            vec!["receive".to_string()],
            "⛔ one operation, and it is delivery. A second verb here widens every \
             standing follow this product authors"
        );
        assert_eq!(
            g.handlers.include,
            vec!["*".to_string()],
            "the handler axis is unbounded, and `K-25` is why: the deliver URI's nonce \
             is minted after the handshake, so no concrete pattern can be written"
        );
        assert!(g.readable, "an unreadable grant is refused by `build_configure_params`");
        // And it is NOT a share: nothing in `Share::grants` may produce it.
        assert!(
            !site_share().grants(ME).contains(&g),
            "*you may dispatch at me* is not a read, so no share may imply it"
        );
    }

    /// ⭐ **The split is narrower, not merely different** — the half of
    /// [`Share::grants`]' doc that says the fix is also an improvement, asserted
    /// so it cannot quietly be re-widened by a future edit that "simplifies"
    /// the two entries back into one.
    #[test]
    fn the_content_entry_does_not_carry_the_trees_resources() {
        // The offer list: a prefix share whose subject keeps bytes (a site keeps
        // none and has no content entry at all, `B-188`).
        let grants = Share::offer_list("MEPID", CREATED).grants("MEPID");
        let content = grants
            .iter()
            .find(|g| g.handlers.include == vec!["system/content".to_string()])
            .expect("a content entry");
        assert_eq!(
            content.resources.include,
            vec![format!("/MEPID/system/content/{NAMESPACE}"), format!("/MEPID/system/content/{NAMESPACE}/*")],
            "the content handler is granted the namespace and its leaves and nothing else — it \
             was previously also granted the share manifest and the shared subtree, which it \
             can do nothing with"
        );
        let tree = grants
            .iter()
            .find(|g| g.handlers.include == vec!["system/tree".to_string()])
            .expect("a tree entry");
        assert!(
            !tree.resources.include.iter().any(|r| r.contains("system/content")),
            "and the tree handler is not granted the content namespace: {:?}",
            tree.resources.include
        );
    }

    #[test]
    fn the_audience_never_reaches_the_grant_it_reaches_the_policy_key() {
        // This test previously asserted the OPPOSITE — that the audience *is*
        // the `peers` axis — and pinned a latent `403`. V7 §5.2 matches `peers`
        // against the peer the request ADDRESSES, which for a grant over our
        // own tree is always us; `peers: ["ALICE"]` therefore matches nothing
        // and denies every read it was meant to allow. Arch ruled Q6 on
        // 2026-08-17. Kept inverted rather than deleted, because a gate that
        // once asserted the defect is the one that must assert the fix.
        let public = file_share().grants("MEPID");
        for g in &public {
            assert!(
                g.peers.is_none(),
                "peers is the network dimension; absent means the local peer, which \
                 is what a grant over our own resources means"
            );
        }

        let mut narrowed = file_share();
        narrowed.audience = Audience::peer("ALICE", ADDED);
        let grants = narrowed.grants("MEPID");

        // The audience changes NOTHING in the grants — not `peers`, not
        // `resources`, not `operations`, and not how many entries there are. A
        // share's grants say *what may be read*; *who may read it* is the
        // policy key below.
        assert_eq!(grants.len(), public.len(), "the audience must not change the partitioning");
        for (g, p) in grants.iter().zip(public.iter()) {
            assert!(g.peers.is_none(), "an audience must not populate `peers`");
            assert_eq!(g.handlers.include, p.handlers.include);
            assert_eq!(g.resources.include, p.resources.include);
            assert_eq!(g.operations.include, p.operations.include);
        }

        // ...and the audience is not lost — it lands on the policy key, which
        // is what the capability handler turns into a token's `grantee`.
        assert_eq!(policy_keys(&Audience::peer("ALICE", ADDED)), vec!["ALICE"]);
        assert_eq!(
            policy_keys(&Audience::Public),
            vec![POLICY_FALLBACK_SEGMENT.to_string()]
        );
        assert!(policy_keys(&Audience::self_only()).is_empty());

        // The grants must not carry ALICE anywhere at all — the encoding-level
        // statement of "the audience is not in the grant". This is what would
        // have caught the original defect. ⚠ Over the WHOLE set, not one entry:
        // formatting a single entry would stop covering the other the day a
        // third handler is added.
        let encoded = format!("{grants:?}");
        assert!(
            !encoded.contains("ALICE"),
            "audience leaked into the grant entries: {encoded}"
        );
    }

    #[test]
    fn a_prefix_share_does_not_authorize_a_sibling_prefix() {
        let grants = site_share().grants("MEPID");
        // ⚠ Over EVERY entry, not the one that happens to carry the subtree:
        // the question is whether the sibling is reachable at all, and a loop
        // over one entry would stop covering a resource that migrated to the
        // other one (which is exactly what the per-handler split just did).
        let all: Vec<String> = grants.iter().flat_map(|g| g.resources.include.clone()).collect();
        assert!(
            all.contains(&"/MEPID/sites/blog/*".to_string()),
            "the shared subtree is granted: {all:?}"
        );
        // The trailing slash is load-bearing: `/sites/blog*` would also match
        // `/sites/blog-private/`. Assert the sibling is NOT reachable by any
        // granted resource pattern.
        for r in &all {
            assert!(
                !"/MEPID/sites/blog-private/secret".starts_with(r.trim_end_matches('*')),
                "sibling prefix reachable via {r}"
            );
        }
    }

    #[test]
    fn a_file_offer_is_expressible_as_a_share_and_back() {
        let offer = FileOffer {
            name: "photo.jpg".to_string(),
            size: 900_000,
            blob: blob_hash(),
            from: "MEPID".to_string(),
            source: None,
        };
        let share = Share::from_file_offer(&offer, CREATED);
        assert!(
            matches!(share.target, ShareTarget::Blob(_)),
            "the target IS the kind — the separate `kind` field was a second \
             expression of one fact and left with the old encoding"
        );
        assert_eq!(
            share.audience,
            Audience::Public,
            "an open offer is pull-only with no per-member token, which is \
             what §2.5 calls a publication"
        );
        assert_eq!(share.id(), offer.id(), "same row, so a re-share overwrites");
        assert_eq!(share.as_file_offer().as_ref(), Some(&offer));
    }

    #[test]
    fn a_site_share_has_no_file_offer_form() {
        assert_eq!(
            site_share().as_file_offer(),
            None,
            "a prefix has no single hash — the reason the old shape needed generalizing"
        );
    }

    #[test]
    fn two_shares_with_the_same_audience_share_one_policy_entry_and_both_survive() {
        // The guard against the trap in `policy_entries`' doc: `configure`
        // REPLACES the entry for a peer_pattern, so authoring share B's grant
        // alone would revoke share A. Both must appear in one entry.
        let a = file_share(); // Public
        let mut b = site_share();
        b.audience = Audience::Public;

        let entries = policy_entries(&[a.clone(), b.clone()], "MEPID", &[]);
        assert_eq!(entries.len(), 1, "one audience ⇒ one policy entry");
        let (key, grants) = &entries[0];
        assert_eq!(key, "default", "public files under the fallback segment");
        assert_eq!(
            grants.len(),
            5,
            "both shares' grants are present, one entry per handler — the file's three, the \
             site's two (a site keeps no bytes, `B-188`; see `Share::grants`)"
        );

        // And concretely: the site's subtree is still reachable after the file
        // share joined the same entry.
        let all: Vec<String> = grants.iter().flat_map(|g| g.resources.include.clone()).collect();
        assert!(all.contains(&"/MEPID/sites/blog/*".to_string()));
    }

    #[test]
    fn audiences_are_filed_under_separate_policy_keys() {
        let public = file_share();
        let alice = site_share(); // a record naming ALICE
        let entries = policy_entries(&[public, alice], "MEPID", &[]);
        let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, vec!["ALICE", "default"], "sorted, and distinct");

        // ⛔⛔ **The asymmetry IS the rule, so assert it rather than a uniform
        // count** (`union_delivery_callback`): a named peer's entry carries the
        // derived delivery callback, and the fallback key MUST NOT — a
        // publication's reader is unknown by construction, so a `default`
        // callback grant would let any peer that reaches us dispatch `receive`
        // at us. **A publication can be polled by anyone and followed by
        // nobody.**
        let by_key: std::collections::BTreeMap<&str, &Vec<GrantEntry>> =
            entries.iter().map(|(k, g)| (k.as_str(), g)).collect();
        assert_eq!(
            by_key["ALICE"].len(),
            3,
            "the site share's two handler entries (no bytes, `B-188`) plus the derived callback"
        );
        assert!(
            by_key["ALICE"].contains(&delivery_callback_grant()),
            "a named peer may deliver to us, because we let it watch"
        );
        assert_eq!(by_key["default"].len(), 3, "one share, one entry per handler");
        assert!(
            !by_key["default"].contains(&delivery_callback_grant()),
            "⛔ the fallback key must never carry a delivery callback"
        );
    }

    #[test]
    fn a_self_only_share_authors_no_policy_at_all() {
        let mut private = file_share();
        private.audience = Audience::self_only();
        assert!(policy_keys(&private.audience).is_empty());
        assert!(
            policy_entries(&[private], "MEPID", &[]).is_empty(),
            "nobody to authorize ⇒ no entry, not an entry keyed by ourselves"
        );
    }

    #[test]
    fn the_public_policy_key_is_default_not_the_grants_star() {
        // The two vocabularies must not be conflated. They are separately
        // named in V7 §6.2 ("they collide only in the informal name 'peer
        // pattern'"), and reaching for the wrong one is what produced the Q6
        // defect: `*` is a legal `peers` scope inside a grant and an ILLEGAL
        // policy path segment, where public is spelled `default`.
        let share = file_share();
        assert_eq!(policy_keys(&share.audience), vec!["default".to_string()]);

        // And note what this says about §2.5's "no grant": the sentence is
        // about the AUDIENCE MODEL — no member to enumerate, no token to mint —
        // not an instruction to author nothing. `default` is how the promise
        // that follows it, "none required, pull-only", is delivered on a
        // substrate where a read still passes `check_permission`.
        assert!(
            policy_entries(std::slice::from_ref(&share), "MEPID", &[])
                .iter()
                .any(|(k, g)| k == "default" && !g.is_empty()),
            "a publication is still reachable — authoring nothing would leave \
             the bytes unreadable under real enforcement"
        );

        // And the resolution: we no longer populate `peers` at all, so the
        // only place a public audience is expressible is the policy key. This
        // assertion used to read `peers == ["*"]`; it is inverted for the same
        // reason as `the_audience_never_reaches_the_grant_it_reaches_the_policy_key`.
        assert!(
            share.grants("MEPID").iter().all(|g| g.peers.is_none()),
            "a public audience must reach the policy key, never the grant"
        );
    }

    #[test]
    fn configure_params_carry_the_key_and_every_grant() {
        let entries = policy_entries(&[file_share(), site_share()], "MEPID", &[]);
        for (key, grants) in &entries {
            let params = build_configure_params(key, grants).expect("encode");
            assert_eq!(params.entity_type, entity_types::TYPE_CAP_POLICY_ENTRY);
            // Round-trip through the same decoder the backend-auth path uses,
            // so a drift between the two authoring sites shows up here.
            let value: Value = ciborium::from_reader(params.data.as_slice()).expect("cbor");
            let map = value.as_map().expect("map");
            let pattern = map
                .iter()
                .find(|(k, _)| k.as_text() == Some("peer_pattern"))
                .and_then(|(_, v)| v.as_text())
                .expect("peer_pattern");
            assert_eq!(pattern, key);
            let n = map
                .iter()
                .find(|(k, _)| k.as_text() == Some("grants"))
                .and_then(|(_, v)| v.as_array())
                .map(|a| a.len())
                .expect("grants array");
            assert_eq!(n, grants.len());
        }
    }

    #[test]
    fn withdrawing_the_last_share_for_an_audience_still_writes_an_empty_entry() {
        // The trap: `policy_entries` drops a key with no shares, so a
        // withdrawal that relied on it would leave the OLD entry granting
        // access to the thing we just stopped sharing.
        let alice = site_share(); // a record naming ALICE
        let key = policy_keys(&alice.audience).remove(0);

        // Before: one grant for ALICE.
        let before = policy_writes_for(&[alice], "MEPID", std::slice::from_ref(&key), &[]);
        assert_eq!(before.len(), 1);
        assert_eq!(
            before[0].1.len(),
            3,
            "one share, one entry per handler (a site has no bytes entry, `B-188`), plus the \
             derived callback"
        );

        // After withdrawing it, the share set is empty — but the write must
        // still happen, and it must say "granted nothing".
        let after = policy_writes_for(&[], "MEPID", std::slice::from_ref(&key), &[]);
        assert_eq!(
            after.len(),
            1,
            "the key must still be written — a vanished key is a stale grant"
        );
        assert_eq!(after[0].0, key);
        assert!(
            after[0].1.is_empty(),
            "an empty grants array IS the revocation"
        );
    }

    #[test]
    fn withdrawing_one_of_two_shares_leaves_the_other_granted() {
        let a = file_share(); // Public
        let mut b = site_share();
        b.audience = Audience::Public;
        let key = "default".to_string();

        let after = policy_writes_for(std::slice::from_ref(&a), "MEPID", std::slice::from_ref(&key), &[]);
        assert_eq!(after[0].1.len(), 3, "b withdrawn, a survives — all its handler entries");
        let res: Vec<String> = after[0].1.iter().flat_map(|g| g.resources.include.clone()).collect();
        assert!(
            !res.contains(&"/MEPID/sites/blog/*".to_string()),
            "the withdrawn site must no longer be granted"
        );
    }

    fn ledger_of(recs: Vec<LedgerRecord>) -> std::collections::BTreeMap<String, LedgerRecord> {
        recs.into_iter().map(|r| (r.key.clone(), r)).collect()
    }

    fn settled(key: &str, grants: Vec<GrantEntry>) -> LedgerRecord {
        LedgerRecord { key: key.into(), grants, withdrawing: Vec::new(), settled: true, last_error: None }
    }

    /// The kernel's entries as the ledger last wrote them: a recorded key holds
    /// its record's `grants`, every other key is unbound.
    fn as_written(
        shares: &[Share],
        ledger: &std::collections::BTreeMap<String, LedgerRecord>,
    ) -> std::collections::BTreeMap<String, Fact<Vec<GrantEntry>>> {
        plan_keys(shares, ledger)
            .into_iter()
            .map(|k| {
                let f = ledger.get(&k).map(|r| Fact::Here(r.grants.clone())).unwrap_or(Fact::Absent);
                (k, f)
            })
            .collect()
    }

    #[test]
    fn a_grant_in_the_entry_with_no_record_of_writing_it_is_still_revoked() {
        // SHARE-12 / BR-20d-1: the ledger records the site grant for ALICE's
        // key; the entry also carries a file grant nobody recorded (a record
        // overwritten, a grant another host wrote). Her share is withdrawn.
        // Writing the entry empty removes BOTH, so both are revoked — from the
        // ledger alone only the recorded one was.
        let site = site_share();
        let file = Share { audience: site.audience.clone(), ..file_share() };
        let key = policy_keys(&site.audience).remove(0);
        let recorded = entry_for(std::slice::from_ref(&site), &key);
        let in_entry = entry_for(&[site, file], &key);
        let ledger = ledger_of(vec![settled(&key, recorded.clone())]);
        let entries = [(key.clone(), Fact::Here(in_entry.clone()))].into_iter().collect();
        let steps = plan_steps(&[], ME, &ledger, &entries, true, &[]);
        assert_eq!(steps.len(), 1);
        assert!(steps[0].write.is_empty());
        assert!(same_grants(&steps[0].withdrawn, &in_entry), "every grant the write removes");
        assert!(in_entry.len() > recorded.len(), "the fixture has an unrecorded grant");
    }

    #[test]
    fn narrowing_an_entry_with_no_ledger_record_revokes_what_it_removes() {
        // Two shares to ALICE in the entry, no record at all; one share left.
        // The write keeps one and removes the other — and the removed one is
        // withdrawn, read from the entry (before the fix: withdrawn was empty,
        // and the status then said *access ended*).
        let site = site_share();
        let file = Share { audience: site.audience.clone(), ..file_share() };
        let key = policy_keys(&site.audience).remove(0);
        let both = entry_for(&[site.clone(), file.clone()], &key);
        let keep = entry_for(std::slice::from_ref(&site), &key);
        let entries = [(key.clone(), Fact::Here(both.clone()))].into_iter().collect();
        let steps = plan_steps(std::slice::from_ref(&site), ME, &Default::default(), &entries, true, &[]);
        assert_eq!(steps.len(), 1);
        assert!(same_grants(&steps[0].write, &keep));
        assert!(same_grants(&steps[0].withdrawn, &grants_minus(&both, &keep)));
        assert!(!steps[0].withdrawn.is_empty(), "the removed share's grants are withdrawn");
    }

    #[test]
    fn an_entry_that_cannot_be_read_is_not_written_over() {
        // Writing over grants the pass cannot see removes them unrevoked, so a
        // key whose entry is not established waits — even a step that only grants.
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        for fact in [Fact::Loading, Fact::Here(Vec::new())] {
            let loading = matches!(fact, Fact::Loading);
            let entries = [(key.clone(), fact)].into_iter().collect();
            let steps = plan_steps(std::slice::from_ref(&alice), ME, &Default::default(), &entries, true, &[]);
            assert_eq!(steps.is_empty(), loading, "loading waits; a read empty entry is written");
        }
        let none = plan_steps(std::slice::from_ref(&alice), ME, &Default::default(), &Default::default(), true, &[]);
        assert!(none.is_empty(), "a key the pass did not read is not written");
    }

    /// The entry a set of shares implies for `key`.
    fn entry_for(shares: &[Share], key: &str) -> Vec<GrantEntry> {
        policy_writes_for(shares, ME, &[key.to_string()], &[]).remove(0).1
    }

    #[test]
    fn a_reconcile_pass_rewrites_a_key_whose_last_share_was_withdrawn() {
        // The ledger says ALICE was granted the site; the share set no longer
        // names her. The key must be written empty AND what she had withdrawn —
        // and this holds after a reload, because the ledger is in the tree.
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        let had = entry_for(std::slice::from_ref(&alice), &key);
        let steps = { let l = ledger_of(vec![settled(&key, had.clone())]); plan_steps(&[], ME, &l, &as_written(&[], &l), true, &[]) };
        assert_eq!(steps, vec![KeyStep { key, write: Vec::new(), withdrawn: had }]);
    }

    #[test]
    fn a_first_pass_authors_every_live_key_with_no_history() {
        let shares = [file_share(), site_share()];
        let steps = plan_steps(&shares, ME, &Default::default(), &as_written(&shares, &Default::default()), true, &[]);
        let keys: Vec<&str> = steps.iter().map(|s| s.key.as_str()).collect();
        let mut want: Vec<String> = shares.iter().flat_map(|s| policy_keys(&s.audience)).collect();
        want.sort();
        assert_eq!(keys, want, "losing the ledger must never lose a grant");
        assert!(steps.iter().all(|s| s.withdrawn.is_empty()), "with no history nothing is withdrawn");
    }

    #[test]
    fn a_quiet_pass_writes_nothing() {
        assert!(plan_steps(&[], ME, &Default::default(), &Default::default(), true, &[]).is_empty(), "no shares, no ledger");
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        let ledger = ledger_of(vec![settled(&key, entry_for(std::slice::from_ref(&alice), &key))]);
        assert!(
            plan_steps(std::slice::from_ref(&alice), ME, &ledger, &as_written(std::slice::from_ref(&alice), &ledger), true, &[]).is_empty(),
            "a settled record that matches the share set needs no traffic"
        );
    }

    #[test]
    fn an_interrupted_step_is_resumed_even_when_its_grants_already_match() {
        // A crash after the ledger write and before the revokes answered: the
        // grants match, the record is not settled, and the withdrawal it
        // carries is still owed.
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        let gone = entry_for(&[file_share()], POLICY_FALLBACK_SEGMENT);
        let rec = LedgerRecord { key: key.clone(), grants: Vec::new(), withdrawing: gone.clone(), settled: false, last_error: None };
        let steps = { let l = ledger_of(vec![rec]); plan_steps(&[], ME, &l, &as_written(&[], &l), true, &[]) };
        assert_eq!(steps, vec![KeyStep { key, write: Vec::new(), withdrawn: gone }]);
    }

    #[test]
    fn a_share_set_not_established_withdraws_nothing_and_still_grants() {
        // D27: a row the pass could not read may be the share that still grants
        // ALICE, so her withdrawal waits. A brand-new key only grants, so it
        // proceeds.
        let alice = site_share();
        let alice_key = policy_keys(&alice.audience).remove(0);
        let ledger = ledger_of(vec![settled(&alice_key, entry_for(std::slice::from_ref(&alice), &alice_key))]);
        let public = file_share();
        let steps = plan_steps(std::slice::from_ref(&public), ME, &ledger, &as_written(std::slice::from_ref(&public), &ledger), false, &[]);
        let keys: Vec<&str> = steps.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, [POLICY_FALLBACK_SEGMENT], "only the step that withdraws nothing ran");
    }

    #[test]
    fn re_sharing_a_grant_before_its_revoke_answered_takes_it_out_of_the_withdrawal() {
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        let grants = entry_for(std::slice::from_ref(&alice), &key);
        let rec = LedgerRecord { key: key.clone(), grants: Vec::new(), withdrawing: grants.clone(), settled: false, last_error: None };
        let steps = { let l = ledger_of(vec![rec]); plan_steps(std::slice::from_ref(&alice), ME, &l, &as_written(std::slice::from_ref(&alice), &l), true, &[]) };
        assert_eq!(steps, vec![KeyStep { key, write: grants, withdrawn: Vec::new() }]);
    }

    #[test]
    fn a_ledger_record_round_trips_and_a_wrong_one_is_refused() {
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        let rec = LedgerRecord {
            key: key.clone(),
            grants: entry_for(std::slice::from_ref(&alice), &key),
            withdrawing: entry_for(&[file_share()], POLICY_FALLBACK_SEGMENT),
            settled: false,
            last_error: None,
        };
        assert_eq!(decode_ledger(&ledger_entity(&rec).unwrap()).unwrap(), rec);
        assert!(decode_ledger(&share_entity(&alice).unwrap()).is_err(), "a share is not a ledger record");
        let bare = Entity::new(SHARE_POLICY_LEDGER_TYPE, to_ecf(&Value::Map(vec![(text("key"), text(&key))]))).unwrap();
        assert!(decode_ledger(&bare).is_err(), "a record missing its grants is refused, never read as empty");
    }

    /// `B-176` item 4: a withdrawal's status, read from the three tree facts,
    /// at each point of its life — and never *ended* before the revokes.
    #[test]
    fn a_withdrawal_is_not_changed_then_revoking_then_settled_and_never_ended_early() {
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        let had = entry_for(std::slice::from_ref(&alice), &key);
        let status = |ledger: Fact<LedgerRecord>, entry: Fact<Vec<GrantEntry>>| key_status(&key, &[], ME, &ledger, &entry);

        // The row is gone; the pass has not started: the entry still grants.
        assert_eq!(
            status(Fact::Here(settled(&key, had.clone())), Fact::Here(had.clone())),
            KeyStatus::NotChangedYet { failed: None }
        );
        // The pass wrote its pending record; configure has not answered.
        let pending = LedgerRecord { key: key.clone(), grants: Vec::new(), withdrawing: had.clone(), settled: false, last_error: None };
        assert_eq!(status(Fact::Here(pending.clone()), Fact::Here(had.clone())), KeyStatus::NotChangedYet { failed: None });
        // The entry is emptied, the revokes are not answered: *no new access*, not *ended*.
        assert_eq!(status(Fact::Here(pending.clone()), Fact::Here(Vec::new())), KeyStatus::Revoking { failed: None });
        // A revoke failed, and the failure is in the record.
        let failed = LedgerRecord { last_error: Some("revoke: status 500".into()), ..pending };
        assert_eq!(
            status(Fact::Here(failed), Fact::Absent),
            KeyStatus::Revoking { failed: Some("revoke: status 500".into()) }
        );
        // Done: the pass removed the record of a key that grants nothing.
        assert_eq!(status(Fact::Absent, Fact::Here(Vec::new())), KeyStatus::Settled);
        // Any fact not read yet is *loading*, never absence.
        assert_eq!(status(Fact::Loading, Fact::Absent), KeyStatus::Loading);
        assert_eq!(status(Fact::Absent, Fact::Loading), KeyStatus::Loading);
    }

    #[test]
    fn a_grant_is_shared_once_the_entry_carries_it() {
        let alice = site_share();
        let key = policy_keys(&alice.audience).remove(0);
        let want = entry_for(std::slice::from_ref(&alice), &key);
        let shares = std::slice::from_ref(&alice);
        assert_eq!(
            key_status(&key, shares, ME, &Fact::Absent, &Fact::Absent),
            KeyStatus::NotChangedYet { failed: None },
            "the row alone is the person's intent, not the share"
        );
        let pending = LedgerRecord { key: key.clone(), grants: want.clone(), withdrawing: Vec::new(), settled: false, last_error: None };
        assert_eq!(key_status(&key, shares, ME, &Fact::Here(pending), &Fact::Here(want)), KeyStatus::Settled);
    }

    #[test]
    fn a_withdrawal_says_access_ended_only_when_every_key_has_settled() {
        let revoking = KeyStatus::Revoking { failed: None };
        let n = |s: &[KeyStatus]| WithdrawalNotice::of(s, false).unwrap();
        assert!(WithdrawalNotice::of(&[KeyStatus::Settled, KeyStatus::Loading], false).is_none());
        assert_eq!(n(&[KeyStatus::Settled, revoking.clone()]).claim("x"), crate::i18n::t("share.no_new_access", &[("name", "x")]));
        assert_eq!(n(&[KeyStatus::Settled, KeyStatus::Settled]).claim("x"), crate::i18n::t("share.access_ended", &[("name", "x")]));
        assert!(!n(&[revoking]).request_minted_outstanding, "under -K every token is named, so none is outstanding");
        assert_eq!(
            WithdrawalNotice::of(&[KeyStatus::Settled], true).unwrap().claim("x"),
            crate::i18n::t("share.unlisted", &[("name", "x")]),
            "a publication is unlisted, never *access ended* (§2.5)"
        );
        assert_eq!(
            n(&[KeyStatus::NotChangedYet { failed: Some("e".into()) }]).claim("x"),
            crate::i18n::t("share.not_applied", &[("name", "x"), ("why", "e")])
        );
    }

    #[test]
    fn a_ledger_record_written_before_last_error_still_decodes() {
        let rec = settled("k", Vec::new());
        let old = Entity::new(
            SHARE_POLICY_LEDGER_TYPE,
            to_ecf(&Value::Map(vec![
                (text("grants"), Value::Array(vec![])),
                (text("key"), text("k")),
                (text("settled"), Value::Bool(true)),
                (text("withdrawing"), Value::Array(vec![])),
            ])),
        )
        .unwrap();
        assert_eq!(decode_ledger(&old).unwrap(), rec, "a returning profile's record is read, not refused");
        let with = LedgerRecord { last_error: Some("why".into()), settled: false, ..rec };
        assert_eq!(decode_ledger(&ledger_entity(&with).unwrap()).unwrap(), with);
    }

    #[test]
    fn a_prefix_share_keys_by_a_stable_slug() {
        let a = site_share().id();
        let b = site_share().id();
        assert_eq!(a, b, "re-sharing the same prefix must land on the same row");
        assert!(!a.contains('/'), "the id must be one safe path segment: {a}");
        assert_eq!(a, "mepid-sites-blog");
    }
}

/// ⛔⛔ `B-164`: **withdrawing a share ends the grantee's access** — on the token
/// they already hold, across a crash, and without taking what is still shared.
///
/// Why each row exists: a handshake token lives the matched entry's `ttl_ms` —
/// [`SHARE_TOKEN_TTL_MS`], an hour — and narrowing an entry does not touch a
/// token already issued (`system/capability` `request` step 4: *the entry's
/// `ttl_ms` is the withdrawal latency for tokens already issued*). So emptying
/// the entry, which is all a withdrawal did, ends nothing for a peer that is
/// already connected. Ending it is `system/capability:revoke`, and that is ours
/// to compose.
#[cfg(test)]
mod withdrawal_tests {
    use super::*;
    use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
    use crate::domain::files::person_files::{create_folder, place_bytes, read_peer_folder};
    use entity_peer::transport::MemoryTransportRegistry;
    use std::time::Duration;

    const NOW: u64 = 1_762_300_000_000;

    /// One pass of the product's reconcile, which must settle. One is enough:
    /// it reads by dispatch, so there is no mirror to wait for.
    async fn reconcile(sync: &mut ShareSync, peers: &crate::adapters::entity::peers::Peers) -> Vec<(String, u32)> {
        let outcome = sync.sync_awaited(peers).await;
        assert!(outcome.settled(), "the pass did not settle: {outcome:?}");
        for (key, status) in &outcome.wrote {
            assert!(*status < 300, "the policy write for {key} was refused: {status}");
        }
        outcome.wrote
    }

    struct Pair {
        owner: crate::adapters::entity::peers::Peers,
        pid_owner: String,
        reader: crate::adapters::entity::peers::Peers,
        pid_reader: String,
        handles: Vec<tokio::task::JoinHandle<()>>,
    }

    impl Pair {
        async fn new() -> Self {
            let registry = MemoryTransportRegistry::new();
            let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
            let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry);
            tokio::task::yield_now().await;
            Self { owner, pid_owner, reader, pid_reader, handles: vec![h_a, h_b] }
        }

        /// A folder holding one file, shared with the reader through the product.
        async fn share_folder(&self, label: &str) -> (String, Share) {
            let dispatch = self.owner.dispatch_handle(&self.pid_owner).expect("the owner is routed");
            let id = create_folder(&dispatch, label).await.expect("a folder").id;
            place_bytes(&dispatch, &id, "notes.md", b"the notes", None, None, None)
                .await
                .expect("a file is placed");
            let share = Share::folder(
                &self.pid_owner,
                &id,
                label,
                vec![AudienceMember::direct(&self.pid_reader, NOW)],
                NOW,
            );
            let writer = self.owner.writer_handle_for(&self.pid_owner).expect("a writer");
            publish_share(&writer, &self.pid_owner, &share).expect("the share encodes");
            (id, share)
        }

        async fn dial(&self) {
            let connect = self.reader.connect_peer(&self.pid_reader, format!("memory://{}", self.pid_owner));
            tokio::time::timeout(Duration::from_secs(2), connect)
                .await
                .expect("connect_peer timed out")
                .expect("connect_peer must succeed");
        }

        /// `Ok(n)` files listed, or the refusal's kind (`not-shared` is a 403).
        async fn read(&self, folder: &str) -> Result<usize, String> {
            let dispatch = self.reader.dispatch_handle(&self.pid_reader).expect("the reader is routed");
            read_peer_folder(&dispatch, &self.pid_owner, folder)
                .await
                .map(|l| l.files.len())
                .map_err(|e| e.kind().to_string())
        }

        /// The reader asks for what the owner's policy gives it NOW
        /// (`connect:renew`), through the product's own road.
        async fn renew(&self) {
            self.reader.renew_peer(&self.pid_reader, &self.pid_owner).await.expect("renew answers");
        }

        fn withdraw(&self, share: &Share) {
            let writer = self.owner.writer_handle_for(&self.pid_owner).expect("a writer");
            withdraw_share(&writer, &self.pid_owner, &share.id());
        }
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            for h in &self.handles {
                h.abort();
            }
        }
    }

    /// The token the reader already holds stops reading once the withdrawal's
    /// reconcile has answered. **Red before B-164**: the entry was emptied and
    /// the 24 h token went on reading.
    ///
    /// Falsify: drop the revoke from the reconcile; the second read lists `1`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_withdrawn_share_is_refused_on_the_token_the_grantee_already_holds() {
        let p = Pair::new().await;
        let (folder, share) = p.share_folder("Holiday").await;
        let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
        reconcile(&mut sync, &p.owner).await;
        p.dial().await;
        assert_eq!(p.read(&folder).await, Ok(1), "control: the share reads before the withdrawal");

        p.withdraw(&share);
        reconcile(&mut sync, &p.owner).await;
        assert_eq!(
            p.read(&folder).await,
            Err("not-shared".to_string()),
            "a withdrawn share still read on the grantee's existing token"
        );
    }

    /// Withdraw, then **crash before any reconcile pass runs**: the next boot's
    /// reconcile still ends access, on the old token and on a fresh renew.
    /// **Red before B-164**: a fresh `ShareSync` remembered nothing it had
    /// authored, saw no shares, and wrote nothing, so the entry kept granting.
    ///
    /// Falsify: start `ShareSync` from an empty memory of the stored policy;
    /// both reads list `1`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_withdrawal_a_crash_interrupted_is_finished_by_the_next_boot() {
        let p = Pair::new().await;
        let (folder, share) = p.share_folder("Holiday").await;
        let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
        reconcile(&mut sync, &p.owner).await;
        p.dial().await;
        assert_eq!(p.read(&folder).await, Ok(1), "control: the share reads before the withdrawal");

        p.withdraw(&share);
        drop(sync); // the crash: no pass ran after the manifest went

        let mut boot = ShareSync::new(&p.owner, &p.pid_owner);
        reconcile(&mut boot, &p.owner).await;
        assert_eq!(
            p.read(&folder).await,
            Err("not-shared".to_string()),
            "after a crash, the withdrawn share still read on the old token"
        );
        p.renew().await;
        assert_eq!(
            p.read(&folder).await,
            Err("not-shared".to_string()),
            "after a crash, a renew was handed the withdrawn grant again"
        );
    }

    /// Withdrawing one of two shares with the same person ends that one and
    /// **only** that one: after the revoke, a renew gives back what is still
    /// shared. The control that the revoke is not "revoke everything they hold".
    ///
    /// Falsify: write the key's entry empty on a withdrawal (take everything);
    /// the kept folder reads `not-shared` after the renew.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn withdrawing_one_share_leaves_the_other_readable_after_a_renew() {
        let p = Pair::new().await;
        let (kept, _) = p.share_folder("Work").await;
        let (gone, share) = p.share_folder("Holiday").await;
        let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
        reconcile(&mut sync, &p.owner).await;
        p.dial().await;
        assert_eq!(p.read(&kept).await, Ok(1), "control: the kept share reads");
        assert_eq!(p.read(&gone).await, Ok(1), "control: the doomed share reads");

        p.withdraw(&share);
        reconcile(&mut sync, &p.owner).await;
        p.renew().await;
        assert_eq!(p.read(&kept).await, Ok(1), "the share that was NOT withdrawn stopped reading");
        assert_eq!(
            p.read(&gone).await,
            Err("not-shared".to_string()),
            "the withdrawn share read again after a renew"
        );
    }

    /// The notice a surface would draw for `share`'s keys, read from the tree.
    fn notice(p: &Pair, share: &Share) -> WithdrawalNotice {
        let row = crate::app_paths::share_path(crate::app_paths::APP_ID, &p.pid_owner, &share.id());
        let statuses = change_status(&p.owner, &p.pid_owner, &row, &policy_keys(&share.audience));
        WithdrawalNotice::of(&statuses, false).expect("every fact is held on the Direct arm")
    }

    /// ⛔ `B-176` item 4: *Shared* is said when the PERMISSION exists, not when
    /// the row is written. Between the two the grantee is refused, so saying
    /// it then is a claim the product cannot back.
    ///
    /// Falsify: read status from the row alone (`policy_written` = true) — the
    /// first assert goes red.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shared_is_said_once_the_permission_exists_and_not_before() {
        let p = Pair::new().await;
        let (folder, share) = p.share_folder("Holiday").await;
        p.dial().await;
        assert!(!notice(&p, &share).policy_written, "*shared* before the policy entry exists");
        assert_eq!(p.read(&folder).await, Err("not-shared".to_string()), "control: before a pass the grantee is refused");

        let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
        reconcile(&mut sync, &p.owner).await;
        assert!(notice(&p, &share).policy_written, "the pass wrote the entry and the status does not say so");
        p.renew().await;
        assert_eq!(p.read(&folder).await, Ok(1), "said *shared* and the grantee cannot read");
    }

    /// ⛔ `B-176` item 4, the withdrawal: *access ended* is said only once every
    /// revoke has answered. Between the row and the pass the grantee still
    /// READS on the token it holds.
    ///
    /// Falsify: a status that does not read the tree (`key_status` answering
    /// `Settled`) — the first `complete` assert goes red. Each branch on the way
    /// (the entry not yet written, revokes outstanding) is pinned by
    /// `tests::a_withdrawal_is_not_changed_then_revoking_then_settled_…`: the
    /// awaited pass here never stops between `configure` and `revoke`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn access_ended_is_said_once_the_revoke_has_and_not_before() {
        let p = Pair::new().await;
        let (folder, share) = p.share_folder("Holiday").await;
        let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
        reconcile(&mut sync, &p.owner).await;
        p.dial().await;
        assert_eq!(p.read(&folder).await, Ok(1), "control: the share reads before the withdrawal");

        p.withdraw(&share);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let before = notice(&p, &share);
        assert!(!before.complete(), "*access ended* before the pass: {before:?}");
        assert_eq!(p.read(&folder).await, Ok(1), "control: before the pass the grantee still reads");

        reconcile(&mut sync, &p.owner).await;
        let after = notice(&p, &share);
        assert!(after.complete() && after.policy_written, "the pass revoked and the status does not say so: {after:?}");
        assert_eq!(p.read(&folder).await, Err("not-shared".to_string()), "said *access ended* and the grantee reads");
    }

    /// ⛔ `B-188`: a share whose subject keeps no bytes grants none. The public
    /// FEED share granted the offers' namespace, so once the person stopped
    /// offering everything (the offer list withdrawn too), **anyone** holding a
    /// withdrawn offer's hash — and it travelled in the offer's manifest — still
    /// read its bytes through the feed's grant.
    ///
    /// Falsify: give a non-folder prefix the offers' namespace back in
    /// [`Share::content_namespace`]; the last pull answers the bytes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_feed_share_reaches_no_bytes_once_nothing_is_offered() {
        let p = Pair::new().await;
        let dispatch = p.owner.dispatch_handle(&p.pid_owner).expect("the owner is routed");
        let writer = p.owner.writer_handle_for(&p.pid_owner).expect("a writer");
        let offer = crate::domain::files::file_offer::offer_file(&dispatch, "private.txt", b"no longer offered")
            .await
            .expect("an offer");
        assert!(crate::domain::files::file_offer::publish_offer_shares(&writer, &p.pid_owner, &offer, NOW).is_empty());
        publish_share(&writer, &p.pid_owner, &Share::feed(&p.pid_owner, NOW)).expect("the feed share encodes");
        let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
        reconcile(&mut sync, &p.owner).await;
        p.dial().await;

        let reader = p.reader.dispatch_handle(&p.pid_reader).expect("the reader is routed");
        let pull = || crate::domain::files::file_offer::pull_offer(&reader, &p.pid_owner, &offer.blob);
        assert_eq!(pull().await.as_deref(), Ok(&b"no longer offered"[..]), "control: an offered file is read");

        crate::domain::files::file_offer::withdraw_offer_fully(&p.owner, &writer, &p.pid_owner, &offer.id());
        reconcile(&mut sync, &p.owner).await;
        p.renew().await;
        let after = pull().await;
        assert!(after.is_err(), "a withdrawn offer's bytes were read through the public feed share: {after:?}");
    }
}


