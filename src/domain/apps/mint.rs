//! Mint the §2 shape from a publisher's `dist/` — the **writer** half of the
//! cutover (`PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 §8).
//!
//! `B-62` increment 6a. Increments 1–5 built every type the new shape needs;
//! this is the one function that turns *what the publisher authored* into
//! *what §3 publishes*: a release entity per app, its payload as a content
//! blob, a §2.3 dataset index per asset bundle, and §2.4's catalog over the
//! lot.
//!
//! ⛔⛔ **Pure, and deliberately not wired to the projection.** The flip — the
//! commit where `publish --ingest-apps` emits these bytes instead of
//! `app/app-catalog` + `app/app-bundle` — is **its own commit**, because it is
//! wire-visible and a bisect over two wire-visible changes in one window stops
//! working (`B-45`'s pin move is the other one in flight). What is here is the
//! part that can be gated exhaustively without a tree, a projection or a
//! browser.
//!
//! ## ⭐ The gate that is the whole point: every declaration survives
//!
//! `AP74` — *a cutover is safe only once the new shape can express everything
//! the old one declared; count declarations, not types.* The per-diff question
//! is executable here:
//! [`every_deployed_declaration_lands_somewhere_on_the_minted_release`](tests)
//! takes an entry that declares **all** of them and asserts each one arrives,
//! and [`mint_release`] destructures [`AppEntry`] **exhaustively, with no
//! `..`** — so a field added to the deployed entry is a compile error here
//! until someone decides where it lands.
//!
//! ## ⭐ The two inputs, and why the tree is not one of them
//!
//! §8: *"`version` in the source manifest, not catalogued | **required** in the
//! release"*. So a release needs **both** the catalog entry (`index.json`,
//! which `read_dist` already parses) **and the app's source manifest** —
//! `version`, `x-opens` and `x-mounts` live only there. Measured at
//! `entity-apps` `d263c2f9`: `dist/source/{apps,games}/{id}/manifest.json`
//! exists for **55 of 55** catalog entries and **all 55 carry `version`**, so
//! the required field has a real source and nothing has to be invented.
//!
//! ⛔ **A tree read cannot mint.** [`crate::domain::apps::read::read_app_set`] rebuilds
//! `IngestedApps` from the **deployed entities**, which never carried
//! `version`, `x-opens` or `x-mounts` — so an app reached that way is refused
//! by name ([`MintError::NoSourceDeclarations`]) rather than minted with a
//! made-up label. ⚠ **Consequence for the operator, and it is the kind of thing
//! that is found at 2 a.m. otherwise: the first §2 publish must ingest from the
//! publisher's `dist/`** (`--ingest-apps=<dir>`), not re-project what is already
//! in this profile's tree.
//!
//! ## ⚠ The one declaration the mint WIDENS, and why it is visible
//!
//! `requires` (§5.1) is the opposite problem from `version`: the deployed
//! catalog **cannot** declare `wasm` or `worker` at all
//! ([`crate::domain::apps::app_reach::Requires::granted_for_deployed`] is the host-side
//! reading that kept the VM, audio and wasm apps alive), and the manifests did
//! not carry them either. So a mint had three choices and two of them are wrong:
//!
//! | mint | result |
//! |---|---|
//! | `requires` from `x-eval` only | ⛔ every VM / audio / wasm app goes dark on a **conformant** host, which is `B-55` again by format change |
//! | derive it by scanning the bytes | ⛔ §7's *declared, never derived* — `APP-22` is the check that forbids exactly this |
//! | ⭐ carry the cutover reading, **and say so** | over-declares `wasm`/`worker` for apps that do not need them; breaks nothing, and is a true description of what this host grants today |
//!
//! ⇒ the third, with [`MintNote::RequiresWidenedByTheCutover`] carried per app
//! so a publish **reports** it rather than a reader discovering it, and with the
//! ask routed to `entity-apps` (declare `requires` per app, the way `reach` was
//! added on our last finding). ⛔ **Under-declaring is the only option that
//! breaks an app on somebody else's host**, which is what settles it.
//!
//! ## ⭐⭐ 2026-11-05 — the ask was answered, so the widening is gone
//!
//! **`entity-apps` declared them** (`AP-16`): `x-wasm` on five apps and
//! `x-worker` on six, in their source manifests **and** in `dist/index.json`,
//! because `build.py` passes the whole `x-` family into the catalog. So the
//! table above now resolves to its **first** row for their corpus — `requires`
//! is what the publisher declared, and 49 of 55 releases stop carrying two
//! capabilities nobody asked for.
//!
//! ⛔ **What did NOT happen is the deletion `B-82` called for.** A dist (or a
//! catalog already in a returning profile's tree) that predates 2026-11-04
//! carries neither key, and reading that silence as *"declares nothing"* takes
//! the three VMs, `llm-chat`, `iade` and `iptv` dark — `B-55` a third time, by
//! vocabulary. ⇒ [`crate::domain::apps::app_reach::CatalogVocabulary`] scopes the widening to
//! a producer that **demonstrably cannot** spell the keys, derived from the
//! population and never dated by hand (`AP77`).
//!
//! ⚠ **And the unit is the PUBLISHER's build, not a set** — all six declarers
//! are `type: "tool"`, so a per-set derivation widens all 17 canvas games.
//! [`mint_publication`] carries the reasoning at the one line that gets it right.

#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use std::sync::Arc;

use entity_entity::Entity;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use entity_hash::Hash;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use entity_store::{ContentStore, MemoryContentStore};

#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use crate::domain::apps::assets::IngestedBundle;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use crate::domain::apps::catalog::{AppCatalog, R7Violation};
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use crate::domain::apps::datasets::dataset_for_bundle;
use crate::domain::apps::datasets::DatasetError;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use crate::domain::apps::format::AppEntry;
use crate::domain::apps::release::AppRelease;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use crate::domain::apps::release::PayloadKind;
use crate::domain::apps::requests::DroppedRequest;
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
use crate::domain::apps::requests::AppRequests;

/// The declarations that live **only** in the app's source manifest, not in the
/// publisher's catalog (§8's `version` row, plus `B-57`'s `x-opens` and §8's
/// `x-mounts`).
///
/// Held as the authored JSON rather than parsed into a third format: the two
/// `x-` readers in [`crate::domain::apps::requests`] already take JSON, and that module
/// holds the whole deployed→§6 mapping on purpose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub struct SourceDeclarations {
    /// §2.1's `version` — **required in a release**, and a label for people.
    pub version: Option<String>,
    /// `x-opens` → §6.3's handles.
    pub opens: Option<serde_json::Value>,
    /// `x-mounts` → §6.2's mounts.
    pub mounts: Option<serde_json::Value>,
    /// ⏳ entity-apps' `x-handles` — what the app takes from a hand (`B-250`).
    pub handles: Option<serde_json::Value>,
    /// ⏳ entity-apps' `x-hands` — what the app hands on (`B-250`).
    pub hands: Option<serde_json::Value>,
    /// ⭐ §5.1's `requires` **list**, authored where a publisher can say the
    /// thing the deployed catalog cannot: *I speak this vocabulary and I need
    /// none of it.*
    ///
    /// ⛔⛔ **Why this had to exist, and it is a hole this repo printed
    /// instructions for and never closed.** [`CatalogVocabulary::of`]
    /// ([`crate::domain::apps::app_reach`]) derives *"can this catalog say `wasm`/`worker`"*
    /// from whether any entry declares one **true** — so a publisher whose apps
    /// genuinely need no code capability can never demonstrate the vocabulary,
    /// lands in the [`MintNote::RequiresWidenedByTheCutover`] arm **forever**,
    /// and has both capabilities disclosed against every app they ship. The
    /// note's own remedy reads *"the fix is a `requires` in the source
    /// manifest"* — and nothing read one. ⇒ **the one escape was to claim a
    /// capability you do not need**, which is the inverse of `APP-22`.
    ///
    /// ⚠ **`[]` is the load-bearing value, not the empty case.** An absent
    /// `requires` is *said nothing* and keeps the dated widening (so a
    /// pre-`AP-16` catalog is untouched and `B-55` does not recur); an empty
    /// array is *declared, and the answer is none*, which is authoritative.
    /// Those are two different facts and this is the only field that can tell
    /// them apart.
    ///
    /// Held as authored JSON for the struct's stated reason; parsed in
    /// [`mint_release`], where [`MintError`] can carry a publisher-side refusal.
    pub requires: Option<serde_json::Value>,
}

/// The publisher's own source roots inside `dist/source/`, in the order
/// `entity-apps`' `build.py` scans them (`SOURCE_ROOTS`, *"a game is just an app
/// whose genre is canvas-game"*).
///
/// ⚠ **Theirs, not ours.** These are directory names in somebody else's dist —
/// `crate::domain::apps::paths::APP_SETS` is the launcher's two sets and answers a
/// different question, and the two happening to share a word is exactly the
/// confusion `apps::paths` warns about for type tags and tree paths.
#[cfg(not(target_arch = "wasm32"))]
pub const SOURCE_ROOTS: [&str; 2] = ["apps", "games"];

/// The source manifest key carrying `x-opens` (1 declarer at `d263c2f9`).
#[cfg(not(target_arch = "wasm32"))]
pub const OPENS_KEY: &str = "x-opens";
/// The source manifest key carrying `x-mounts` (0 declarers at `d263c2f9`).
#[cfg(not(target_arch = "wasm32"))]
pub const MOUNTS_KEY: &str = "x-mounts";
/// ⭐ The source manifest key carrying §5.1's `requires` list — **not** an `x-`
/// key, because it is the convention's own spelling and not a deployed-shape
/// extension being mapped onto it. 0 declarers in `entity-apps` today.
#[cfg(not(target_arch = "wasm32"))]
pub const REQUIRES_KEY: &str = "requires";

impl SourceDeclarations {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_manifest(manifest: &serde_json::Value) -> Self {
        Self {
            version: manifest.get("version").and_then(|v| v.as_str()).map(str::to_string),
            opens: manifest.get(OPENS_KEY).cloned(),
            mounts: manifest.get(MOUNTS_KEY).cloned(),
            handles: manifest.get(crate::domain::apps::app_hand::HANDLES_KEY).cloned(),
            hands: manifest.get(crate::domain::apps::app_hand::HANDS_KEY).cloned(),
            // ⚠ `null` is ABSENT, which is `parse_reach`'s `B-69` lesson one
            // key over: a producer that emits every key in a closed list writes
            // `null` for the ones the manifest does not carry, and reading that
            // as *"declared, and the answer is none"* would silently narrow
            // every app in such a corpus.
            requires: manifest.get(REQUIRES_KEY).filter(|v| !v.is_null()).cloned(),
        }
    }
}

/// Read one app's source manifest out of a publisher's `dist/`.
///
/// `dist/source/{root}/{id}/manifest.json`, tried over [`SOURCE_ROOTS`] — the
/// publisher's own two roots. ⚠
/// **Keyed by the app id and not by the catalog's `type`**: the root an app
/// lives under is the publisher's layout, and `set_for_type` answers a
/// different question (which of *our* two launcher sets it belongs to).
///
/// `None` means *no manifest in this dist*, which is a refusal one level up and
/// never a release with an invented version.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_source_declarations(dist: &Path, id: &str) -> Option<SourceDeclarations> {
    for root in SOURCE_ROOTS {
        let path = dist.join("source").join(root).join(id).join("manifest.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(v) => return Some(SourceDeclarations::from_manifest(&v)),
            Err(e) => {
                tracing::warn!(id = %id, path = %path.display(), error = %e, "mint: source manifest does not parse");
                return None;
            }
        }
    }
    None
}

/// Something the mint had to **decide**, carried per app so a publish reports
/// it. ⚠ Not an error: every note here describes a release that is correct and
/// a reader that will be fine.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub enum MintNote {
    /// ⚠ The module doc's table: `wasm` / `worker` are declared because the
    /// deployed shape could not, not because the publisher asked.
    ///
    /// ⭐ **Since `B-82` this fires only for a producer whose whole build
    /// declares neither key** — `entity-apps` at `fc6b7f343` does, so this note
    /// is now silent for their corpus and the row that reports it is a real
    /// signal again rather than 55 copies of the same sentence.
    RequiresWidenedByTheCutover { words: Vec<&'static str> },
    /// ⛔ This release declares `worker`, and **DRAFT 4 means something narrower
    /// by the word than the app does**: `worker` is a worker started from a
    /// shipped file, and a `blob:` worker is `eval` (§5.1, `A-111`). Reported so
    /// the publisher hears it; never rewritten here (`APP-22`).
    WorkerIsEvalUntilItShipsAsAFile,
    /// A request in the source manifest that §6 could not read. Dropped on the
    /// way in, with the reason — `requests`' rule, surfaced at mint time where
    /// the publisher can still fix it.
    DroppedRequest(DroppedRequest),
    /// The deployed `saves: true` says the app keeps saves and names **no**
    /// format version; §2.1 has one place for it, so the mint writes
    /// `save_format: 0` meaning *the publisher named none*. ⛔ A host
    /// **[MUST NOT]** act on the number either way (§2.1).
    SavesFormatUndeclared,
    /// ⭐ **This app's `category` decides a launcher chip and no chip maps it**
    /// ([`crate::domain::apps::category::unmapped_category`]) — `B-100`'s detector.
    ///
    /// ⚠ **A report, never a refusal**, and the split matters: an unmapped
    /// category costs this app its **chip**, never its listing — it lands in
    /// `other`, a real chip that shows it. Same line `B-69` draws one layer up
    /// (*one publisher's broken manifest costs that app, never the list*), and
    /// the opposite of the `requires` refusal beside it, which fails closed
    /// because R4 makes a wrong capability a safety question.
    CategoryHasNoCoarseChip { category: String },
}

impl std::fmt::Display for MintNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RequiresWidenedByTheCutover { words } => write!(
                f,
                "declares requires {:?} because the deployed catalog has no way to say them — not \
                 because this app asked. Under-declaring would take it dark on a conformant host \
                 (B-55 by format change); the fix is a `requires` in the source manifest",
                words
            ),
            Self::DroppedRequest(d) => write!(
                f,
                "a request was dropped on the way into §6 ({:?} {:?}): {}",
                d.kind, d.named, d.why
            ),
            Self::SavesFormatUndeclared => write!(
                f,
                "keeps saves and declares no format version; minted as save_format 0, which a host \
                 must not act on"
            ),
            Self::CategoryHasNoCoarseChip { category } => write!(
                f,
                "declares category {category:?}, which no launcher chip maps, so it shows under \
                 \"Other\" rather than a chip of its own. Costs the app its chip, never its \
                 listing. The fix is ours — a coarse arm in `apps::category` — and this line \
                 exists because nothing else in the system could tell us the value appeared"
            ),
            Self::WorkerIsEvalUntilItShipsAsAFile => write!(
                f,
                "declares `worker`, which DRAFT 4 §5.1 binds to a worker started from a SHIPPED \
                 FILE — a `blob:` worker is `eval`. A one-document payload has no other URL, so \
                 this app needs `eval` on a conformant host until its workers ship as files in a \
                 §5.2 file set. Not rewritten here: deriving `eval` from `x-worker` is exactly \
                 what APP-22 forbids"
            ),
        }
    }
}

/// Why one app could not be minted. **Every variant names an input that is
/// missing or unusable**, so each one is a publisher-side fix rather than a
/// thing a reader has to tolerate.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub enum MintError {
    /// ⛔ No source manifest for this app in this dist — see the module doc:
    /// a tree read cannot mint, and neither can a dist without its `source/`.
    NoSourceDeclarations(String),
    /// ⛔ §2.1 makes `version` required and the manifest has none. **Not
    /// invented**: a release labelled `"1"` for a person reading it is a false
    /// claim about somebody else's app.
    NoVersion(String),
    /// ⛔ §2.3 / R9 refused one of the app's datasets — `x-assets` carries a
    /// bundle name §2.3 cannot spell, almost always.
    Dataset { id: String, why: DatasetError },
    /// ⛔ The source manifest carries a `requires` this reader cannot use.
    ///
    /// **Present and wrong is an error**, which is `parse_reach`'s and
    /// `parse_bundle_names`' rule and lands hardest here: `requires` is the one
    /// field R4 **fails closed** on, so a word we cannot read becomes a release
    /// no conformant host will run — and from the person's side that is the app
    /// looking broken rather than the manifest looking wrong. The publisher is
    /// the only party who can tell those apart, and only while the manifest is
    /// open, which is now.
    BadRequires { id: String, why: String },
}

impl std::fmt::Display for MintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSourceDeclarations(id) => write!(
                f,
                "app {id:?}: no source manifest in this dist (source/{{apps,games}}/{id}/manifest.json). \
                 §2.1's `version` lives there, so this app cannot be minted — ingest from the \
                 publisher's dist rather than re-projecting a tree"
            ),
            Self::NoVersion(id) => write!(
                f,
                "app {id:?}: the source manifest declares no `version`, which §2.1 requires on a \
                 release. Not invented — a version is a label a person reads"
            ),
            Self::Dataset { id, why } => write!(f, "app {id:?}: {why}"),
            Self::BadRequires { id, why } => write!(
                f,
                "app {id:?}: the source manifest's `requires` cannot be read ({why}). §5.1's \
                 vocabulary is [\"eval\", \"wasm\", \"worker\"]; `[]` declares none and is the \
                 value a publisher who needs no code capability wants. Refused rather than \
                 widened, because R4 fails closed on this field"
            ),
        }
    }
}

/// Read §5.1's `requires` **list** out of a source manifest into the resolved
/// [`Requires`](crate::domain::apps::app_reach::Requires).
///
/// ⚠ **An empty array is the whole point and is NOT an error** — it is the
/// publisher saying *this app needs no code capability*, which is the one fact
/// a deployed catalog structurally cannot express
/// ([`SourceDeclarations::requires`]).
///
/// ⛔ An unknown word is refused HERE rather than carried. `AppRelease` holds
/// `requires` as raw words precisely so a **reader** can fail closed on a
/// capability from the future (R4) — but that is a reader tolerating somebody
/// else's bytes. We are the author, the publisher is present, and minting a
/// release that no conformant host will run is not a service to them.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
fn requires_from_source(
    v: &serde_json::Value,
    app_id: &str,
) -> Result<crate::domain::apps::app_reach::Requires, MintError> {
    let bad = |why: String| MintError::BadRequires { id: app_id.to_string(), why };
    let arr = v
        .as_array()
        .ok_or_else(|| bad("it must be an array of capability words".into()))?;
    let mut words: Vec<&str> = Vec::new();
    for item in arr {
        let w = item
            .as_str()
            .ok_or_else(|| bad(format!("it holds a non-string entry {item}")))?;
        words.push(w);
    }
    crate::domain::apps::app_reach::Requires::from_entries(&words)
        .map_err(|e| bad(format!("unknown capability {:?}", e.0)))
}

/// One app, minted: the release, its entity, and every content entity the
/// release names that did not already exist.
///
/// **The content is a return value** for `assets::read_bundle_dir`'s reason
/// (`AP44`): the projection must write it and the signed root must commit to it,
/// and a function that only computed hashes would leave that to whoever
/// remembered.
#[derive(Debug, Clone)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub struct MintedApp {
    pub release: AppRelease,
    /// The release entity. ⭐ **Its hash is the app's identity** at this
    /// version — what §2.4's entry pins and what an adoption record records.
    pub entity: Entity,
    /// The payload blob + its chunks, and one `app/application/dataset-index`
    /// per asset bundle. ⚠ The dataset **files'** closure is not here: it is
    /// already carried by [`IngestedBundle::content`], and duplicating it would
    /// double every VM image in the projection.
    pub content: Vec<Entity>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the publisher's half (native); a browser never builds it
    pub notes: Vec<MintNote>,
}

impl MintedApp {
    /// The §3 path this release is published at.
    #[cfg(any(test, feature = "demo-apps"))]
    pub fn release_path(&self) -> String {
        crate::domain::apps::catalog::release_path(&self.release, &self.entity.content_hash)
    }
}

/// ⭐ **The catalog's `content_namespace` (§2.4, R16), as this host can honestly
/// fill it today.**
///
/// §3 gives the field one job — *"where every blob a listed release names is
/// bound, on the **live** road"* — and says that on the static road *"the
/// publication is the grant"* and this is advisory. Our app publish is the
/// static road, so the value names the namespace our own peer binds content in:
/// the content extension's default, `/{publisher}/system/content`.
///
/// ⚠ **A dedicated namespace is what R16 and `SHARE-10` actually want** (*"a
/// publisher granting this through a `default` policy entry exposes more than
/// the namespace; grant the namespace path itself"*) — and declaring
/// `…/system/content/apps` today would name a namespace **nothing binds into**,
/// which is worse than a wide-but-true answer: a live reader would call it and
/// get nothing. ⇒ the narrow namespace is a **live-road** item, and it is the
/// ingest side that has to bind there first (`B-62`).
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn content_namespace_for(publisher: &str) -> String {
    format!("/{publisher}/system/content")
}

/// Mint one app's release.
///
/// ⛔ The `AppEntry` destructure is **exhaustive with no `..`** — the module
/// doc's reason, and `from_legacy_entry`'s rule one layer up.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn mint_release(
    publisher: &str,
    entry: &AppEntry,
    decls: &SourceDeclarations,
    vocabulary: crate::domain::apps::app_reach::CatalogVocabulary,
    html: &str,
    assets: &[IngestedBundle],
) -> Result<MintedApp, MintError> {
    let AppEntry {
        id,
        name,
        description,
        saves,
        category,
        glyph,
        icon,
        size,
        app_type,
        // The four that are §6 requests, read by `from_legacy_entry` below —
        // named here so the destructure stays exhaustive.
        files: _,
        workspace: _,
        fs: _,
        reach: _,
        // `x-assets` → §2.3 `datasets`, placed from `assets` below rather than
        // from these names: the names alone cannot carry an index.
        assets: declared_bundles,
        requires,
        // `B-146`: presentation, copied to the release as authored.
        tags,
    } = entry;

    let version = decls
        .version
        .clone()
        .ok_or_else(|| MintError::NoVersion(id.clone()))?;

    let mut notes = Vec::new();

    // §6: services + reach off the deployed entry, handles and mounts off the
    // source manifest. One module owns all three mappings.
    let (mut requests, gaps) = AppRequests::from_legacy_entry(entry);
    let (opens, dropped_opens) = crate::domain::apps::requests::opens_from_legacy_opens(
        decls.opens.as_ref(),
    );
    let (mounts, dropped_mounts) =
        crate::domain::apps::requests::mounts_from_legacy_mounts(decls.mounts.as_ref());
    requests.opens = opens;
    requests.mounts = mounts;
    for d in dropped_opens.into_iter().chain(dropped_mounts) {
        notes.push(MintNote::DroppedRequest(d));
    }
    // ⏳ `B-250`: the hand's two declarations ride beside `x-opens`, which an
    // `open` row that names no type inherits at read.
    for (key, raw, slot) in [
        (crate::domain::apps::app_hand::HANDLES_KEY, decls.handles.as_ref(), &mut requests.handles),
        (crate::domain::apps::app_hand::HANDS_KEY, decls.hands.as_ref(), &mut requests.hands),
    ] {
        let (rows, dropped) = crate::domain::apps::app_hand::decls_from_json(raw);
        *slot = rows;
        for _ in 0..dropped {
            notes.push(MintNote::DroppedRequest(DroppedRequest {
                kind: crate::domain::apps::requests::RequestKind::Hand,
                named: Some(key.to_string()),
                why: crate::domain::apps::requests::RequestError::MissingField("verb"),
            }));
        }
    }
    // ⚠ `requests.dropped` is a READER's field and is never encoded; a mint
    // reports its drops as notes instead, where the publisher can act.
    requests.dropped.clear();
    // The `x-assets` gap is discharged by `datasets` below, not carried: the
    // names are the input to `dataset_for_bundle`, which is where they land.
    debug_assert!(
        gaps.len() == usize::from(!declared_bundles.is_empty()),
        "the only legacy gap is x-assets, and it is discharged here"
    );

    // §2.3: one dataset per declared bundle, with its index entity.
    let mut datasets = Vec::new();
    let mut content = Vec::new();
    for bundle in assets.iter().filter(|b| &b.app_id == id) {
        let (dataset, index) = dataset_for_bundle(&bundle.bundle, &bundle.index)
            .map_err(|why| MintError::Dataset { id: id.clone(), why })?;
        datasets.push(dataset);
        content.push(index);
    }

    // R3: the payload is a content blob, never inline — chunked with the app
    // tier's existing chunker, so this module adds no constant (`B-60`).
    let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
    let (payload_entry, closure) = crate::domain::apps::assets::stage_bytes(html.as_bytes(), &store)
        .expect("staging a document in a memory store cannot fail");
    content.extend(closure);

    // ⭐ §5.1 authored at the source, which OUTRANKS both the deployed entry and
    // the vocabulary: the publisher wrote the convention's own field, so there
    // is nothing left to infer and nothing to widen. This is the only input
    // that can express *"declared, and the answer is none"* — see
    // [`SourceDeclarations::requires`] for why the deployed shape cannot.
    let declared = match decls.requires.as_ref() {
        Some(v) => Some(requires_from_source(v, id)?),
        None => None,
    };
    // §5.1, and the module doc's table: the cutover reading, said out loud —
    // now only for a producer whose build cannot spell the keys at all, AND
    // which did not author the field either.
    let (resolved, widened) = match declared {
        Some(d) => (d, Vec::new()),
        None => {
            let resolved = requires.granted_for_deployed(vocabulary);
            let widened: Vec<&'static str> = resolved
                .to_entries()
                .into_iter()
                .filter(|w| !requires.to_entries().contains(w))
                .collect();
            (resolved, widened)
        }
    };
    if !widened.is_empty() {
        notes.push(MintNote::RequiresWidenedByTheCutover { words: widened });
    }
    // ⚠ The authored declaration replaces the deployed reading for everything
    // downstream, the `worker`-is-`eval` note below included — a publisher who
    // authored `requires` is the one being talked to, and the note has to be
    // about what THEY wrote.
    let requires = &declared.unwrap_or(*requires);
    // ⛔⛔ **The declaration is true and the WORD is lagging** — DRAFT 4 §5.1
    // binds `worker` to a worker started from a shipped file and makes a
    // `blob:` worker `eval`, and every one of the six declarers starts its
    // worker from a `blob:` because a one-document payload has no other URL
    // (`A-111`). Arch's words: *"the six `x-worker` apps are `eval` until their
    // workers ship as files."*
    //
    // ⚠ **Reported, never rewritten.** Minting `eval` off an `x-worker` key
    // would be deriving the single widest capability in the vocabulary from a
    // narrower declaration — §7's *declared, never derived* (`APP-22`), and
    // `eval` is the one a host **[SHOULD]** disclose before running. The fix is
    // the publisher's (declare `eval`, or ship the workers as files, per arch's
    // own interim) and it is routed; what is ours is to say so at the one moment
    // a publisher is looking at the output.
    //
    // ⚠ **Keyed on what the PUBLISHER declared, not on what was resolved.** The
    // widened arm grants `worker` to every app in a pre-`AP-16` catalog
    // including the 49 that start none, and telling a publisher *"your
    // calculator's worker should be `eval`"* is noise about a word they never
    // wrote — the widening note beside it already says the word is not theirs.
    if requires.worker {
        notes.push(MintNote::WorkerIsEvalUntilItShipsAsAFile);
    }

    let saves_format = saves.then(|| {
        notes.push(MintNote::SavesFormatUndeclared);
        0
    });

    // ⭐ `B-100`'s detector, at the one moment the publisher is looking at the
    // output. ⚠ **The set is derived from the deployed `type`, not assumed** —
    // `set_for_type` is the one place the games/apps split is decided, and the
    // fold's *set wins over category* rule means a canvas game's fine label
    // never decides a chip, so reporting it would be noise.
    let set = crate::domain::apps::paths::set_for_type(app_type.as_deref().unwrap_or(""));
    // ⚠ Over the category the chips actually FOLD — a `category:` tag first,
    // the field second (`apps::facets::category_of`) — so the note cannot
    // name a value the launcher no longer reads.
    if let Some(c) = crate::domain::apps::category::unmapped_category(
        set,
        crate::domain::apps::facets::category_of(tags, category.as_deref()),
    ) {
        notes.push(MintNote::CategoryHasNoCoarseChip { category: c.to_string() });
    }

    let release = AppRelease {
        publisher: publisher.to_string(),
        id: id.clone(),
        version,
        // ⛔ **No `replaces` on a first mint**, and never a guess: §2.5 makes
        // the chain the thing an update is judged by, and a fabricated link
        // would offer a reader a "newer" release that descends from nothing
        // (APP-13's exact wrong answer). A republish that knows the release it
        // succeeds sets this; `read_dist` does not know it.
        replaces: None,
        name: name.clone(),
        description: (!description.is_empty()).then(|| description.clone()),
        // §8: `type` split into `category` (presentation) + `payload_kind`
        // (runtime). The publisher's own `category` is the presentation half
        // already, so nothing is derived from `type` here but the kind.
        category: category.clone(),
        tags: tags.clone(),
        glyph: glyph.clone(),
        icon: icon.clone(),
        preferred_size: *size,
        payload_kind: payload_kind_for(app_type.as_deref()),
        requires_words: resolved.to_entries().into_iter().map(str::to_string).collect(),
        payload: payload_entry.blob,
        datasets,
        requests,
        saves_format,
    };
    let entity = release.to_entity();
    Ok(MintedApp { release, entity, content, notes })
}

/// The distinct unmapped `category` values across a minted batch, with how many
/// releases carry each, in first-seen order — `B-100`'s detector as the publish
/// report shows it.
///
/// ⛔ **Read off the NOTES, never recomputed from the releases.** Two reasons,
/// and the second is the load-bearing one:
///
/// 1. the set narrowing [`mint_release`] applied lives in the note's existence,
///    and `AppRelease` does not carry the set to re-derive it from;
/// 2. `AP83` — *a surface that COUNTS and one that SHOWS must agree.* A second
///    derivation beside the per-app notes is a second thing to keep in step,
///    and the day they disagree the operator has two numbers and no way to pick.
///
/// **Why this exists at all, when the notes are already reported:** the report
/// collapses notes to a count plus the first one spelled out — right for 55
/// copies of one sentence, and it would hide exactly this. *"12 mint notes,
/// first: iptv"* does not say whether one new value appeared or four, and the
/// distinct **values** are what a person acts on: one coarse arm per value.
#[cfg(not(target_arch = "wasm32"))]
pub fn unmapped_categories(minted: &[MintedApp]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for app in minted {
        for note in &app.notes {
            let MintNote::CategoryHasNoCoarseChip { category } = note else {
                continue;
            };
            match out.iter_mut().find(|(v, _)| v == category) {
                Some(slot) => slot.1 += 1,
                None => out.push((category.clone(), 1)),
            }
        }
    }
    out
}

/// §8: the deployed `type` decides the **runtime** half only.
///
/// `entity-peer-app` is a WASM entity-peer payload (`paths::APP_TYPE_L5`) ⇒
/// §5's `entity-peer`. Everything else the publisher ships — `canvas-game`,
/// `tool`, … — is one self-contained HTML document ⇒ `web-document`. ⚠ A
/// canvas game is a web document: *"game"* is a category, which is the whole
/// point of the split.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn payload_kind_for(app_type: Option<&str>) -> PayloadKind {
    if crate::domain::apps::paths::is_l5_app(app_type) {
        PayloadKind::EntityPeer
    } else {
        PayloadKind::WebDocument
    }
}

/// One app that could not be minted, kept beside the ones that could.
///
/// **Returned, not logged**, for `LegacyGap`'s reason: a publish that dropped
/// an app silently would ship a catalog missing an app the operator thinks they
/// published.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub struct MintRefusal {
    pub id: String,
    pub why: MintError,
}

/// Mint a whole app set: every app the publisher carried, plus §2.4's catalog
/// over the ones that minted.
///
/// ⛔ **The catalog comes from [`AppCatalog::listing`]**, which is R7's
/// enforcement point — a release whose `publisher` is not ours refuses the whole
/// listing rather than quietly becoming our publication.
///
/// ⚠ **An app that refuses is NOT in the catalog**, and the refusal is returned.
/// That is the correct direction (a catalog entry pinning a release nobody
/// published is unusable), and it is why the caller has to report refusals
/// rather than count entries.
#[cfg(any(test, feature = "demo-apps"))]
pub fn mint_set(
    publisher: &str,
    publisher_name: Option<String>,
    ing: &crate::domain::apps::ingest::IngestedApps,
    declarations: &BTreeMap<String, SourceDeclarations>,
) -> Result<(Vec<MintedApp>, AppCatalog, Vec<MintRefusal>), R7Violation> {
    let mut minted = Vec::new();
    let mut refusals = Vec::new();
    // ⚠ **Derived from this ONE set, which is the best this signature can do
    // and is why every caller is a fixture or a test.** The honest unit is the
    // publisher's whole build ([`mint_publication`]) — see the warning there.
    let vocabulary = ing.catalog.vocabulary();
    mint_into(publisher, ing, declarations, vocabulary, &mut minted, &mut refusals);
    let catalog = AppCatalog::listing(
        publisher,
        content_namespace_for(publisher),
        publisher_name,
        minted.iter().map(|m| (&m.release, m.entity.content_hash)),
    )?;
    Ok((minted, catalog, refusals))
}

/// ⭐⭐ **Mint a publisher's WHOLE publication — every set, under ONE catalog.**
///
/// This is what the writer flip projects (`B-62` increment 6c), and it is not
/// [`mint_set`] in a loop: **§2.4's catalog is per PUBLISHER, not per set.** The
/// deployed shape had one `app/app-catalog` per `/{peer}/apps/{set}/`, and §3
/// has exactly one `/{publisher}/app/application/catalog`. Minting per set would
/// emit the second one over the first and publish whichever sorted last — with
/// the other set's apps simply gone, and nothing in the report saying so.
///
/// ⚠ **The set does not survive into §2 and does not need to.** The launcher's
/// grouping comes from [`crate::domain::apps::launcher::set_for_release`], which is why
/// `A-113` was answered *grouping is the host's, no new field* — so flattening
/// the sets here loses nothing a reader asks for.
///
/// ⛔ **Refusals are per app and the caller MUST report them.** `B-69`'s rule
/// one layer up: one publisher's broken manifest costs that app, never the
/// list. The counter-rule is the caller's — see
/// [`crate::domain::publish_axes::AppsAxis::project`], which **fails the publish** when
/// every app refused, because that is the shape of *"you published from a tree
/// and a tree read cannot mint"* and emitting an empty catalog over a live
/// corpus is the one outcome worse than stopping.
#[cfg(not(target_arch = "wasm32"))]
pub fn mint_publication(
    publisher: &str,
    publisher_name: Option<String>,
    sets: &crate::domain::apps::ingest::IngestedSets,
) -> Result<(Vec<MintedApp>, AppCatalog, Vec<MintRefusal>), R7Violation> {
    let mut minted = Vec::new();
    let mut refusals = Vec::new();
    // ⭐⭐ **Derived ACROSS EVERY SET, and the per-set spelling is a live bug
    // this nearly shipped** (`B-82`, caught 2026-11-05 before it landed).
    //
    // `CatalogVocabulary` answers *can this producer's build say `wasm` and
    // `worker` at all*, and that is a property of **the build**, never of a set.
    // All six declarers in `entity-apps`' corpus are `type: "tool"` ⇒ the
    // `apps` set, so a vocabulary derived per set reads the `games` set as
    // *"cannot say the words"* and **widens all 17 canvas games** — the exact
    // over-grant this row exists to retire, reintroduced for a third of the
    // corpus, and silently: nothing refuses, nothing logs, the games simply get
    // two capabilities none of them asked for.
    //
    // ⇒ `AP78` in one line: *adding a dimension to a cached thing — count the
    // keys that cover it, there is rarely one.* The key is the publisher, and
    // this loop is where every one of their sets is in scope at once.
    let vocabulary = crate::domain::apps::app_reach::CatalogVocabulary::of(
        sets.values().flat_map(|ing| ing.catalog.entries.iter().map(|e| &e.requires)),
    );
    for ing in sets.values() {
        mint_into(publisher, ing, &ing.declarations, vocabulary, &mut minted, &mut refusals);
    }
    let catalog = AppCatalog::listing(
        publisher,
        content_namespace_for(publisher),
        publisher_name,
        minted.iter().map(|m| (&m.release, m.entity.content_hash)),
    )?;
    Ok((minted, catalog, refusals))
}

/// The per-entry loop both minters share, appending rather than returning —
/// because [`mint_publication`] accumulates across sets into one listing and a
/// per-set return would have to be merged by whoever called it twice.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
fn mint_into(
    publisher: &str,
    ing: &crate::domain::apps::ingest::IngestedApps,
    declarations: &BTreeMap<String, SourceDeclarations>,
    vocabulary: crate::domain::apps::app_reach::CatalogVocabulary,
    minted: &mut Vec<MintedApp>,
    refusals: &mut Vec<MintRefusal>,
) {
    for entry in &ing.catalog.entries {
        let Some(html) = ing.bundles.iter().find(|(id, _)| id == &entry.id).map(|(_, b)| &b.html)
        else {
            // No bytes for a catalogued app: the deployed ingest already skips
            // and warns, so there is nothing new to say and nothing to mint.
            continue;
        };
        let Some(decls) = declarations.get(&entry.id) else {
            refusals.push(MintRefusal {
                id: entry.id.clone(),
                why: MintError::NoSourceDeclarations(entry.id.clone()),
            });
            continue;
        };
        match mint_release(publisher, entry, decls, vocabulary, html, &ing.assets) {
            Ok(app) => minted.push(app),
            Err(why) => refusals.push(MintRefusal { id: entry.id.clone(), why }),
        }
    }
}

/// Every content entity a minted set needs published, deduplicated by hash.
///
/// Separate from [`mint_set`] because the projection writes content once for the
/// whole set: two apps built from the same SDK file share chunks, and the same
/// dataset index can be named by two releases.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn content_closure(minted: &[MintedApp]) -> Vec<Entity> {
    let mut by_hash: BTreeMap<Hash, Entity> = BTreeMap::new();
    for app in minted {
        for e in &app.content {
            by_hash.entry(e.content_hash).or_insert_with(|| e.clone());
        }
    }
    by_hash.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::app_reach::{Origins, Reach, Requires};
    use crate::domain::apps::datasets::{DatasetIndex, Supplier};
    use crate::domain::apps::format::{AppBundle, AppSize};
    use crate::domain::apps::requests::{AccessMode, Service};

    const PUB: &str = "zPeerPublisher";

    /// An entry that declares **every** deployed declaration there is — the
    /// input the survival census needs.
    fn declares_everything() -> AppEntry {
        AppEntry {
            id: "tinycore".into(),
            name: "Tiny Core".into(),
            description: "a tiny linux".into(),
            saves: true,
            category: Some("system".into()),
            glyph: Some("🐧".into()),
            icon: Some("<path d='M0 0'/>".into()),
            size: Some(AppSize { width: Some(900), height: Some(640) }),
            app_type: Some("tool".into()),
            tags: vec!["category:system".into(), "maturity:labs".into()],
            files: true,
            assets: vec!["image".into()],
            workspace: true,
            fs: true,
            reach: Reach {
                connect: Some(Origins::Listed(vec!["https://mirror.example".into()])),
                media: None,
                image: None,
                links: true,
            },
            // ⭐ **All three, since 2026-11-05** — this fixture's whole job is
            // to declare *everything the deployed shape can carry* (`AP74`), and
            // `AP-16` added two more things it can carry. Leaving it at `eval`
            // alone would have left the gate below asserting that two
            // declarations arrive **which the widening was supplying anyway** —
            // `AP80`'s shape exactly: a fixture whose two writers are
            // interchangeable until somebody reads the distinction, and which
            // stays green while naming the wrong party.
            requires: Requires { eval: true, wasm: true, worker: true },
        }
    }

    /// ⭐ **The post-`AP-16` normal** — the producer's build declares
    /// `x-wasm`/`x-worker`, so an absent one is the publisher saying *no* and
    /// every entry is minted at its word (`B-82`).
    const DECLARES: crate::domain::apps::app_reach::CatalogVocabulary =
        crate::domain::apps::app_reach::CatalogVocabulary::DeclaresCodeCapabilities;

    /// ⏳ **A producer whose whole build can say neither word** — a dist or a
    /// catalog from before 2026-11-04. The dated widening's only remaining arm.
    const PRE: crate::domain::apps::app_reach::CatalogVocabulary =
        crate::domain::apps::app_reach::CatalogVocabulary::PreCodeCapabilities;

    fn declarations() -> SourceDeclarations {
        SourceDeclarations::from_manifest(
            &serde_json::from_str(
                r#"{
                  "id": "tinycore",
                  "version": "3.1.0",
                  "x-opens": [{ "ext": ["iso"], "media": "application/x-iso9660-image", "as": "view" }],
                  "x-mounts": [{ "name": "shared", "mode": "write", "suggest": "Shared", "why": "9p" }],
                  "x-handles": [{ "verb": "run", "ext": ["recipe.json"], "out": true }, { "verb": "open" }],
                  "x-hands": [{ "verb": "open", "ext": ["*"] }]
                }"#,
            )
            .unwrap(),
        )
    }

    fn one_bundle(app: &str, bundle: &str) -> IngestedBundle {
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let mut index = crate::domain::apps::assets::AssetIndex::default();
        let (entry, content) = crate::domain::apps::assets::stage_bytes(b"vmlinuz-bytes", &store).unwrap();
        index.entries.insert("boot/vmlinuz".to_string(), entry);
        IngestedBundle { app_id: app.into(), bundle: bundle.into(), index, content }
    }

    /// ⭐ **`B-269`: Code Editor, as its manifest says (entity-apps `d5d4810b7`),
    /// takes a FOLDER handed to `open`** — Nix Inspector's *Edit a copy of the
    /// source* hands `{ at }` and heard `no-app`. The declaration survives the
    /// mint and the match finds it, so the `no-app` was not the match.
    #[test]
    fn code_editor_minted_from_its_manifest_takes_a_folder_handed_to_open() {
        let decls = SourceDeclarations::from_manifest(
            &serde_json::from_str(
                r#"{
                  "id": "code-editor", "version": "1.0.0", "x-fs": true,
                  "x-handles": [{ "verb": "open", "args": { "line": "int" } }, { "verb": "open", "media": ["inode/directory"], "mode": "write" }],
                  "x-opens": [{ "ext": ["txt", "md", "json"], "as": "edit" }]
                }"#,
            )
            .unwrap(),
        );
        let entry = AppEntry { id: "code-editor".into(), name: "Code Editor".into(), fs: true, ..Default::default() };
        let app = mint_release(PUB, &entry, &decls, DECLARES, "<!doctype html><title>ce</title>", &[]).expect("mints");
        let r = &app.release.requests;
        let ce = crate::domain::apps::app_hand::HandApp {
            key: "code-editor".into(),
            name: "Code Editor".into(),
            takes_files: r.folder_pick.is_some(),
            opens: r.opens.clone(),
            hands: r.hands.clone(),
            handles: r.handles.clone(),
        };
        assert!(ce.takes_files, "x-fs must mint to folder_pick, or no folder can be handed to it");
        let found = crate::domain::apps::app_hand::handlers_for(std::slice::from_ref(&ce), "open", "hello-2.12", "inode/directory");
        assert_eq!(found.len(), 1, "a folder handed to open finds Code Editor: rows {:?}", ce.rows());
    }

    /// ⭐⭐ **`AP74`'s per-diff question, as a gate.** Every declaration the
    /// deployed shape carries lands somewhere on the minted release — and the
    /// list is the one §8's table enumerates, not a list of fields someone
    /// remembered.
    #[test]
    fn every_deployed_declaration_lands_somewhere_on_the_minted_release() {
        let entry = declares_everything();
        let assets = vec![one_bundle("tinycore", "image")];
        let app =
            mint_release(PUB, &entry, &declarations(), DECLARES, "<!doctype html><title>tc</title>", &assets)
                .expect("a fully-declaring app mints");
        let r = &app.release;

        // Identity and presentation.
        assert_eq!((r.publisher.as_str(), r.id.as_str()), (PUB, "tinycore"));
        assert_eq!(r.version, "3.1.0", "§8: version comes from the SOURCE manifest");
        assert_eq!(r.name, "Tiny Core");
        assert_eq!(r.description.as_deref(), Some("a tiny linux"));
        assert_eq!(r.category.as_deref(), Some("system"), "category is the presentation half");
        assert_eq!(r.glyph.as_deref(), Some("🐧"));
        assert_eq!(r.tags, entry.tags, "`B-146`: the tags are copied as authored");
        assert!(r.icon.is_some());
        assert_eq!(r.preferred_size, Some(AppSize { width: Some(900), height: Some(640) }));
        // §8's split: `type` decides the runtime half only, and a tool is a
        // web document.
        assert_eq!(r.payload_kind, PayloadKind::WebDocument);

        // `x-files` + `x-workspace` → services; `reach` → §7 on the release.
        assert!(r.requests.declares(&Service::Files));
        assert!(r.requests.declares(&Service::Workspace));
        assert!(!r.requests.reach.is_offline(), "the reach declaration survived");
        assert_eq!(
            r.requests.reach.connect,
            Some(Origins::Listed(vec!["https://mirror.example".into()]))
        );
        assert!(r.requests.reach.links);

        // `x-opens` → §6.3 handles; `x-mounts` → §6.2 mounts.
        assert_eq!(r.requests.opens.len(), 1);
        assert_eq!(r.requests.opens[0].media.as_deref(), Some("application/x-iso9660-image"));
        assert_eq!(r.requests.opens[0].mode, AccessMode::Read);
        assert_eq!(r.requests.mounts.len(), 1);
        assert_eq!(r.requests.mounts[0].name, "shared");
        assert_eq!(r.requests.mounts[0].mode, AccessMode::Write);
        // ⏳ `B-250`: entity-apps' hand, beside `x-opens` — and through the
        // release's own bytes, so a reader of the published tree has it too.
        assert_eq!(r.requests.handles.iter().map(|h| h.verb.as_str()).collect::<Vec<_>>(), ["run", "open"]);
        assert!(r.requests.handles[0].out);
        assert_eq!(r.requests.hands[0].ext, ["*"]);
        let back = AppRelease::from_entity(&app.entity).expect("the minted release reads back");
        assert_eq!((back.requests.handles.clone(), back.requests.hands.clone()), (r.requests.handles.clone(), r.requests.hands.clone()));
        assert!(back.requests.unknown.is_empty(), "the hand's keys are KNOWN to this reader: {:?}", back.requests.unknown);

        // `x-eval` → §5.1 `requires`, and the cutover's two words beside it.
        assert_eq!(r.requires_words, ["eval", "wasm", "worker"]);
        assert_eq!(r.requires(), Ok(Requires { eval: true, wasm: true, worker: true }));

        // `x-assets` → §2.3 `datasets`, with a real index behind it.
        assert_eq!(r.datasets.len(), 1);
        assert_eq!(r.datasets[0].name, "image");
        assert_eq!(r.datasets[0].supplier, Supplier::Publisher);
        let index_hash = r.datasets[0].index.expect("a publisher dataset names its index (R9)");
        let index = app
            .content
            .iter()
            .find(|e| e.content_hash == index_hash)
            .expect("the index entity is in the content the mint returns");
        let page = DatasetIndex::from_entity(index).unwrap();
        assert!(page.entries.contains_key("boot/vmlinuz"));

        // `saves: true` → §2.1's one place for it, with the note that says the
        // number was not declared.
        assert_eq!(r.saves_format, Some(0));
        assert!(app.notes.contains(&MintNote::SavesFormatUndeclared));

        // R3: the payload is a hash, and the bytes behind it are in the closure.
        let payload = app
            .content
            .iter()
            .find(|e| e.content_hash == r.payload)
            .expect("the payload blob is published with the release");
        assert_eq!(payload.content_hash, r.payload);
        assert_eq!(
            crate::domain::apps::release::resolve_payload(r, |h| app
                .content
                .iter()
                .find(|e| &e.content_hash == h)
                .cloned())
            .unwrap(),
            b"<!doctype html><title>tc</title>".to_vec()
        );

        // …and the release reads back out of its own entity unchanged, so what
        // is published is what was minted.
        assert_eq!(AppRelease::from_entity(&app.entity).unwrap(), *r);
        assert_eq!(app.release_path(), crate::domain::apps::catalog::release_path(r, &app.entity.content_hash));
    }

    /// ⭐⭐ **`B-100`'s detector fires at mint, and the set decides whether it
    /// speaks at all.**
    ///
    /// The failure it answers: `media` and `developer` fell into `other` across
    /// five of `entity-apps`' 55 releases and **a packet from the publisher was
    /// the only detector in the system** (`AP77`). So the note has to exist, it
    /// has to name the value rather than the app, and it must not fire where the
    /// value costs nothing.
    #[test]
    fn an_unmapped_category_is_reported_at_mint_where_the_publisher_can_act() {
        let decls = SourceDeclarations {
            version: Some("1".into()),
            // Authored `[]`, so the widening note does not crowd the assertions.
            requires: Some(serde_json::json!([])),
            ..Default::default()
        };
        let mint = |id: &str, app_type: Option<&str>, category: Option<&str>| {
            let e = AppEntry {
                id: id.into(),
                app_type: app_type.map(str::to_string),
                category: category.map(str::to_string),
                ..Default::default()
            };
            mint_release(PUB, &e, &decls, PRE, "<!doctype html>", &[]).unwrap()
        };

        // A chip-deciding value the fold does not place → reported, by VALUE.
        let app = mint("holo", Some("tool"), Some("holography"));
        assert_eq!(
            app.notes,
            vec![MintNote::CategoryHasNoCoarseChip { category: "holography".into() }]
        );
        let said = app.notes[0].to_string();
        assert!(said.contains("holography"), "names the value: {said}");
        assert!(said.contains("Other"), "says where the app lands instead: {said}");

        // ⛔ And it is a NOTE, not a refusal — the release is minted and
        // carries the publisher's own word through untouched.
        assert_eq!(app.release.category.as_deref(), Some("holography"));
        assert_eq!(app.release.id, "holo");

        // The two values that earned their arms are silent now.
        for (ty, c) in [("tool", "media"), ("tool", "developer")] {
            assert_eq!(mint("x", Some(ty), Some(c)).notes, vec![], "{c} has a chip");
        }

        // ⚠ The set narrowing: a canvas game's fine label never decides a chip,
        // so an unknown one there is not reported. Derived from the deployed
        // `type` through `set_for_type`, not assumed.
        assert_eq!(mint("g", Some("canvas-game"), Some("holography")).notes, vec![]);

        // Absence is not a value — nothing to add a chip for.
        assert_eq!(mint("bare", Some("tool"), None).notes, vec![]);
        assert_eq!(mint("empty", Some("tool"), Some("")).notes, vec![]);
        // An absent `type` is the apps set, so the category still decides.
        assert_eq!(
            mint("untyped", None, Some("holography")).notes,
            vec![MintNote::CategoryHasNoCoarseChip { category: "holography".into() }]
        );
    }

    /// The publish report's roll-up: **distinct values with counts**, which is
    /// the thing the note collapse one line above it destroys. Four affected
    /// apps carrying two values must read as two, because two is how many arms
    /// are missing.
    #[test]
    fn the_report_rolls_unmapped_categories_up_by_value_not_by_app() {
        let decls = SourceDeclarations {
            version: Some("1".into()),
            requires: Some(serde_json::json!([])),
            ..Default::default()
        };
        let mint = |id: &str, category: &str| {
            let e = AppEntry {
                id: id.into(),
                app_type: Some("tool".into()),
                category: Some(category.into()),
                ..Default::default()
            };
            mint_release(PUB, &e, &decls, PRE, "<!doctype html>", &[]).unwrap()
        };
        // First-seen order, and `utility` contributes nothing.
        let batch = vec![
            mint("a", "holography"),
            mint("b", "utility"),
            mint("c", "telepathy"),
            mint("d", "holography"),
        ];
        assert_eq!(
            unmapped_categories(&batch),
            vec![("holography".to_string(), 2), ("telepathy".to_string(), 1)]
        );
        assert!(unmapped_categories(&[]).is_empty());
        assert!(unmapped_categories(&[mint("e", "art")]).is_empty());
    }

    /// ⚠ **The widening is reported, not silent** — and an app that declares
    /// nothing still gets the cutover's two words, because the deployed shape
    /// cannot say them (module doc).
    #[test]
    fn the_requires_widening_is_carried_as_a_note_on_every_app_it_touches() {
        let plain = AppEntry { id: "war".into(), ..Default::default() };
        let decls = SourceDeclarations { version: Some("1".into()), ..Default::default() };
        let app = mint_release(PUB, &plain, &decls, PRE, "<!doctype html>", &[]).unwrap();
        assert_eq!(app.release.requires_words, ["wasm", "worker"]);
        assert_eq!(
            app.notes,
            vec![MintNote::RequiresWidenedByTheCutover { words: vec!["wasm", "worker"] }]
        );
        assert!(app.notes[0].to_string().contains("not"), "{}", app.notes[0]);

        // ⛔ And the one thing the mint must never do: narrow it. `eval` is the
        // only one a deployed entry can declare, so it is the only one whose
        // presence is the publisher's own.
        let evals = AppEntry {
            id: "iade".into(),
            requires: Requires { eval: true, wasm: false, worker: false },
            ..Default::default()
        };
        let app = mint_release(PUB, &evals, &decls, PRE, "<!doctype html>", &[]).unwrap();
        assert_eq!(app.release.requires_words, ["eval", "wasm", "worker"]);
        assert_eq!(
            app.notes,
            vec![MintNote::RequiresWidenedByTheCutover { words: vec!["wasm", "worker"] }],
            "eval is the publisher's; the other two are the cutover's"
        );
    }

    /// ⭐⭐ **An AUTHORED `requires` outranks the vocabulary, and `[]` is the
    /// value that had nowhere to live** — the hole found 2026-11-06 while
    /// cutting the `app-exchange` fixture `entity-workbench-go` asked for.
    ///
    /// Both arms run at [`PRE`], which is the only arm the widening survives
    /// on: a 2-app fixture needing no code capability can **never** reach
    /// [`DECLARES`], because [`crate::domain::apps::app_reach::CatalogVocabulary::of`] counts
    /// positive declarations only. So before this, the honest minimal publisher
    /// and the pre-`AP-16` legacy corpus were the same input, and every release
    /// such a publisher cut disclosed `wasm` + `worker` they never asked for.
    #[test]
    fn an_authored_requires_outranks_the_vocabulary_and_an_empty_list_declares_none() {
        let plain = AppEntry { id: "notepad".into(), ..Default::default() };
        let authored = |json: &str| {
            SourceDeclarations::from_manifest(
                &serde_json::from_str::<serde_json::Value>(json).unwrap(),
            )
        };

        // ⭐ `[]` — *declared, and the answer is none.* No widening, no note.
        let decls = authored(r#"{"version": "1.0.0", "requires": []}"#);
        let app = mint_release(PUB, &plain, &decls, PRE, "<!doctype html>", &[]).unwrap();
        assert!(
            app.release.requires_words.is_empty(),
            "an authored empty list is the publisher's own no: {:?}",
            app.release.requires_words
        );
        assert_eq!(app.release.requires(), Ok(Requires::NONE));
        assert_eq!(app.notes, vec![], "nothing was inferred, so there is nothing to report");

        // An authored list is taken verbatim, and is not widened up to the
        // cutover's pair either.
        let decls = authored(r#"{"version": "1.0.0", "requires": ["wasm"]}"#);
        let app = mint_release(PUB, &plain, &decls, PRE, "<!doctype html>", &[]).unwrap();
        assert_eq!(app.release.requires_words, ["wasm"]);
        assert_eq!(app.notes, vec![]);

        // ⚠ And the note that keys on the publisher's declaration follows the
        // AUTHORED one, because that is who wrote `worker`.
        let decls = authored(r#"{"version": "1.0.0", "requires": ["worker"]}"#);
        let app = mint_release(PUB, &plain, &decls, PRE, "<!doctype html>", &[]).unwrap();
        assert_eq!(app.release.requires_words, ["worker"]);
        assert_eq!(app.notes, vec![MintNote::WorkerIsEvalUntilItShipsAsAFile]);
    }

    /// ⛔ **The regression guard, and it is the half that matters most:** an
    /// **absent** `requires` must keep the dated widening. `entity-apps`
    /// authors none today, so a reading that treated absence as *"declares
    /// nothing"* would narrow their whole corpus and take the six code-capable
    /// apps dark — `B-55` a fourth time, now by source manifest.
    ///
    /// ⚠ **`null` is absent too**, which is `parse_reach`'s `B-69` lesson: a
    /// producer emitting every key of a closed list writes `null` for the ones
    /// the manifest does not carry.
    #[test]
    fn an_absent_or_null_requires_is_not_a_declaration_and_still_widens() {
        let plain = AppEntry { id: "war".into(), ..Default::default() };
        let widened = vec![MintNote::RequiresWidenedByTheCutover { words: vec!["wasm", "worker"] }];

        for json in [
            r#"{"version": "1.0.0"}"#,
            r#"{"version": "1.0.0", "requires": null}"#,
        ] {
            let decls = SourceDeclarations::from_manifest(
                &serde_json::from_str::<serde_json::Value>(json).unwrap(),
            );
            assert_eq!(decls.requires, None, "{json} carries no declaration");
            let app = mint_release(PUB, &plain, &decls, PRE, "<!doctype html>", &[]).unwrap();
            assert_eq!(app.release.requires_words, ["wasm", "worker"], "{json}");
            assert_eq!(app.notes, widened, "{json}");
        }
    }

    /// ⛔ **Present and wrong is refused**, not widened and not dropped —
    /// `requires` is the one field R4 fails closed on, so a word we cannot read
    /// becomes a release no conformant host will run, and the symptom reaches
    /// the person as *the app is broken* rather than *the manifest is wrong*.
    #[test]
    fn a_requires_this_reader_cannot_use_refuses_the_app_rather_than_minting_it() {
        let plain = AppEntry { id: "notepad".into(), ..Default::default() };
        for (json, fragment) in [
            (r#"{"version": "1.0.0", "requires": ["telepathy"]}"#, "telepathy"),
            (r#"{"version": "1.0.0", "requires": "eval"}"#, "array"),
            (r#"{"version": "1.0.0", "requires": [true]}"#, "non-string"),
        ] {
            let decls = SourceDeclarations::from_manifest(
                &serde_json::from_str::<serde_json::Value>(json).unwrap(),
            );
            let why = mint_release(PUB, &plain, &decls, PRE, "<!doctype html>", &[])
                .expect_err(json);
            assert!(
                matches!(&why, MintError::BadRequires { id, .. } if id == "notepad"),
                "{json} → {why:?}"
            );
            let msg = why.to_string();
            assert!(msg.contains(fragment), "{json} → {msg}");
            // The refusal names the escape hatch, because the publisher is the
            // only party who can take it.
            assert!(msg.contains("[]"), "{json} → {msg}");
        }
    }

    /// ⛔⛔ **The trap `B-82` nearly shipped, as a gate.**
    ///
    /// `CatalogVocabulary` asks *can this producer's build say the words* — a
    /// property of **the build**, not of a set. Every declarer in `entity-apps`'
    /// corpus is `type: "tool"` ⇒ the `apps` set, so a vocabulary derived
    /// **per set** reads the `games` set as pre-`AP-16` and widens all 17 canvas
    /// games: the exact over-grant this row retires, silently reintroduced for a
    /// third of the corpus, with nothing refusing and nothing logging.
    ///
    /// ⇒ [`mint_publication`] derives it across every set, and this is the gate
    /// that fails if somebody "simplifies" it back into [`mint_set`]'s loop
    /// (`AP78`: *count the keys that cover it, there is rarely one*).
    #[test]
    fn a_publishers_vocabulary_spans_every_set_so_a_silent_set_is_not_widened() {
        let mut sets = crate::domain::apps::ingest::IngestedSets::new();

        // The `apps` set: one declarer, as `entity-apps` ships.
        let mut apps = crate::domain::apps::ingest::IngestedApps::default();
        apps.catalog.entries.push(AppEntry {
            id: "alpine".into(),
            requires: Requires { eval: false, wasm: true, worker: true },
            ..Default::default()
        });
        apps.bundles.push(("alpine".into(), AppBundle::new("<!doctype html>")));

        // The `games` set: **not one declarer**, which is the real corpus.
        let mut games = crate::domain::apps::ingest::IngestedApps::default();
        games.catalog.entries.push(AppEntry { id: "war".into(), ..Default::default() });
        games.bundles.push(("war".into(), AppBundle::new("<!doctype html>")));

        for (set, mut ing) in [("apps", apps), ("games", games)] {
            ing.declarations = ing
                .catalog
                .entries
                .iter()
                .map(|e| {
                    (
                        e.id.clone(),
                        SourceDeclarations { version: Some("1".into()), ..Default::default() },
                    )
                })
                .collect();
            sets.insert(set.to_string(), ing);
        }

        let (minted, _, refusals) =
            mint_publication(PUB, None, &sets).expect("no R7 violation");
        assert!(refusals.is_empty(), "{refusals:?}");
        assert_eq!(minted.len(), 2);

        let war = minted.iter().find(|m| m.release.id == "war").expect("the game minted");
        assert!(
            war.release.requires_words.is_empty(),
            "⛔ the games set was widened because its own catalog declares nothing: {:?}",
            war.release.requires_words
        );
        assert!(
            !war.notes.iter().any(|n| matches!(n, MintNote::RequiresWidenedByTheCutover { .. })),
            "{:?}",
            war.notes
        );

        // …and the declarer in the other set still gets exactly what it said.
        let alpine = minted.iter().find(|m| m.release.id == "alpine").unwrap();
        assert_eq!(alpine.release.requires_words, ["wasm", "worker"]);
    }

    /// ⛔ **A release with no `version` is refused, not labelled.** Both roads
    /// to it: no manifest at all (a tree read, or a dist with no `source/`), and
    /// a manifest that carries no `version`.
    #[test]
    fn no_version_refuses_the_app_and_names_which_input_is_missing() {
        let entry = declares_everything();
        let empty = SourceDeclarations::default();
        let got = mint_release(PUB, &entry, &empty, DECLARES, "<!doctype html>", &[]);
        assert!(
            matches!(&got, Err(MintError::NoVersion(id)) if id == "tinycore"),
            "{:?}",
            got.map(|m| m.release)
        );

        // …and through `mint_set`, where a missing manifest is the other road.
        let mut ing = crate::domain::apps::ingest::IngestedApps::default();
        ing.catalog.entries.push(entry.clone());
        ing.bundles.push(("tinycore".into(), AppBundle::new("<!doctype html>")));
        ing.assets.push(one_bundle("tinycore", "image"));
        let (minted, catalog, refusals) =
            mint_set(PUB, None, &ing, &BTreeMap::new()).expect("no R7 violation");
        assert!(minted.is_empty());
        assert!(catalog.entries.is_empty(), "a refused app is not catalogued");
        assert_eq!(refusals.len(), 1);
        assert!(
            matches!(&refusals[0].why, MintError::NoSourceDeclarations(id) if id == "tinycore"),
            "{:?}",
            refusals[0]
        );
        // The message says what to do, because this is the one an operator hits
        // by publishing from the tree instead of from the dist.
        let msg = refusals[0].why.to_string();
        assert!(msg.contains("manifest.json") && msg.contains("dist"), "{msg}");
    }

    /// A whole set mints: the catalog pins each release's hash, the entries are
    /// R7-checked, and the content closure is deduplicated across apps.
    #[test]
    fn a_set_mints_into_a_catalog_that_pins_every_release_hash() {
        let mut ing = crate::domain::apps::ingest::IngestedApps::default();
        let mut decls = BTreeMap::new();
        for (id, html) in [("tinycore", "<!doctype html><title>tc</title>"), ("war", "<!doctype html>")] {
            ing.catalog.entries.push(AppEntry {
                id: id.into(),
                name: id.to_uppercase(),
                glyph: Some("x".into()),
                ..Default::default()
            });
            ing.bundles.push((id.into(), AppBundle::new(html)));
            decls.insert(
                id.to_string(),
                SourceDeclarations { version: Some("2.0".into()), ..Default::default() },
            );
        }
        let (minted, catalog, refusals) = mint_set(PUB, Some("Entity Church".into()), &ing, &decls).unwrap();
        assert!(refusals.is_empty());
        assert_eq!(minted.len(), 2);
        assert_eq!(catalog.entries.len(), 2);
        assert_eq!(catalog.content_namespace, content_namespace_for(PUB));
        assert_eq!(catalog.publisher_name.as_deref(), Some("Entity Church"));
        for app in &minted {
            let entry = catalog.entry(&app.release.id).expect("every minted app is listed");
            assert_eq!(entry.release, app.entity.content_hash, "the entry pins the release hash");
            assert_eq!(entry.name.as_deref(), Some(app.release.name.as_str()));
        }
        // ⚠ R15: `publisher_name` is a CLAIM, carried and never verified — the
        // gate is that it round-trips, not that it means anything.
        assert_eq!(
            AppCatalog::from_entity(&catalog.to_entity()).unwrap().publisher_name,
            catalog.publisher_name
        );

        // The closure holds each app's payload exactly once.
        let closure = content_closure(&minted);
        let hashes: Vec<Hash> = closure.iter().map(|e| e.content_hash).collect();
        for app in &minted {
            assert_eq!(
                hashes.iter().filter(|h| **h == app.release.payload).count(),
                1,
                "a payload appears once in the closure"
            );
        }
    }

    /// ⛔ **R7, through the minter.** A release whose publisher is not ours
    /// refuses the listing — the check is `AppCatalog::listing`'s, and this is
    /// the gate that says the mint path goes through it rather than building
    /// entries by hand.
    #[test]
    fn minting_cannot_list_another_publishers_release() {
        let theirs = AppRelease {
            publisher: "2KSomeoneElse".into(),
            ..mint_release(
                PUB,
                &AppEntry { id: "calc".into(), ..Default::default() },
                &SourceDeclarations { version: Some("1".into()), ..Default::default() },
                DECLARES,
                "<!doctype html>",
                &[],
            )
            .unwrap()
            .release
        };
        let hash = theirs.to_entity().content_hash;
        let err = AppCatalog::listing(PUB, content_namespace_for(PUB), None, [(&theirs, hash)])
            .expect_err("R7 refuses");
        assert_eq!(err.ours, PUB);
        assert_eq!(err.theirs, "2KSomeoneElse");
    }

    /// ⛔ A bundle name §2.3 cannot spell refuses the **app**, with the bundle
    /// named — rather than publishing a release whose dataset list is short by
    /// one (`AP74`, one level below the key).
    #[test]
    fn a_bundle_name_that_is_not_a_dataset_name_refuses_the_app() {
        let entry = AppEntry {
            id: "alpine".into(),
            assets: vec!["alpine-3.21".into()],
            ..Default::default()
        };
        let decls = SourceDeclarations { version: Some("1".into()), ..Default::default() };
        let got = mint_release(PUB, &entry, &decls, DECLARES, "<!doctype html>", &[one_bundle("alpine", "alpine-3.21")]);
        assert!(
            matches!(&got, Err(MintError::Dataset { id, why: DatasetError::BundleNameIsNotADatasetName(b) })
                if id == "alpine" && b == "alpine-3.21"),
            "{got:?}"
        );
    }

    /// An L5 app is §5's `entity-peer`; everything else the publisher ships is
    /// one HTML document. ⚠ A canvas game included — *"game"* is a category.
    #[test]
    fn only_an_l5_payload_is_not_a_web_document() {
        assert_eq!(
            payload_kind_for(Some(crate::domain::apps::paths::APP_TYPE_L5)),
            PayloadKind::EntityPeer
        );
        for t in [Some("canvas-game"), Some("tool"), Some("calendar"), None] {
            assert_eq!(payload_kind_for(t), PayloadKind::WebDocument, "{t:?}");
        }
    }

    /// ⛔ **No `replaces` is invented.** A first mint knows no predecessor, and
    /// a fabricated link would offer a reader an update that descends from
    /// nothing (APP-13).
    #[test]
    fn a_minted_release_claims_no_predecessor_it_does_not_know() {
        let app = mint_release(
            PUB,
            &AppEntry { id: "calc".into(), ..Default::default() },
            &SourceDeclarations { version: Some("9".into()), ..Default::default() },
            DECLARES,
            "<!doctype html>",
            &[],
        )
        .unwrap();
        assert_eq!(app.release.replaces, None);
    }

    /// ⭐ **Minting twice is the same bytes.** The release hash is the app's
    /// identity and what an adoption pins, so an unstable mint would make every
    /// republish look like a new version of every app.
    #[test]
    fn minting_the_same_app_twice_produces_the_same_release_hash() {
        let entry = declares_everything();
        let assets = vec![one_bundle("tinycore", "image")];
        let once = mint_release(PUB, &entry, &declarations(), DECLARES, "<html>", &assets).unwrap();
        let twice = mint_release(PUB, &entry, &declarations(), DECLARES, "<html>", &assets).unwrap();
        assert_eq!(once.entity.content_hash, twice.entity.content_hash);
        assert_eq!(once.entity.data, twice.entity.data);
    }

    /// ⭐ **The instrument, not a gate: mint a publisher's WHOLE dist and
    /// report what happened.**
    ///
    /// ```text
    /// MINT_CORPUS_DIST=../entity-apps/dist \
    ///   cargo test --bin entity-browser mint_the_whole_corpus -- --nocapture --ignored
    /// ```
    ///
    /// ⚠ **Why it cannot be a gate**: the corpus is another seat's build output,
    /// present on one host and absent on the next — a
    /// test that asserted over it would pass or fail depending on the host's
    /// directory layout, which is `method-how-we-measure`'s own rule about
    /// measuring somebody else's tree. `#[ignore]`d so an unset run is not a
    /// silent pass, and it prints the invocation when the variable is absent.
    ///
    /// ⭐ **Measured 2026-11-04 over `entity-apps` `d263c2f9`: 55 catalog
    /// entries → 55 releases minted, 0 refused** (38 `apps` + 17 `games`), with
    /// **13 datasets** over 5 apps, **2 handles** plus `player`'s one known
    /// extension-only drop (`A-112`, routed), **0 mounts** (0 declarers), and
    /// **55 of 55 widened by the cutover** — the module doc's `requires` row,
    /// measured rather than estimated. ⚠ The run stood in token bytes for the
    /// 816 MiB of VM asset bundles: the bundle **names** and the declaration
    /// mapping are what it measures, not the payload sizes.
    #[test]
    #[ignore = "measurement instrument — needs MINT_CORPUS_DIST"]
    fn mint_the_whole_corpus() {
        let Ok(dist) = std::env::var("MINT_CORPUS_DIST") else {
            println!(
                "mint_the_whole_corpus: set MINT_CORPUS_DIST=<publisher dist> to measure; \
                 nothing was minted"
            );
            return;
        };
        let dist = std::path::PathBuf::from(dist);
        let sets = crate::domain::apps::ingest::read_dist(&dist).expect("the dist reads");
        // ⛔⛔ **Derived across EVERY set, and this instrument used to call
        // `mint_set` per set — which would have measured the bug rather than the
        // corpus.** All six declarers are `type: "tool"`, so a per-set
        // vocabulary reads the `games` set as pre-`AP-16` and reports 17 apps
        // widened that are not. ⚠ `mint_publication` is the production spelling
        // and gets this right; the instrument has to agree with it or the number
        // it prints is about neither the corpus nor the code (`AP78`).
        let vocabulary = crate::domain::apps::app_reach::CatalogVocabulary::of(
            sets.values().flat_map(|ing| ing.catalog.entries.iter().map(|e| &e.requires)),
        );
        println!("mint: catalog vocabulary across every set = {vocabulary:?}");
        let mut total = (0usize, 0usize);
        for (set, ing) in &sets {
            let decls: BTreeMap<String, SourceDeclarations> = ing
                .catalog
                .entries
                .iter()
                .filter_map(|e| read_source_declarations(&dist, &e.id).map(|d| (e.id.clone(), d)))
                .collect();
            let mut minted = Vec::new();
            let mut refusals = Vec::new();
            mint_into(PUB, ing, &decls, vocabulary, &mut minted, &mut refusals);
            let catalog = AppCatalog::listing(
                PUB,
                content_namespace_for(PUB),
                Some("measurement".into()),
                minted.iter().map(|m| (&m.release, m.entity.content_hash)),
            )
            .expect("no R7 violation");
            total.0 += minted.len();
            total.1 += refusals.len();
            let datasets: usize = minted.iter().map(|m| m.release.datasets.len()).sum();
            let handles: usize = minted.iter().map(|m| m.release.requests.opens.len()).sum();
            let mounts: usize = minted.iter().map(|m| m.release.requests.mounts.len()).sum();
            let widened = minted
                .iter()
                .filter(|m| {
                    m.notes
                        .iter()
                        .any(|n| matches!(n, MintNote::RequiresWidenedByTheCutover { .. }))
                })
                .count();
            // ⭐ The two counts `B-82` is about: how many releases carry each
            // word, which is the number that used to be 55/55 for both.
            let declares_wasm = minted
                .iter()
                .filter(|m| m.release.requires_words.iter().any(|w| w == "wasm"))
                .count();
            let declares_worker = minted
                .iter()
                .filter(|m| m.release.requires_words.iter().any(|w| w == "worker"))
                .count();
            let payload_bytes: usize = content_closure(&minted).iter().map(|e| e.data.len()).sum();
            println!(
                "mint[{set}]: {} entries → {} minted, {} refused · {datasets} dataset(s) · \
                 {handles} handle(s) · {mounts} mount(s) · {widened} widened by the cutover · \
                 {declares_wasm} declare wasm · {declares_worker} declare worker · \
                 catalog {} entries · content {:.2} MiB",
                ing.catalog.entries.len(),
                minted.len(),
                refusals.len(),
                catalog.entries.len(),
                payload_bytes as f64 / 1048576.0
            );
            for r in &refusals {
                println!("mint[{set}]: REFUSED {} — {}", r.id, r.why);
            }
            for m in &minted {
                for n in &m.notes {
                    if !matches!(n, MintNote::RequiresWidenedByTheCutover { .. }
                        | MintNote::SavesFormatUndeclared)
                    {
                        println!("mint[{set}]: note {} — {n}", m.release.id);
                    }
                }
            }
        }
        println!("mint: {} minted, {} refused across every set", total.0, total.1);
    }

    /// The source manifest is read out of a real directory layout — the one
    /// `entity-apps`' `build.py` emits (`dist/source/{apps,games}/{id}/`).
    #[test]
    fn source_declarations_are_read_from_the_dist_layout_under_either_root() {
        let dir = std::env::temp_dir().join(format!("mint-decls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (root, id, version) in [("apps", "weather", "0.1.0"), ("games", "war", "1.2.3")] {
            let app_dir = dir.join("source").join(root).join(id);
            std::fs::create_dir_all(&app_dir).unwrap();
            std::fs::write(
                app_dir.join("manifest.json"),
                format!(r#"{{"id":"{id}","version":"{version}"}}"#),
            )
            .unwrap();
        }
        assert_eq!(
            read_source_declarations(&dir, "weather").and_then(|d| d.version).as_deref(),
            Some("0.1.0")
        );
        assert_eq!(
            read_source_declarations(&dir, "war").and_then(|d| d.version).as_deref(),
            Some("1.2.3"),
            "the publisher's games root is read too"
        );
        // An app with no manifest is `None`, which is a refusal one level up
        // and never a default.
        assert!(read_source_declarations(&dir, "nobody").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
