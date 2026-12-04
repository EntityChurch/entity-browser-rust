//! `app/application/release` — one version of one app
//! (`PROPOSAL-APP-CONVENTION-APPLICATION` **DRAFT 3** §2.1), and the payload it
//! names by hash.
//!
//! `B-62` increment 1. The type, the payload-as-content-blob, and the refusals
//! the convention makes a host's job: **R3** (the payload is a hash, never
//! inline), **R4** (an unknown `payload_kind` is held and not run; an unknown
//! `requires` entry fails closed) and **APP-3** (a fetched payload whose hash
//! differs from `release.payload` is refused, not run).
//!
//! ## Why this decoder REFUSES where `apps::format`'s decoders narrow
//!
//! Every decoder in [`crate::domain::apps::format`] is lossy on purpose: a catalog is
//! untrusted input, a malformed entry is dropped, and the other apps still run.
//! **This one returns a `Result`, and the difference is the convention's**, not
//! a change of taste: §4's rules are written as refusals a host performs
//! (*"a reader refuses a release that breaks either half, as a publisher
//! error"*), and §9 turns four of them into checks that discriminate **refusal
//! from running it**. A lossy read of a release would answer APP-14 by running
//! an app whose payload was inline bytes, which is the exact thing the check
//! names.
//!
//! ## What a holder does with a release, and what it must not do
//!
//! **A held release's bytes are kept, not re-encoded.** R7 — *"a republished
//! release is byte-identical and carries its publisher's signature"* — plus
//! §2's *"unknown fields are preserved and never a reason to reject"* mean a
//! round-trip through this struct is **lossy by construction** for anything
//! DRAFT 3 adds after us. ⇒ [`AppRelease::to_entity`] exists for a release
//! **we mint**, and nothing else; a holder copies the entity. Gated by
//! [`a_held_release_is_republished_as_its_own_bytes`](tests).
//!
//! ## What has since landed on this type, and what has not
//!
//! `requests` (§6, increment 3), `datasets` (§2.3, increment 5) and R12's key
//! ([`crate::domain::apps::identity`], increment 4b) are read and minted here; the
//! catalog type is §2.4 ([`crate::domain::apps::catalog`], increment 2). ⛔ **Still
//! absent: the adoption record (§2.5) and its `granted`** — so nothing on this
//! type is wired to a provider, which is R5's two-gate rule and the one thing
//! this module must not be read as deciding.
//! ⚠ `B-60` / `A-99` are **not decided here**: the payload is chunked with
//! whatever [`crate::domain::apps::assets::stage_bytes`] already uses, which is §6.1's
//! locked default, and this module adds no constant.

use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::apps::app_reach::{Requires, UnknownRequirement};
use crate::domain::apps::format::AppSize;
use crate::domain::apps::requests::AppRequests;

/// Release entity type — one version of one app.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub const APP_RELEASE_TYPE: &str = "app/application/release";

/// §2.1's `payload-kind`. **An unknown kind is a value, not an error** (R4): a
/// host that cannot run a kind still holds, shows and serves the release, and
/// is a full participant in distribution. APP-4 is the check, and it
/// discriminates three outcomes, not two — *held and shown* from *rejected as
/// malformed* from *run*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadKind {
    /// One self-contained HTML document — the kind this host runs.
    WebDocument,
    /// A compute program (our L5 payload's kind).
    ComputeProgram,
    /// An entity peer.
    EntityPeer,
    /// A kind this build has never heard of. **Held, shown, served, not run.**
    Other(String),
}

impl PayloadKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::WebDocument => "web-document",
            Self::ComputeProgram => "compute-program",
            Self::EntityPeer => "entity-peer",
            Self::Other(s) => s,
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "web-document" => Self::WebDocument,
            "compute-program" => Self::ComputeProgram,
            "entity-peer" => Self::EntityPeer,
            other => Self::Other(other.to_string()),
        }
    }

    /// Can **this host** run it? `web-document` is our runner; everything else
    /// is held and shown. ⚠ Not *"is it valid"* — R4 is explicit that the two
    /// are different questions and that only one of them is a refusal.
    #[cfg(test)]
    pub fn is_runnable_here(&self) -> bool {
        matches!(self, Self::WebDocument)
    }
}

/// Why a release entity was refused. **Every variant is a publisher error a
/// person could be shown**, which is the point: a release we cannot read is not
/// an app that is broken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseError {
    /// The entity's `data` is not a CBOR map.
    Malformed(String),
    /// A field §2.1 marks required is absent or the wrong CBOR type.
    MissingField(&'static str),
    /// ⛔ **R3 / APP-14.** `payload` is present and is not a content hash —
    /// the shape an inline payload takes. *"An inline payload exceeds a frame
    /// and defeats dedup"*, and a host that ran it would be running bytes the
    /// release does not name.
    InlinePayload,
    /// `id` is not §2.1's `app-id` (`[a-z0-9]+(-[a-z0-9]+)*`).
    BadAppId(String),
    /// ⛔ **R9.** A `datasets` entry this host refuses — a publisher-supplied
    /// dataset with no index, a non-publisher one carrying an index, or a
    /// supplier word §2.3 does not name. *"A reader refuses a release that
    /// breaks either half, as a publisher error."*
    ///
    /// ⚠ **The opposite direction from `requests`**, which drops what it cannot
    /// read: a dropped dataset costs the app its own data and surfaces as
    /// `not-found` for a key the publisher shipped. Argued on
    /// [`crate::domain::apps::datasets::DatasetError`].
    Dataset(crate::domain::apps::datasets::DatasetError),
}

impl std::fmt::Display for ReleaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(m) => write!(f, "release is malformed: {m}"),
            Self::MissingField(k) => write!(f, "release has no {k}"),
            Self::InlinePayload => write!(
                f,
                "release carries its payload inline; §2.1's payload is a content hash (R3)"
            ),
            Self::BadAppId(id) => write!(f, "release id {id:?} is not an app-id"),
            Self::Dataset(e) => write!(f, "release declares a dataset this reader refuses: {e}"),
        }
    }
}

/// One version of one app — §2.1's `release`, as much of it as increment 1
/// reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRelease {
    /// Who signs and lists it (R1, R13). The canonical Base58 peer-id text,
    /// and **R12's hash input is the UTF-8 of exactly this string** (A-83,
    /// answered: *"the release's `publisher` field … exactly as it appears"*).
    pub publisher: String,
    /// Unique within the publisher. `{publisher, id}` is the app's identity —
    /// **never `id` alone** (R1, R12).
    pub id: String,
    /// A label for people. ⚠ **The release hash is the identity**, not this.
    pub version: String,
    /// The release this one succeeds (R6, §2.5). An update is a release naming
    /// the taken one in its `replaces` chain; a catalog entry that does not
    /// descend is **different, not newer** (APP-13, increment 3).
    pub replaces: Option<Hash>,
    pub name: String,
    pub description: Option<String>,
    /// Presentation only.
    pub category: Option<String>,
    /// APPLICATION DRAFT 7 am. 1's `tags` — presentation only, read by
    /// [`crate::domain::apps::facets`] (`B-146`). ⚠ **Empty encodes as an ABSENT key**,
    /// `datasets`' rule: every release minted before tags re-mints to the same
    /// bytes, so no pinned release hash moves.
    pub tags: Vec<String>,
    /// One grapheme a host may show as the icon.
    pub glyph: Option<String>,
    /// R14: an `svg` icon's `body`, drawn **inert** — no script, no external
    /// reference, no event handler (APP-16). The `kind` is checked on the way
    /// in and dropped; an unknown kind is ignored, per §2.1.
    pub icon: Option<String>,
    /// CSS px; an absent axis fills.
    pub preferred_size: Option<AppSize>,
    /// §5.
    pub payload_kind: PayloadKind,
    /// §5.1, **as the words the release wrote** — not as [`Requires`]. Kept raw
    /// because R4 fails closed on a word we do not know, and a decoded-to-known
    /// field would have thrown that word away before anyone could refuse on it.
    /// [`Self::requires`] is the resolved form.
    pub requires_words: Vec<String>,
    /// The payload, **always a content hash** (R3). Retrieved from the
    /// publisher's content namespace (§3) and verified against this hash before
    /// it runs ([`resolve_payload`], APP-3).
    pub payload: Hash,
    /// §2.3 — the data this app ships *beside* its code, each named by the
    /// content hash of its index (for a publisher-supplied one) or by nothing at
    /// all (for the person's or a source's, chosen at adopt time).
    ///
    /// ⚠ **Empty means the release declares none**, and it encodes as an
    /// **absent key** — `requests`' rule, for the same reason: every release
    /// minted before §2.3 re-mints to the same bytes, so the release hash an
    /// adoption record pins (R2) does not move.
    ///
    /// ⛔ R9 is enforced at the decode boundary, so a `Dataset` reached through
    /// here has already had both halves checked.
    pub datasets: Vec<crate::domain::apps::datasets::Dataset>,
    /// §6 — what the release asks the host for: services, mount slots, handles
    /// and §7's reach. **Absent means it asks for nothing** (R5), which is
    /// [`AppRequests::NOTHING`] and is what this field holds for every release
    /// that carries no `requests` key.
    ///
    /// ⛔ **A declaration, never a grant.** R5 has two gates and this is the
    /// first; the second is the adoption record's `granted` (§2.5, increment
    /// 4). Nothing in this type may be read as permission — see
    /// [`crate::domain::apps::requests`]'s module doc.
    pub requests: AppRequests,
    /// The app keeps saves, in this format version (R12).
    ///
    /// ⛔ **[MUST NOT] act on it.** §2.1: *"a host is key→blob storage for
    /// saves and nothing more"* — it is not inspected, migrated, or a reason to
    /// refuse. Carried so a person moving saves between hosts can tell which
    /// format a save is in, and for no other purpose.
    pub saves_format: Option<u64>,
}

impl AppRelease {
    /// §5.1's words, resolved — or the first one this host does not understand
    /// (R4, APP-12). **The only conformant response to `Err` is not to run it**;
    /// holding, showing and serving are all still fine.
    pub fn requires(&self) -> Result<Requires, UnknownRequirement> {
        Requires::from_entries(&self.requires_words)
    }

    /// May **this host** run this release at all? Both halves of R4 in one
    /// question, because a caller that asks only one of them runs something it
    /// should not: the kind has to be ours *and* every `requires` word has to
    /// be one we meet.
    #[cfg(test)]
    pub fn is_runnable_here(&self) -> bool {
        self.payload_kind.is_runnable_here() && self.requires().is_ok()
    }

    /// Read a release entity. See the module doc for why this refuses rather
    /// than narrowing.
    pub fn from_entity(entity: &Entity) -> Result<Self, ReleaseError> {
        let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice())
            .map_err(|e| ReleaseError::Malformed(e.to_string()))?;
        let map = value
            .as_map()
            .ok_or_else(|| ReleaseError::Malformed("data is not a map".into()))?;

        let text = |k: &str| -> Option<String> {
            map.iter()
                .find(|(mk, _)| mk.as_text() == Some(k))
                .and_then(|(_, v)| v.as_text())
                .map(str::to_string)
        };
        let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);

        let publisher = text("publisher").ok_or(ReleaseError::MissingField("publisher"))?;
        let id = text("id").ok_or(ReleaseError::MissingField("id"))?;
        if !is_app_id(&id) {
            return Err(ReleaseError::BadAppId(id));
        }
        let version = text("version").ok_or(ReleaseError::MissingField("version"))?;
        let name = text("name").ok_or(ReleaseError::MissingField("name"))?;
        let payload_kind = PayloadKind::parse(
            &text("payload_kind").ok_or(ReleaseError::MissingField("payload_kind"))?,
        );

        // ⛔ R3 / APP-14. A present-but-not-a-hash payload is the inline shape
        // and is a refusal, never a narrowing: `hash_field` returns `None` for
        // an absent key and `Err` for a key that is there and is not a hash.
        let payload = match get("payload") {
            None => return Err(ReleaseError::MissingField("payload")),
            Some(v) => hash_of(v).ok_or(ReleaseError::InlinePayload)?,
        };
        // `replaces` is optional; present-and-unreadable is still a publisher
        // error, because a chain that silently loses a link reads as "this does
        // not descend from what you took" — APP-13's exact wrong answer.
        let replaces = match get("replaces") {
            None => None,
            Some(v) => Some(hash_of(v).ok_or(ReleaseError::Malformed(
                "replaces is present and is not a content hash".into(),
            ))?),
        };

        // ⛔ R9 refuses the release, so this is a `?` and not a filter_map —
        // the one field in this decoder's optional half that fails closed.
        let datasets = match get("datasets").and_then(|v| v.as_array()) {
            None => Vec::new(),
            Some(items) => items
                .iter()
                .map(crate::domain::apps::datasets::Dataset::decode)
                .collect::<Result<Vec<_>, _>>()
                .map_err(ReleaseError::Dataset)?,
        };

        let requires_words = get("requires")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_text().map(str::to_string)).collect())
            .unwrap_or_default();

        Ok(Self {
            publisher,
            id,
            version,
            replaces,
            name,
            description: text("description"),
            category: text("category"),
            // Must-ignore when absent; lossy per element, never a refusal.
            tags: get(crate::domain::apps::format::TAGS_KEY)
                .map(crate::domain::apps::format::decode_tags)
                .unwrap_or_default(),
            glyph: text("glyph"),
            icon: get("icon").and_then(icon_body),
            preferred_size: get("preferred_size").and_then(size_of),
            payload_kind,
            requires_words,
            payload,
            datasets,
            // §6. ⚠ Lossy per request and never a refusal of the release —
            // only `requires` fails closed (§2, R4). The reasons are carried
            // in `requests.dropped`.
            requests: get("requests").map(AppRequests::decode).unwrap_or(AppRequests::NOTHING),
            saves_format: get("saves")
                .and_then(|v| v.as_map())
                .and_then(|m| {
                    m.iter().find(|(k, _)| k.as_text() == Some("save_format")).map(|(_, v)| v)
                })
                .and_then(|v| v.as_integer())
                .and_then(|i| u64::try_from(i128::from(i)).ok()),
        })
    }

    /// Encode a release **we mint**. ⛔ Not for a release we hold — see the
    /// module doc and `a_held_release_is_republished_as_its_own_bytes`.
    ///
    /// Fixed key order, optionals omitted when absent, so the same release
    /// content-addresses to the same hash on every host that mints it.
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn to_entity(&self) -> Entity {
        use entity_ecf::{text, Value};
        let mut f = vec![
            (Value::Text("publisher".into()), text(&self.publisher)),
            (Value::Text("id".into()), text(&self.id)),
            (Value::Text("version".into()), text(&self.version)),
        ];
        if let Some(r) = &self.replaces {
            f.push((Value::Text("replaces".into()), ecf_hash(r)));
        }
        f.push((Value::Text("name".into()), text(&self.name)));
        for (k, v) in [
            ("description", &self.description),
            ("category", &self.category),
            ("glyph", &self.glyph),
        ] {
            if let Some(v) = v {
                f.push((Value::Text(k.into()), text(v)));
            }
        }
        // `B-146`. Absent when empty — see the field. (`to_ecf` canonicalizes
        // key order, so where this is pushed never reaches the wire.)
        if !self.tags.is_empty() {
            f.push((
                Value::Text(crate::domain::apps::format::TAGS_KEY.into()),
                Value::Array(self.tags.iter().map(text).collect()),
            ));
        }
        if let Some(body) = &self.icon {
            f.push((
                Value::Text("icon".into()),
                Value::Map(vec![
                    (Value::Text("kind".into()), text("svg")),
                    (Value::Text("body".into()), text(body)),
                ]),
            ));
        }
        if let Some(s) = &self.preferred_size {
            let mut axes = Vec::new();
            if let Some(w) = s.width {
                axes.push((Value::Text("width".into()), entity_ecf::integer(w as i64)));
            }
            if let Some(h) = s.height {
                axes.push((Value::Text("height".into()), entity_ecf::integer(h as i64)));
            }
            f.push((Value::Text("preferred_size".into()), Value::Map(axes)));
        }
        f.push((Value::Text("payload_kind".into()), text(self.payload_kind.as_str())));
        if !self.requires_words.is_empty() {
            f.push((
                Value::Text("requires".into()),
                Value::Array(self.requires_words.iter().map(text).collect()),
            ));
        }
        f.push((Value::Text("payload".into()), ecf_hash(&self.payload)));
        // §2.3, in the CDDL's position — between `payload` and `requests`.
        // ⚠ **Absent, not an empty array**, when the release declares none: a
        // release that ships no data must re-mint to the bytes it had before
        // §2.3 existed, or every release hash in the corpus moves.
        if !self.datasets.is_empty() {
            f.push((
                Value::Text("datasets".into()),
                Value::Array(self.datasets.iter().map(|d| d.encode()).collect()),
            ));
        }
        // §6, in the CDDL's position (after `datasets`). `None` when the release
        // asks for nothing, so the key is **absent** rather than an empty map —
        // R5's default has one encoding.
        if let Some(r) = self.requests.encode() {
            f.push((Value::Text("requests".into()), r));
        }
        if let Some(n) = self.saves_format {
            f.push((
                Value::Text("saves".into()),
                Value::Map(vec![(
                    Value::Text("save_format".into()),
                    entity_ecf::integer(n as i64),
                )]),
            ));
        }
        Entity::new(APP_RELEASE_TYPE, entity_ecf::to_ecf(&Value::Map(f))).unwrap()
    }
}

/// Why a payload was not handed to the runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadRefusal {
    /// ⛔ **APP-3.** Something answered for `release.payload` and **is not what
    /// the release names**. Refused, not run — and named separately from
    /// *unavailable* because the two are different events: one is a peer or a
    /// cache serving the wrong bytes, the other is bytes we do not have yet.
    HashMismatch { named: Hash, got: Hash },
    /// The blob or one of its chunks is not held.
    Unavailable(String),
    /// The content is held and does not reassemble.
    Unreadable(String),
}

impl std::fmt::Display for PayloadRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HashMismatch { named, got } => write!(
                f,
                "the payload offered for {} is {} — the release names different bytes (R3)",
                named.to_hex(),
                got.to_hex()
            ),
            Self::Unavailable(m) => write!(f, "the payload is not held: {m}"),
            Self::Unreadable(m) => write!(f, "the payload does not reassemble: {m}"),
        }
    }
}

/// Fetch a release's payload through `lookup` and **verify it is the bytes the
/// release names** before anyone can run them (APP-3).
///
/// ⚠ **The explicit hash check is not redundant with content addressing**, and
/// that is the whole reason this function exists rather than a bare
/// `reassemble_blob`. Content addressing makes a *store* unable to answer the
/// wrong entity; `lookup` is an arbitrary closure — a peer's response, an HTTP
/// consumer's map, a cache — and nothing in its type says it answers honestly.
/// Without the check, a lookup that returns the wrong entity fails deep inside
/// reassembly as **`BlobMissing`**, and *"we do not have it"* is a different
/// thing to tell a person than *"someone served us a different app"*.
#[allow(clippy::result_large_err)] // Err carries two inline 66-byte Hashes; returned once per verify, boxing would churn every match site
pub fn resolve_payload<F>(release: &AppRelease, lookup: F) -> Result<Vec<u8>, PayloadRefusal>
where
    F: Fn(&Hash) -> Option<Entity>,
{
    let named = release.payload;
    let blob = lookup(&named)
        .ok_or_else(|| PayloadRefusal::Unavailable(format!("blob {} is not held", named.to_hex())))?;
    if blob.content_hash != named {
        return Err(PayloadRefusal::HashMismatch { named, got: blob.content_hash });
    }
    crate::adapters::storage::asset_store::reassemble_blob(named, |h| {
        // Every chunk is checked the same way, for the same reason: a lookup
        // that lies about one chunk lies about the payload.
        lookup(h).filter(|e| e.content_hash == *h)
    })
    .map_err(|e| {
        use crate::adapters::storage::asset_store::ResolveError;
        match e {
            ResolveError::BlobMissing(h) | ResolveError::ChunkMissing(h) => {
                PayloadRefusal::Unavailable(format!("content {} is not held", h.to_hex()))
            }
            other => PayloadRefusal::Unreadable(other.to_string()),
        }
    })
}

/// §2.1's `app-id`: `[a-z0-9]+(-[a-z0-9]+)*`.
pub fn is_app_id(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A CBOR value read as a content hash — `None` when it is anything else,
/// which at the `payload` key means the inline shape (R3).
fn hash_of(v: &ciborium::Value) -> Option<Hash> {
    v.as_bytes().and_then(|b| Hash::from_bytes(b).ok())
}

#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
fn ecf_hash(h: &Hash) -> entity_ecf::Value {
    entity_ecf::Value::Bytes(h.to_bytes().to_vec())
}

/// §2.1's `icon = { kind: "svg", body: tstr }`. An unknown `kind` is ignored
/// rather than refused — the one place in this module that narrows, because
/// §2.1 says so in the type (*"further kinds MAY be added; unknown → ignored"*).
fn icon_body(v: &ciborium::Value) -> Option<String> {
    let m = v.as_map()?;
    let field = |k: &str| m.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);
    if field("kind").and_then(|v| v.as_text()) != Some("svg") {
        return None;
    }
    field("body").and_then(|v| v.as_text()).map(str::to_string)
}

fn size_of(v: &ciborium::Value) -> Option<AppSize> {
    let m = v.as_map()?;
    let axis = |k: &str| {
        m.iter()
            .find(|(mk, _)| mk.as_text() == Some(k))
            .and_then(|(_, v)| v.as_integer())
            .and_then(|i| u32::try_from(i128::from(i)).ok())
            .filter(|n| *n > 0)
    };
    let size = AppSize { width: axis("width"), height: axis("height") };
    (size.width.is_some() || size.height.is_some()).then_some(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use entity_store::{ContentStore, MemoryContentStore};
    use std::sync::Arc;

    fn store() -> Arc<dyn ContentStore> {
        Arc::new(MemoryContentStore::new())
    }

    /// Stage bytes as a payload blob exactly the way a publisher would — the
    /// app tier's existing chunker, **with no constant of this module's own**
    /// (`B-60` / `A-99` are not decided here).
    fn payload(bytes: &[u8]) -> (Hash, Vec<Entity>) {
        let s = store();
        let (entry, closure) = crate::domain::apps::assets::stage_bytes(bytes, &s).unwrap();
        (entry.blob, closure)
    }

    fn lookup_in(content: &[Entity]) -> impl Fn(&Hash) -> Option<Entity> + '_ {
        move |h| content.iter().find(|e| e.content_hash == *h).cloned()
    }

    fn minimal(payload_hash: Hash) -> AppRelease {
        AppRelease {
            publisher: "zPeerPublisher".into(),
            id: "weather".into(),
            version: "1.2.0".into(),
            replaces: None,
            name: "Weather".into(),
            description: None,
            category: None,
            tags: Vec::new(),
            glyph: None,
            icon: None,
            preferred_size: None,
            payload_kind: PayloadKind::WebDocument,
            requires_words: Vec::new(),
            payload: payload_hash,
            datasets: Vec::new(),
            requests: AppRequests::NOTHING,
            saves_format: None,
        }
    }

    #[test]
    fn a_release_round_trips_through_its_entity() {
        let (h, _) = payload(b"<!doctype html><title>w</title>");
        let (prev, _) = payload(b"<!doctype html><title>old</title>");
        let r = AppRelease {
            replaces: Some(prev),
            description: Some("forecasts".into()),
            category: Some("tool".into()),
            tags: vec!["maturity:labs".into(), "weather".into()],
            glyph: Some("🌤️".into()),
            icon: Some("<path d='M1 1'/>".into()),
            preferred_size: Some(AppSize { width: Some(460), height: None }),
            requires_words: vec!["eval".into(), "wasm".into()],
            saves_format: Some(3),
            ..minimal(h)
        };
        let ent = r.to_entity();
        assert_eq!(ent.entity_type, APP_RELEASE_TYPE);
        assert_eq!(AppRelease::from_entity(&ent).unwrap(), r);

        // Minting the same release twice is the same bytes — the release hash
        // is the app's identity (§2.1), so an unstable encoding would make two
        // hosts disagree about what they are holding.
        assert_eq!(r.to_entity().data, r.to_entity().data);
    }

    /// ⭐ `B-146` §4 — `tags` is additive on the wire, both ways.
    ///
    /// 1. **A release with no tags carries no `tags` key**, so it re-mints to
    ///    the bytes it had before the field existed and no pinned release hash
    ///    moves. Falsified by encoding the empty list unconditionally.
    /// 2. **A release written before tags decodes**, with none.
    /// 3. **A reader that does not know `tags` still reads a tagged release** —
    ///    the decoder below is a map lookup, so the extra key is ignored, which
    ///    is what an old host does with it (§2's must-ignore).
    #[test]
    fn tags_are_additive_on_the_wire_and_absent_when_empty() {
        let (h, _) = payload(b"<!doctype html><title>t</title>");
        let plain = minimal(h);
        let ent = plain.to_entity();
        let value: ciborium::Value = ciborium::from_reader(ent.data.as_slice()).unwrap();
        let keys: Vec<&str> =
            value.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text()).collect();
        assert!(!keys.contains(&"tags"), "no tags, no key: {keys:?}");
        assert!(AppRelease::from_entity(&ent).unwrap().tags.is_empty());

        let tagged = AppRelease { tags: vec!["maturity:debug".into(), "probe".into()], ..minimal(h) };
        let tent = tagged.to_entity();
        assert_ne!(tent.data, ent.data, "the tags are on the wire");
        assert_eq!(AppRelease::from_entity(&tent).unwrap().tags, tagged.tags);
        // Everything else reads as it does without the key.
        assert_eq!(
            AppRelease { tags: Vec::new(), ..AppRelease::from_entity(&tent).unwrap() },
            plain
        );

        // A tags value that is not a list of text is no tags, never a refusal.
        let mut m = value.as_map().unwrap().clone();
        m.push((ciborium::Value::Text("tags".into()), ciborium::Value::Integer(7.into())));
        let odd = Entity::new(APP_RELEASE_TYPE, entity_ecf::to_ecf(&ciborium::Value::Map(m))).unwrap();
        assert!(AppRelease::from_entity(&odd).unwrap().tags.is_empty());
    }

    /// §6 on the release: it survives a round trip, and ⛔ **a release that
    /// asks for nothing carries no `requests` key at all.**
    ///
    /// The second half is what keeps this field from being a format change:
    /// every release minted before §6 existed re-mints to the **same bytes**,
    /// so the release hash — which is the app's identity (§2.1) and what an
    /// adoption record pins (R2) — does not move for an app that asks for
    /// nothing. An empty map here would have re-hashed the whole corpus.
    #[test]
    fn requests_survive_a_release_round_trip_and_asking_for_nothing_adds_no_key() {
        use crate::domain::apps::app_reach::{Origins, Reach};
        use crate::domain::apps::requests::{AccessMode, AppRequests, Mount, Service};

        let (h, _) = payload(b"<!doctype html><title>radio</title>");

        // Asking for nothing: no key, and the bytes are a pre-§6 release's.
        let plain = minimal(h);
        assert!(plain.requests.is_nothing());
        let keys = |r: &AppRelease| -> Vec<String> {
            let v: ciborium::Value =
                ciborium::from_reader(r.to_entity().data.as_slice()).unwrap();
            v.as_map()
                .unwrap()
                .iter()
                .filter_map(|(k, _)| k.as_text().map(str::to_string))
                .collect()
        };
        assert!(
            !keys(&plain).contains(&"requests".to_string()),
            "R5's default must have ONE encoding — an absent key, never an empty map: {:?}",
            keys(&plain)
        );

        // Asking for things: every part survives, including the per-kind reach.
        let asked = AppRelease {
            requests: AppRequests {
                files: true,
                mounts: vec![Mount {
                    name: "music".into(),
                    mode: AccessMode::Read,
                    suggest: Some("Music".into()),
                    why: Some("to play your library".into()),
                }],
                reach: Reach {
                    connect: Some(Origins::Any),
                    media: Some(Origins::Listed(vec!["https://stream.example".into()])),
                    image: None,
                    links: false,
                },
                ..AppRequests::NOTHING
            },
            ..minimal(h)
        };
        let back = AppRelease::from_entity(&asked.to_entity()).expect("a release that asks");
        assert_eq!(back, asked);
        assert!(keys(&asked).contains(&"requests".to_string()));
        // The CDDL's position: `requests` sits after `payload`, before `saves`.
        let ks = keys(&asked);
        let at = |k: &str| ks.iter().position(|x| x == k).unwrap();
        assert!(at("payload") < at("requests"), "{ks:?}");
    }

    /// §2.3 on the release: the datasets survive a round trip in the CDDL's
    /// position, ⛔ **declaring none adds no key**, and ⛔ **R9 refuses the
    /// release** — which is the opposite direction from `requests` one field
    /// over, and the reason both are asserted in one test.
    #[test]
    fn datasets_survive_a_release_round_trip_and_r9_refuses_the_whole_release() {
        use crate::domain::apps::datasets::{dataset_for_bundle, Dataset, Supplier};
        use entity_ecf::{text, Value};

        let (h, _) = payload(b"<!doctype html><title>tinycore</title>");
        let keys = |r: &AppRelease| -> Vec<String> {
            let v: ciborium::Value = ciborium::from_reader(r.to_entity().data.as_slice()).unwrap();
            v.as_map()
                .unwrap()
                .iter()
                .filter_map(|(k, _)| k.as_text().map(str::to_string))
                .collect()
        };

        // Declaring none: the key is absent, so a pre-§2.3 release re-mints to
        // the bytes it had — the release hash an adoption pins does not move.
        let plain = minimal(h);
        assert!(!keys(&plain).contains(&"datasets".to_string()), "{:?}", keys(&plain));

        // The adapter's output, on a release: `x-assets`' index, as §2.3's.
        let s = store();
        let mut idx = crate::domain::apps::assets::AssetIndex::default();
        let (entry, _) = crate::domain::apps::assets::stage_bytes(b"vmlinuz", &s).unwrap();
        idx.entries.insert("vmlinuz".to_string(), entry);
        let (image, _) = dataset_for_bundle("image", &idx).unwrap();
        let ships = AppRelease {
            datasets: vec![
                image,
                Dataset {
                    name: "my-library".into(),
                    supplier: Supplier::Person,
                    index: None,
                    bytes: None,
                    raw_bytes: None,
                    format: Some("audio/*".into()),
                },
            ],
            ..minimal(h)
        };
        assert_eq!(AppRelease::from_entity(&ships.to_entity()).unwrap(), ships);
        // The CDDL's position: `payload` < `datasets` < `requests`.
        let asking = AppRelease {
            requests: AppRequests {
                // ⚠ Was `services: [Datasets]`. DRAFT 4 moved `datasets` onto
                // the RELEASE, so it is no longer a request at all — and this
                // fixture only needs `requests` to be present so its POSITION
                // can be asserted. `files` is the cheapest key that still is one.
                files: true,
                ..AppRequests::NOTHING
            },
            ..ships.clone()
        };
        let ks = keys(&asking);
        let at = |k: &str| ks.iter().position(|x| x == k).unwrap();
        assert!(at("payload") < at("datasets") && at("datasets") < at("requests"), "{ks:?}");

        // ⛔ R9: a publisher-supplied dataset with no index refuses the RELEASE.
        // Hand-built, because `Dataset::encode` of a valid struct cannot
        // produce it — which is the point of checking at the decode boundary.
        let data = entity_ecf::to_ecf(&Value::Map(vec![
            (Value::Text("publisher".into()), text("zPeer")),
            (Value::Text("id".into()), text("tinycore")),
            (Value::Text("version".into()), text("1")),
            (Value::Text("name".into()), text("Tiny Core")),
            (Value::Text("payload_kind".into()), text("web-document")),
            (Value::Text("payload".into()), ecf_hash(&h)),
            (
                Value::Text("datasets".into()),
                Value::Array(vec![Value::Map(vec![
                    (Value::Text("name".into()), text("image")),
                    (Value::Text("supplier".into()), text("publisher")),
                ])]),
            ),
        ]));
        let got = AppRelease::from_entity(&Entity::new(APP_RELEASE_TYPE, data).unwrap());
        assert_eq!(
            got,
            Err(ReleaseError::Dataset(
                crate::domain::apps::datasets::DatasetError::PublisherWithoutIndex("image".into())
            )),
            "a dataset the app could never read must refuse the release, not be dropped"
        );
    }

    /// ⛔ **The fail-direction asymmetry, at the release level.** An
    /// unreadable entry in `requests` is dropped and the release still reads
    /// (§2: unknown fields are never a reason to reject); an unreadable entry
    /// in `requires` is carried raw so [`AppRelease::requires`] can fail closed
    /// on it (R4). One release, both halves, because the thing that would go
    /// wrong is a reader applying one rule to both fields.
    #[test]
    fn an_unreadable_request_does_not_refuse_the_release_but_an_unknown_requirement_stops_it() {
        use entity_ecf::{text, Value};
        let (h, _) = payload(b"<!doctype html><title>x</title>");
        let data = entity_ecf::to_ecf(&Value::Map(vec![
            (Value::Text("publisher".into()), text("zPeer")),
            (Value::Text("id".into()), text("radio")),
            (Value::Text("version".into()), text("1")),
            (Value::Text("name".into()), text("Radio")),
            (Value::Text("payload_kind".into()), text("web-document")),
            (
                Value::Text("requires".into()),
                Value::Array(vec![text("eval"), text("telepathy")]),
            ),
            (Value::Text("payload".into()), ecf_hash(&h)),
            (
                Value::Text("requests".into()),
                Value::Map(vec![(
                    Value::Text("mounts".into()),
                    // A mount with a mode nobody knows — the request is lost,
                    // the release is not.
                    Value::Array(vec![Value::Map(vec![
                        (Value::Text("name".into()), text("docs")),
                        (Value::Text("mode".into()), text("append")),
                    ])]),
                )]),
            ),
        ]));
        let r = AppRelease::from_entity(&Entity::new(APP_RELEASE_TYPE, data).unwrap())
            .expect("an unreadable request is not a malformed release");
        assert!(r.requests.mounts.is_empty());
        assert_eq!(r.requests.dropped.len(), 1, "and the reason is carried");
        assert!(r.requests.mount("docs").is_none(), "a dropped mount is not a mount (R5)");

        // The other direction, on the same release: `requires` fails closed and
        // names the word, so this release does not run here at all.
        assert_eq!(r.requires().expect_err("fails closed").0, "telepathy");
        assert!(!r.is_runnable_here());
    }

    /// ⛔ **R3 / APP-14.** The shape of the deployed `app/app-bundle` — HTML in
    /// a field — must be refused **as a release**, not read as one with a
    /// missing payload. This is the assertion that would have to be deliberately
    /// deleted for the old shape to leak into the new one.
    #[test]
    fn an_inline_payload_is_refused_and_is_not_read_as_an_absent_one() {
        use entity_ecf::{text, Value};
        let with = |payload: Value| {
            let data = entity_ecf::to_ecf(&Value::Map(vec![
                (Value::Text("publisher".into()), text("zPeer")),
                (Value::Text("id".into()), text("war")),
                (Value::Text("version".into()), text("1")),
                (Value::Text("name".into()), text("War")),
                (Value::Text("payload_kind".into()), text("web-document")),
                (Value::Text("payload".into()), payload),
            ]));
            AppRelease::from_entity(&Entity::new(APP_RELEASE_TYPE, data).unwrap())
        };
        // The bundle's own shape: the document as a text field.
        assert_eq!(with(text("<!doctype html><title>war</title>")), Err(ReleaseError::InlinePayload));
        // …and as raw bytes, which is the same mistake one encoding over.
        assert_eq!(
            with(Value::Bytes(b"<!doctype html><title>war</title>".to_vec())),
            Err(ReleaseError::InlinePayload)
        );
        // Absent is a DIFFERENT refusal, and the distinction is the point: one
        // is a release that forgot its payload, the other is a release that
        // carries the app in a field a host might be tempted to run.
        let data = entity_ecf::to_ecf(&Value::Map(vec![
            (Value::Text("publisher".into()), text("zPeer")),
            (Value::Text("id".into()), text("war")),
            (Value::Text("version".into()), text("1")),
            (Value::Text("name".into()), text("War")),
            (Value::Text("payload_kind".into()), text("web-document")),
        ]));
        assert_eq!(
            AppRelease::from_entity(&Entity::new(APP_RELEASE_TYPE, data).unwrap()),
            Err(ReleaseError::MissingField("payload"))
        );
    }

    /// ⛔ **APP-3.** A payload offered for this release's hash that is not the
    /// bytes the release names is **refused, and named as a mismatch** rather
    /// than reported as missing.
    #[test]
    fn a_payload_that_is_not_the_bytes_the_release_names_is_refused() {
        let (ours, our_content) = payload(b"<!doctype html><title>the real app</title>");
        let (theirs, their_content) = payload(b"<!doctype html><script>steal()</script>");
        let r = minimal(ours);

        // The honest lookup resolves.
        assert_eq!(
            resolve_payload(&r, lookup_in(&our_content)).unwrap(),
            b"<!doctype html><title>the real app</title>".to_vec()
        );

        // A lookup that answers the *wrong entity* for the named hash — a peer
        // or a cache serving different bytes — is refused as a MISMATCH.
        let swapped = their_content.clone();
        let got = resolve_payload(&r, |h| {
            if *h == ours {
                swapped.iter().find(|e| e.content_hash == theirs).cloned()
            } else {
                swapped.iter().find(|e| e.content_hash == *h).cloned()
            }
        });
        assert_eq!(got, Err(PayloadRefusal::HashMismatch { named: ours, got: theirs }));

        // And a lookup that simply does not have it is UNAVAILABLE, not a
        // mismatch: "we don't have it" and "someone served us a different app"
        // are different things to tell a person.
        assert!(matches!(
            resolve_payload(&r, |_| None),
            Err(PayloadRefusal::Unavailable(_))
        ));
    }

    /// A chunk substituted under an honest blob is the same attack one level
    /// down, and is refused the same way.
    #[test]
    fn a_substituted_chunk_does_not_reassemble_into_a_verified_payload() {
        let big: Vec<u8> = (0..300_000).map(|i| (i * 31 % 251) as u8).collect();
        let (h, content) = payload(&big);
        let r = minimal(h);
        assert_eq!(resolve_payload(&r, lookup_in(&content)).unwrap(), big);

        // Hand back a chunk-shaped entity that is not the chunk asked for.
        let (_, other) = payload(b"not the chunk you asked for");
        let decoy = other[0].clone();
        let res = resolve_payload(&r, |want| {
            let real = content.iter().find(|e| e.content_hash == *want).cloned();
            match real {
                // leave the blob alone; swap the first chunk
                Some(e) if e.content_hash == h => Some(e),
                Some(_) => Some(decoy.clone()),
                None => None,
            }
        });
        assert!(
            matches!(res, Err(PayloadRefusal::Unavailable(_)) | Err(PayloadRefusal::Unreadable(_))),
            "a substituted chunk produced {res:?}"
        );
    }

    /// ⛔ **R4 / APP-4 and APP-12, both halves.** An unknown `payload_kind` is
    /// **held and shown and not run** — three outcomes, not two — and an
    /// unknown `requires` word fails closed.
    #[test]
    fn an_unknown_kind_is_held_and_not_run_and_an_unknown_requirement_fails_closed() {
        let (h, _) = payload(b"x");

        let exotic = AppRelease {
            payload_kind: PayloadKind::Other("native-binary".into()),
            ..minimal(h)
        };
        // Held and readable: NOT a decode error. A host that refused here would
        // have stopped being a participant in distribution.
        let round = AppRelease::from_entity(&exotic.to_entity()).unwrap();
        assert_eq!(round.payload_kind, PayloadKind::Other("native-binary".into()));
        assert!(!round.is_runnable_here());

        let ours = minimal(h);
        assert!(ours.is_runnable_here());

        // An unknown capability: the release reads fine, the words survive, and
        // running is refused with the word named.
        let future = AppRelease { requires_words: vec!["eval".into(), "gpu".into()], ..minimal(h) };
        let round = AppRelease::from_entity(&future.to_entity()).unwrap();
        assert_eq!(round.requires(), Err(UnknownRequirement("gpu".into())));
        assert!(!round.is_runnable_here(), "a release requiring `gpu` was reported runnable");

        // The three we do meet resolve, and nothing else is granted.
        let known = AppRelease { requires_words: vec!["worker".into(), "wasm".into()], ..minimal(h) };
        assert_eq!(
            known.requires().unwrap(),
            Requires { eval: false, wasm: true, worker: true }
        );
    }

    /// ⛔ **R7.** A release we hold is republished **as its own bytes**. This
    /// module's struct is a view, and §2 preserves unknown fields — so a holder
    /// that re-encoded would publish a *different* release under the
    /// publisher's signature, and the one DRAFT 3 adds a field to is the one it
    /// would silently drop.
    #[test]
    fn a_held_release_is_republished_as_its_own_bytes() {
        use entity_ecf::{text, Value};
        let (h, _) = payload(b"x");
        // A release from a publisher running a later draft than we do.
        let data = entity_ecf::to_ecf(&Value::Map(vec![
            (Value::Text("publisher".into()), text("zPeer")),
            (Value::Text("id".into()), text("war")),
            (Value::Text("version".into()), text("1")),
            (Value::Text("name".into()), text("War")),
            (Value::Text("payload_kind".into()), text("web-document")),
            (Value::Text("payload".into()), ecf_hash(&h)),
            // §6 requests and a field nobody has written yet.
            (
                Value::Text("requests".into()),
                Value::Map(vec![(Value::Text("services".into()), Value::Array(vec![text("files")]))]),
            ),
            (Value::Text("minted_on_a_tuesday".into()), Value::Bool(true)),
        ]));
        let held = Entity::new(APP_RELEASE_TYPE, data).unwrap();

        let view = AppRelease::from_entity(&held).unwrap();
        assert_eq!(view.id, "war", "the fields we know are readable");
        // …and the view is NOT the release.
        assert_ne!(
            view.to_entity().data,
            held.data,
            "re-encoding a held release produced the same bytes by luck — this test is about the \
             fact that it cannot be relied on to; a holder republishes `held`, never `view`"
        );
        assert_ne!(view.to_entity().content_hash, held.content_hash);
    }

    #[test]
    fn an_app_id_is_the_convention_spelling() {
        for ok in ["weather", "world-radio", "a", "v86", "a-b-c"] {
            assert!(is_app_id(ok), "{ok}");
        }
        for bad in ["", "-x", "x-", "a--b", "Weather", "world radio", "app_1", "ünicode"] {
            assert!(!is_app_id(bad), "{bad}");
        }
        // …and the decoder refuses on it rather than publishing a path segment
        // nobody can address.
        let (h, _) = payload(b"x");
        let r = AppRelease { id: "World Radio".into(), ..minimal(h) };
        assert_eq!(
            AppRelease::from_entity(&r.to_entity()),
            Err(ReleaseError::BadAppId("World Radio".into()))
        );
    }
}
