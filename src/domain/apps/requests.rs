//! `requests` — what a release asks the host for
//! (`PROPOSAL-APP-CONVENTION-APPLICATION` **DRAFT 3** §6): services, mount
//! slots, handles, and §7's reach.
//!
//! `B-62` increment 3. Increments 1 and 2 gave a reader a release it can verify
//! and a catalog that can find one. **Neither could carry a single thing the
//! deployed catalog declares.** §8's migration table sends five of our six
//! declarations here:
//!
//! | deployed | here |
//! |---|---|
//! | `x-files: true` · `x-workspace: true` | [`Service::Files`] · [`Service::Workspace`] |
//! | `x-opens: [{ext, media, as}]` | [`Handle`] (`B-57`'s declaration half) |
//! | `x-mounts: [{name, suggest, mode, why}]` | [`Mount`] |
//! | `reach` on a **catalog entry** | [`AppRequests::reach`] on the **release** |
//! | `x-assets: [names]` | `datasets` (§2.3) — **a release field, not a request** ([`crate::domain::apps::datasets`], increment 5) |
//!
//! ⛔⛔ **This module is why the writer cannot flip yet, and it is the whole
//! reason it exists before the flip.** Our publisher emits one shape (§8: *"no
//! compatibility shim … a 'side' is an implementation"*), so the day
//! `publish --ingest-apps` emits §2.4 is the day every declaration the old
//! shape carried must survive the trip. Before this module, flipping would have
//! dropped `reach` for the whole corpus — which is `B-55` (*not one app
//! declares reach, so every networked app is dead*) reintroduced by a format
//! change, on a path where the app's own failure points at the app.
//!
//! ## Three fail directions, and nothing here may inherit the wrong one
//!
//! The convention is explicit that its fields fail in different directions, and
//! this module sits between two that look alike:
//!
//! | field | an entry we do not know | because |
//! |---|---|---|
//! | `requires` (§5.1) | ⛔ **do not run** | *"a restriction, and it fails closed"* (R4, core §2.10) |
//! | `requests` (§6) | **not provided** — the app runs with less | a request, and the CDDL says so: `tstr ; unknown → not provided` |
//! | the release's own unknown fields | **preserved** | §2, core §2.10 |
//!
//! ⚠ **The same word in the two fields produces opposite outcomes**, which is
//! not a subtlety a reviewer should have to hold —
//! [`the_same_unknown_word_refuses_in_requires_and_is_merely_unprovided_in_requests`](tests)
//! is the gate.
//!
//! ## R5 is the one rule this module is built around
//!
//! > **R5 Nothing is ambient.** **[MUST NOT]** A host provides a host service,
//! > a mount, a handle, reach, or a `requires` capability that the release did
//! > not declare — and, for everything in `requests`, that the person did not
//! > grant.
//!
//! So **declaration and grant are two gates, not one.** This module is the
//! first: [`AppRequests`] is what the release asked for, [`AppRequests::NOTHING`]
//! is what an absent `requests` means, and every accessor answers *did it ask*
//! — never *may it have it*. The second gate is the adoption record's `granted`
//! (§2.5, R6), which is increment 4; until it exists **nothing in this module
//! is wired to a provider**, deliberately, because a declaration read as a
//! grant is R5 inverted.
//!
//! ⚠ And R5's *"did not declare"* is why a request we cannot read is **dropped
//! and never narrowed**. A mount whose `mode` is a word we do not know is not
//! downgraded to `read`: inventing a smaller grant still invents one, and the
//! person was never asked. It is dropped, with the reason in
//! [`AppRequests::dropped`] — `catalog.rs`'s per-entry rule, same argument.
//!
//! ## What a declared service actually gets, today — computed, not remembered
//!
//! [`Service::provided_by_this_host`] answers per service, with the mechanism
//! named in its own arm. ⛔ `datasets` is still **false**, and ⚠ **as of
//! increment 5 the reason has changed** — the vocabulary is built
//! ([`crate::domain::apps::datasets`]) and the mechanism always was; what is missing is
//! the **binding**, because nothing hands the player a release's datasets until
//! the launcher reads a release at all. Read the arm, not this line: *"we do not
//! support datasets"*, *"we do not support app data"* and *"nothing has wired
//! the two together yet"* are three different sentences, and the first one
//! misled the operator once already (`AP74`).

use crate::domain::apps::app_reach::Reach;
use crate::domain::apps::app_hand::{HANDLES_KEY, HANDS_KEY};
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use entity_ecf::Value;

// ---------------------------------------------------------------------------
// The mode vocabulary — ONE, for mounts and handles both
// ---------------------------------------------------------------------------

/// §6's `access-mode = "read" / "write"`.
///
/// **One vocabulary for handles and mounts** — §8 gives that as the reason
/// `x-opens`' `as: view/edit` was renamed on the way in: two spellings of one
/// idea let a host grant `edit` on a slot and `write` on a handle through two
/// code paths that cannot be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    Read,
    Write,
}

impl AccessMode {
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }

    /// ⚠ **Returns `None` for a word that is not one of the two** — never
    /// `Read` as a "safe default". See the module doc: a narrowed grant is
    /// still an invented one, so the request is dropped instead.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            _ => None,
        }
    }

    /// Does this mode permit writing? The one question a caller may ask, so
    /// nobody re-derives it from `== Write` at four call sites.
    #[cfg(test)]
    pub fn may_write(&self) -> bool {
        matches!(self, Self::Write)
    }
}

// ---------------------------------------------------------------------------
// Services (§6.1)
// ---------------------------------------------------------------------------

/// §6.1's `service`. **An unknown one is a value, not an error** — the CDDL's
/// own comment is `tstr ; unknown → not provided`, which is the opposite
/// direction from `requires` (see the module doc).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    /// Keyed reads from the app's **own** datasets. R5's first exception:
    /// declaring the datasets is the declaration, so listing this service is
    /// optional and its absence means nothing.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the publisher's half (native); a browser never builds it
    Datasets,
    /// Hand a file to the person (*Save to my files*), and receive one the
    /// person picks — a standing channel for both directions.
    Files,
    /// The app's own bulk storage, with a version check against concurrent
    /// windows. ⚠ **R17: outside the entity system** — never content-addressed,
    /// synced or published.
    Workspace,
    /// *Reserved by §6.1 and not specified in DRAFT 3.* Held as a known word so
    /// a host does not report it as unknown vocabulary, and provided by nobody.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the publisher's half (native); a browser never builds it
    Stream,
    /// A word this build has never heard of. **Not provided**, and not a reason
    /// to refuse anything.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the publisher's half (native); a browser never builds it
    Other(String),
}

impl Service {
    #[cfg(test)]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Datasets => "datasets",
            Self::Files => "files",
            Self::Workspace => "workspace",
            Self::Stream => "stream",
            Self::Other(s) => s,
        }
    }

    /// Is the word in §6.1's table at all? **Not the same question as
    /// [`Self::provided_by_this_host`]**, and conflating them is how a host ends
    /// up reporting *"this app asked for something that does not exist"* about a
    /// service the convention specifies and the host simply has not built.
    #[cfg(test)]
    pub fn is_specified(&self) -> bool {
        !matches!(self, Self::Other(_))
    }

    /// ⛔ **Can *this* host provide it today — the writer flip's blocker, as a
    /// predicate.** Each arm names the mechanism, so this answer moves when the
    /// code moves and not when somebody remembers to edit a document.
    #[cfg(test)]
    pub fn provided_by_this_host(&self) -> bool {
        match self {
            // ⭐⭐ **TRUE as of `B-62` increment 6b** (2026-11-04), and the arc
            // took three answers to the same question — each one true when it
            // was written, which is why the sentence is kept rather than
            // replaced:
            //
            //   1. the MECHANISM was missing — it was not: `crate::domain::apps::assets`
            //      + `dom::app_assets` have served app data since September
            //      (five apps, three of them VMs whose guest images *are*
            //      bundles);
            //   2. the SHAPE was missing — built in increment 5:
            //      `crate::domain::apps::datasets` reads and mints §2.3's `datasets`
            //      and `app/application/dataset-index` in both directions;
            //   3. the WIRE was missing — the launcher built the player's
            //      `AssetSource` from the deployed catalog entry, so a
            //      release's `datasets` reached nothing. ⇒ **that is what
            //      landed**: `AssetSource` carries
            //      `datasets::BundleBinding`, and the pinned arm of
            //      `dom::app_assets::mount_pinned` serves an index the release
            //      named by hash — with **no currency check**, because a hash
            //      cannot go stale.
            //
            // ⚠ `AP74`'s refinement, in one line: *"what is missing"* had three
            // different true answers in six weeks, and only the last of them
            // was the one that stopped an app from reading its own data.
            Self::Datasets => true,
            // `crate::domain::apps::app_files` — the `x-files` contract, built and measured.
            Self::Files => true,
            // `crate::domain::apps::workspace` — built. ⚠ In-tree, where R17 says
            // outside the entity system; that is a placement gap (`B-62`), not
            // an absence, so the service IS provided.
            Self::Workspace => true,
            // Reserved and unspecified (§6.1).
            Self::Stream => false,
            // The CDDL's rule, and the only safe reading of a word we cannot
            // know the semantics of.
            Self::Other(_) => false,
        }
    }
}

// ---------------------------------------------------------------------------
// Mounts (§6.2) and handles (§6.3)
// ---------------------------------------------------------------------------

/// §6.2's `mount` — *the app names a slot, the person picks the folder.*
///
/// ⛔ **There is no path on this struct and there must never be one.** §6.2:
/// *"A path names where in someone else's files; a slot names what the app
/// needs, so the person grants the least that serves it"* — and a path also
/// breaks outright on a shared peer, where the person's files root is under
/// `storage/{identity}/files/`. [`Mount::suggest`] is where a path-shaped
/// *hint* is allowed to live, and it is a picker's starting point, never an
/// address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    /// `slot-name` — the same regexp as §2.1's `app-id`, which is why
    /// [`is_slot_name`] delegates rather than restating it.
    pub name: String,
    pub mode: AccessMode,
    /// A hint for where a picker starts (*"Music"*). **Never a path** (§6.2).
    pub suggest: Option<String>,
    /// Shown to the person when the host asks which folder fills the slot.
    pub why: Option<String>,
}

/// §6.3's `opens` entry — what the app can open, and whether it may write that
/// one file back.
///
/// **A host builds *Open with* from these**, and the app's own picker accepts
/// from the same list — one declaration, both directions, which is why `B-57`'s
/// association table has exactly one input.
///
/// ⭐ **Renamed from `handle` and `media` made optional by DRAFT 4 §6, which is
/// `A-112` answered as asked.** DRAFT 3 made `media` **required** while the
/// deployed `x-opens` key was the exact inverse — `ext` always present, `media`
/// optional — so an extension-only declaration had no spelling and we dropped
/// it rather than invent a media type (`m3u` has two plausible ones, and
/// picking either edits a publisher's declaration). **DRAFT 4: `media` or
/// `ext`, at least one of the two, and a file matches on either.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    /// `None` is legal **only** when [`Self::ext`] is non-empty — the
    /// at-least-one rule, enforced in both decoders rather than asserted here.
    pub media: Option<String>,
    /// File extensions, as the release wrote them. ⚠ Not normalized here: a
    /// host that lowercases or strips a leading `.` is editing a publisher's
    /// declaration, and the comparison belongs at the association table where
    /// both sides are in hand.
    pub ext: Vec<String>,
    /// `write` lets the app write back to **that file only, for that use**
    /// (R5's second exception). It is not a standing grant over anything.
    pub mode: AccessMode,
}

/// §2.1's `app-id` regexp is also §6.2's `slot-name` — one predicate, so the
/// two cannot drift apart.
pub fn is_slot_name(s: &str) -> bool {
    crate::domain::apps::release::is_app_id(s)
}

// ---------------------------------------------------------------------------
// The drop reasons
// ---------------------------------------------------------------------------

/// Which list a dropped request came out of, so a disclosure surface can say
/// *which* ask it could not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Mount,
    /// §6.3, renamed from `Handle` with the key (DRAFT 4 §6).
    Open,
    /// §6.4 `folder_pick` — one value, so a drop names no list.
    FolderPick,
    /// ⏳ entity-apps' `x-handles` / `x-hands` row (`B-250`) — `named` says which key.
    Hand,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    /// A mount or handle that is not a CBOR map.
    NotAMap,
    /// A service entry that is not text.
    NotText,
    MissingField(&'static str),
    /// `name` is present and is not a `slot-name`.
    BadSlotName(String),
    /// ⛔ `mode` is present and is neither `read` nor `write`. **Dropped, not
    /// narrowed** — see the module doc.
    BadMode(String),
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAMap => write!(f, "the request is not a map"),
            Self::NotText => write!(f, "the service is not a text word"),
            Self::MissingField(k) => write!(f, "the request has no {k}"),
            Self::BadSlotName(n) => write!(f, "slot name {n:?} is not a slot-name"),
            Self::BadMode(m) => write!(f, "mode {m:?} is neither read nor write"),
        }
    }
}

/// One request this read could not use. **Carried, not logged**, for
/// `catalog.rs`'s reason: a person who is about to be asked for a folder is
/// owed the fact that one of the asks was unreadable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedRequest {
    pub kind: RequestKind,
    /// The slot or media name when there was a readable one.
    pub named: Option<String>,
    pub why: RequestError,
}

// ---------------------------------------------------------------------------
// The requests map
// ---------------------------------------------------------------------------

/// §6's `requests`. **Absent means asks for nothing** (§2.1, R5), which is
/// [`Self::NOTHING`] and is also `Default`.
/// ⭐⭐ **DRAFT 4 §6 replaced the `services` ARRAY with NAMED KEYS, and that is
/// a shape change rather than a rename.** DRAFT 3 was
/// `services: ["files", "workspace"]`; DRAFT 4 is
/// `{ files: true, workspace: true, folder_pick: "write", … }`. The operator's
/// own cold read of the old shape is why — *"the vague services list"* said
/// nothing about what any of it gave you, and a reader had to know the
/// vocabulary to know what had been asked for.
///
/// ⚠ **`datasets` is NOT here any more**: DRAFT 4 declares it **once, on the
/// release** (§2.3), which this type cannot carry — see [`Self::declares`].
///
/// ⛔ **`AP74`'s count for this cutover — every declaration DRAFT 3 could carry,
/// and where it goes.** *Count declarations, not types, and list what the HOST
/// derived from them:*
///
/// | DRAFT 3 | DRAFT 4 | expressible? |
/// |---|---|---|
/// | `services: ["datasets"]` | the release's `datasets` field | ✅ at a different level, and equivalent because one release *is* one app |
/// | `services: ["files"]` | `files: true` | ✅ |
/// | `services: ["workspace"]` | `workspace: true` | ✅ |
/// | `services: ["stream"]` | — | ⚠ **NO.** See below |
/// | `services: ["<unknown>"]` | an unrecognized **key** | ✅ same semantics — reported, never refused |
/// | `mounts` | `mounts` | ✅ unchanged |
/// | `handles` | `opens`, `media` now optional | ✅ **wider** (`A-112`) |
/// | `reach` | `reach` | ✅ unchanged |
/// | — | `folder_pick` | additive (`x-fs`'s successor, `B-56`) |
///
/// **What the host derived from them:** [`Service::provided_by_this_host`] per
/// word, the disclosure surface (`B-58`), and `from_legacy_entry`'s gap
/// reporting. All three survive, because [`Service`] is kept as the
/// **host-capability** vocabulary even though it is no longer the wire shape.
///
/// ⛔ **The one declaration that does NOT survive, reported as a finding rather
/// than worked around: `stream`.** §6.1 reserves it and specifies nothing, and
/// we held it as a *known* word precisely so a host would not report it as
/// unknown vocabulary. Under named keys there is no such position: `stream`
/// becomes an unrecognized key and is **indistinguishable from a typo**. Nothing
/// declares it (0 of 57), so nothing breaks — but *"reserved"* and *"unknown"*
/// were two states and are now one.
///
/// §6's `requests`. **Absent means asks for nothing** (§2.1, R5), which is
/// [`Self::NOTHING`] and is also `Default`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppRequests {
    /// §6.1 `files: true` — hand a file to the person and receive one they pick.
    pub files: bool,
    /// §6.1 `workspace: true` — the app's own bulk storage (R17).
    pub workspace: bool,
    /// §6.4 `folder_pick: "read" | "write"` — **a folder the person picks while
    /// the app runs, for that use.** `x-fs`'s successor, and not a mount: a
    /// mount is a standing slot the person fills once, this is a one-shot pick.
    /// `None` = not asked for.
    pub folder_pick: Option<AccessMode>,
    pub mounts: Vec<Mount>,
    pub opens: Vec<Open>,
    /// ⏳ entity-apps' `x-handles` — what the app TAKES from another app's
    /// hand (`B-250`, [`crate::domain::apps::app_hand`]). **Not the
    /// convention's vocabulary**: their launcher's extension, carried under its
    /// own `x-` key so a reader that does not know it reports it as an unknown
    /// key (DRAFT 4 §6: *reported, never refused*). Read off the source
    /// manifest at mint, beside `x-opens`.
    pub handles: Vec<crate::domain::apps::app_hand::HandDecl>,
    /// ⏳ entity-apps' `x-hands` — what the app HANDS ON. Same terms.
    pub hands: Vec<crate::domain::apps::app_hand::HandDecl>,
    /// §7, decoded by [`crate::domain::apps::app_reach`] — the same type the person's grant
    /// takes, because *"reach may be granted in part"* makes declaration and
    /// grant one shape.
    pub reach: Reach,
    /// ⭐ Keys this build has never heard of. **REPORTED (SHOULD), never a
    /// refusal** (DRAFT 4 §6) — the same rule the old `Service::Other` carried,
    /// moved from a value to a key. Never encoded: we do not re-emit a word we
    /// could not read.
    pub unknown: Vec<String>,
    /// Requests dropped on the way in, with the reason. Never encoded.
    pub dropped: Vec<DroppedRequest>,
}

impl AppRequests {
    /// What an absent `requests` means: nothing asked for, nothing provided.
    pub const NOTHING: Self = Self {
        files: false,
        workspace: false,
        folder_pick: None,
        mounts: Vec::new(),
        opens: Vec::new(),
        handles: Vec::new(),
        hands: Vec::new(),
        reach: Reach::DENY,
        unknown: Vec::new(),
        dropped: Vec::new(),
    };

    /// Did the release ask for anything at all? The predicate a disclosure
    /// surface needs before it decides whether to say anything (`B-58`).
    ///
    /// ⚠ [`Self::unknown`] does **not** count. An unreadable key is not a
    /// declaration we can disclose — it is reported separately, as itself.
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn is_nothing(&self) -> bool {
        !self.files
            && !self.workspace
            && self.folder_pick.is_none()
            && self.mounts.is_empty()
            && self.opens.is_empty()
            && self.handles.is_empty()
            && self.hands.is_empty()
            && self.reach.is_offline()
            && !self.reach.links
    }

    /// ⛔ **R5's first gate: did the release DECLARE this service.** Not *may
    /// it have it* — that is the adoption record's `granted` (§2.5), and a
    /// caller that treats this as the answer has inverted R5.
    /// ⚠ **`Datasets` answers `false` here and that is not a bug.** DRAFT 4
    /// declares datasets **once, on the release** (§2.3), so the question *"does
    /// this app want its own data"* is answered by `AppRelease::datasets` and
    /// never by this map. A caller that asks here would get a confident `false`
    /// for an app that ships three datasets — so it is named rather than left
    /// to the `_` arm, and `Stream` likewise (reserved, specified nowhere).
    pub fn declares(&self, service: &Service) -> bool {
        match service {
            Service::Files => self.files,
            Service::Workspace => self.workspace,
            Service::Datasets | Service::Stream | Service::Other(_) => false,
        }
    }

    /// The mount for a slot name, if the release declared one.
    #[cfg(test)]
    pub fn mount(&self, slot: &str) -> Option<&Mount> {
        self.mounts.iter().find(|m| m.name == slot)
    }

    /// Every `opens` entry that claims a media type, in declaration order — one
    /// input to *Open with* (§6.3).
    #[cfg(test)]
    pub fn opens_for_media(&self, media: &str) -> Vec<&Open> {
        self.opens.iter().filter(|h| h.media.as_deref() == Some(media)).collect()
    }

    /// Every `opens` entry that claims a file extension, in declaration order —
    /// **the other input, and it is not a convenience.** DRAFT 4 §6 says *a file
    /// matches on either*, so a host that only ever asked by media type would
    /// read an `ext`-only declaration, store it, and then never match it —
    /// which is the whole of `A-112` arriving back as a silent no-op.
    ///
    /// ⚠ **Compared verbatim.** Normalizing case or a leading `.` here would be
    /// editing a publisher's declaration; `B-57`'s association table is where
    /// both sides are in hand and the comparison rule belongs.
    #[cfg(test)]
    pub fn opens_for_ext(&self, ext: &str) -> Vec<&Open> {
        self.opens.iter().filter(|h| h.ext.iter().any(|e| e == ext)).collect()
    }

    /// ⛔ **§6.2's [MUST], at the one point an app's slot-relative path becomes
    /// a path.** *"A host normalizes a slot-relative path and refuses one with
    /// an empty, `.` or `..` segment, or one that resolves outside the folder
    /// bound to the slot."*
    ///
    /// Three checks, in this order, and each is a different party's error:
    ///
    /// 1. **The slot is declared** — R5. An undeclared slot is the app
    ///    addressing something it never asked for.
    /// 2. **`write` was declared** when the caller intends to write. A `read`
    ///    mount does not become writable because a message says so.
    /// 3. **The path is a path** — [`parse_slot_ref`]'s refusals.
    ///
    /// ⚠ **`..` is REFUSED, never resolved.** The MUST names two requirements
    /// — refuse the segments, and refuse what escapes the folder — and
    /// refusing `..` outright satisfies the second by construction. A host that
    /// resolved `..` and then compared the result against the folder would have
    /// a comparison to get wrong, against a root it is handed; this has none.
    #[cfg(test)]
    pub fn resolve_slot_ref(&self, raw: &str, write: bool) -> Result<SlotRef, SlotPathError> {
        let r = parse_slot_ref(raw)?;
        let mount = self.mount(&r.slot).ok_or_else(|| SlotPathError::NoSuchSlot(r.slot.clone()))?;
        if write && !mount.mode.may_write() {
            return Err(SlotPathError::NotWritable(r.slot.clone()));
        }
        Ok(r)
    }

    /// Decode §6's map off a release's CBOR. **Lossy per request, never a
    /// refusal of the release** (§2: unknown fields are preserved and never a
    /// reason to reject; only `requires` fails closed).
    pub fn decode(v: &ciborium::Value) -> Self {
        let Some(map) = v.as_map() else {
            return Self::NOTHING;
        };
        let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);
        let mut out = Self::NOTHING;

        // §6.1's two booleans. ⚠ `true` only — a key present with any other
        // value is **not** a declaration, because `files: "maybe"` is a
        // publisher error and reading it as a grant request is the wrong
        // direction to guess in.
        out.files = get("files").and_then(|v| v.as_bool()) == Some(true);
        out.workspace = get("workspace").and_then(|v| v.as_bool()) == Some(true);

        // §6.4 `folder_pick`. A mode, not a boolean — and an unreadable mode is
        // DROPPED rather than narrowed to `read`, which is this module's rule
        // for every mode it reads (see the module doc).
        if let Some(v) = get("folder_pick") {
            match v.as_text() {
                Some(s) => match AccessMode::parse(s) {
                    Some(m) => out.folder_pick = Some(m),
                    None => out.dropped.push(DroppedRequest {
                        kind: RequestKind::FolderPick,
                        named: None,
                        why: RequestError::BadMode(s.to_string()),
                    }),
                },
                None => out.dropped.push(DroppedRequest {
                    kind: RequestKind::FolderPick,
                    named: None,
                    why: RequestError::NotText,
                }),
            }
        }

        if let Some(arr) = get("mounts").and_then(|v| v.as_array()) {
            for item in arr {
                match decode_mount(item) {
                    Ok(m) => out.mounts.push(m),
                    Err(d) => out.dropped.push(d),
                }
            }
        }
        if let Some(arr) = get("opens").and_then(|v| v.as_array()) {
            for item in arr {
                match decode_open(item) {
                    Ok(h) => out.opens.push(h),
                    Err(d) => out.dropped.push(d),
                }
            }
        }
        // ⏳ `B-250`: entity-apps' hand. A row we cannot read is dropped and
        // reported, as a mount or an open is — never narrowed.
        for key in [HANDLES_KEY, HANDS_KEY] {
            let Some(v) = get(key) else { continue };
            let rows = crate::domain::apps::app_hand::decode_decls(v);
            let unread = v.as_array().map_or(1, |a| a.len()).saturating_sub(rows.len());
            for _ in 0..unread {
                out.dropped.push(DroppedRequest { kind: RequestKind::Hand, named: Some(key.to_string()), why: RequestError::MissingField("verb") });
            }
            if key == HANDLES_KEY {
                out.handles = rows;
            } else {
                out.hands = rows;
            }
        }
        if let Some(r) = get("reach").and_then(crate::domain::apps::app_reach::decode) {
            out.reach = r;
        }

        // ⭐ Every key we did not recognize, in declaration order — DRAFT 4 §6's
        // *reported, never refused*. This is the only place in the decoder that
        // enumerates the vocabulary, so a key added above and forgotten here
        // would be reported as unknown while being read, which is why `KNOWN`
        // sits beside the reads rather than at the top of the file.
        const KNOWN: &[&str] =
            &["files", "workspace", "folder_pick", "mounts", "opens", HANDLES_KEY, HANDS_KEY, "reach"];
        for (k, _) in map.iter() {
            if let Some(name) = k.as_text() {
                if !KNOWN.contains(&name) && !out.unknown.iter().any(|u| u == name) {
                    out.unknown.push(name.to_string());
                }
            }
        }
        out
    }

    /// Encode for a release **we mint**. Fixed key order (the CDDL's), empty
    /// lists omitted, so a release that asks for nothing encodes to the bytes
    /// it would have before this key existed — and the whole `requests` key is
    /// omitted rather than written empty.
    ///
    /// ⚠ [`Self::dropped`] is **not** encoded: it is what a read could not use,
    /// not something a publisher declared.
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn encode(&self) -> Option<Value> {
        if self.is_nothing() {
            return None;
        }
        let mut f = Vec::new();
        // ⚠ A `false` boolean is OMITTED, not written. `files: false` and no
        // `files` key are the same declaration (R5: absent means not asked
        // for), and writing the negative would make two byte sequences for one
        // meaning — which a content-addressed release cannot afford.
        if self.files {
            f.push((Value::Text("files".into()), Value::Bool(true)));
        }
        if self.workspace {
            f.push((Value::Text("workspace".into()), Value::Bool(true)));
        }
        if let Some(m) = self.folder_pick {
            f.push((Value::Text("folder_pick".into()), entity_ecf::text(m.as_str())));
        }
        if !self.mounts.is_empty() {
            f.push((
                Value::Text("mounts".into()),
                Value::Array(
                    self.mounts
                        .iter()
                        .map(|m| {
                            let mut mf = vec![
                                (Value::Text("name".into()), entity_ecf::text(&m.name)),
                                (Value::Text("mode".into()), entity_ecf::text(m.mode.as_str())),
                            ];
                            if let Some(s) = &m.suggest {
                                mf.push((Value::Text("suggest".into()), entity_ecf::text(s)));
                            }
                            if let Some(w) = &m.why {
                                mf.push((Value::Text("why".into()), entity_ecf::text(w)));
                            }
                            Value::Map(mf)
                        })
                        .collect(),
                ),
            ));
        }
        if !self.opens.is_empty() {
            f.push((
                Value::Text("opens".into()),
                Value::Array(
                    self.opens
                        .iter()
                        .map(|h| {
                            // `media` is now optional, so it is omitted rather
                            // than written empty — an `ext`-only entry is a
                            // conformant declaration under DRAFT 4 §6, which is
                            // `A-112`, and `media: ""` would be a third state.
                            let mut hf = Vec::new();
                            if let Some(media) = &h.media {
                                hf.push((
                                    Value::Text("media".into()),
                                    entity_ecf::text(media),
                                ));
                            }
                            if !h.ext.is_empty() {
                                hf.push((
                                    Value::Text("ext".into()),
                                    Value::Array(h.ext.iter().map(entity_ecf::text).collect()),
                                ));
                            }
                            hf.push((
                                Value::Text("mode".into()),
                                entity_ecf::text(h.mode.as_str()),
                            ));
                            Value::Map(hf)
                        })
                        .collect(),
                ),
            ));
        }
        // ⏳ `B-250`: entity-apps' hand, under its own `x-` keys — written only
        // when declared, so a release that declares neither encodes to the
        // bytes it had before these keys existed.
        if !self.handles.is_empty() {
            f.push((Value::Text(HANDLES_KEY.into()), crate::domain::apps::app_hand::encode_decls(&self.handles)));
        }
        if !self.hands.is_empty() {
            f.push((Value::Text(HANDS_KEY.into()), crate::domain::apps::app_hand::encode_decls(&self.hands)));
        }
        if !self.reach.is_offline() || self.reach.links {
            f.push((Value::Text("reach".into()), crate::domain::apps::app_reach::encode(&self.reach)));
        }
        Some(Value::Map(f))
    }

    /// ⏳ **The deployed catalog entry's declarations, mapped onto §6** — the
    /// one place §8's table is executable, and the input the writer flip needs.
    ///
    /// ⛔ **`assets` is still named here, and as of increment 5 it is a
    /// ROUTING note rather than a gap.** §8 sends `x-assets` to `datasets`
    /// (§2.3), which is built — but `datasets` is a **release** field, and this
    /// type cannot carry one. So the names come back as a [`LegacyGap`] the
    /// minter must place with [`crate::domain::apps::datasets::dataset_for_bundle`];
    /// a mint that ignores it still publishes an app that cannot read its own
    /// data, which is why it is returned and not logged.
    ///
    /// ⚠ **`requires` is NOT here.** It is a release field of its own (§2.1),
    /// not a request — `eval`/`wasm`/`worker` are capabilities of the runner,
    /// and §5.1 vs §6 is the distinction `app_reach`'s module doc argues.
    /// `AppRelease::requires_words` carries it.
    ///
    /// The destructure below is **exhaustive on purpose**: adding a field to
    /// [`crate::domain::apps::format::AppEntry`] is a compile error here until someone
    /// decides where §8 sends it. `AP44` — *if the rule needs the word "every",
    /// the structure has to enforce it.*
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn from_legacy_entry(entry: &crate::domain::apps::format::AppEntry) -> (Self, Vec<LegacyGap>) {
        let crate::domain::apps::format::AppEntry {
            // Presentation and identity: §2.1 release fields, not requests.
            id: _,
            name: _,
            description: _,
            category: _,
            // `B-146`: presentation, copied to the release by the mint.
            tags: _,
            glyph: _,
            icon: _,
            size: _,
            // §8: `type` split into `category` (presentation) + `payload_kind`
            // (runtime). Neither is a request.
            app_type: _,
            // `saves` → §2.1's `saves.save_format`, a release field.
            saves: _,
            // §5.1's `requires`, a release field — see the doc above.
            requires: _,
            // The four that are requests:
            files,
            workspace,
            fs,
            reach,
            assets,
        } = entry;

        let mut gaps = Vec::new();
        if !assets.is_empty() {
            gaps.push(LegacyGap::AssetBundles(assets.clone()));
        }
        (
            Self {
                // ⭐ The two deployed booleans map **straight** onto DRAFT 4's
                // two keys. The DRAFT 3 shape needed a `Vec<Service>` built
                // from them; the named-key shape is the same shape the legacy
                // entry already had, which is one small piece of evidence that
                // §6's rename went the right way.
                files: *files,
                workspace: *workspace,
                // `x-fs` is what DRAFT 4 calls `folder_pick` (`B-56`), read off
                // the deployed entry since 2026-11-11. It declares no mode —
                // HOST-FILES asks one per pick — so the declaration is the
                // widest a pick may ask for, which is `write`.
                folder_pick: fs.then_some(AccessMode::Write),
                // `x-opens` / `x-mounts` are not on the deployed entry at all —
                // nothing in this repo has ever read them (`B-57`). They come
                // from the source manifest at ingest, not from here.
                mounts: Vec::new(),
                opens: Vec::new(),
                // Nor are `x-handles` / `x-hands` (`B-250`): source manifest only.
                handles: Vec::new(),
                hands: Vec::new(),
                reach: reach.clone(),
                // A deployed entry is a fixed struct, so there is no key it
                // could carry that we failed to recognize — unknown vocabulary
                // is a property of reading a MAP, which this is not.
                unknown: Vec::new(),
                dropped: Vec::new(),
            },
            gaps,
        )
    }
}

/// ⏳ **`x-opens` → §6.3's handles, read off the SOURCE manifest** — `B-57`'s
/// declaration half, and the second place §8's table is executable.
///
/// **Why here and not in [`crate::domain::apps::ingest`]**, where `parse_reach` and
/// `parse_bundle_names` live: nothing in this repo has ever read `x-opens`, so
/// there is no field for it on the deployed [`crate::domain::apps::format::AppEntry`]
/// and adding one would grow a format that is dated for deletion
/// ([`crate::domain::apps::catalog::DUAL_READ_UNTIL`]). The declaration goes straight
/// to §6, which is the only shape that will outlive the cutover. One module
/// holds the whole deployed→§6 mapping.
///
/// The deployed shape, measured at `entity-apps` `3b3b9a7f` (`apps/player`, the
/// corpus's **only** declarer — `B-57` said *"declared by one app"* and that is
/// still exactly true):
///
/// ```json
/// "x-opens": [
///   { "ext": ["mp3", …], "media": "audio/*", "as": "view" },
///   { "ext": ["m3u", "m3u8"],                "as": "view" }
/// ]
/// ```
///
/// ✅✅ **The second entry NOW MAPS, and that is `A-112` answered as asked.**
/// DRAFT 3's `handle` made `media` **required** and `ext` optional, which was
/// the exact inverse of the deployed key, so an extension-only declaration had
/// no spelling and this function dropped it — refusing to invent a media type,
/// because `m3u` has two plausible ones and picking either would edit a
/// publisher's declaration (§7's *declared, never derived*). **DRAFT 4 §6:
/// `media` or `ext`, at least one, and a file matches on either.** ⇒ all three
/// of `apps/player`'s entries are read, the corpus's only declarer is whole,
/// and `B-57`'s association table can list it for `.m3u`.
///
/// `as: view/edit` → [`AccessMode`], which is §8's own mapping (*"one mode
/// vocabulary for handles and mounts"*).
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn opens_from_legacy_opens(
    v: Option<&serde_json::Value>,
) -> (Vec<Open>, Vec<DroppedRequest>) {
    let mut opens = Vec::new();
    let mut dropped = Vec::new();
    let Some(items) = v.and_then(|v| v.as_array()) else {
        return (opens, dropped);
    };
    for item in items {
        let ext: Vec<String> = item
            .get("ext")
            .and_then(|e| e.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        // The name a drop is reported under: the media type when there is one,
        // otherwise the extensions, so a publisher can find the entry.
        let named = item
            .get("media")
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .or_else(|| (!ext.is_empty()).then(|| ext.join(",")));
        let drop = |why| DroppedRequest { kind: RequestKind::Open, named: named.clone(), why };

        let media = item.get("media").and_then(|m| m.as_str()).map(str::to_string);
        // The at-least-one rule. An entry naming neither is still dropped —
        // `A-112` widened what is declarable, it did not remove the floor.
        if media.is_none() && ext.is_empty() {
            dropped.push(drop(RequestError::MissingField("media or ext")));
            continue;
        }
        let mode = match item.get("as").and_then(|a| a.as_str()) {
            None => {
                dropped.push(drop(RequestError::MissingField("as")));
                continue;
            }
            // §8: `as: view/edit` is the deployed spelling of one mode
            // vocabulary.
            Some("view") => AccessMode::Read,
            Some("edit") => AccessMode::Write,
            Some(other) => {
                dropped.push(drop(RequestError::BadMode(other.to_string())));
                continue;
            }
        };
        opens.push(Open { media, ext, mode });
    }
    (opens, dropped)
}

/// ⏳ **`x-mounts` → §6.2's mounts, read off the SOURCE manifest** — the third
/// and last place §8's table is executable, and §8 calls this row *"the same
/// shape, standard"*.
///
/// ⚠ **Zero declarers in the corpus** (measured at `entity-apps` `d263c2f9`,
/// 55 manifests), which is why this is built against §8's stated shape and
/// `[MUST]` be re-checked against the first real declaration. It exists because
/// the row exists: `AP74` counts declarations, and *"nothing declares it today"*
/// is not *"there is nowhere for it to go"* — the second one is what blocks a
/// cutover, and only one unbuilt row is enough to block it.
///
/// ```json
/// "x-mounts": [{ "name": "music", "suggest": "Music", "mode": "read", "why": "…" }]
/// ```
///
/// ⛔ **`mode` is REQUIRED here and dropped when unreadable, never narrowed** —
/// `AccessMode::parse`'s rule, because a mount with an invented mode is a grant
/// the person was never asked for. An absent `mode` is the same drop and not a
/// default `read`: §6.2's whole point is that the person grants the least that
/// serves the app, and *"the publisher forgot to say"* is not a declaration.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn mounts_from_legacy_mounts(
    v: Option<&serde_json::Value>,
) -> (Vec<Mount>, Vec<DroppedRequest>) {
    let mut mounts = Vec::new();
    let mut dropped = Vec::new();
    let Some(items) = v.and_then(|v| v.as_array()) else {
        return (mounts, dropped);
    };
    for item in items {
        let named = item.get("name").and_then(|n| n.as_str()).map(str::to_string);
        let drop = |why| DroppedRequest { kind: RequestKind::Mount, named: named.clone(), why };
        let Some(name) = item.get("name").and_then(|n| n.as_str()) else {
            dropped.push(drop(RequestError::MissingField("name")));
            continue;
        };
        if !is_slot_name(name) {
            dropped.push(drop(RequestError::BadSlotName(name.to_string())));
            continue;
        }
        let mode = match item.get("mode").and_then(|m| m.as_str()) {
            None => {
                dropped.push(drop(RequestError::MissingField("mode")));
                continue;
            }
            Some(word) => match AccessMode::parse(word) {
                Some(m) => m,
                None => {
                    dropped.push(drop(RequestError::BadMode(word.to_string())));
                    continue;
                }
            },
        };
        mounts.push(Mount {
            name: name.to_string(),
            mode,
            // ⚠ Carried as the publisher wrote it, and §6.2 forbids reading it
            // as a path — `Mount::suggest`'s own doc is the rule.
            suggest: item.get("suggest").and_then(|s| s.as_str()).map(str::to_string),
            why: item.get("why").and_then(|s| s.as_str()).map(str::to_string),
        });
    }
    (mounts, dropped)
}

/// A declaration the deployed shape carries that **this type** has nowhere to
/// put. Returned rather than logged so a mint can act on it rather than publish
/// an app that has lost something.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub enum LegacyGap {
    /// `x-assets` → `datasets` (§2.3) — built, and a **release** field, so it
    /// lands past this type. The bundle names are carried so the minter can
    /// place each one and so a refusal can say which app and which bundles.
    AssetBundles(Vec<String>),
}

impl std::fmt::Display for LegacyGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AssetBundles(names) => write!(
                f,
                "declares {} asset bundle(s) ({}): §8 sends x-assets to datasets (§2.3), which is \
                 a release field and not a request, so apps::datasets::dataset_for_bundle must \
                 place each one on the release being minted. Ignoring this would publish an app \
                 whose data our own reader could no longer find",
                names.len(),
                names.join(", ")
            ),
        }
    }
}

// ---------------------------------------------------------------------------
// §6.2's slot-relative paths
// ---------------------------------------------------------------------------

/// `{slot}:/{relative path}` — how an app addresses a file in a mounted folder
/// (§6.2), parsed and checked.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotRef {
    pub slot: String,
    /// The path segments, each already checked. Never empty, never `.`, `..`
    /// or empty.
    pub segments: Vec<String>,
}

#[cfg(test)]
impl SlotRef {
    /// The relative path, re-joined — what a host appends to the folder bound
    /// to the slot.
    pub fn relative(&self) -> String {
        self.segments.join("/")
    }
}

/// Why a slot-relative reference was refused. **Each names whose problem it
/// is** — `app_files::Refusal`'s rule — because an app author and a person go
/// to different places for each.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotPathError {
    /// No `:/` at all — not a slot reference. The app's defect.
    NotSlotRelative,
    /// The text before `:/` is not a `slot-name`.
    BadSlotName(String),
    /// ⛔ R5. The release declared no mount for this slot.
    NoSuchSlot(String),
    /// ⛔ R5. The slot is declared `read` and the caller intends to write.
    NotWritable(String),
    /// Nothing after `:/`.
    EmptyPath,
    /// A `//` or a trailing `/`.
    EmptySegment,
    /// A `.` segment.
    DotSegment,
    /// ⛔ A `..` segment — refused, never resolved (see
    /// [`AppRequests::resolve_slot_ref`]).
    DotDotSegment,
}

#[cfg(test)]
impl std::fmt::Display for SlotPathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotSlotRelative => {
                write!(f, "not a slot reference: a path is addressed as {{slot}}:/{{path}}")
            }
            Self::BadSlotName(s) => write!(f, "slot name {s:?} is not a slot-name"),
            Self::NoSuchSlot(s) => {
                write!(f, "this app declared no {s:?} mount, so it has none (R5)")
            }
            Self::NotWritable(s) => {
                write!(f, "this app declared the {s:?} mount read-only, so it may not write (R5)")
            }
            Self::EmptyPath => write!(f, "the path after the slot is empty"),
            Self::EmptySegment => write!(f, "the path has an empty segment"),
            Self::DotSegment => write!(f, "the path has a '.' segment"),
            Self::DotDotSegment => {
                write!(f, "the path has a '..' segment, which is refused rather than resolved")
            }
        }
    }
}

/// Parse and check `{slot}:/{relative path}` — the **shape** half of §6.2's
/// MUST. The declaration half (is the slot declared, may it be written) is
/// [`AppRequests::resolve_slot_ref`], which calls this.
///
/// ⚠ **Split on the FIRST `:/`.** A slot name cannot contain `:` (it is
/// `[a-z0-9-]+`), so the first occurrence is the separator and anything after
/// it is path — including another `:/`, which is a legal filename on every
/// platform that matters and must not become a second slot.
#[cfg(test)]
pub fn parse_slot_ref(raw: &str) -> Result<SlotRef, SlotPathError> {
    let (slot, rest) = raw.split_once(":/").ok_or(SlotPathError::NotSlotRelative)?;
    if !is_slot_name(slot) {
        return Err(SlotPathError::BadSlotName(slot.to_string()));
    }
    if rest.is_empty() {
        return Err(SlotPathError::EmptyPath);
    }
    let mut segments = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" => return Err(SlotPathError::EmptySegment),
            "." => return Err(SlotPathError::DotSegment),
            ".." => return Err(SlotPathError::DotDotSegment),
            s => segments.push(s.to_string()),
        }
    }
    Ok(SlotRef { slot: slot.to_string(), segments })
}

fn decode_mount(item: &ciborium::Value) -> Result<Mount, DroppedRequest> {
    let drop = |named: Option<String>, why: RequestError| DroppedRequest {
        kind: RequestKind::Mount,
        named,
        why,
    };
    let map = item.as_map().ok_or_else(|| drop(None, RequestError::NotAMap))?;
    let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);
    let text = |k: &str| {
        get(k)
            .filter(|v| !matches!(v, ciborium::Value::Null))
            .and_then(|v| v.as_text())
            .map(str::to_string)
    };

    let name = text("name").ok_or_else(|| drop(None, RequestError::MissingField("name")))?;
    if !is_slot_name(&name) {
        return Err(drop(Some(name.clone()), RequestError::BadSlotName(name)));
    }
    let raw_mode =
        text("mode").ok_or_else(|| drop(Some(name.clone()), RequestError::MissingField("mode")))?;
    let mode = AccessMode::parse(&raw_mode)
        .ok_or_else(|| drop(Some(name.clone()), RequestError::BadMode(raw_mode)))?;
    Ok(Mount { name, mode, suggest: text("suggest"), why: text("why") })
}

fn decode_open(item: &ciborium::Value) -> Result<Open, DroppedRequest> {
    let drop = |named: Option<String>, why: RequestError| DroppedRequest {
        kind: RequestKind::Open,
        named,
        why,
    };
    let map = item.as_map().ok_or_else(|| drop(None, RequestError::NotAMap))?;
    let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);
    let text = |k: &str| {
        get(k)
            .filter(|v| !matches!(v, ciborium::Value::Null))
            .and_then(|v| v.as_text())
            .map(str::to_string)
    };

    let media = text("media");
    let ext: Vec<String> = get("ext")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_text().map(str::to_string)).collect())
        .unwrap_or_default();
    // The name a drop reports under: the media type when there is one,
    // otherwise the extensions, so a publisher can find the entry either way.
    let named = media.clone().or_else(|| (!ext.is_empty()).then(|| ext.join(",")));

    // ⛔ **DRAFT 4 §6's at-least-one rule, and it is the whole of `A-112`.**
    // An entry with neither names nothing openable, so it is dropped — but an
    // entry with `ext` alone is now CONFORMANT, where DRAFT 3 required `media`
    // and this decoder refused it.
    if media.is_none() && ext.is_empty() {
        return Err(drop(None, RequestError::MissingField("media or ext")));
    }
    let raw_mode =
        text("mode").ok_or_else(|| drop(named.clone(), RequestError::MissingField("mode")))?;
    let mode = AccessMode::parse(&raw_mode)
        .ok_or_else(|| drop(named.clone(), RequestError::BadMode(raw_mode)))?;
    Ok(Open { media, ext, mode })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::app_reach::{Origins, Requires};

    fn cbor(v: entity_ecf::Value) -> ciborium::Value {
        ciborium::from_reader(entity_ecf::to_ecf(&v).as_slice()).expect("ecf round-trips to cbor")
    }

    fn map(fields: Vec<(&str, entity_ecf::Value)>) -> entity_ecf::Value {
        entity_ecf::Value::Map(
            fields.into_iter().map(|(k, v)| (entity_ecf::Value::Text(k.into()), v)).collect(),
        )
    }

    /// ⛔⛔ **The asymmetry, as one test.** `requires` is a restriction and
    /// fails closed (R4); `requests` is an ask and an unknown one is simply not
    /// provided (§6's CDDL). The *same word* in the two fields must produce
    /// opposite outcomes, and nothing in either type's shape says so — which is
    /// exactly why it is gated rather than documented.
    #[test]
    fn the_same_unknown_word_refuses_in_requires_and_is_merely_unprovided_in_requests() {
        const WORD: &str = "telepathy";

        // In `requires`: the host must not run it, and must name the word.
        let err = Requires::from_entries(&[WORD]).expect_err("an unknown requirement fails closed");
        assert_eq!(err.0, WORD);

        // ⭐ Under DRAFT 4 §6 an unrecognized ask is an unrecognized KEY, not
        // an unrecognized value in a `services` array — so this is the same
        // rule read one shape over: **reported, never refused.**
        let r = AppRequests::decode(&cbor(map(vec![
            (WORD, entity_ecf::Value::Bool(true)),
            ("files", entity_ecf::Value::Bool(true)),
        ])));
        assert!(r.dropped.is_empty(), "an unknown request key is not a drop: {r:?}");
        assert_eq!(r.unknown, vec![WORD.to_string()], "reported, by name");
        assert!(!Service::Other(WORD.into()).is_specified());
        assert!(!Service::Other(WORD.into()).provided_by_this_host(), "unknown ⇒ not provided");
        // …and the known key beside it is unaffected, which is the half that
        // says the unknown one was not a refusal.
        assert!(r.declares(&Service::Files));
        assert!(Service::Files.provided_by_this_host());
    }

    /// ⭐ **`datasets` is PROVIDED as of increment 6b**, and the three questions
    /// still must not collapse into one: *is it specified* · *is the shape
    /// built* · *does anything hand it to the player*. The third was the last
    /// to become true, and it is the one an app's missing data was about.
    ///
    /// ⚠ The predicate is what the arm's own comment documents, so this test
    /// asserts the ANSWER and `provided_by_this_host`'s arms carry the reason —
    /// a reader who flips one without the other has a gate telling them.
    #[test]
    fn datasets_is_specified_and_provided_and_those_are_different_questions() {
        assert!(Service::Datasets.is_specified());
        assert!(
            Service::Datasets.provided_by_this_host(),
            "the player binds a release's datasets as of 6b (`dom::app_assets::mount_pinned`)"
        );
        // ⚠ And *built* is a third fact, measured on the module rather than
        // remembered: the type exists and the adapter maps our shipped index.
        let (ds, index) = crate::domain::apps::datasets::dataset_for_bundle(
            "image",
            &crate::domain::apps::assets::AssetIndex::default(),
        )
        .expect("§2.3 is built");
        assert_eq!(ds.index, Some(index.content_hash));
        assert!(Service::Stream.is_specified(), "§6.1 reserves the word");
        assert!(!Service::Stream.provided_by_this_host());
        for s in [Service::Files, Service::Workspace] {
            assert!(s.is_specified());
            assert!(s.provided_by_this_host(), "{} is built here", s.as_str());
        }
    }

    /// R5's first gate, and the thing it is NOT. `declares` answers *did the
    /// release ask*; nothing in this module answers *may it have it*.
    #[test]
    fn an_absent_requests_asks_for_nothing() {
        let nothing = AppRequests::NOTHING;
        assert!(nothing.is_nothing());
        assert_eq!(nothing, AppRequests::default());
        assert!(!nothing.declares(&Service::Files));
        assert!(nothing.mount("music").is_none());
        assert!(nothing.reach.is_offline());
        // A non-map `requests` is the same fact, not a refusal.
        assert_eq!(AppRequests::decode(&cbor(entity_ecf::text("nope"))), AppRequests::NOTHING);
        // …and it encodes to nothing at all, so a release that asks for
        // nothing has no `requests` key.
        assert!(nothing.encode().is_none());
    }

    #[test]
    fn requests_round_trip_through_the_release_encoding() {
        let r = AppRequests {
            files: true,
            workspace: true,
            // §6.4, and it round-trips like any other key: a mode, not a flag.
            folder_pick: Some(AccessMode::Write),
            mounts: vec![
                Mount {
                    name: "music".into(),
                    mode: AccessMode::Read,
                    suggest: Some("Music".into()),
                    why: Some("to play your library".into()),
                },
                Mount { name: "out-dir".into(), mode: AccessMode::Write, suggest: None, why: None },
            ],
            opens: vec![Open {
                media: Some("image/png".into()),
                ext: vec!["png".into()],
                mode: AccessMode::Write,
            }],
            // ⏳ `B-250`: entity-apps' hand, under its own `x-` keys.
            handles: crate::domain::apps::app_hand::decls_from_json(Some(&serde_json::json!([
                { "verb": "run", "ext": ["recipe.json"], "media": ["application/x-recipe+json"], "args": { "line": "int" }, "result": "text/csv", "mode": "write", "out": true },
                { "verb": "open" }
            ])))
            .0,
            hands: crate::domain::apps::app_hand::decls_from_json(Some(&serde_json::json!([{ "verb": "open", "ext": ["*"] }]))).0,
            // ⚠ Never encoded, so it must round-trip to EMPTY rather than to
            // itself — a key we could not read is not re-emitted.
            unknown: Vec::new(),
            reach: Reach {
                connect: Some(Origins::Listed(vec!["https://api.example".into()])),
                media: None,
                image: Some(Origins::Any),
                links: true,
            },
            dropped: Vec::new(),
        };
        let encoded = r.encode().expect("asks for things");
        let back = AppRequests::decode(&cbor(encoded.clone()));
        assert_eq!(back, r, "a round trip is lossless for what we mint");
        // Stable bytes: the same asks encode identically, so a release
        // content-addresses the same on every host that mints it.
        assert_eq!(entity_ecf::to_ecf(&encoded), entity_ecf::to_ecf(&r.encode().unwrap()));
    }

    /// ⛔ **DRAFT 4 §6's shape change, as the three properties that are easy to
    /// get wrong once `services` is an array no more.**
    ///
    /// A named-key map has a failure mode the array did not: **a key present
    /// with the wrong value.** `services: ["files"]` could only ever be the word
    /// or not the word; `files: "yes"` is a third state, and reading it as a
    /// declaration would hand an app a capability on the strength of a
    /// publisher's typo. The safe direction here is *not a declaration*.
    #[test]
    fn a_named_key_declares_only_on_the_value_the_draft_names() {
        // 1. `true` declares.
        let yes = AppRequests::decode(&cbor(map(vec![
            ("files", entity_ecf::Value::Bool(true)),
            ("workspace", entity_ecf::Value::Bool(true)),
        ])));
        assert!(yes.files && yes.workspace);

        // 2. ⛔ Anything else does NOT, in either direction — and `files: false`
        //    is the same declaration as no `files` key at all (R5).
        for bad in [
            entity_ecf::Value::Bool(false),
            entity_ecf::text("yes"),
            entity_ecf::Value::Integer(1.into()),
        ] {
            let r = AppRequests::decode(&cbor(map(vec![("files", bad.clone())])));
            assert!(!r.files, "a non-`true` value is not a declaration: {bad:?}");
            assert!(r.is_nothing(), "…and it asks for nothing: {r:?}");
        }

        // 3. `folder_pick` is a MODE, so it has the mode rule and not the
        //    boolean one: an unreadable mode is DROPPED, never narrowed to
        //    `read`. (The whole module's rule; `B-56` is what will read it.)
        let pick = AppRequests::decode(&cbor(map(vec![(
            "folder_pick",
            entity_ecf::text("write"),
        )])));
        assert_eq!(pick.folder_pick, Some(AccessMode::Write));
        let bad_pick = AppRequests::decode(&cbor(map(vec![(
            "folder_pick",
            entity_ecf::text("append"),
        )])));
        assert_eq!(bad_pick.folder_pick, None, "not narrowed to read");
        assert_eq!(bad_pick.dropped.len(), 1);
        assert_eq!(bad_pick.dropped[0].kind, RequestKind::FolderPick);
        assert_eq!(bad_pick.dropped[0].why, RequestError::BadMode("append".into()));

        // 4. An unknown key is reported and is NOT an ask — so a release
        //    carrying only vocabulary we cannot read still reads as asking for
        //    nothing, which is what a disclosure surface must say about it.
        let unknown = AppRequests::decode(&cbor(map(vec![(
            "telepathy",
            entity_ecf::Value::Bool(true),
        )])));
        assert_eq!(unknown.unknown, vec!["telepathy".to_string()]);
        assert!(unknown.is_nothing(), "unreadable vocabulary is not a declaration");
        assert!(unknown.dropped.is_empty(), "reported, not dropped");
        // …and it is never re-emitted: we do not mint a word we could not read.
        assert_eq!(unknown.encode(), None);
    }

    /// Lossy per request, never a refusal — and a drop is **named**, so a
    /// person about to be asked for a folder can be told one ask was
    /// unreadable.
    #[test]
    fn an_unreadable_request_is_dropped_with_its_reason_and_never_narrowed() {
        let v = map(vec![
            (
                "mounts",
                entity_ecf::Value::Array(vec![
                    // Good.
                    map(vec![("name", entity_ecf::text("music")), ("mode", entity_ecf::text("read"))]),
                    // ⛔ A mode we do not know — dropped, NOT narrowed to read.
                    map(vec![
                        ("name", entity_ecf::text("docs")),
                        ("mode", entity_ecf::text("append")),
                    ]),
                    // Not a slot-name.
                    map(vec![
                        ("name", entity_ecf::text("My Music")),
                        ("mode", entity_ecf::text("read")),
                    ]),
                    // No mode at all.
                    map(vec![("name", entity_ecf::text("photos"))]),
                    // Not a map.
                    entity_ecf::text("music"),
                ]),
            ),
            (
                "opens",
                entity_ecf::Value::Array(vec![
                    map(vec![
                        ("media", entity_ecf::text("text/plain")),
                        ("mode", entity_ecf::text("write")),
                    ]),
                    map(vec![("media", entity_ecf::text("text/csv"))]),
                ]),
            ),
            // ⭐ DRAFT 3's own key name, now unrecognized vocabulary. It is
            // REPORTED rather than silently ignored — which is the difference
            // between a host that can say *"this release asked for something I
            // do not understand"* and one that just drops it. (Nothing
            // published carries `requests` yet, so this is hygiene rather than
            // a migration: there is no deployed `handles` to read.)
            ("handles", entity_ecf::Value::Array(vec![])),
        ]);
        let r = AppRequests::decode(&cbor(v));

        assert_eq!(r.unknown, vec!["handles".to_string()], "the old key is reported by name");

        assert_eq!(r.mounts.len(), 1, "the good mount survives the four bad ones: {r:?}");
        assert_eq!(r.mounts[0].name, "music");
        assert!(r.mount("docs").is_none(), "a mount we could not read is not a mount");

        assert_eq!(r.opens.len(), 1);
        assert_eq!(r.opens[0].media.as_deref(), Some("text/plain"));

        assert_eq!(r.dropped.len(), 5);
        assert_eq!(r.dropped[0].why, RequestError::BadMode("append".into()));
        assert_eq!(r.dropped[0].named.as_deref(), Some("docs"));
        assert!(matches!(r.dropped[1].why, RequestError::BadSlotName(_)));
        assert_eq!(r.dropped[2].why, RequestError::MissingField("mode"));
        assert_eq!(r.dropped[3].why, RequestError::NotAMap);
        assert_eq!(r.dropped[4].kind, RequestKind::Open);
        assert_eq!(r.dropped[4].why, RequestError::MissingField("mode"));
    }

    /// ⛔ §6.2's MUST, every refusal it names, plus the two R5 gates in front
    /// of it.
    #[test]
    fn a_slot_relative_path_is_refused_rather_than_resolved() {
        let r = AppRequests {
            mounts: vec![
                Mount { name: "music".into(), mode: AccessMode::Read, suggest: None, why: None },
                Mount { name: "out".into(), mode: AccessMode::Write, suggest: None, why: None },
            ],
            ..AppRequests::NOTHING
        };

        // The ordinary case, and the one property a host needs out of it.
        let ok = r.resolve_slot_ref("music:/jazz/miles.flac", false).expect("a plain path resolves");
        assert_eq!(ok.slot, "music");
        assert_eq!(ok.segments, ["jazz", "miles.flac"]);
        assert_eq!(ok.relative(), "jazz/miles.flac");

        // Every segment refusal the MUST names.
        for (path, want) in [
            ("music:/", SlotPathError::EmptyPath),
            ("music://jazz", SlotPathError::EmptySegment),
            ("music:/jazz/", SlotPathError::EmptySegment),
            ("music:/./jazz", SlotPathError::DotSegment),
            ("music:/jazz/./x", SlotPathError::DotSegment),
            ("music:/../../etc/passwd", SlotPathError::DotDotSegment),
            ("music:/jazz/../../..", SlotPathError::DotDotSegment),
            ("/music/jazz", SlotPathError::NotSlotRelative),
            ("My Music:/jazz", SlotPathError::BadSlotName("My Music".into())),
        ] {
            assert_eq!(r.resolve_slot_ref(path, false), Err(want.clone()), "{path}");
        }

        // ⛔ R5, both gates.
        assert_eq!(
            r.resolve_slot_ref("photos:/a.jpg", false),
            Err(SlotPathError::NoSuchSlot("photos".into())),
            "an undeclared slot is not a slot"
        );
        assert_eq!(
            r.resolve_slot_ref("music:/a.flac", true),
            Err(SlotPathError::NotWritable("music".into())),
            "a read mount does not become writable because a message says write"
        );
        assert!(r.resolve_slot_ref("out:/render.png", true).is_ok());

        // A `:/` inside the path is path, not a second slot.
        let odd = r.resolve_slot_ref("music:/weird:/name.flac", false).expect("legal filename");
        assert_eq!(odd.segments, ["weird:", "name.flac"]);
    }

    /// ⏳ §8's table, executed: everything the deployed entry declares either
    /// lands in `requests`, is a release field, or is a **named** gap.
    #[test]
    fn the_deployed_entrys_declarations_map_onto_section_6_except_the_one_named_gap() {
        use crate::domain::apps::format::AppEntry;

        let entry = AppEntry {
            id: "radio".into(),
            name: "Radio".into(),
            files: true,
            workspace: true,
            reach: Reach {
                connect: Some(Origins::Any),
                media: Some(Origins::Any),
                image: None,
                links: false,
            },
            ..Default::default()
        };
        let (req, gaps) = AppRequests::from_legacy_entry(&entry);
        assert!(gaps.is_empty());
        assert!(req.files && req.workspace, "{req:?}");
        assert_eq!(req.reach, entry.reach, "reach moves verbatim — §7's shape did not change");
        assert!(req.mounts.is_empty(), "x-mounts is not on the deployed entry (B-57)");

        // ⛔ The gap, named rather than silent.
        let with_assets = AppEntry {
            id: "vm".into(),
            assets: vec!["guest".into(), "image".into()],
            ..Default::default()
        };
        let (req, gaps) = AppRequests::from_legacy_entry(&with_assets);
        assert!(req.is_nothing(), "an asset-only app asks for nothing §6 can carry");
        assert_eq!(gaps.len(), 1);
        let LegacyGap::AssetBundles(names) = &gaps[0];
        assert_eq!(names, &["guest", "image"]);
        // The message says which app's data would vanish, not just that a
        // field was unmapped.
        assert!(gaps[0].to_string().contains("datasets"), "{}", gaps[0]);

        // An app that declares nothing maps to NOTHING, which is R5's default.
        let (plain, gaps) = AppRequests::from_legacy_entry(&AppEntry::default());
        assert!(plain.is_nothing());
        assert!(gaps.is_empty());
    }

    /// ⏳ `x-opens` → §6.3, **against the bytes the only declarer in the corpus
    /// actually ships** (`entity-apps` `3b3b9a7f`, `apps/player`) — not against
    /// a shape we imagined for it.
    ///
    /// ✅✅ **ALL THREE entries map now, and the third one is `A-112` closing.**
    /// This test was `…_maps_except_for_its_extension_only_entry` and asserted
    /// a **drop**: DRAFT 3 made `media` required while the deployed key had it
    /// optional, so `{ ext: ["m3u","m3u8"], as: "view" }` had no spelling and we
    /// refused to invent one (`m3u` has two plausible media types, and §7 says
    /// *declared, never derived*). DRAFT 4 §6 makes it **`media` or `ext`, at
    /// least one** — so the publisher's own declaration is now readable as
    /// written, which is what we asked for and what we got.
    #[test]
    #[allow(non_snake_case)] // the capitals are the emphasis the test name is read for
    fn the_only_x_opens_in_the_corpus_maps_IN_FULL_including_its_extension_only_entry() {
        let declared: serde_json::Value = serde_json::from_str(
            r#"[
              { "ext": ["mp3","m4a","flac"], "media": "audio/*", "as": "view" },
              { "ext": ["mp4","webm"],       "media": "video/*", "as": "view" },
              { "ext": ["m3u","m3u8"],                           "as": "view" }
            ]"#,
        )
        .unwrap();
        let (opens, dropped) = opens_from_legacy_opens(Some(&declared));

        assert_eq!(opens.len(), 3, "all three, not two: {opens:?}");
        assert_eq!(opens[0].media.as_deref(), Some("audio/*"));
        assert_eq!(opens[0].ext, ["mp3", "m4a", "flac"]);
        assert_eq!(opens[0].mode, AccessMode::Read, "as: view is read, never write");
        assert_eq!(opens[1].media.as_deref(), Some("video/*"));

        // ⭐ The entry that used to be dropped. `media` is `None` — **not an
        // invented type** — and the extensions are carried as the publisher
        // wrote them.
        assert_eq!(opens[2].media, None, "no media type was invented for it");
        assert_eq!(opens[2].ext, ["m3u", "m3u8"]);
        assert_eq!(opens[2].mode, AccessMode::Read);
        assert!(dropped.is_empty(), "nothing is dropped any more: {dropped:?}");

        // …and it is REACHABLE, which is the half that would have made `A-112`
        // a silent no-op: a host that only ever asks by media type would read
        // this declaration, store it, and never match it.
        let by_ext = AppRequests { opens: opens.clone(), ..AppRequests::NOTHING };
        assert_eq!(by_ext.opens_for_ext("m3u").len(), 1, "an ext-only entry matches on ext");
        assert!(by_ext.opens_for_media("audio/x-mpegurl").is_empty(), "and on no media type");

        // ⛔ The floor is unchanged: an entry naming NEITHER is still dropped.
        let neither: serde_json::Value =
            serde_json::from_str(r#"[{ "as": "view" }]"#).unwrap();
        let (none_ok, none_dropped) = opens_from_legacy_opens(Some(&neither));
        assert!(none_ok.is_empty());
        assert_eq!(none_dropped[0].why, RequestError::MissingField("media or ext"));
        assert_eq!(none_dropped[0].kind, RequestKind::Open);

        // `as: edit` is the write half of the same vocabulary, and an `as` we
        // do not know is a drop rather than a guess.
        let other: serde_json::Value = serde_json::from_str(
            r#"[{ "media": "text/plain", "as": "edit" },
                { "media": "text/csv",   "as": "append" },
                { "media": "text/html" }]"#,
        )
        .unwrap();
        let (h, d) = opens_from_legacy_opens(Some(&other));
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].mode, AccessMode::Write);
        assert_eq!(d[0].why, RequestError::BadMode("append".into()));
        assert_eq!(d[1].why, RequestError::MissingField("as"));

        // An app with no `x-opens` declares no `opens`, which is every other
        // app in the corpus.
        assert_eq!(opens_from_legacy_opens(None).0.len(), 0);
        assert_eq!(opens_from_legacy_opens(Some(&serde_json::Value::Null)).1.len(), 0);
    }

    /// ⏳ `x-mounts` → §6.2. ⚠ **Zero declarers in the corpus**, so this is
    /// built against §8's stated shape and against the failure directions that
    /// matter: a mount whose `mode` is missing or unreadable is **dropped**, and
    /// `suggest` is carried as written and never read as a path.
    #[test]
    fn the_deployed_x_mounts_shape_maps_and_an_unreadable_mode_is_dropped_not_narrowed() {
        let declared: serde_json::Value = serde_json::from_str(
            r#"[
              { "name": "music", "suggest": "Music", "mode": "read",   "why": "to play your library" },
              { "name": "notes",                     "mode": "write" },
              { "name": "logs",                      "mode": "append" },
              { "name": "cache" },
              { "name": "Not A Slot",                "mode": "read" },
              { "suggest": "Music",                  "mode": "read" }
            ]"#,
        )
        .unwrap();
        let (mounts, dropped) = mounts_from_legacy_mounts(Some(&declared));

        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[0].name, "music");
        assert_eq!(mounts[0].mode, AccessMode::Read);
        assert_eq!(mounts[0].suggest.as_deref(), Some("Music"));
        assert_eq!(mounts[0].why.as_deref(), Some("to play your library"));
        assert_eq!(mounts[1].mode, AccessMode::Write);
        assert!(mounts[1].suggest.is_none() && mounts[1].why.is_none());

        // ⛔ Four drops, each naming whose problem it is — and NONE of them
        // produced a mount with a mode nobody declared.
        assert_eq!(dropped.len(), 4);
        assert_eq!(dropped[0].why, RequestError::BadMode("append".into()));
        assert_eq!(dropped[1].why, RequestError::MissingField("mode"));
        assert_eq!(dropped[2].why, RequestError::BadSlotName("Not A Slot".into()));
        assert_eq!(dropped[3].why, RequestError::MissingField("name"));
        assert!(dropped.iter().all(|d| d.kind == RequestKind::Mount));
        assert!(!mounts.iter().any(|m| m.name == "logs" || m.name == "cache"));

        // No declaration is no mounts — every app in the corpus today.
        assert_eq!(mounts_from_legacy_mounts(None).0.len(), 0);
        assert_eq!(mounts_from_legacy_mounts(Some(&serde_json::Value::Null)).1.len(), 0);
    }

    /// One mode vocabulary for mounts and handles (§8). The gate is that the
    /// same parser serves both, so a third spelling cannot appear in one.
    #[test]
    fn mounts_and_handles_share_one_mode_vocabulary() {
        assert_eq!(AccessMode::parse("read"), Some(AccessMode::Read));
        assert_eq!(AccessMode::parse("write"), Some(AccessMode::Write));
        for word in ["edit", "view", "rw", "Read", "WRITE", ""] {
            assert_eq!(AccessMode::parse(word), None, "{word} is not the vocabulary");
        }
        assert!(!AccessMode::Read.may_write());
        assert!(AccessMode::Write.may_write());
    }

    /// §6.3: *a host builds Open with from `opens`, and the app's own picker
    /// accepts from the same list* — one declaration, both directions.
    #[test]
    fn open_with_and_the_apps_own_picker_read_one_list() {
        let r = AppRequests {
            opens: vec![
                Open {
                    media: Some("image/png".into()),
                    ext: vec!["png".into()],
                    mode: AccessMode::Read,
                },
                Open {
                    media: Some("image/png".into()),
                    ext: vec!["PNG".into()],
                    mode: AccessMode::Write,
                },
            ],
            ..AppRequests::NOTHING
        };
        let both = r.opens_for_media("image/png");
        assert_eq!(both.len(), 2, "two declarations of one media type are two entries");
        assert!(both.iter().any(|h| h.mode.may_write()));
        assert!(r.opens_for_media("image/jpeg").is_empty());
        // ⚠ Extensions are carried as written — not lowercased, not stripped.
        assert_eq!(both[1].ext, ["PNG"]);
    }
}
