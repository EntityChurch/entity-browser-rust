//! `app/application/catalog` — a publisher's current list
//! (`PROPOSAL-APP-CONVENTION-APPLICATION` **DRAFT 3** §2.4), the §3 paths it
//! lives at, and the two refusals that make a holder not a distributor.
//!
//! `B-62` increment 2. Increment 1 ([`crate::domain::apps::release`]) gave a reader a
//! release it can verify; **nothing could find one.** This is the entity that
//! lists them, the path convention that locates them, and the reader that
//! accepts the shape our own deployment still publishes.
//!
//! ## Strict on the catalog, lossy per entry — and the asymmetry is earned
//!
//! [`AppCatalog::from_entity`] **refuses** a catalog with no
//! `content_namespace` or no `entries` array (there is nothing to do with one),
//! and **drops** an entry it cannot read, recording why in
//! [`AppCatalog::dropped`]. ⛔ That second half is `B-69` in code: a `null` in
//! `entity-apps`' catalog — their `build.py` null-fills every `CATALOG_KEYS`
//! entry, so `"reach": null` is on 48 of 55 — made a *present-and-wrong* rule
//! refuse **the whole 55-app publish** at one app. A read path that refuses a
//! corpus because one entry is malformed turns a publisher's typo into an
//! outage for every other app in the list.
//!
//! **But a dropped entry is not a silent drop.** `dropped` is a field and not a
//! log line because a launcher has something to say with it (*"2 apps in this
//! catalog could not be read"*), and because the thing we were measured on in
//! `B-69` was a refusal nobody could see the reason for.
//!
//! ## R7 — the enforcement point, and why it is a constructor
//!
//! > **R7 [MUST NOT]** A host lists or binds an app it holds under its **own**
//! > `app/application/` namespace, or binds its blobs in its own published
//! > content namespace, as a side effect of fetching, caching, previewing or
//! > adopting it.
//!
//! Two structural answers rather than a review rule:
//!
//! 1. **A release's path is derived from the release** ([`release_path`] takes
//!    the [`AppRelease`], not a peer id), so there is no call that puts a
//!    foreign app under our own prefix. A held copy lives at **the publisher's**
//!    paths in our tree, which is where core §1.4 puts every cached remote
//!    entity and is what §3 says.
//! 2. **A catalog we publish cannot list a release we did not publish** —
//!    [`AppCatalog::listing`] refuses it and names the publisher
//!    ([`R7Violation`]). The content-namespace half follows the listing half:
//!    the blobs a catalog's entries name are bound in the namespace the catalog
//!    declares (§3), so a catalog that cannot list a foreign release cannot
//!    bind its blobs either.
//!
//! ⭐ **And the third answer, which is the one that actually holds today:** this
//! repo has no path from the content store to the published tree at all.
//! `AppsAxis` projects from an **authored source directory**
//! (`publish --ingest-apps` → `crate::domain::apps::ingest`), so a cached foreign app
//! is not republishable by construction — stated to arch on 2026-10-20 as a
//! correction to our own earlier claim. The two above are what keep that true
//! once a reader for somebody else's catalog exists.
//!
//! ## ⏳ The dual read, dated — `A-106`
//!
//! §8 says *"no compatibility shim — both sides move once"*, and we asked
//! whether a host's own rollover read is that shim. **Arch answered no**
//! (`A-106`): *"yes, with an end date in your code; never written, published,
//! served or accepted from a peer."* So [`read_catalog_entity`] accepts
//! `app/app-catalog` **and** `app/application/catalog`, our writer emits
//! exactly one shape, and [`DUAL_READ_UNTIL`] carries the date.
//!
//! **The dual read's real holder is a returning person's own browser**, not the
//! corpus: profiles hold app entities durably and nothing we run moves entities
//! already in somebody's profile. Every release that emits the old shape adds a
//! cohort of them.
//!
//! ## Not in increment 2
//!
//! Wiring the live publish path to emit this shape, the browse/adopt surface,
//! the subgraph fetch for a foreign publisher, `adoption` (§2.5) and R12's
//! re-key. The order and what is deliberately out of phase 1 are in
//! `docs/plans/DESIGN-2026-11-03-a-…` and `B-62`.

use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::apps::release::is_app_id;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use crate::domain::apps::release::AppRelease;

/// Catalog entity type — a publisher's current list (§2.4).
pub const APP_APPLICATION_CATALOG_TYPE: &str = "app/application/catalog";

/// The published-tree namespace this convention declares (§3), for
/// `GUIDE-PEER-CONCERNS-AND-NAMESPACES` §4.1b.
pub const APPLICATION_SUBPATH: &str = "app/application";

/// ⏳ **The end date of the dual read, in the source** (`A-106`).
///
/// By this date the deployed corpus has been republished in the §2.4 shape and
/// [`read_catalog_entity`]'s legacy arm is deleted — along with
/// `Requires::legacy_catalog_cutover` and
/// `ScriptSources::legacy_catalog_cutover`, which are dated to the same event
/// (`B-62` increment 4). **A compatibility path with no stated end becomes the
/// format.**
///
/// ⚠ It is not a timer that reds the suite: a gate that fails on a date fails
/// in a session that changed nothing, which teaches people to delete gates.
/// What is checkable is that the legacy arm has **exactly one entry point**
/// ([`the_dual_read_is_dated_and_has_one_entry_point`](tests)) and that this
/// constant is cited by the backlog row that owns the republish.
#[cfg(test)]
pub const DUAL_READ_UNTIL: &str = "2027-02-01";

/// `/{publisher}/app/application/catalog` (§3).
pub fn catalog_path(publisher: &str) -> String {
    format!("/{publisher}/{APPLICATION_SUBPATH}/catalog")
}

/// `/{publisher}/app/application/releases/{id}/` — every version of one app.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn releases_prefix(publisher: &str, id: &str) -> String {
    format!("/{publisher}/{APPLICATION_SUBPATH}/releases/{id}/")
}

/// `/{publisher}/app/application/releases/{id}/{release-hex}` (§3).
///
/// ⛔ **The publisher comes from the release, never from the caller** — that is
/// R7's first structural answer (see the module doc). `hash` is the release
/// entity's own hash, so *"rebinding a release path to different bytes is
/// detectable by any reader"* (R2).
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn release_path(release: &AppRelease, hash: &Hash) -> String {
    format!(
        "{}{}",
        releases_prefix(&release.publisher, &release.id),
        hash.to_hex()
    )
}

/// The **peer-relative key** half of [`catalog_path`] — `app/application/catalog`.
///
/// ⚠ **Derived from the path builder, never restated**, like
/// [`crate::domain::feed::signature_key`]: a publish writes peer-relative keys
/// (`publish_writer::write_entity` joins the peer segment itself) while a tree
/// read takes a qualified path, so this convention necessarily has two
/// spellings and only one of them may be authored. C15.
#[cfg(not(target_arch = "wasm32"))]
pub fn catalog_key(publisher: &str) -> String {
    strip_peer(&catalog_path(publisher), publisher)
}

/// The **peer-relative key** half of [`release_path`] —
/// `app/application/releases/{id}/{release-hex}`. Same derivation rule as
/// [`catalog_key`].
#[cfg(not(target_arch = "wasm32"))]
pub fn release_key(release: &AppRelease, hash: &Hash) -> String {
    strip_peer(&release_path(release, hash), &release.publisher)
}

/// `/{peer}/rest` → `rest`. Shared by the two key builders above so the
/// trimming cannot differ between them.
#[cfg(not(target_arch = "wasm32"))]
fn strip_peer(path: &str, peer: &str) -> String {
    path.trim_start_matches('/')
        .strip_prefix(peer)
        .unwrap_or(path)
        .trim_start_matches('/')
        .to_string()
}

/// **What a launcher watching one publisher's §2 apps must subscribe** — the
/// catalog it renders from, and the releases a player is read out of.
///
/// ⛔ **D27: a synchronous read of shared state is a read of a subscription.**
/// On the Worker arm a read lands in the cache mirror only for a subscribed
/// prefix, so a §2 path this window reads and does not watch reads **empty**
/// after a reload — and the symptom is *"it works when I try it"*, because
/// another window's subscription covered it. The deployed pair is
/// [`crate::domain::apps::paths::launcher_watch_prefixes`]; this is its §2 twin, and
/// ⏳ both live for exactly as long as [`DUAL_READ_UNTIL`].
///
/// ⚠ **Per publisher, not per set** — §2.4's catalog is one per publisher and
/// the releases prefix holds every app of theirs, so this is called once for a
/// publisher however many sets resolved to it.
///
/// ⚠ And the payload is NOT here: payloads are content, not tree entities, and
/// a content store is not a watched prefix.
pub fn application_watch_prefixes(publisher: &str) -> [String; 2] {
    [
        catalog_path(publisher),
        format!("/{publisher}/{APPLICATION_SUBPATH}/releases/"),
    ]
}

/// One entry — §2.4's `catalog-entry`.
///
/// The display copies exist *"so a launcher renders without fetching every
/// release"*. ⚠ **Where a held release disagrees, the release wins** (R3), so
/// nothing here may be used to decide what runs; [`CatalogEntry::release`] is
/// the authoritative field and the only required one besides the id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    /// §2.1's `app-id`. With the catalog's publisher it is the app's identity
    /// (R1) — **never on its own** (R12).
    pub id: String,
    /// The current release. **AUTHORITATIVE** (R3).
    pub release: Hash,
    pub name: Option<String>,
    pub glyph: Option<String>,
    pub category: Option<String>,
    /// `A-92`: the deployed catalog had no `description`, so browse-before-adopt
    /// had to fetch every release to show a line of text. DRAFT 3 added it.
    pub description: Option<String>,
    /// APPLICATION DRAFT 7 am. 1's `tags` display copy (`B-146`), read by
    /// [`crate::domain::apps::facets`]. Empty when the entry carries none, and then
    /// **absent on the wire** — a catalog without tags keeps its bytes.
    pub tags: Vec<String>,
}

/// Why one entry was dropped. **Carried, not logged** — see the module doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedEntry {
    /// The entry's `id` when it had a readable one, so a person can be told
    /// *which* app could not be read.
    pub id: Option<String>,
    pub why: EntryError,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryError {
    /// Not a CBOR map.
    NotAMap,
    /// `id` or `release` absent.
    MissingField(&'static str),
    /// `id` is not §2.1's `app-id`.
    BadAppId(String),
    /// ⛔ `release` is present and is not a content hash. The same shape R3
    /// refuses on a release's `payload`, one level up: an entry whose
    /// authoritative field is unreadable cannot be adopted, so it is dropped
    /// rather than listed with a release nobody can fetch.
    ReleaseNotAHash,
}

impl std::fmt::Display for EntryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAMap => write!(f, "entry is not a map"),
            Self::MissingField(k) => write!(f, "entry has no {k}"),
            Self::BadAppId(id) => write!(f, "entry id {id:?} is not an app-id"),
            Self::ReleaseNotAHash => {
                write!(f, "entry's release is present and is not a content hash (R3)")
            }
        }
    }
}

/// Why a whole catalog was refused. Both variants mean *there is nothing here a
/// reader can do*, which is the line between this and [`EntryError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    Malformed(String),
    MissingField(&'static str),
    /// ⏳ The dual read's other arm — the entity is a shape we read but this
    /// caller asked for the §2.4 one. Never a refusal of the *bytes*.
    NotThisShape(String),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(m) => write!(f, "catalog is malformed: {m}"),
            Self::MissingField(k) => write!(f, "catalog has no {k}"),
            Self::NotThisShape(t) => write!(f, "entity type {t:?} is not a §2.4 catalog"),
        }
    }
}

/// ⛔ **R7.** A catalog we publish listing a release we did not publish.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub struct R7Violation {
    /// Our own publisher id — the namespace the listing would have appeared in.
    pub ours: String,
    /// The release's publisher.
    pub theirs: String,
    pub id: String,
}

impl std::fmt::Display for R7Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "refusing to list {}'s app {:?} in {}'s catalog: a holder does not become a \
             distributor under its own name as a side effect of holding (R7). Republishing is \
             an explicit act, and a republished release is byte-identical and carries its \
             publisher's signature (R13)",
            self.theirs, self.id, self.ours
        )
    }
}

/// §2.4's `catalog`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppCatalog {
    /// Where every blob a listed release names is bound, on the live road
    /// (§3, R16). ⚠ **R16: a reader [MUST NOT] infer confidentiality from it.**
    /// On the static road there is no caller and no grant, so the publication
    /// *is* the grant and this field is advisory there.
    pub content_namespace: String,
    /// R15: the publisher's **claim** about itself. **[MUST NOT]** be presented
    /// as verified, and where two held publishers would render with the same
    /// name a host distinguishes them by something neither asserts.
    pub publisher_name: Option<String>,
    pub entries: Vec<CatalogEntry>,
    /// Entries this read could not use, with the reason. Empty is the normal
    /// case; non-empty is something a launcher says out loud.
    pub dropped: Vec<DroppedEntry>,
}

impl AppCatalog {
    /// Build the catalog **we** publish, from the releases we are publishing.
    ///
    /// ⛔ **This is R7's enforcement point** (APP-8): a release whose
    /// `publisher` is not `ours` is refused, named, and nothing is emitted. The
    /// check is here rather than in a reviewer's head because *"as a side
    /// effect of fetching, caching, previewing or adopting"* describes four
    /// code paths that do not look like publishing.
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn listing<'a>(
        ours: &str,
        content_namespace: impl Into<String>,
        publisher_name: Option<String>,
        releases: impl IntoIterator<Item = (&'a AppRelease, Hash)>,
    ) -> Result<Self, R7Violation> {
        let mut entries = Vec::new();
        for (release, hash) in releases {
            if release.publisher != ours {
                return Err(R7Violation {
                    ours: ours.to_string(),
                    theirs: release.publisher.clone(),
                    id: release.id.clone(),
                });
            }
            entries.push(CatalogEntry {
                id: release.id.clone(),
                release: hash,
                name: Some(release.name.clone()),
                glyph: release.glyph.clone(),
                category: release.category.clone(),
                description: release.description.clone(),
                tags: release.tags.clone(),
            });
        }
        Ok(Self {
            content_namespace: content_namespace.into(),
            publisher_name,
            entries,
            dropped: Vec::new(),
        })
    }

    /// The entry for one app id, if the catalog lists it.
    #[cfg(test)]
    pub fn entry(&self, id: &str) -> Option<&CatalogEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Read a §2.4 catalog. Strict on the catalog, lossy per entry — see the
    /// module doc.
    pub fn from_entity(entity: &Entity) -> Result<Self, CatalogError> {
        if entity.entity_type != APP_APPLICATION_CATALOG_TYPE {
            return Err(CatalogError::NotThisShape(entity.entity_type.clone()));
        }
        let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice())
            .map_err(|e| CatalogError::Malformed(e.to_string()))?;
        let map = value
            .as_map()
            .ok_or_else(|| CatalogError::Malformed("data is not a map".into()))?;
        let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);

        let content_namespace = get("content_namespace")
            .and_then(|v| v.as_text())
            .ok_or(CatalogError::MissingField("content_namespace"))?
            .to_string();
        let entries_value =
            get("entries").and_then(|v| v.as_array()).ok_or(CatalogError::MissingField("entries"))?;

        let mut entries = Vec::new();
        let mut dropped = Vec::new();
        for item in entries_value {
            match decode_entry(item) {
                Ok(e) => entries.push(e),
                Err(d) => dropped.push(d),
            }
        }
        Ok(Self {
            content_namespace,
            // ⚠ `null` is read as absent, not as a value — `B-69`'s lesson,
            // applied to the shape their build actually emits.
            publisher_name: get("publisher_name")
                .filter(|v| !matches!(v, ciborium::Value::Null))
                .and_then(|v| v.as_text())
                .map(str::to_string),
            entries,
            dropped,
        })
    }

    /// Encode the catalog **we** mint. Fixed key order, optionals omitted when
    /// absent, so the same list content-addresses identically on every host —
    /// and so a catalog whose apps declare no display copies encodes to the
    /// bytes it would have before those keys existed.
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn to_entity(&self) -> Entity {
        use entity_ecf::{text, Value};
        let mut f = vec![(
            Value::Text("content_namespace".into()),
            text(&self.content_namespace),
        )];
        if let Some(n) = &self.publisher_name {
            f.push((Value::Text("publisher_name".into()), text(n)));
        }
        let items: Vec<Value> = self
            .entries
            .iter()
            .map(|e| {
                let mut ef = vec![
                    (Value::Text("id".into()), text(&e.id)),
                    (
                        Value::Text("release".into()),
                        Value::Bytes(e.release.to_bytes().to_vec()),
                    ),
                ];
                for (k, v) in [
                    ("name", &e.name),
                    ("glyph", &e.glyph),
                    ("category", &e.category),
                    ("description", &e.description),
                ] {
                    if let Some(v) = v {
                        ef.push((Value::Text(k.into()), text(v)));
                    }
                }
                if !e.tags.is_empty() {
                    ef.push((
                        Value::Text(crate::domain::apps::format::TAGS_KEY.into()),
                        Value::Array(e.tags.iter().map(text).collect()),
                    ));
                }
                Value::Map(ef)
            })
            .collect();
        f.push((Value::Text("entries".into()), Value::Array(items)));
        Entity::new(APP_APPLICATION_CATALOG_TYPE, entity_ecf::to_ecf(&Value::Map(f))).unwrap()
    }
}

/// What a catalog read produced — ⏳ **the dual read** (`A-106`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))] // read by tests only
pub enum CatalogRead {
    /// §2.4, the shape our writer emits.
    Application(AppCatalog),
    /// ⏳ `app/app-catalog`, the shape the deployed corpus and every returning
    /// profile still carry. **Read, never written** — see [`DUAL_READ_UNTIL`].
    Legacy(crate::domain::apps::format::AppCatalog),
}

/// ⏳ **The dual read, and the ONE place the legacy shape is accepted.**
///
/// A reader takes both shapes during our own rollover; the writer emits exactly
/// one. Arch confirmed this is not §8's forbidden shim (`A-106`) on the
/// condition the end date is in the code — [`DUAL_READ_UNTIL`].
///
/// ⚠ **Dispatch is on the entity TYPE, never on the field set.** Two shapes
/// that are told apart by sniffing their contents are a format with two
/// spellings, which is the thing §8 actually forbids.
#[cfg(test)]
pub fn read_catalog_entity(entity: &Entity) -> Result<CatalogRead, CatalogError> {
    match entity.entity_type.as_str() {
        APP_APPLICATION_CATALOG_TYPE => {
            AppCatalog::from_entity(entity).map(CatalogRead::Application)
        }
        crate::domain::apps::format::APP_CATALOG_TYPE => Ok(CatalogRead::Legacy(
            crate::domain::apps::format::AppCatalog::from_entity(entity),
        )),
        other => Err(CatalogError::NotThisShape(other.to_string())),
    }
}

fn decode_entry(item: &ciborium::Value) -> Result<CatalogEntry, DroppedEntry> {
    let map = item.as_map().ok_or(DroppedEntry { id: None, why: EntryError::NotAMap })?;
    let get = |k: &str| map.iter().find(|(mk, _)| mk.as_text() == Some(k)).map(|(_, v)| v);
    let text = |k: &str| {
        get(k)
            .filter(|v| !matches!(v, ciborium::Value::Null))
            .and_then(|v| v.as_text())
            .map(str::to_string)
    };

    let id = text("id").ok_or(DroppedEntry { id: None, why: EntryError::MissingField("id") })?;
    if !is_app_id(&id) {
        return Err(DroppedEntry { id: Some(id.clone()), why: EntryError::BadAppId(id) });
    }
    let release = match get("release") {
        None => {
            return Err(DroppedEntry {
                id: Some(id),
                why: EntryError::MissingField("release"),
            })
        }
        Some(v) => match v.as_bytes().and_then(|b| Hash::from_bytes(b).ok()) {
            Some(h) => h,
            None => {
                return Err(DroppedEntry { id: Some(id), why: EntryError::ReleaseNotAHash })
            }
        },
    };
    Ok(CatalogEntry {
        id,
        release,
        name: text("name"),
        glyph: text("glyph"),
        category: text("category"),
        description: text("description"),
        // `B-146`: must-ignore when absent; a malformed list is no tags, never
        // a dropped entry (tags decide nothing that runs).
        tags: get(crate::domain::apps::format::TAGS_KEY)
            .map(crate::domain::apps::format::decode_tags)
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(publisher: &str, id: &str) -> AppRelease {
        AppRelease {
            publisher: publisher.to_string(),
            id: id.to_string(),
            version: "1".into(),
            replaces: None,
            name: format!("App {id}"),
            description: Some("a line".into()),
            category: Some("tool".into()),
            tags: Vec::new(),
            glyph: Some("★".into()),
            icon: None,
            preferred_size: None,
            payload_kind: crate::domain::apps::release::PayloadKind::WebDocument,
            requires_words: Vec::new(),
            payload: Hash::compute("system/content/blob", b"payload"),
            datasets: Vec::new(),
            requests: crate::domain::apps::requests::AppRequests::NOTHING,
            saves_format: None,
        }
    }

    fn hash(seed: &[u8]) -> Hash {
        Hash::compute(APP_APPLICATION_CATALOG_TYPE, seed)
    }

    #[test]
    fn the_section_3_paths_are_the_conventions_paths() {
        assert_eq!(catalog_path("2KAbc"), "/2KAbc/app/application/catalog");
        assert_eq!(releases_prefix("2KAbc", "chess"), "/2KAbc/app/application/releases/chess/");
        let r = release("2KAbc", "chess");
        let h = hash(b"r1");
        assert_eq!(
            release_path(&r, &h),
            format!("/2KAbc/app/application/releases/chess/{}", h.to_hex())
        );
    }

    /// ⛔ **R7's first structural answer.** A release's path is derived from the
    /// release, so there is no call that files a foreign app under our prefix —
    /// a held copy lives at **the publisher's** paths in our tree (core §1.4,
    /// §3). This gate is the one that would fail if a `peer_id` parameter were
    /// ever added for convenience.
    #[test]
    fn a_held_release_is_pathed_under_its_publisher_and_never_under_us() {
        let theirs = release("2KTheirs", "chess");
        let h = hash(b"r2");
        let p = release_path(&theirs, &h);
        assert!(p.starts_with("/2KTheirs/"), "{p}");
        assert!(!p.contains("2KOurs"), "{p}");
    }

    /// ⛔⛔ **R7's second, and `APP-8`.** *"A host [MUST NOT] list … an app it
    /// holds under its own `app/application/` namespace."* The constructor
    /// refuses, names both publishers, and emits nothing — and it refuses on
    /// the **first** foreign release rather than filtering, because a catalog
    /// silently missing an app is a different wrong answer.
    #[test]
    fn our_catalog_cannot_list_somebody_elses_release() {
        let ours = release("2KOurs", "calc");
        let theirs = release("2KTheirs", "chess");
        let h1 = hash(b"a");
        let h2 = hash(b"b");

        let ok = AppCatalog::listing(
            "2KOurs",
            "/2KOurs/system/content",
            Some("Ours".into()),
            vec![(&ours, h1)],
        )
        .expect("our own release lists");
        assert_eq!(ok.entries.len(), 1);
        assert_eq!(ok.entries[0].release, h1);

        let err = AppCatalog::listing(
            "2KOurs",
            "/2KOurs/system/content",
            None,
            vec![(&ours, h1), (&theirs, h2)],
        )
        .expect_err("R7: a holder does not become a distributor by listing");
        assert_eq!(err.theirs, "2KTheirs");
        assert_eq!(err.id, "chess");
        // The message is for a person, so it says what the rule is rather than
        // naming the rule only.
        assert!(err.to_string().contains("distributor"), "{err}");
    }

    #[test]
    fn a_catalog_round_trips_and_its_bytes_are_stable() {
        let r = release("2KOurs", "calc");
        let h = hash(b"c");
        let cat = AppCatalog::listing(
            "2KOurs",
            "/2KOurs/system/content",
            Some("Ours".into()),
            vec![(&r, h)],
        )
        .unwrap();
        let e = cat.to_entity();
        assert_eq!(e.entity_type, APP_APPLICATION_CATALOG_TYPE);
        let back = AppCatalog::from_entity(&e).unwrap();
        assert_eq!(back, cat);
        // Same list → same bytes → one blob in the store (dedup is the point).
        assert_eq!(cat.to_entity().content_hash, cat.to_entity().content_hash);
        assert_eq!(back.to_entity().content_hash, e.content_hash);
    }

    /// ⭐ `B-146` §4 — the release's `tags` reach the catalog entry, survive the
    /// round trip, and an entry without them carries no key (so the catalog a
    /// tagless publisher mints keeps its bytes). An entry written before tags
    /// existed decodes with none.
    #[test]
    fn tags_flow_from_the_release_into_the_entry_and_are_absent_when_empty() {
        let plain = release("2KOurs", "calc");
        let tagged = AppRelease {
            tags: vec!["category:tools".into(), "maturity:labs".into()],
            ..release("2KOurs", "abacus")
        };
        let cat = AppCatalog::listing(
            "2KOurs",
            "/2KOurs/system/content",
            None,
            vec![(&plain, hash(b"p")), (&tagged, hash(b"t"))],
        )
        .unwrap();
        assert_eq!(cat.entries[1].tags, tagged.tags, "the listing copies the release's tags");
        let back = AppCatalog::from_entity(&cat.to_entity()).unwrap();
        assert_eq!(back.entries[1].tags, tagged.tags);
        assert!(back.entries[0].tags.is_empty());

        // The tagless entry has no `tags` key on the wire.
        let value: ciborium::Value =
            ciborium::from_reader(cat.to_entity().data.as_slice()).unwrap();
        let entries = value
            .as_map()
            .unwrap()
            .iter()
            .find(|(k, _)| k.as_text() == Some("entries"))
            .and_then(|(_, v)| v.as_array())
            .unwrap()
            .clone();
        let has_tags = |i: usize| {
            entries[i].as_map().unwrap().iter().any(|(k, _)| k.as_text() == Some("tags"))
        };
        assert!(!has_tags(0) && has_tags(1));

        // Without the field, the bytes are the pre-tags bytes: listing only the
        // tagless release encodes exactly as it did before `B-146`.
        let only_plain = AppCatalog::listing("2KOurs", "/2KOurs/system/content", None, vec![(&plain, hash(b"p"))])
            .unwrap()
            .to_entity();
        let reread = AppCatalog::from_entity(&only_plain).unwrap();
        assert!(reread.entries[0].tags.is_empty());
        assert_eq!(reread.to_entity().content_hash, only_plain.content_hash);
    }

    /// The asymmetry: no `content_namespace` is a refusal (nothing to do with
    /// it), one bad entry is a drop (the other apps still list).
    #[test]
    fn a_catalog_refuses_and_an_entry_drops() {
        use entity_ecf::{text, Value};
        // No content_namespace at all.
        let bare = Entity::new(
            APP_APPLICATION_CATALOG_TYPE,
            entity_ecf::to_ecf(&Value::Map(vec![(
                Value::Text("entries".into()),
                Value::Array(vec![]),
            )])),
        )
        .unwrap();
        assert_eq!(
            AppCatalog::from_entity(&bare),
            Err(CatalogError::MissingField("content_namespace"))
        );

        // Four entries: one good, one with a non-hash release, one with a bad
        // id, one that is not a map. ⭐ The good one must survive all three —
        // that is `B-69`, where one bad entry refused a 55-app publish.
        let good = Value::Map(vec![
            (Value::Text("id".into()), text("calc")),
            (
                Value::Text("release".into()),
                Value::Bytes(hash(b"ok").to_bytes().to_vec()),
            ),
            // `null` where a display copy would be — the exact shape
            // `entity-apps`' build emits for an unset key.
            (Value::Text("description".into()), Value::Null),
        ]);
        let not_a_hash = Value::Map(vec![
            (Value::Text("id".into()), text("inline")),
            (Value::Text("release".into()), text("deadbeef")),
        ]);
        let bad_id = Value::Map(vec![
            (Value::Text("id".into()), text("Not An Id")),
            (
                Value::Text("release".into()),
                Value::Bytes(hash(b"x").to_bytes().to_vec()),
            ),
        ]);
        let cat = Entity::new(
            APP_APPLICATION_CATALOG_TYPE,
            entity_ecf::to_ecf(&Value::Map(vec![
                (Value::Text("content_namespace".into()), text("/2KOurs/system/content")),
                (
                    Value::Text("entries".into()),
                    Value::Array(vec![good, not_a_hash, bad_id, text("not a map")]),
                ),
            ])),
        )
        .unwrap();
        let read = AppCatalog::from_entity(&cat).expect("a bad entry is not a bad catalog");
        assert_eq!(read.entries.len(), 1, "the good entry must survive: {read:?}");
        assert_eq!(read.entries[0].id, "calc");
        assert_eq!(read.entries[0].description, None, "a null display copy reads as absent");
        assert_eq!(read.dropped.len(), 3);
        assert_eq!(read.dropped[0].why, EntryError::ReleaseNotAHash);
        assert_eq!(read.dropped[0].id.as_deref(), Some("inline"));
        assert!(matches!(read.dropped[1].why, EntryError::BadAppId(_)));
        assert_eq!(read.dropped[2].why, EntryError::NotAMap);
    }

    /// ⏳ `A-106`. Both shapes read, **by entity type**, through one function —
    /// and the date is in the source beside it.
    #[test]
    fn the_dual_read_is_dated_and_has_one_entry_point() {
        // The new shape.
        let r = release("2KOurs", "calc");
        let new = AppCatalog::listing("2KOurs", "/2KOurs/system/content", None, vec![(&r, hash(b"d"))])
            .unwrap()
            .to_entity();
        assert!(matches!(read_catalog_entity(&new), Ok(CatalogRead::Application(_))));

        // The deployed shape, built by the module that owns it.
        let legacy = crate::domain::apps::format::AppCatalog {
            entries: vec![crate::domain::apps::format::AppEntry {
                id: "calc".into(),
                name: "Calculator".into(),
                ..Default::default()
            }],
        }
        .to_entity();
        match read_catalog_entity(&legacy) {
            Ok(CatalogRead::Legacy(c)) => assert_eq!(c.entries.len(), 1),
            other => panic!("the deployed catalog shape must still read: {other:?}"),
        }

        // Anything else is refused by TYPE, not sniffed.
        let alien = Entity::new("app/application/release", b"\xa0".to_vec()).unwrap();
        assert!(matches!(read_catalog_entity(&alien), Err(CatalogError::NotThisShape(_))));

        // The expiry is a date a person can read, and it is this module's.
        assert_eq!(DUAL_READ_UNTIL.len(), 10, "DUAL_READ_UNTIL is a YYYY-MM-DD date");
        assert!(DUAL_READ_UNTIL.starts_with("202"), "{DUAL_READ_UNTIL}");
    }

    /// R16, as a gate on the only field that could be misread as a privacy
    /// claim: the reader records it and nothing in this module treats it as a
    /// boundary. The sentence that matters is in the field's own doc, and this
    /// asserts the value survives a round trip unaltered — never normalized,
    /// never defaulted to something that looks scoped.
    #[test]
    fn the_content_namespace_is_carried_verbatim_and_grants_nothing() {
        let r = release("2KOurs", "calc");
        for ns in ["/2KOurs/system/content", "weird but theirs", ""] {
            let cat = AppCatalog::listing("2KOurs", ns, None, vec![(&r, hash(b"e"))]).unwrap();
            let back = AppCatalog::from_entity(&cat.to_entity());
            if ns.is_empty() {
                // An empty namespace is still a value the publisher wrote; it
                // is not our business to invent one.
                assert_eq!(back.unwrap().content_namespace, "");
            } else {
                assert_eq!(back.unwrap().content_namespace, ns);
            }
        }
    }
}
