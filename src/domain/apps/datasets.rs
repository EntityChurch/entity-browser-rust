//! `dataset` and `app/application/dataset-index` — the data an app ships
//! *beside* its code (`PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 **§2.3**,
//! **R9**).
//!
//! `B-62` increment 5. ⭐ **An adapter over a working subsystem, not a new
//! one**, and the distinction is `AP74`'s refinement — earned here, by writing
//! the gap down wrong. [`crate::domain::apps::assets`] has served app data since
//! September: five apps in the corpus read bundled datasets through it
//! (`alpine`, `kolibri`, `tinycore` — the VMs, whose guest images *are* asset
//! bundles — plus `eterm` and `world-radio`), the serving half is
//! `dom::app_assets`, and it has a currency trigger. What was missing is §2.3's
//! **vocabulary**, which is what this module is.
//!
//! ## ⭐ The index stops being a pointer, and the currency check goes with it
//!
//! This is the one thing the rename changes that is not a rename, and it is a
//! deletion rather than an addition:
//!
//! | | `x-assets` (deployed) | §2.3 `datasets` |
//! |---|---|---|
//! | the index is named by | a **tree path** — `/{peer}/apps/{set}/assets/{id}/{bundle}` | a **content hash**, carried in the release |
//! | so it is | the bundle's one **mutable pointer** | immutable — the release is (R2) |
//! | currency (D24) | ⭐ **yes**: `ForeignArtifact::AppAssetIndex`, one check per bundle per launch | ⛔ **none at all** — there is no trigger to write |
//! | how a republish reaches a reader | the publisher moves the pointer | the publisher mints a **new release** |
//!
//! ⛔ **So a dataset index gets no `ForeignArtifact` variant**, for the reason
//! [`crate::domain::apps::foreign`] gives about a release: a currency check on an
//! immutable artifact is not merely wasted, *it teaches the next reader that the
//! path is mutable.* It is fetched by hash (`foreign_cache::ensure_content`'s
//! road) and checked against the hash the release named, which is APP-3's
//! comparison one entity over.
//!
//! ⭐ **And a property `dom::app_assets` implements as policy becomes
//! structural.** That module holds an app's requests until one currency check
//! settles, so *"a session reads **one** index, fixed at mount"* — because
//! answering an app's first key from the old index and the rest from the new one
//! hands a running program an inconsistent bundle. Under §2.3 the index cannot
//! change while the release is the release, so the property costs nothing and
//! cannot be lost by a later edit to that state machine.
//!
//! ## ⚠ A dataset name is NARROWER than a bundle name — measured
//!
//! §2.3's `dataset-name` is `[a-z0-9]+(-[a-z0-9]+)*` (§2.1's `app-id` regexp);
//! [`crate::domain::apps::assets::valid_bundle_name`] also allows `.` and `_`. So the
//! conversion is **total for today's corpus and partial in principle**: all
//! **13** bundle names across the 5 declaring apps are valid dataset names
//! (measured against `entity-apps` `d263c2f9`, and gated by
//! [`every_deployed_bundle_name_is_a_dataset_name`](tests)), and
//! [`dataset_for_bundle`] **refuses** one that is not rather than rewriting it.
//! `AP74`'s per-diff question, one level below the key: the key maps, and a
//! *value* still might not.
//!
//! ## ⛔ Two key rules, and the index decodes under §2.3's
//!
//! §2.3's `key` rule is *"`/`-separated; no empty, `.` or `..` segment; no
//! leading `/`"*. [`crate::domain::apps::assets::valid_key`] is **stricter** — it also
//! refuses a backslash, a control character, and anything over
//! [`MAX_SERVED_KEY_BYTES`]. Decoding a publisher's index under the strict rule
//! would refuse **the whole dataset** over one odd key (this module is
//! all-or-nothing, for `assets`' reason: a short index answers *"not found"* for
//! a key the publisher shipped, which is a wrong answer on the path that looks
//! like success). So:
//!
//! - **decode** under [`valid_dataset_key`] — §2.3's rule exactly;
//! - **refuse per request**, at the serving edge, for a key this host will not
//!   serve.
//!
//! One odd key then costs that key, never the dataset. Gated by
//! [`the_index_decodes_under_2_3s_key_rule_and_serving_is_where_ours_narrows`](tests).
//!
//! ## What this module does NOT decide
//!
//! - ⛔ **Nothing is wired to the player.** A release's `datasets` reaches
//!   `dom::app_assets` only once the launcher reads a release at all, which is
//!   the writer flip's own work and the first thing in this arc a browser can
//!   see. [`BundleBinding`] is the pure half of that wiring, so the flip binds
//!   rather than decides.
//! - ⛔ **`raw_bytes` is never derived.** The host knows the bytes it stores; it
//!   cannot know what an app unpacks them to (a `.tar.gz` package, a disk image
//!   in a compressed format). §7's rule is *declared, never derived*, so a
//!   dataset we mint carries `bytes` and **omits** `raw_bytes` — rather than
//!   repeating `bytes` into it, which would understate the decision §2.3 says
//!   `raw_bytes` exists for a person to make.
//! - ⛔ **`B-60` / `A-99` are not decided here** — blobs are staged with
//!   whatever [`crate::domain::apps::assets::stage_bytes`] already uses.

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeSet;

#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use entity_ecf::bytes as ecf_bytes;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use entity_ecf::{integer, text, to_ecf, Value};
use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::apps::assets::{AssetEntry, AssetIndex};

/// The index entity type (§2.3). ⚠ Not `app/app-asset-index`, which is the
/// deployed one [`crate::domain::apps::assets`] reads and keeps reading until
/// [`crate::domain::apps::catalog::DUAL_READ_UNTIL`].
pub const DATASET_INDEX_TYPE: &str = "app/application/dataset-index";

/// The longest key **this host serves**, re-exported from the deployed
/// contract so the two cannot drift. §2.3 bounds no key; this is a host
/// resource bound and it belongs at the serving edge (module doc).
#[cfg(test)]
pub const MAX_SERVED_KEY_BYTES: usize = crate::domain::apps::assets::MAX_KEY_BYTES;

// ---------------------------------------------------------------------------
// Names and keys
// ---------------------------------------------------------------------------

/// §2.3's `dataset-name` — `[a-z0-9]+(-[a-z0-9]+)*`.
///
/// **The same regexp as §2.1's `app-id`, so it is the same predicate**
/// ([`crate::domain::apps::release::is_app_id`]) rather than a second spelling of one
/// rule. ⚠ Narrower than [`crate::domain::apps::assets::valid_bundle_name`] — see the
/// module doc.
pub fn valid_dataset_name(name: &str) -> bool {
    crate::domain::apps::release::is_app_id(name)
}

/// §2.3's `key`: `/`-separated, no empty / `.` / `..` segment, no leading `/`.
///
/// ⚠ **Exactly the convention's rule and no more** — the module doc says why
/// this is not [`crate::domain::apps::assets::valid_key`]. The empty string fails on
/// the empty-segment clause, so it needs no case of its own.
pub fn valid_dataset_key(key: &str) -> bool {
    !key.starts_with('/') && key.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

// ---------------------------------------------------------------------------
// §2.3's `dataset`, on the release
// ---------------------------------------------------------------------------

/// Who supplies a dataset's bytes (§2.3). **A closed set, and the CDDL has no
/// `tstr` escape here** — unlike `payload-kind` and `requirement`, which both
/// carry one for future values. So an unknown word is non-conformant input, not
/// a later draft, and [`Dataset::decode`] refuses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Supplier {
    /// The publisher ships it, and `index` names it (R9).
    Publisher,
    /// A source the person points the app at. No `index` (R9).
    Source,
    /// The person's own data. No `index` (R9).
    Person,
}

impl Supplier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Publisher => "publisher",
            Self::Source => "source",
            Self::Person => "person",
        }
    }

    /// ⚠ `None` for anything else — never a default. Guessing `person` would
    /// invent the one supplier whose data a host must not fabricate; guessing
    /// `publisher` would make R9 demand an `index` the release never carried.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "publisher" => Some(Self::Publisher),
            "source" => Some(Self::Source),
            "person" => Some(Self::Person),
            _ => None,
        }
    }
}

/// One dataset declared on a release (§2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dataset {
    pub name: String,
    pub supplier: Supplier,
    /// **REQUIRED for `publisher` and ABSENT otherwise** (R9), checked at
    /// decode in both directions.
    pub index: Option<Hash>,
    /// Total stored size, so a host can show weight before the pull.
    pub bytes: Option<u64>,
    /// Total size once the app has decoded it, where that differs. ⛔ Never
    /// derived by us — see the module doc.
    pub raw_bytes: Option<u64>,
    /// Opaque to the host; lets a source's or a person's data be matched.
    pub format: Option<String>,
}

/// Why a dataset declaration was refused. **Every variant is a publisher
/// error**, and R9 is explicit that a reader refuses the release over it — so
/// these travel up as a [`crate::domain::apps::release::ReleaseError`].
///
/// ⛔ **This is the opposite fail direction from §6's `requests`**, which drops
/// an entry it cannot read and lets the app run with less. The asymmetry is the
/// convention's and it is deliberate: a dropped *request* costs a capability the
/// person was never asked to grant, while a dropped *dataset* costs the app its
/// own data and surfaces later as `not-found` for a key the publisher shipped —
/// a wrong answer that looks like success, pointing at the app instead of at the
/// release that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatasetError {
    /// Not a CBOR map, or a required field has the wrong type.
    Malformed(String),
    MissingField(&'static str),
    /// Not §2.3's `dataset-name`.
    BadName(String),
    /// A `supplier` outside the closed set (see [`Supplier`]).
    UnknownSupplier(String),
    /// ⛔ **R9, first half.** `supplier: "publisher"` and no `index`.
    PublisherWithoutIndex(String),
    /// ⛔ **R9, second half.** A non-publisher dataset carrying an `index`.
    IndexWithoutPublisher { name: String, supplier: &'static str },
    /// The adapter's refusal: a deployed bundle name that §2.3 cannot spell
    /// (module doc). Not rewritten — a renamed dataset is a different dataset.
    #[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
    BundleNameIsNotADatasetName(String),
}

impl std::fmt::Display for DatasetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(m) => write!(f, "dataset is malformed: {m}"),
            Self::MissingField(k) => write!(f, "dataset has no {k}"),
            Self::BadName(n) => write!(f, "dataset name {n:?} is not a dataset-name"),
            Self::UnknownSupplier(s) => write!(
                f,
                "dataset supplier {s:?} is not one of publisher/source/person (§2.3 names no \
                 others, and a guess would either invent the person's data or demand an index)"
            ),
            Self::PublisherWithoutIndex(n) => write!(
                f,
                "dataset {n:?} is supplied by the publisher and carries no index (R9)"
            ),
            Self::IndexWithoutPublisher { name, supplier } => write!(
                f,
                "dataset {name:?} is supplied by the {supplier} and carries an index (R9) — the \
                 bytes are chosen when the app is adopted, not published with it"
            ),
            Self::BundleNameIsNotADatasetName(n) => write!(
                f,
                "asset bundle {n:?} cannot be a §2.3 dataset-name ([a-z0-9]+(-[a-z0-9]+)*), and \
                 renaming it would publish a different dataset than the app asks for"
            ),
        }
    }
}

/// Where a dataset's bytes come from **right now** — the question a host asks
/// before it serves a key.
///
/// Three-valued rather than `Option<Hash>` because *"the publisher ships it"*
/// and *"the person has not chosen it yet"* are different facts about a
/// perfectly valid release, and §2.3 says the second one is **not an error**:
/// *"a non-publisher dataset that is missing when it is used is not an error."*
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Supply {
    /// The publisher's index, named by the release (R9).
    FromPublisher(Hash),
    /// Supplied by the person or by a source, and nothing is bound yet. The
    /// binding is the adoption record's `datasets` (§2.5), which is not built.
    NotSupplied { supplier: Supplier },
}

impl Dataset {
    /// R9 in one question, so no caller re-derives it from `index.is_some()`.
    pub fn supply(&self) -> Supply {
        match (self.supplier, self.index) {
            (Supplier::Publisher, Some(h)) => Supply::FromPublisher(h),
            // R9 makes the other three combinations unreachable through
            // `decode`; a struct built by hand gets the honest answer rather
            // than an assertion.
            (supplier, _) => Supply::NotSupplied { supplier },
        }
    }

    /// Read one `dataset` out of a release's `datasets` array.
    pub fn decode(v: &ciborium::Value) -> Result<Self, DatasetError> {
        let map = v
            .as_map()
            .ok_or_else(|| DatasetError::Malformed("a dataset is not a map".into()))?;
        let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);
        let text_at = |k: &str| get(k).and_then(|v| v.as_text()).map(str::to_string);
        let uint_at = |k: &str| {
            get(k)
                .and_then(|v| v.as_integer())
                .and_then(|i| u64::try_from(i128::from(i)).ok())
        };

        let name = text_at("name").ok_or(DatasetError::MissingField("name"))?;
        if !valid_dataset_name(&name) {
            return Err(DatasetError::BadName(name));
        }
        let supplier_word = text_at("supplier").ok_or(DatasetError::MissingField("supplier"))?;
        let supplier =
            Supplier::parse(&supplier_word).ok_or(DatasetError::UnknownSupplier(supplier_word))?;
        let index = match get("index") {
            None => None,
            Some(v) => Some(
                v.as_bytes()
                    .and_then(|b| Hash::from_bytes(b).ok())
                    .ok_or_else(|| {
                        DatasetError::Malformed(format!(
                            "dataset {name:?} has an index that is not a content hash"
                        ))
                    })?,
            ),
        };
        // ⛔ R9, both halves, and a reader refuses the release over either.
        match (supplier, index) {
            (Supplier::Publisher, None) => {
                return Err(DatasetError::PublisherWithoutIndex(name))
            }
            (s @ (Supplier::Source | Supplier::Person), Some(_)) => {
                return Err(DatasetError::IndexWithoutPublisher { name, supplier: s.as_str() })
            }
            _ => {}
        }
        Ok(Self {
            name,
            supplier,
            index,
            bytes: uint_at("bytes"),
            raw_bytes: uint_at("raw_bytes"),
            format: text_at("format"),
        })
    }

    /// Encode a dataset **we mint**, in the CDDL's key order.
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn encode(&self) -> Value {
        let mut f = vec![
            (text("name"), text(&self.name)),
            (text("supplier"), text(self.supplier.as_str())),
        ];
        if let Some(h) = &self.index {
            f.push((text("index"), ecf_bytes(h.to_bytes())));
        }
        for (k, n) in [("bytes", self.bytes), ("raw_bytes", self.raw_bytes)] {
            if let Some(n) = n {
                f.push((text(k), integer(n as i64)));
            }
        }
        if let Some(fmt) = &self.format {
            f.push((text("format"), text(fmt)));
        }
        Value::Map(f)
    }
}

// ---------------------------------------------------------------------------
// §2.3's `dataset-index`
// ---------------------------------------------------------------------------

/// One key's row: what it costs, what it unpacks to, and the blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    pub bytes: u64,
    pub raw_bytes: Option<u64>,
    pub blob: Hash,
}

impl IndexEntry {
    /// The deployed entry shape, so **the serving decisions are reused and not
    /// reimplemented**: [`crate::domain::apps::assets::missing_content`] and
    /// [`crate::domain::apps::assets::resolve_entry`] — which is where the length check
    /// that catches a publisher's corrupt blob lives — work unchanged on a
    /// §2.3 index. (`R13`'s move in increment 4a, one plane over.)
    ///
    /// ⚠ `raw_bytes` is dropped, and that is correct: `resolve_entry` checks the
    /// bytes it reassembled against the bytes the index claims are **stored**.
    pub fn as_asset_entry(&self) -> AssetEntry {
        AssetEntry { size: self.bytes, blob: self.blob }
    }
}

/// Why an index entity could not be read. Separate from
/// [`crate::domain::apps::assets::IndexError`] because the message names the type it
/// expected, and one shared variant would name the wrong one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    WrongType(String),
    Malformed(String),
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongType(t) => write!(f, "expected {DATASET_INDEX_TYPE}, found {t}"),
            Self::Malformed(why) => write!(f, "dataset index does not decode: {why}"),
        }
    }
}

/// One page of a dataset's index (§2.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DatasetIndex {
    /// Entries in the **whole** index, across every page — a publisher's claim,
    /// carried for *"weight before the pull"*. ⛔ Never a reason to stop
    /// reading: [`Self::entries`] is what this page has, and a page walk ends on
    /// an absent [`Self::next`], never on a count.
    pub keys: Option<u64>,
    pub entries: BTreeMap<String, IndexEntry>,
    /// The next page, when one index would exceed a frame (§2.7).
    pub next: Option<Hash>,
}

/// Looking a key up in one page — **three outcomes, not two.**
///
/// ⛔ A caller that folded `OnAnotherPage` into `Absent` would answer *"the
/// publisher does not ship this"* about a key on page 2. That is the same
/// wrong-answer-that-looks-like-success this module refuses a short index over.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))] // read by tests only
pub enum KeyLookup {
    Found(IndexEntry),
    /// Not on this page, and the chain continues here.
    OnAnotherPage(Hash),
    /// Not on this page, and there is no next page: the dataset does not carry
    /// it.
    Absent,
}

impl DatasetIndex {
    /// Total stored bytes on **this page** — what mirroring it costs.
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn page_bytes(&self) -> u64 {
        self.entries.values().map(|e| e.bytes).sum()
    }

    /// Every distinct blob this page names. Several keys may share one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn blobs(&self) -> BTreeSet<Hash> {
        self.entries.values().map(|e| e.blob).collect()
    }

    #[cfg(test)]
    pub fn find(&self, key: &str) -> KeyLookup {
        match self.entries.get(key) {
            Some(e) => KeyLookup::Found(*e),
            None => match self.next {
                Some(h) => KeyLookup::OnAnotherPage(h),
                None => KeyLookup::Absent,
            },
        }
    }

    /// This index as the deployed [`AssetIndex`], so the serving path needs no
    /// second implementation — ⛔ **and `None` when the index is chained.**
    ///
    /// A one-page view of a chained index serves every key on page 1 and
    /// answers *"not found"* for the rest. That is why this returns an option
    /// rather than a lossy conversion: a caller that cannot walk the chain must
    /// not be able to half-serve it by accident.
    pub fn single_page_as_asset_index(&self) -> Option<AssetIndex> {
        self.next.is_none().then(|| AssetIndex {
            entries: self
                .entries
                .iter()
                .map(|(k, e)| (k.clone(), e.as_asset_entry()))
                .collect(),
        })
    }

    /// ⭐ **The adapter.** Our deployed asset index, as §2.3's.
    ///
    /// `size` → `bytes`; `blob` → `blob`; `keys` is this page's count because a
    /// minted index is one page; `raw_bytes` is **omitted** on every row — the
    /// host stores bytes and does not decode them (module doc, §7's *declared,
    /// never derived*).
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn from_asset_index(index: &AssetIndex) -> Self {
        Self {
            keys: Some(index.entries.len() as u64),
            entries: index
                .entries
                .iter()
                .map(|(k, e)| {
                    (k.clone(), IndexEntry { bytes: e.size, raw_bytes: None, blob: e.blob })
                })
                .collect(),
            next: None,
        }
    }

    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn to_entity(&self) -> Entity {
        let entries = self
            .entries
            .iter()
            .map(|(key, e)| {
                let mut row = vec![(text("bytes"), integer(e.bytes as i64))];
                if let Some(raw) = e.raw_bytes {
                    row.push((text("raw_bytes"), integer(raw as i64)));
                }
                row.push((text("blob"), ecf_bytes(e.blob.to_bytes())));
                (text(key.clone()), Value::Map(row))
            })
            .collect();
        let mut f = Vec::new();
        if let Some(n) = self.keys {
            f.push((text("keys"), integer(n as i64)));
        }
        f.push((text("entries"), Value::Map(entries)));
        if let Some(h) = &self.next {
            f.push((text("next"), ecf_bytes(h.to_bytes())));
        }
        Entity::new(DATASET_INDEX_TYPE, to_ecf(&Value::Map(f)))
            .expect("a dataset index always encodes")
    }

    /// Decode an index page. **All or nothing**, for
    /// [`crate::domain::apps::assets::AssetIndex::from_entity`]'s reason: a short index
    /// answers *"not found"* for a key the publisher shipped.
    pub fn from_entity(entity: &Entity) -> Result<Self, IndexError> {
        if entity.entity_type != DATASET_INDEX_TYPE {
            return Err(IndexError::WrongType(entity.entity_type.clone()));
        }
        let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice())
            .map_err(|e| IndexError::Malformed(e.to_string()))?;
        let map = value
            .as_map()
            .ok_or_else(|| IndexError::Malformed("body is not a map".into()))?;
        let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);
        let entries = get("entries")
            .and_then(|v| v.as_map())
            .ok_or_else(|| IndexError::Malformed("no `entries` map".into()))?;

        let mut out = Self {
            keys: get("keys")
                .and_then(|v| v.as_integer())
                .and_then(|i| u64::try_from(i128::from(i)).ok()),
            entries: BTreeMap::new(),
            next: match get("next") {
                None => None,
                Some(v) => Some(
                    v.as_bytes()
                        .and_then(|b| Hash::from_bytes(b).ok())
                        .ok_or_else(|| {
                            IndexError::Malformed("`next` is present and is not a hash".into())
                        })?,
                ),
            },
        };
        for (k, v) in entries {
            let key = k
                .as_text()
                .ok_or_else(|| IndexError::Malformed("a key is not text".into()))?;
            // §2.3's rule, not ours — the module doc argues which one belongs
            // here and which one belongs at the serving edge.
            if !valid_dataset_key(key) {
                return Err(IndexError::Malformed(format!("invalid key {key:?}")));
            }
            let row = v
                .as_map()
                .ok_or_else(|| IndexError::Malformed(format!("row {key:?} is not a map")))?;
            let at = |n: &str| row.iter().find(|(rk, _)| rk.as_text() == Some(n)).map(|(_, v)| v);
            let uint = |n: &str| {
                at(n).and_then(|v| v.as_integer()).and_then(|i| u64::try_from(i128::from(i)).ok())
            };
            let (Some(bytes), Some(blob)) =
                (uint("bytes"), at("blob").and_then(|v| v.as_bytes()).and_then(|b| Hash::from_bytes(b).ok()))
            else {
                return Err(IndexError::Malformed(format!("row {key:?} lacks bytes or blob")));
            };
            out.entries
                .insert(key.to_string(), IndexEntry { bytes, raw_bytes: uint("raw_bytes"), blob });
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// The adapter: a deployed bundle → a §2.3 dataset + its index entity
// ---------------------------------------------------------------------------

/// One deployed asset bundle as §2.3 declares it: the `dataset` for the
/// release, and the index **entity** whose hash it names.
///
/// The entity is a **return value** for [`crate::domain::apps::assets`]' reason
/// (`AP44`): the minter must put it in the content namespace the catalog
/// declares (§3), and a function that only computed the hash would leave that
/// to whoever remembered.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn dataset_for_bundle(
    bundle: &str,
    index: &AssetIndex,
) -> Result<(Dataset, Entity), DatasetError> {
    if !valid_dataset_name(bundle) {
        return Err(DatasetError::BundleNameIsNotADatasetName(bundle.to_string()));
    }
    let page = DatasetIndex::from_asset_index(index);
    let entity = page.to_entity();
    Ok((
        Dataset {
            name: bundle.to_string(),
            supplier: Supplier::Publisher,
            index: Some(entity.content_hash),
            // What we store, summed from our own index — our own fact, not a
            // reading of someone else's.
            bytes: Some(page.page_bytes()),
            // ⛔ Never derived. Module doc.
            raw_bytes: None,
            // Opaque to the host, and the deployed shape declares nothing we
            // could put here without inventing it.
            format: None,
        },
        entity,
    ))
}

// ---------------------------------------------------------------------------
// The pure half of the player's wiring
// ---------------------------------------------------------------------------

/// How a running app's bundle index is **named** — the one decision the
/// serving path has to make differently for the two shapes, as a value rather
/// than as a branch somebody writes twice.
///
/// ⛔ Nothing consumes this yet: `dom::app_assets` is wired from the deployed
/// catalog, and a release reaches it only with the writer flip. It is here so
/// the flip **binds** instead of deciding (module doc).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexBinding {
    /// The deployed pointer at a tree path, which can move under a reader ⇒
    /// `ForeignArtifact::AppAssetIndex` and one currency check per launch.
    LegacyPointer { peer: String, set: String, id: String, bundle: String },
    /// §2.3: the hash the release named. Immutable while the release is the
    /// release ⇒ fetched by hash and checked against this value, never
    /// currency-checked.
    Pinned(Hash),
}

impl IndexBinding {
    /// ⭐ **D24's question, answered by the shape of the name.** A pointer needs
    /// a trigger; a hash cannot go stale.
    #[cfg(test)]
    pub fn needs_currency_check(&self) -> bool {
        matches!(self, Self::LegacyPointer { .. })
    }

    /// The hash a reader must check the arriving index against — APP-3's
    /// comparison, and `None` when there is nothing to compare because the
    /// publisher's pointer is the only name there is.
    #[cfg(test)]
    pub fn expected_hash(&self) -> Option<Hash> {
        match self {
            Self::LegacyPointer { .. } => None,
            Self::Pinned(h) => Some(*h),
        }
    }
}

/// One named bundle of a running app, with how its index is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleBinding {
    pub name: String,
    pub index: IndexBinding,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::assets;
    use entity_store::{ContentStore, MemoryContentStore};
    use std::sync::Arc;

    fn asset_index(rows: &[(&str, &[u8])]) -> (AssetIndex, Vec<Entity>) {
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let mut index = AssetIndex::default();
        let mut content = Vec::new();
        for (k, body) in rows {
            let (entry, closure) = assets::stage_bytes(body, &store).unwrap();
            index.entries.insert((*k).to_string(), entry);
            content.extend(closure);
        }
        (index, content)
    }

    fn dataset(supplier: Supplier, index: Option<Hash>) -> Dataset {
        Dataset {
            name: "packages".into(),
            supplier,
            index,
            bytes: Some(12),
            raw_bytes: None,
            format: None,
        }
    }

    fn some_hash() -> Hash {
        Hash::compute(DATASET_INDEX_TYPE, b"an index")
    }

    #[test]
    fn a_dataset_round_trips_through_its_cbor() {
        let d = Dataset {
            name: "radio".into(),
            supplier: Supplier::Publisher,
            index: Some(some_hash()),
            bytes: Some(9_000),
            raw_bytes: Some(31_000),
            format: Some("application/x-sqlite3".into()),
        };
        let encoded = to_ecf(&d.encode());
        let v: ciborium::Value = ciborium::from_reader(encoded.as_slice()).unwrap();
        assert_eq!(Dataset::decode(&v).unwrap(), d);

        // A person-supplied dataset: no index, and the optional keys stay
        // optional.
        let p = Dataset {
            name: "my-library".into(),
            supplier: Supplier::Person,
            index: None,
            bytes: None,
            raw_bytes: None,
            format: Some("audio/*".into()),
        };
        let encoded = to_ecf(&p.encode());
        let v: ciborium::Value = ciborium::from_reader(encoded.as_slice()).unwrap();
        assert_eq!(Dataset::decode(&v).unwrap(), p);
    }

    /// ⛔ **R9, both halves, as refusals** — and [`Dataset::supply`] is the one
    /// question a caller asks instead of re-deriving it.
    #[test]
    fn r9_refuses_a_publisher_without_an_index_and_a_person_with_one() {
        let decode = |d: &Dataset| {
            let encoded = to_ecf(&d.encode());
            let v: ciborium::Value = ciborium::from_reader(encoded.as_slice()).unwrap();
            Dataset::decode(&v)
        };

        assert_eq!(
            decode(&dataset(Supplier::Publisher, None)),
            Err(DatasetError::PublisherWithoutIndex("packages".into()))
        );
        for s in [Supplier::Source, Supplier::Person] {
            assert_eq!(
                decode(&dataset(s, Some(some_hash()))),
                Err(DatasetError::IndexWithoutPublisher {
                    name: "packages".into(),
                    supplier: s.as_str()
                }),
                "{s:?}"
            );
        }
        // The two conformant shapes read, and `supply` tells them apart.
        let pubd = decode(&dataset(Supplier::Publisher, Some(some_hash()))).unwrap();
        assert_eq!(pubd.supply(), Supply::FromPublisher(some_hash()));
        let mine = decode(&dataset(Supplier::Person, None)).unwrap();
        assert_eq!(mine.supply(), Supply::NotSupplied { supplier: Supplier::Person });
        // ⚠ And *not supplied* is not an error (§2.3) — there is no refusal
        // variant it could even be reported as.
        assert!(matches!(mine.supply(), Supply::NotSupplied { .. }));
    }

    /// ⛔ An unknown `supplier` **refuses**, where an unknown §6 request is
    /// merely dropped. The CDDL has no `tstr` escape at this key, and the
    /// asymmetry is argued on [`DatasetError`].
    #[test]
    fn an_unknown_supplier_refuses_the_dataset_rather_than_dropping_it() {
        let v = Value::Map(vec![
            (text("name"), text("packages")),
            (text("supplier"), text("mirror")),
        ]);
        let encoded = to_ecf(&v);
        let v: ciborium::Value = ciborium::from_reader(encoded.as_slice()).unwrap();
        assert_eq!(Dataset::decode(&v), Err(DatasetError::UnknownSupplier("mirror".into())));

        // …and the two fields §2.3 makes required are required.
        for missing in ["name", "supplier"] {
            let mut f = vec![
                (text("name"), text("packages")),
                (text("supplier"), text("person")),
            ];
            f.retain(|(k, _)| k != &text(missing));
            let encoded = to_ecf(&Value::Map(f));
            let v: ciborium::Value = ciborium::from_reader(encoded.as_slice()).unwrap();
            assert!(
                matches!(Dataset::decode(&v), Err(DatasetError::MissingField(k)) if k == missing),
                "{missing}"
            );
        }
    }

    #[test]
    fn a_dataset_name_is_the_conventions_app_id_and_is_narrower_than_a_bundle_name() {
        for ok in ["packages", "world-radio", "image", "v86"] {
            assert!(valid_dataset_name(ok), "{ok}");
        }
        // Spellings `valid_bundle_name` accepts and §2.3 does not.
        for narrowed in ["alpine-3.21", "pkgs_x86", "a.b"] {
            assert!(assets::valid_bundle_name(narrowed), "{narrowed} is a bundle name");
            assert!(!valid_dataset_name(narrowed), "{narrowed} must not be a dataset-name");
        }
    }

    /// ⚠ **The census that says the cutover is safe for the corpus we have**
    /// (`AP74`: count declarations, not types). Measured over `entity-apps`
    /// `d263c2f9` — every `x-assets` value of all 5 declaring apps, 13 names.
    /// A name added there that §2.3 cannot spell turns into
    /// [`DatasetError::BundleNameIsNotADatasetName`] at mint time, which is
    /// what this gate is paired with.
    #[test]
    fn every_deployed_bundle_name_is_a_dataset_name() {
        let deployed = [
            ("alpine", &["engine", "image", "packages"][..]),
            ("eterm", &["ref", "co", "macro", "fund"][..]),
            ("kolibri", &["engine", "image"][..]),
            ("tinycore", &["engine", "image", "packages"][..]),
            ("world-radio", &["radio"][..]),
        ];
        let mut n = 0;
        for (app, bundles) in deployed {
            for b in bundles {
                assert!(valid_dataset_name(b), "{app}'s bundle {b:?} has no §2.3 spelling");
                n += 1;
            }
        }
        // A PIN of five known apps, not the census: the census is derived from
        // their index by `every_x_assets_value_in_their_index_is_a_dataset_name`.
        assert_eq!(n, 13, "the pinned list changed — the census is `make apps-census`");
    }

    /// ⭐ `B-146` §2 — **the census DERIVED from entity-apps' own `dist/index.json`**,
    /// every `x-assets` value of every declaring app, rather than the hand list
    /// above (which cannot notice an app it does not name, `AP77`). Their tree is
    /// outside the build container's mount, so this runs through `make
    /// apps-census`, which mounts `APPS_SRC` read-only and sets
    /// `ENTITY_APPS_INDEX`. Without that variable it fails, never passes: *could
    /// not look* is not *nothing to see*.
    #[test]
    #[ignore = "reads a sibling tree; run with `make apps-census`"]
    fn every_x_assets_value_in_their_index_is_a_dataset_name() {
        let path = std::env::var("ENTITY_APPS_INDEX")
            .expect("ENTITY_APPS_INDEX unset — run `make apps-census` (it mounts entity-apps' dist/)");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let apps: Vec<serde_json::Value> = serde_json::from_str(&text).expect("their index is a JSON array of apps");
        let (mut declaring, mut values, mut bad) = (0, 0, Vec::new());
        for app in &apps {
            // An array of bundle names (their index's shape, read 2026-11-14).
            let Some(assets) = app.get("x-assets").and_then(|v| v.as_array()) else { continue };
            declaring += 1;
            let id = app.get("id").and_then(|v| v.as_str()).unwrap_or("?");
            for name in assets.iter().map(|v| v.as_str().unwrap_or("")) {
                values += 1;
                if !valid_dataset_name(name) {
                    bad.push(format!("{id}:{name}"));
                }
            }
        }
        eprintln!("[B-146 §2] {} apps in their index · {declaring} declare x-assets · {values} values", apps.len());
        assert!(declaring > 0, "no app in {path} declares x-assets — the wrong file, or the field moved");
        assert!(bad.is_empty(), "x-assets names with no §2.3 spelling (the mint would refuse them): {bad:?}");
    }

    #[test]
    fn an_index_round_trips_and_encodes_deterministically() {
        let (src, _) = asset_index(&[("b/two", b"two"), ("a", b"one"), ("c/d/e", b"")]);
        let mut page = DatasetIndex::from_asset_index(&src);
        page.entries.get_mut("a").unwrap().raw_bytes = Some(4_096);
        page.next = Some(some_hash());

        let ent = page.to_entity();
        assert_eq!(ent.entity_type, DATASET_INDEX_TYPE);
        assert_eq!(DatasetIndex::from_entity(&ent).unwrap(), page);

        // Built in another order → the same bytes, so an unchanged dataset
        // re-mints to the same hash and the release that names it does too.
        let mut again = DatasetIndex { keys: page.keys, entries: BTreeMap::new(), next: page.next };
        for (k, v) in page.entries.iter().rev() {
            again.entries.insert(k.clone(), *v);
        }
        assert_eq!(again.to_entity().content_hash, ent.content_hash);
    }

    /// ⭐ **The adapter maps our index and invents no `raw_bytes`.**
    #[test]
    fn the_adapter_maps_our_index_onto_2_3_and_derives_no_decoded_size() {
        let (src, content) = asset_index(&[("fs.json", br#"{"v":3}"#), ("blobs/aa", b"same bytes")]);
        let (ds, entity) = dataset_for_bundle("image", &src).expect("a mintable bundle");

        assert_eq!(ds.name, "image");
        assert_eq!(ds.supplier, Supplier::Publisher);
        assert_eq!(ds.index, Some(entity.content_hash), "the dataset names the index it minted");
        assert_eq!(ds.bytes, Some(src.total_bytes()));
        assert_eq!(ds.raw_bytes, None, "the host does not know what an app unpacks to (§7)");
        assert_eq!(ds.supply(), Supply::FromPublisher(entity.content_hash));

        let page = DatasetIndex::from_entity(&entity).unwrap();
        assert_eq!(page.keys, Some(2));
        assert_eq!(page.next, None);
        assert!(page.entries.values().all(|e| e.raw_bytes.is_none()));
        assert_eq!(page.blobs(), src.blobs());
        assert_eq!(page.page_bytes(), src.total_bytes());

        // ⭐ The reuse: the serving decisions are `assets`', unchanged — bytes
        // come back through them, length check included.
        let lookup = |h: &Hash| content.iter().find(|e| &e.content_hash == h).cloned();
        let entry = match page.find("fs.json") {
            KeyLookup::Found(e) => e,
            other => panic!("{other:?}"),
        };
        assert!(assets::missing_content(&entry.as_asset_entry(), lookup, |h| lookup(h).is_some()).unwrap().is_empty());
        assert_eq!(
            assets::resolve_entry(&entry.as_asset_entry(), lookup).unwrap(),
            br#"{"v":3}"#.to_vec()
        );
    }

    #[test]
    fn a_bundle_name_with_no_dataset_spelling_is_refused_and_never_rewritten() {
        let (src, _) = asset_index(&[("a", b"1")]);
        assert_eq!(
            dataset_for_bundle("alpine-3.21", &src),
            Err(DatasetError::BundleNameIsNotADatasetName("alpine-3.21".into()))
        );
        assert!(dataset_for_bundle("pkgs_x86", &src).is_err());
    }

    /// ⛔ **A malformed row fails the whole page**, never a short index.
    #[test]
    fn an_index_that_does_not_decode_is_an_error_and_never_a_short_index() {
        let other = Entity::new("app/app-asset-index", to_ecf(&Value::Map(vec![]))).unwrap();
        assert!(matches!(DatasetIndex::from_entity(&other), Err(IndexError::WrongType(_))));

        let blob = ecf_bytes(some_hash().to_bytes());
        let with_rows = |rows: Vec<(Value, Value)>| {
            let data = to_ecf(&Value::Map(vec![(text("entries"), Value::Map(rows))]));
            DatasetIndex::from_entity(&Entity::new(DATASET_INDEX_TYPE, data).unwrap())
        };
        // One good row and one row with no `bytes`.
        assert!(matches!(
            with_rows(vec![
                (text("good"), Value::Map(vec![(text("bytes"), integer(1)), (text("blob"), blob.clone())])),
                (text("bad"), Value::Map(vec![(text("blob"), blob.clone())])),
            ]),
            Err(IndexError::Malformed(_))
        ));
        // A key §2.3 itself forbids.
        assert!(matches!(
            with_rows(vec![(
                text("../escape"),
                Value::Map(vec![(text("bytes"), integer(1)), (text("blob"), blob.clone())]),
            )]),
            Err(IndexError::Malformed(_))
        ));
        // A `next` that is not a hash — a chain that silently loses its link
        // would make page 2's keys read as absent.
        let data = to_ecf(&Value::Map(vec![
            (text("entries"), Value::Map(vec![])),
            (text("next"), text("later")),
        ]));
        assert!(matches!(
            DatasetIndex::from_entity(&Entity::new(DATASET_INDEX_TYPE, data).unwrap()),
            Err(IndexError::Malformed(_))
        ));
    }

    /// ⛔ **The two key rules, and which one belongs where.** §2.3's rule
    /// decodes the index; ours narrows at the serving edge, per request.
    #[test]
    fn the_index_decodes_under_2_3s_key_rule_and_serving_is_where_ours_narrows() {
        for ok in ["fs.json", "blobs/8711abcd", "a/b/c.txt", "..hidden"] {
            assert!(valid_dataset_key(ok), "{ok}");
        }
        for bad in ["", "/abs", "a//b", "./a", "a/./b", "../x", "a/..", "a/"] {
            assert!(!valid_dataset_key(bad), "{bad:?}");
        }
        // Ours is strictly stricter: everything we serve is a §2.3 key…
        for ours in ["fs.json", "x86/APKINDEX.tar.gz", "..hidden"] {
            assert!(assets::valid_key(ours) && valid_dataset_key(ours), "{ours}");
        }
        // …and a conformant key we will not serve costs that KEY, not the
        // dataset: it decodes, and admission refuses the request.
        let odd = "a\\b";
        let long = "k".repeat(MAX_SERVED_KEY_BYTES + 1);
        for weird in [odd, long.as_str()] {
            assert!(valid_dataset_key(weird), "§2.3 permits {:?}", &weird[..weird.len().min(12)]);
            assert!(!assets::valid_key(weird), "and this host does not serve it");
            let data = to_ecf(&Value::Map(vec![(
                text("entries"),
                Value::Map(vec![(
                    text(weird.to_string()),
                    Value::Map(vec![
                        (text("bytes"), integer(1)),
                        (text("blob"), ecf_bytes(some_hash().to_bytes())),
                    ]),
                )]),
            )]));
            let page = DatasetIndex::from_entity(&Entity::new(DATASET_INDEX_TYPE, data).unwrap())
                .expect("a conformant key must not refuse the whole dataset");
            assert_eq!(page.entries.len(), 1);
            assert_eq!(
                assets::admit(&["image".to_string()], Some("image"), Some(weird)),
                Err(assets::Refusal::BadKey),
                "the refusal belongs to the request"
            );
        }
    }

    /// ⛔ **Three outcomes**, and a chained page cannot be served as a whole
    /// index by accident.
    #[test]
    fn a_key_that_is_not_on_this_page_is_told_apart_from_a_key_the_dataset_lacks() {
        let (src, _) = asset_index(&[("a", b"1")]);
        let flat = DatasetIndex::from_asset_index(&src);
        assert!(matches!(flat.find("a"), KeyLookup::Found(_)));
        assert_eq!(flat.find("zz"), KeyLookup::Absent);
        assert!(flat.single_page_as_asset_index().is_some());

        let chained = DatasetIndex { next: Some(some_hash()), ..flat.clone() };
        assert!(matches!(chained.find("a"), KeyLookup::Found(_)));
        assert_eq!(chained.find("zz"), KeyLookup::OnAnotherPage(some_hash()));
        assert!(
            chained.single_page_as_asset_index().is_none(),
            "a one-page view of a chained index answers not-found for every key on page 2"
        );

        // ⚠ `keys` is a claim about the whole index and never bounds a read: a
        // page that carries more rows than the count still decodes all of them.
        let lying = DatasetIndex { keys: Some(0), ..flat };
        let back = DatasetIndex::from_entity(&lying.to_entity()).unwrap();
        assert_eq!(back.keys, Some(0));
        assert_eq!(back.entries.len(), 1, "`keys` must not truncate a read");
    }

    /// ⭐⭐ **D24, answered by the shape of the name** — and the gate that keeps
    /// a dataset index off the currency path, the way increment 4a keeps a
    /// release off it.
    #[test]
    fn a_pinned_index_needs_no_currency_trigger_and_no_foreign_artifact_names_one() {
        use crate::domain::content_site::foreign_cache::ForeignArtifact;

        let pinned = IndexBinding::Pinned(some_hash());
        assert!(!pinned.needs_currency_check());
        assert_eq!(pinned.expected_hash(), Some(some_hash()));

        let legacy = IndexBinding::LegacyPointer {
            peer: "2KPub".into(),
            set: "apps".into(),
            id: "tinycore".into(),
            bundle: "image".into(),
        };
        assert!(legacy.needs_currency_check(), "a tree pointer can move under a reader");
        assert_eq!(
            legacy.expected_hash(),
            None,
            "there is nothing to compare a pointer's bytes against"
        );

        // Structural, like `no_foreign_artifact_resolves_to_a_release_path`:
        // every currency-checked artifact is a mutable pointer, so none of them
        // may be named by a hash — which is exactly how §2.3 names an index.
        let hex = some_hash().to_hex();
        for a in [
            ForeignArtifact::ApplicationCatalog { peer: "2KPub".into() },
            ForeignArtifact::AppCatalog { peer: "2KPub".into(), set: "apps".into() },
            ForeignArtifact::AppBundle {
                peer: "2KPub".into(),
                set: "apps".into(),
                id: "tinycore".into(),
            },
            ForeignArtifact::Manifest { peer: "2KPub".into(), site: "s".into() },
            ForeignArtifact::AppAssetIndex {
                peer: "2KPub".into(),
                set: "apps".into(),
                id: "tinycore".into(),
                bundle: "image".into(),
            },
        ] {
            assert!(
                !a.store_path().contains(&hex),
                "a currency-checked artifact must not be named by a hash: {a:?}"
            );
        }
    }
}
