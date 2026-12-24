//! Read **one app to run** out of the §2 shape — the reader half of the
//! cutover (`PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 §2.4 → §2.1 → §3).
//!
//! `B-62` increment 6b, first half. The launcher's two reads today are *the
//! catalog, for the grid* and *the bundle, for the player*; this module is the
//! second one on the new shape — catalog entry → the release it pins → what the
//! player needs. The grid's own read needs nothing new: §2.4 carries `name`,
//! `glyph`, `category` and (`A-92`) `description` as display copies, *"so a
//! launcher renders without fetching every release"*.
//!
//! ⛔ **Nothing in the window is wired to this yet.** That is the rest of 6b,
//! and it is the first step in this arc a browser can see.
//!
//! ## ⭐ Why the reader goes BEFORE the writer, which reverses the plan
//!
//! `B-62`'s plan said *writer flip, then the reader*; its own point 3 is the
//! argument against that order (*"the cutover is a **reader-side** problem …
//! our reader accepts both shapes during the cutover; our writer emits one"*).
//! Writer-first publishes a shape **our own launcher cannot read** for as long
//! as the reader takes. Reader-first is not wire-visible at all, and it is
//! gateable today against a tree the **minter** seeds — which is what
//! [`a_minted_app_reads_back_with_every_declaration_intact`](tests) does:
//! mint → write → read back.
//!
//! ## ⛔ Two bytes-shaped decisions, and both are about NOT loading bytes
//!
//! - **The payload is resolved lazily** ([`ReleaseView::payload_bytes`]), not
//!   as part of reading the set. The launcher reads a catalog for the grid and
//!   a payload only for the app a person picked; resolving every payload up
//!   front would reassemble every app's bytes on every open — and for an L5
//!   payload (`AppDelivery::Src`, a multi-MB wasm served by URL) the bytes are
//!   **never** wanted in the launcher's memory at all.
//! - **R4's three outcomes survive**: a release whose `payload_kind` this host
//!   cannot run is still read, still listed and still has a view
//!   ([`ReleaseView::is_runnable_here`] is a separate question from whether the
//!   read worked).
//!
//! ## ⚠ R13 is answered here and it does not gate listing
//!
//! A launcher may show another publisher's app it holds — *"a host **[MAY]**
//! list a catalog without verifying each release"*, because verifying at
//! listing time costs N fetches before anything renders. So this read computes
//! [`ExchangeDisposition`] (increment 4a, reused whole) and **carries** it: it
//! is the surface's input for *may I say this is theirs*, and the gate on
//! adopting. ⚠ **Nothing here refuses an app for want of a signature**, and
//! that is R13 as written, not a relaxation of it.
//!
//! ⛔ **Our own minted releases have no signature yet** — R13 requires one at
//! `/{publisher}/system/signature/{hex}` and the writer (6c) is what will mint
//! it, the way the feed axis already mints one per entry. Until then our own
//! apps read back as `ListableOnly`, which is honest and costs nothing on this
//! path.
//!
//! ## ⛔⛔ The one declaration a release cannot carry — the `A-111` waiver
//!
//! See [`script_posture_for`]. It is the reader half's **blocker**, it is not a
//! property of a release, and it is the one place this module decides something
//! the convention has no word for yet.

use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::apps::app_reach::{Reach, Requires, ScriptPosture, UnknownRequirement};
use crate::domain::apps::catalog::CatalogEntry;
use crate::domain::apps::datasets::{BundleBinding, IndexBinding, Supply};
use crate::domain::apps::foreign::{ExchangeDisposition, ForeignReleaseError, ReleaseRef};
use crate::domain::apps::format::AppSize;
use crate::domain::apps::release::{AppRelease, PayloadRefusal, PayloadKind};
use entity_sdk_port::port::HostPeer;
use crate::adapters::entity::port_write::PortWrite;

/// ⏳ **The date the `A-111` waiver below is reviewed**, and the same date the
/// dual read ends ([`crate::domain::apps::catalog::DUAL_READ_UNTIL`]) — deliberately
/// the same, because both are *"the deployed corpus has been republished and
/// nothing reads the old shape"*, and two dates would drift.
#[cfg(test)]
pub const WORKLET_WAIVER_UNTIL: &str = crate::domain::apps::catalog::DUAL_READ_UNTIL;

/// ⛔⛔ **The `A-111` waiver: a payload may build a module from its own bytes,
/// as a dated DEPLOYMENT posture — and this is the only place it is decided.**
///
/// §5.1 + amendment 1 make the conformant shape for a release that declared
/// nothing **pinned, with no `blob:`** ([`crate::domain::apps::app_reach::ScriptSources::for_release`]),
/// and that is right. But the SDK's **recorder worklet** has no other URL for a
/// payload's own bytes: `addModule` takes a URL, a sandboxed `srcdoc` document
/// has an opaque origin where `'self'` matches nothing, and a `web-document`
/// payload is one file — so amendment 1's *"ship it as a file and pass its
/// URL"* has no file to point at. That is `A-111`, open with arch.
///
/// **Measured at `entity-apps` `d263c2f9`: 30 of the 57 built documents carry
/// the worklet's `blob:` `addModule`, and ZERO of them ship their own CSP** —
/// so the *CSP composes by intersection* mitigation that covered `worker` and
/// `wasm` (7 of 9 and 3 of 5 callers sat inside the lockdown set, where the
/// app's own policy was the narrower arm) is **empty here**. All 30 depend on
/// the host's policy alone.
///
/// ⇒ Three ways past it and we are on the third: arch rules · the 30 apps
/// declare `eval`, which buys the **unpinned** shape and is strictly worse than
/// the `blob:` it replaces · **the host keeps the waiver on the release path**.
///
/// ⚠⚠ **It cannot be a property of a release, which is why this takes none.** A
/// release minted from the deployed corpus needs it; one authored natively
/// under the convention does not; and **nothing in a release says which it
/// is.** So it is a posture of this deployment, dated, with one entry point —
/// not a value read off somebody's bytes.
///
/// ⛔ **Retire it when `A-111` is answered**, by deleting this function: the
/// call sites then use [`ScriptPosture::Declared`] and R5 holds on the release
/// path, which is the path it was written for.
pub fn script_posture_for(_release: &AppRelease) -> ScriptPosture {
    // The variant's name says *legacy catalog* because that was its only
    // caller; what it MEANS is "pinned, plus a module from the payload's own
    // bytes". See `app_reach::ScriptPosture`'s own note.
    ScriptPosture::LegacyCatalog
}

/// Why one app could not be read off the new shape. ⚠ **Every variant is one
/// app**, never the catalog: the other entries still render, which is
/// `apps::catalog`'s per-entry rule one level down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewError {
    /// The §3 path the catalog entry pins holds nothing. Not *"the app is
    /// broken"* — on a foreign publisher this is the ordinary *not fetched
    /// yet*, and the path is carried so a fetch can be started from it.
    ReleaseMissing(String),
    /// ⛔ The entity at that path is not the release the entry asked for (R2),
    /// or it is somebody else's app under the right name (R1). `ReleaseRef`'s
    /// four refusals, unchanged.
    ReleaseRefused(ForeignReleaseError),
}

impl std::fmt::Display for ViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReleaseMissing(path) => {
                write!(f, "nothing is held at {path} — the release this entry pins is not here yet")
            }
            Self::ReleaseRefused(e) => write!(f, "{e}"),
        }
    }
}

/// Why a payload did not become something runnable. Kept apart from
/// [`ViewError`] because this one is reached **after** a successful read, when a
/// person has picked an app: *"the catalog is stale"* and *"the bytes are not
/// here"* send a person to different places (`AP40`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadError {
    /// APP-3 / R3, verbatim from [`crate::domain::apps::release::resolve_payload`].
    Refused(PayloadRefusal),
    /// The payload resolved and is not UTF-8, so it is not a `web-document`.
    /// A publisher error, and distinct from *"a kind we do not run"*.
    NotText,
    /// The release's kind is not one this host runs, so there is no document to
    /// ask for (R4). ⚠ Not a failure of the read — see the module doc.
    NotAWebDocument(PayloadKind),
}

impl std::fmt::Display for PayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(r) => write!(f, "{r}"),
            Self::NotText => write!(f, "the payload is not UTF-8, so it is not a web document"),
            Self::NotAWebDocument(k) => write!(
                f,
                "the payload kind is {:?}, which this host holds and shows and does not run (R4)",
                k.as_str()
            ),
        }
    }
}

/// One app, as the player needs it: the release, what it asked for, where its
/// datasets are pinned, and what it may be presented as.
///
/// ⛔ **No payload bytes** — see the module doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseView {
    pub release: AppRelease,
    /// The hash the catalog entry pinned, which is also the identity this view
    /// was verified against (R2).
    pub hash: Hash,
    /// R13's three outcomes, carried for the surface rather than acted on here.
    pub disposition: ExchangeDisposition,
    /// §2.3's datasets that have bytes behind them, as the player's bundle
    /// list. ⚠ A `source`/`person` dataset is **not** here: nothing is bound
    /// until the person chooses (§2.5's `datasets`), and §2.3 says a
    /// non-publisher dataset missing when it is used is not an error.
    pub bundles: Vec<BundleBinding>,
    /// §5.1 resolved, **failing closed** on a word we do not know (R4,
    /// APP-12) — so a caller cannot run an app by ignoring an `Err`.
    pub requires: Result<Requires, UnknownRequirement>,
    /// The `script-src` shape this host will police the frame with — the
    /// `A-111` waiver, from [`script_posture_for`] and nowhere else.
    pub script_posture: ScriptPosture,
}

impl ReleaseView {
    /// Both halves of R4 in one question, the same predicate the release type
    /// answers — restated here so a caller holding a view does not reach past
    /// it for the release.
    #[cfg(test)]
    pub fn is_runnable_here(&self) -> bool {
        self.release.is_runnable_here()
    }

    /// §7's declaration. ⚠ **What was declared, not what was granted** — the
    /// grant is §2.5's `granted` and does not exist yet, which is why this is
    /// named after the declaration.
    pub fn declared_reach(&self) -> &Reach {
        &self.release.requests.reach
    }

    /// The app's preferred size, for the window that will hold it.
    pub fn preferred_size(&self) -> Option<AppSize> {
        self.release.preferred_size
    }

    /// Resolve the payload's bytes out of content, **verified against the hash
    /// the release names** (APP-3 — `resolve_payload` is the one place that
    /// check lives).
    #[allow(clippy::result_large_err)] // Err carries two inline 66-byte Hashes; returned once per verify, boxing would churn every match site
    #[cfg(test)]
    pub fn payload_bytes(&self, port: &dyn HostPeer) -> Result<Vec<u8>, PayloadError> {
        crate::domain::apps::release::resolve_payload(&self.release, |h| port.content_by_hash(h))
            .map_err(PayloadError::Refused)
    }

    /// The document to hand a frame — `web-document` only.
    #[allow(clippy::result_large_err)] // Err carries two inline 66-byte Hashes; returned once per verify, boxing would churn every match site
    pub fn html(&self, port: &dyn HostPeer) -> Result<String, PayloadError> {
        self.html_from(|h| port.content_by_hash(h))
    }

    /// [`Self::html`] over any content lookup — a closure already read with an
    /// await (`DispatchHandle::load_closure`), when the chunks are kept on disk.
    #[allow(clippy::result_large_err)] // as `html`
    pub fn html_from<F>(&self, lookup: F) -> Result<String, PayloadError>
    where
        F: Fn(&Hash) -> Option<Entity>,
    {
        if !matches!(self.release.payload_kind, PayloadKind::WebDocument) {
            return Err(PayloadError::NotAWebDocument(self.release.payload_kind.clone()));
        }
        let bytes = crate::domain::apps::release::resolve_payload(&self.release, lookup).map_err(PayloadError::Refused)?;
        String::from_utf8(bytes).map_err(|_| PayloadError::NotText)
    }
}

/// Read the app a catalog entry pins, off `me`'s tree.
///
/// ⭐ **`ReleaseRef::verify` is increment 4a's, reused whole** — R2's
/// check-against-the-hash-we-asked-for plus R1's two refusals (a release that
/// verifies by hash and names a different `id` or `publisher` is still not the
/// one asked for). The publisher comes from the catalog it was listed in, and
/// the hash from the entry, never from the path (`foreign`'s module doc).
///
/// ⚠ **Works for our own publisher and for somebody else's, identically.** A
/// cached foreign release lives at the publisher's own paths in our tree (core
/// §1.4), so there is one read path and the only thing that differs is what
/// [`ExchangeDisposition`] comes back as.
#[allow(clippy::result_large_err)] // Err carries two inline 66-byte Hashes; returned once per verify, boxing would churn every match site
pub fn read_app(
    port: &dyn HostPeer,
    publisher: &str,
    entry: &CatalogEntry,
) -> Result<ReleaseView, ViewError> {
    let rref = ReleaseRef::from_entry(publisher, entry);
    let path = rref.tree_path();
    let entity = port.read(&path).entity()
        .ok_or_else(|| ViewError::ReleaseMissing(path.clone()))?;
    let release = rref.verify(&entity).map_err(ViewError::ReleaseRefused)?;

    // R13: the detached signature at the invariant pointer. `None` is ordinary
    // (nothing fetched, or nothing published there), never an error here.
    let signature = port.read(&rref.signature_path()).entity();
    let disposition = ExchangeDisposition::of(&release, &rref.hash, signature.as_ref());

    let bundles = release
        .datasets
        .iter()
        .filter_map(|d| match d.supply() {
            Supply::FromPublisher(index) => Some(BundleBinding {
                name: d.name.clone(),
                // ⭐ Pinned, so no currency check — `apps::datasets`' table.
                index: IndexBinding::Pinned(index),
            }),
            Supply::NotSupplied { .. } => None,
        })
        .collect();

    Ok(ReleaseView {
        requires: release.requires(),
        script_posture: script_posture_for(&release),
        bundles,
        hash: rref.hash,
        disposition,
        release,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;
    use crate::domain::apps::catalog::{catalog_path, AppCatalog};
    use crate::domain::apps::format::{AppBundle, AppEntry};
    use crate::domain::apps::mint::{mint_set, SourceDeclarations};
    use crate::domain::apps::app_reach::{Origins, Requires as Req};
    use std::collections::BTreeMap;

    /// Mint one app, write everything it needs into a tree, and hand back the
    /// catalog — the §2 shape as the writer (6c) will put it there, built by
    /// the minter rather than by hand so the two cannot drift.
    fn seed(peers: &Peers, me: &str, entry: AppEntry, html: &str) -> AppCatalog {
        let mut ing = crate::domain::apps::ingest::IngestedApps::default();
        let id = entry.id.clone();
        let assets: Vec<crate::domain::apps::assets::IngestedBundle> = entry
            .assets
            .iter()
            .map(|b| {
                let store: std::sync::Arc<dyn entity_store::ContentStore> =
                    std::sync::Arc::new(entity_store::MemoryContentStore::new());
                let mut index = crate::domain::apps::assets::AssetIndex::default();
                let (e, content) =
                    crate::domain::apps::assets::stage_bytes(b.as_bytes(), &store).unwrap();
                index.entries.insert("one".to_string(), e);
                crate::domain::apps::assets::IngestedBundle {
                    app_id: id.clone(),
                    bundle: b.clone(),
                    index,
                    content,
                }
            })
            .collect();
        ing.catalog.entries.push(entry);
        ing.bundles.push((id.clone(), AppBundle::new(html)));
        ing.assets = assets;
        let mut decls = BTreeMap::new();
        decls.insert(
            id,
            SourceDeclarations::from_manifest(
                &serde_json::from_str(
                    r#"{"version":"4.2.0",
                        "x-opens":[{"ext":["wav"],"media":"audio/wav","as":"edit"}],
                        "x-mounts":[{"name":"takes","mode":"write","suggest":"Recordings"}]}"#,
                )
                .unwrap(),
            ),
        );
        let (minted, catalog, refusals) = mint_set(me, Some("Us".into()), &ing, &decls).unwrap();
        assert!(refusals.is_empty(), "{refusals:?}");

        // The writer's three writes, as 6c will do them: the content closure
        // (payload blobs, chunks, dataset indexes), each release at its §3
        // path, and the catalog.
        for e in crate::domain::apps::mint::content_closure(&minted) {
            crate::domain::feed::feed_read::block_on(peers.seed_content_kept(me, e)).expect("kept");
        }
        for app in &minted {
            peers.seed_write(me, app.release_path(), app.entity.clone());
        }
        // The dataset files' own closure — carried by the ingest, not by the
        // mint (it would double every VM image).
        for b in &ing.assets {
            for e in &b.content {
                crate::domain::feed::feed_read::block_on(peers.seed_content_kept(me, e.clone())).expect("kept");
            }
        }
        peers.seed_write(me, catalog_path(me), catalog.to_entity());
        catalog
    }

    fn recorder_app() -> AppEntry {
        AppEntry {
            id: "sfx-lab".into(),
            name: "SFX Lab".into(),
            description: "a recorder".into(),
            saves: true,
            category: Some("audio".into()),
            glyph: Some("🎛".into()),
            size: Some(AppSize { width: Some(820), height: None }),
            files: true,
            workspace: true,
            assets: vec!["samples".into()],
            reach: Reach {
                connect: Some(Origins::Listed(vec!["https://samples.example".into()])),
                ..Reach::DENY
            },
            requires: Req { eval: true, wasm: false, worker: false },
            ..Default::default()
        }
    }

    /// ⭐⭐ **The round trip the cutover needs: mint → write → read back, with
    /// every declaration intact.** `AP74` closed in both directions — the
    /// minter's gate proves the new shape can *express* them, and this one
    /// proves a reader gets them out again.
    #[tokio::test]
    async fn a_minted_app_reads_back_with_every_declaration_intact() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let html = "<!doctype html><title>sfx</title><script>1</script>";
        let catalog = seed(&peers, &me, recorder_app(), html);

        let entry = catalog.entry("sfx-lab").expect("the minted app is listed");
        let view = read_app(&peers.folder_peer(&me), &me, entry).expect("the release reads back");

        // Identity, and the hash the entry pinned (R2/R3).
        assert_eq!(view.release.id, "sfx-lab");
        assert_eq!(view.release.publisher, me);
        assert_eq!(view.hash, entry.release);
        assert_eq!(view.release.version, "4.2.0");

        // The payload, resolved out of content and verified (APP-3).
        assert_eq!(view.html(&peers.folder_peer(&me)).unwrap(), html);

        // §6 and §7 survived the trip.
        assert!(view.release.requests.declares(&crate::domain::apps::requests::Service::Files));
        assert!(view.release.requests.declares(&crate::domain::apps::requests::Service::Workspace));
        assert_eq!(
            view.declared_reach().connect,
            Some(Origins::Listed(vec!["https://samples.example".into()]))
        );
        assert_eq!(view.release.requests.opens.len(), 1, "x-opens → §6.3");
        assert_eq!(view.release.requests.mounts.len(), 1, "x-mounts → §6.2");
        assert_eq!(view.preferred_size(), Some(AppSize { width: Some(820), height: None }));
        assert_eq!(view.release.saves_format, Some(0));

        // §5.1, read off the release — ⭐ NOT through `legacy_catalog_cutover`.
        // `eval` is the app's own; `wasm`/`worker` are the mint's cutover
        // widening, which is `AP-16`'s ask and is visible in the words.
        assert_eq!(view.requires, Ok(Req { eval: true, wasm: true, worker: true }));
        assert!(view.is_runnable_here());

        // §2.3: the dataset is a PINNED binding, so nothing on this path has a
        // currency trigger.
        assert_eq!(view.bundles.len(), 1);
        assert_eq!(view.bundles[0].name, "samples");
        assert!(!view.bundles[0].index.needs_currency_check());
        let index_hash = view.bundles[0].index.expected_hash().expect("pinned names its index");
        let page = crate::domain::apps::datasets::DatasetIndex::from_entity(
            &peers.content_by_hash(&me, &index_hash).expect("the index is held as content"),
        )
        .unwrap();
        assert!(page.entries.contains_key("one"));

        // ⚠ R13: our own minted release carries no signature yet (6c mints
        // it), so it is LISTABLE and not presentable as attributed — and that
        // does not refuse anything here.
        assert!(view.disposition.may_list());
        assert!(!view.disposition.may_present_as_the_publishers());
        assert!(!view.disposition.may_adopt());
    }

    /// ⛔ **A catalog entry whose release is not in the tree is ONE app's
    /// problem, and the path is carried so a fetch can start from it.**
    #[tokio::test]
    async fn a_release_that_is_not_held_names_the_path_it_would_be_at() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let catalog = seed(&peers, &me, recorder_app(), "<!doctype html>");
        let mut entry = catalog.entry("sfx-lab").unwrap().clone();
        // Point the entry at a release nobody published.
        entry.release = Hash::compute(crate::domain::apps::release::APP_RELEASE_TYPE, b"not ours");

        let got = read_app(&peers.folder_peer(&me), &me, &entry);
        let path = match &got {
            Err(ViewError::ReleaseMissing(p)) => p.clone(),
            other => panic!("{other:?}"),
        };
        assert!(path.contains(&entry.release.to_hex()), "{path}");
        assert!(got.unwrap_err().to_string().contains("not here yet"));
    }

    /// ⛔ **R2 through the reader**: bytes rebound at a release path are
    /// refused, because the check is against the hash the **entry** asked for.
    #[tokio::test]
    async fn bytes_rebound_at_a_release_path_are_refused_by_the_reader() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let catalog = seed(&peers, &me, recorder_app(), "<!doctype html>");
        let entry = catalog.entry("sfx-lab").unwrap().clone();

        // A different release, written at the path the entry pins — the
        // publisher rebinding, which R2 says a reader detects.
        let other = seed(&peers, &me, AppEntry { id: "war".into(), ..Default::default() }, "<html>");
        let imposter = peers
            .get_entity(&me, &{
                let r = ReleaseRef::from_entry(&me, other.entry("war").unwrap());
                r.tree_path()
            })
            .unwrap();
        let pinned_path = ReleaseRef::from_entry(&me, &entry).tree_path();
        peers.seed_write(&me, pinned_path, imposter);

        let got = read_app(&peers.folder_peer(&me), &me, &entry);
        assert!(matches!(got, Err(ViewError::ReleaseRefused(_))), "{got:?}");
    }

    /// ⛔ **R4's three outcomes at the reader**: a kind we cannot run is read
    /// and viewed, `is_runnable_here` is false, and asking for a document says
    /// so rather than handing back bytes.
    #[tokio::test]
    async fn a_kind_this_host_cannot_run_still_reads_and_refuses_to_be_a_document() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let catalog = seed(
            &peers,
            &me,
            AppEntry {
                id: "l5".into(),
                app_type: Some(crate::domain::apps::paths::APP_TYPE_L5.into()),
                ..Default::default()
            },
            "a wasm-ish payload",
        );
        let view = read_app(&peers.folder_peer(&me), &me, catalog.entry("l5").unwrap()).unwrap();
        assert_eq!(view.release.payload_kind, PayloadKind::EntityPeer);
        assert!(!view.is_runnable_here(), "R4: held and shown, not run");
        assert!(matches!(
            view.html(&peers.folder_peer(&me)),
            Err(PayloadError::NotAWebDocument(PayloadKind::EntityPeer))
        ));
        // …and the bytes are still reachable, because holding and serving is
        // the other half of R4.
        assert_eq!(view.payload_bytes(&peers.folder_peer(&me)).unwrap(), b"a wasm-ish payload".to_vec());
    }

    /// ⛔ **A payload whose bytes are not held is a refusal a person can be
    /// shown, and it is told apart from a release that is missing.**
    #[tokio::test]
    async fn a_payload_whose_content_is_absent_is_refused_after_a_successful_read() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        // Seed the catalog and the release, and deliberately NOT the content.
        let mut ing = crate::domain::apps::ingest::IngestedApps::default();
        ing.catalog.entries.push(AppEntry { id: "calc".into(), ..Default::default() });
        ing.bundles.push(("calc".into(), AppBundle::new("<!doctype html>")));
        let mut decls = BTreeMap::new();
        decls.insert(
            "calc".to_string(),
            SourceDeclarations { version: Some("1".into()), ..Default::default() },
        );
        let (minted, catalog, _) = mint_set(&me, None, &ing, &decls).unwrap();
        for app in &minted {
            peers.seed_write(&me, app.release_path(), app.entity.clone());
        }
        peers.seed_write(&me, catalog_path(&me), catalog.to_entity());

        let view = read_app(&peers.folder_peer(&me), &me, catalog.entry("calc").unwrap())
            .expect("the release itself reads");
        let got = view.html(&peers.folder_peer(&me));
        assert!(
            matches!(got, Err(PayloadError::Refused(PayloadRefusal::Unavailable(_)))),
            "{got:?}"
        );
    }

    /// ⛔⛔ **The `A-111` waiver has ONE entry point and it is dated.** The
    /// shape of `catalog.rs`'s own gate: a waiver nobody can find is a waiver
    /// nobody retires.
    #[test]
    fn the_worklet_waiver_is_dated_and_decided_in_one_place() {
        let src = include_str!("view.rs");
        let body = src
            .split("pub fn script_posture_for")
            .nth(1)
            .expect("the function is here");
        assert!(
            body.contains("ScriptPosture::LegacyCatalog"),
            "the waiver's one decision moved out of script_posture_for"
        );
        // Nothing else in this module may decide the posture.
        assert_eq!(
            src.matches("ScriptPosture::LegacyCatalog").count(),
            // the one in the function, plus this assertion's own two literals
            3,
            "a second posture decision appeared in this module"
        );
        assert_eq!(WORKLET_WAIVER_UNTIL, crate::domain::apps::catalog::DUAL_READ_UNTIL);
        assert!(src.contains("A-111"), "the waiver names the open ask that retires it");
    }
}
