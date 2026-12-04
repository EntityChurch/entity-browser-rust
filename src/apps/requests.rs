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
//! | `x-assets: [names]` | ⛔ `datasets` (§2.3) — **not this increment** |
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
//! named in its own arm. ⛔ `datasets` is **false**: §2.3's `dataset` /
//! `app/application/dataset-index` are unbuilt, and the mechanism that would
//! back it (`x-assets` → [`crate::apps::assets`]) is what §8 renames *into* it.
//! That predicate is the writer flip's remaining blocker, in code rather than
//! in a handoff.

use crate::app_reach::Reach;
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
    Stream,
    /// A word this build has never heard of. **Not provided**, and not a reason
    /// to refuse anything.
    Other(String),
}

impl Service {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Datasets => "datasets",
            Self::Files => "files",
            Self::Workspace => "workspace",
            Self::Stream => "stream",
            Self::Other(s) => s,
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "datasets" => Self::Datasets,
            "files" => Self::Files,
            "workspace" => Self::Workspace,
            "stream" => Self::Stream,
            other => Self::Other(other.to_string()),
        }
    }

    /// Is the word in §6.1's table at all? **Not the same question as
    /// [`Self::provided_by_this_host`]**, and conflating them is how a host ends
    /// up reporting *"this app asked for something that does not exist"* about a
    /// service the convention specifies and the host simply has not built.
    pub fn is_specified(&self) -> bool {
        !matches!(self, Self::Other(_))
    }

    /// ⛔ **Can *this* host provide it today — the writer flip's blocker, as a
    /// predicate.** Each arm names the mechanism, so this answer moves when the
    /// code moves and not when somebody remembers to edit a document.
    pub fn provided_by_this_host(&self) -> bool {
        match self {
            // ⛔ §2.3's `dataset` + `app/application/dataset-index` are not
            // built. The mechanism that would back this is `x-assets`
            // (`crate::apps::assets`), which §8 renames INTO `datasets` — so
            // the honest answer until that rename ships is no.
            Self::Datasets => false,
            // `crate::app_files` — the `x-files` contract, built and measured.
            Self::Files => true,
            // `crate::apps::workspace` — built. ⚠ In-tree, where R17 says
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

/// §6.3's `handle` — a media type the app can open, and whether it may write
/// that one file back.
///
/// **A host builds *Open with* from handles**, and the app's own picker accepts
/// from the same list — one declaration, both directions, which is why `B-57`'s
/// association table has exactly one input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handle {
    pub media: String,
    /// Optional file extensions, as the release wrote them. ⚠ Not normalized
    /// here: a host that lowercases or strips a leading `.` is editing a
    /// publisher's declaration, and the comparison belongs at the association
    /// table where both sides are in hand.
    pub ext: Vec<String>,
    /// `write` lets the app write back to **that file only, for that use**
    /// (R5's second exception). It is not a standing grant over anything.
    pub mode: AccessMode,
}

/// §2.1's `app-id` regexp is also §6.2's `slot-name` — one predicate, so the
/// two cannot drift apart.
pub fn is_slot_name(s: &str) -> bool {
    crate::apps::release::is_app_id(s)
}

// ---------------------------------------------------------------------------
// The drop reasons
// ---------------------------------------------------------------------------

/// Which list a dropped request came out of, so a disclosure surface can say
/// *which* ask it could not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Service,
    Mount,
    Handle,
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppRequests {
    pub services: Vec<Service>,
    pub mounts: Vec<Mount>,
    pub handles: Vec<Handle>,
    /// §7, decoded by [`crate::app_reach`] — the same type the person's grant
    /// takes, because *"reach may be granted in part"* makes declaration and
    /// grant one shape.
    pub reach: Reach,
    /// Requests dropped on the way in, with the reason. Never encoded.
    pub dropped: Vec<DroppedRequest>,
}

impl AppRequests {
    /// What an absent `requests` means: nothing asked for, nothing provided.
    pub const NOTHING: Self = Self {
        services: Vec::new(),
        mounts: Vec::new(),
        handles: Vec::new(),
        reach: Reach::DENY,
        dropped: Vec::new(),
    };

    /// Did the release ask for anything at all? The predicate a disclosure
    /// surface needs before it decides whether to say anything (`B-58`).
    pub fn is_nothing(&self) -> bool {
        self.services.is_empty()
            && self.mounts.is_empty()
            && self.handles.is_empty()
            && self.reach.is_offline()
            && !self.reach.links
    }

    /// ⛔ **R5's first gate: did the release DECLARE this service.** Not *may
    /// it have it* — that is the adoption record's `granted` (§2.5), and a
    /// caller that treats this as the answer has inverted R5.
    pub fn declares(&self, service: &Service) -> bool {
        self.services.contains(service)
    }

    /// The mount for a slot name, if the release declared one.
    pub fn mount(&self, slot: &str) -> Option<&Mount> {
        self.mounts.iter().find(|m| m.name == slot)
    }

    /// Every handle that claims a media type, in declaration order — the input
    /// to *Open with* (§6.3).
    pub fn handles_for_media(&self, media: &str) -> Vec<&Handle> {
        self.handles.iter().filter(|h| h.media == media).collect()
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

        if let Some(arr) = get("services").and_then(|v| v.as_array()) {
            for item in arr {
                match item.as_text() {
                    Some(s) => {
                        let svc = Service::parse(s);
                        // A list that names one service twice asks for it once.
                        if !out.services.contains(&svc) {
                            out.services.push(svc);
                        }
                    }
                    None => out.dropped.push(DroppedRequest {
                        kind: RequestKind::Service,
                        named: None,
                        why: RequestError::NotText,
                    }),
                }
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
        if let Some(arr) = get("handles").and_then(|v| v.as_array()) {
            for item in arr {
                match decode_handle(item) {
                    Ok(h) => out.handles.push(h),
                    Err(d) => out.dropped.push(d),
                }
            }
        }
        if let Some(r) = get("reach").and_then(crate::app_reach::decode) {
            out.reach = r;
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
    pub fn encode(&self) -> Option<Value> {
        if self.is_nothing() {
            return None;
        }
        let mut f = Vec::new();
        if !self.services.is_empty() {
            f.push((
                Value::Text("services".into()),
                Value::Array(self.services.iter().map(|s| entity_ecf::text(s.as_str())).collect()),
            ));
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
        if !self.handles.is_empty() {
            f.push((
                Value::Text("handles".into()),
                Value::Array(
                    self.handles
                        .iter()
                        .map(|h| {
                            let mut hf =
                                vec![(Value::Text("media".into()), entity_ecf::text(&h.media))];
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
        if !self.reach.is_offline() || self.reach.links {
            f.push((Value::Text("reach".into()), crate::app_reach::encode(&self.reach)));
        }
        Some(Value::Map(f))
    }

    /// ⏳ **The deployed catalog entry's declarations, mapped onto §6** — the
    /// one place §8's table is executable, and the input the writer flip needs.
    ///
    /// ⛔ **`assets` is the named gap.** §8 sends `x-assets` to `datasets`
    /// (§2.3), which is out of phase 1, so an app with asset bundles loses them
    /// across this mapping. [`LegacyGap`] is what the caller gets told, because
    /// a mint that silently dropped them would publish an app that cannot read
    /// its own data.
    ///
    /// ⚠ **`requires` is NOT here.** It is a release field of its own (§2.1),
    /// not a request — `eval`/`wasm`/`worker` are capabilities of the runner,
    /// and §5.1 vs §6 is the distinction `app_reach`'s module doc argues.
    /// `AppRelease::requires_words` carries it.
    ///
    /// The destructure below is **exhaustive on purpose**: adding a field to
    /// [`crate::apps::format::AppEntry`] is a compile error here until someone
    /// decides where §8 sends it. `AP44` — *if the rule needs the word "every",
    /// the structure has to enforce it.*
    pub fn from_legacy_entry(entry: &crate::apps::format::AppEntry) -> (Self, Vec<LegacyGap>) {
        let crate::apps::format::AppEntry {
            // Presentation and identity: §2.1 release fields, not requests.
            id: _,
            name: _,
            description: _,
            category: _,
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
            reach,
            assets,
        } = entry;

        let mut services = Vec::new();
        if *files {
            services.push(Service::Files);
        }
        if *workspace {
            services.push(Service::Workspace);
        }
        let mut gaps = Vec::new();
        if !assets.is_empty() {
            gaps.push(LegacyGap::AssetBundles(assets.clone()));
        }
        (
            Self {
                services,
                // `x-opens` / `x-mounts` are not on the deployed entry at all —
                // nothing in this repo has ever read them (`B-57`). They come
                // from the source manifest at ingest, not from here.
                mounts: Vec::new(),
                handles: Vec::new(),
                reach: reach.clone(),
                dropped: Vec::new(),
            },
            gaps,
        )
    }
}

/// ⏳ **`x-opens` → §6.3's handles, read off the SOURCE manifest** — `B-57`'s
/// declaration half, and the second place §8's table is executable.
///
/// **Why here and not in [`crate::apps::ingest`]**, where `parse_reach` and
/// `parse_bundle_names` live: nothing in this repo has ever read `x-opens`, so
/// there is no field for it on the deployed [`crate::apps::format::AppEntry`]
/// and adding one would grow a format that is dated for deletion
/// ([`crate::apps::catalog::DUAL_READ_UNTIL`]). The declaration goes straight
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
/// ⛔⛔ **The second entry does not map, and that is a finding, not a bug
/// here.** §6.3's `handle` makes `media` **required** and `ext` optional; the
/// deployed key is the exact inverse — `ext` is always there and `media` is
/// optional. An extension-only declaration therefore has no §6.3 spelling, and
/// **we do not invent one**: `m3u` has two plausible media types and picking
/// either edits a publisher's declaration. It is dropped, named, and routed
/// (1 of 1 declarers, 1 of its 3 entries).
///
/// `as: view/edit` → [`AccessMode`], which is §8's own mapping (*"one mode
/// vocabulary for handles and mounts"*).
pub fn handles_from_legacy_opens(
    v: Option<&serde_json::Value>,
) -> (Vec<Handle>, Vec<DroppedRequest>) {
    let mut handles = Vec::new();
    let mut dropped = Vec::new();
    let Some(items) = v.and_then(|v| v.as_array()) else {
        return (handles, dropped);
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
        let drop = |why| DroppedRequest { kind: RequestKind::Handle, named: named.clone(), why };

        let Some(media) = item.get("media").and_then(|m| m.as_str()) else {
            dropped.push(drop(RequestError::MissingField("media")));
            continue;
        };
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
        handles.push(Handle { media: media.to_string(), ext, mode });
    }
    (handles, dropped)
}

/// A declaration the deployed shape carries that §6 has nowhere to put **yet**.
/// Returned rather than logged so a mint can refuse rather than publish an app
/// that has lost something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyGap {
    /// ⛔ `x-assets` → `datasets` (§2.3), not built. The bundle names are
    /// carried so the refusal can say which app and which bundles.
    AssetBundles(Vec<String>),
}

impl std::fmt::Display for LegacyGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AssetBundles(names) => write!(
                f,
                "declares {} asset bundle(s) ({}) and §8 sends x-assets to datasets (§2.3), which \
                 this host does not build yet — minting this release would publish an app that \
                 cannot read its own data",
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotRef {
    pub slot: String,
    /// The path segments, each already checked. Never empty, never `.`, `..`
    /// or empty.
    pub segments: Vec<String>,
}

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

fn decode_handle(item: &ciborium::Value) -> Result<Handle, DroppedRequest> {
    let drop = |named: Option<String>, why: RequestError| DroppedRequest {
        kind: RequestKind::Handle,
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

    let media = text("media").ok_or_else(|| drop(None, RequestError::MissingField("media")))?;
    let raw_mode =
        text("mode").ok_or_else(|| drop(Some(media.clone()), RequestError::MissingField("mode")))?;
    let mode = AccessMode::parse(&raw_mode)
        .ok_or_else(|| drop(Some(media.clone()), RequestError::BadMode(raw_mode)))?;
    let ext = get("ext")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_text().map(str::to_string)).collect())
        .unwrap_or_default();
    Ok(Handle { media, ext, mode })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_reach::{Origins, Requires};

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

        // In `requests.services`: read, held, and not provided. Nothing refuses.
        let r = AppRequests::decode(&cbor(map(vec![(
            "services",
            entity_ecf::Value::Array(vec![entity_ecf::text(WORD), entity_ecf::text("files")]),
        )])));
        assert!(r.dropped.is_empty(), "an unknown service is not a drop: {r:?}");
        assert_eq!(r.services.len(), 2);
        assert_eq!(r.services[0], Service::Other(WORD.into()));
        assert!(!r.services[0].is_specified());
        assert!(!r.services[0].provided_by_this_host(), "unknown ⇒ not provided");
        // …and the known one beside it is unaffected.
        assert!(r.declares(&Service::Files));
        assert!(Service::Files.provided_by_this_host());
    }

    /// ⛔ The writer flip's blocker, as the predicate rather than as a memory:
    /// `datasets` is specified vocabulary this host cannot provide, because
    /// §2.3 is unbuilt. The two questions must not collapse into one.
    #[test]
    fn datasets_is_specified_and_not_provided_and_those_are_different_questions() {
        assert!(Service::Datasets.is_specified());
        assert!(!Service::Datasets.provided_by_this_host(), "§2.3 is not built — say so");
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
            services: vec![Service::Files, Service::Workspace],
            mounts: vec![
                Mount {
                    name: "music".into(),
                    mode: AccessMode::Read,
                    suggest: Some("Music".into()),
                    why: Some("to play your library".into()),
                },
                Mount { name: "out-dir".into(), mode: AccessMode::Write, suggest: None, why: None },
            ],
            handles: vec![Handle {
                media: "image/png".into(),
                ext: vec!["png".into()],
                mode: AccessMode::Write,
            }],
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
                "handles",
                entity_ecf::Value::Array(vec![
                    map(vec![
                        ("media", entity_ecf::text("text/plain")),
                        ("mode", entity_ecf::text("write")),
                    ]),
                    map(vec![("media", entity_ecf::text("text/csv"))]),
                ]),
            ),
        ]);
        let r = AppRequests::decode(&cbor(v));

        assert_eq!(r.mounts.len(), 1, "the good mount survives the four bad ones: {r:?}");
        assert_eq!(r.mounts[0].name, "music");
        assert!(r.mount("docs").is_none(), "a mount we could not read is not a mount");

        assert_eq!(r.handles.len(), 1);
        assert_eq!(r.handles[0].media, "text/plain");

        assert_eq!(r.dropped.len(), 5);
        assert_eq!(r.dropped[0].why, RequestError::BadMode("append".into()));
        assert_eq!(r.dropped[0].named.as_deref(), Some("docs"));
        assert!(matches!(r.dropped[1].why, RequestError::BadSlotName(_)));
        assert_eq!(r.dropped[2].why, RequestError::MissingField("mode"));
        assert_eq!(r.dropped[3].why, RequestError::NotAMap);
        assert_eq!(r.dropped[4].kind, RequestKind::Handle);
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
        use crate::apps::format::AppEntry;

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
        assert_eq!(req.services, [Service::Files, Service::Workspace]);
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
    /// a shape we imagined for it. The third entry is the finding: `media` is
    /// required by §6.3 and optional in the deployed key, so an
    /// extension-only declaration is dropped rather than given an invented
    /// media type.
    #[test]
    fn the_only_x_opens_in_the_corpus_maps_except_for_its_extension_only_entry() {
        let declared: serde_json::Value = serde_json::from_str(
            r#"[
              { "ext": ["mp3","m4a","flac"], "media": "audio/*", "as": "view" },
              { "ext": ["mp4","webm"],       "media": "video/*", "as": "view" },
              { "ext": ["m3u","m3u8"],                           "as": "view" }
            ]"#,
        )
        .unwrap();
        let (handles, dropped) = handles_from_legacy_opens(Some(&declared));

        assert_eq!(handles.len(), 2);
        assert_eq!(handles[0].media, "audio/*");
        assert_eq!(handles[0].ext, ["mp3", "m4a", "flac"]);
        assert_eq!(handles[0].mode, AccessMode::Read, "as: view is read, never write");
        assert_eq!(handles[1].media, "video/*");

        // ⛔ The one that does not map, named by its extensions so a publisher
        // can find the entry.
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].why, RequestError::MissingField("media"));
        assert_eq!(dropped[0].named.as_deref(), Some("m3u,m3u8"));
        assert_eq!(dropped[0].kind, RequestKind::Handle);

        // `as: edit` is the write half of the same vocabulary, and an `as` we
        // do not know is a drop rather than a guess.
        let other: serde_json::Value = serde_json::from_str(
            r#"[{ "media": "text/plain", "as": "edit" },
                { "media": "text/csv",   "as": "append" },
                { "media": "text/html" }]"#,
        )
        .unwrap();
        let (h, d) = handles_from_legacy_opens(Some(&other));
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].mode, AccessMode::Write);
        assert_eq!(d[0].why, RequestError::BadMode("append".into()));
        assert_eq!(d[1].why, RequestError::MissingField("as"));

        // An app with no `x-opens` declares no handles, which is every other
        // app in the corpus.
        assert_eq!(handles_from_legacy_opens(None).0.len(), 0);
        assert_eq!(handles_from_legacy_opens(Some(&serde_json::Value::Null)).1.len(), 0);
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

    /// §6.3: *a host builds Open with from handles, and the app's own picker
    /// accepts from the same list* — one declaration, both directions.
    #[test]
    fn open_with_and_the_apps_own_picker_read_one_list() {
        let r = AppRequests {
            handles: vec![
                Handle {
                    media: "image/png".into(),
                    ext: vec!["png".into()],
                    mode: AccessMode::Read,
                },
                Handle {
                    media: "image/png".into(),
                    ext: vec!["PNG".into()],
                    mode: AccessMode::Write,
                },
            ],
            ..AppRequests::NOTHING
        };
        let both = r.handles_for_media("image/png");
        assert_eq!(both.len(), 2, "two declarations of one media type are two handles");
        assert!(both.iter().any(|h| h.mode.may_write()));
        assert!(r.handles_for_media("image/jpeg").is_empty());
        // ⚠ Extensions are carried as written — not lowercased, not stripped.
        assert_eq!(both[1].ext, ["PNG"]);
    }
}
