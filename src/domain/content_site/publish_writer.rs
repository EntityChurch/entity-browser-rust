//! ⭐ **The published tree's writer** — every file `entity-browser publish` emits goes through here: a
//! content site as a static Amendment-5 directory (the shape `entity-publish` produces), and the
//! blob/pointer writers the feed, the app set and the registry publishers share.
//!
//! Layout written (the v0.5 tree-path mirror the HTTP-poll consumer reads):
//! ```text
//! {dir}/
//!   content/{aa}/{bb}/{hex66}                ← bare hashable body (content-hash space)
//!   {peer_id}/sites/{site}/manifest.bin      ← system/hash pointer (site subgraph)
//!   {peer_id}/sites/{site}/pages/{slug}.bin
//! ```
//! Note `content/` is still the content-hash blob store (CONTENT extension,
//! `{hex(H)}` leaves) — the site subgraph moved OUT of it to a bare `sites/`
//! (v0.5 §2; was `content/sites/…`, the dropped layer violation).
//!
//! Native-only (writes files); never compiled into the wasm bundle. The bytes are produced with
//! the **same** `entity_ecf` encoders the consumer verifies against, so a successful resolve of
//! what this wrote is a real proof of the on-disk wire shape. The e2e harness and the round-trip
//! tests use it too, which is where its old name came from: it was `publish_fixture` until
//! 2026-11-22, a dev/test publisher the CLI's `publish` verb grew onto (plan P3/P5). Only
//! `emit_app_set` is test-only now.

#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::Path;

use entity_entity::Entity;

use crate::base::site_format::{SiteAsset, SiteManifest, SitePage};
use super::read::OwnedSite;
use super::signed_root::RootProjector;

/// Emit a set of sites read off the **live tree** ([`OwnedSite`]) as the
/// entity-native content-data publish — the [A]→[B2] path. Writes the
/// content-addressed blob store (`content/{aa}/{bb}/{hex}`) plus the
/// peer-first `system/hash` pointer mirror (`{peer}/sites/{site}/….bin`) an
/// entity-aware peer / the HTTP-poll consumer ingests. Distinct top-level
/// dirs from the `.html` projection (`sites/{peer}/…`), so a unified publish
/// emits both into one `out_dir` without collision. Returns the site count.
///
/// **Scope: the `sites/` subgraph only** — `read_all_sites` reads a peer's
/// published sites, never its keys/app-state/private tree. Publishing the
/// *whole* peer tree is a separate, deliberately-gated capability (MAP §7),
/// not this. The content data here is exactly the site entities, content-
/// addressed and hash-verifiable.
///
/// `prefix` is the published-tree hosting scope (empty = root, byte-identical
/// to the un-prefixed layout). Everything — `content/` blobs and the `{peer}/`
/// pointer mirror — nests under `{dir}/{prefix}/…`; the registered HTTP origin
/// carries the same prefix, so the two-hop consumer resolves with no change.
pub fn emit_owned_sites(
    dir: &Path,
    sites: &[OwnedSite],
    prefix: &str,
    mut root: Option<&mut RootProjector>,
) -> std::io::Result<usize> {
    let base = super::paths::prefixed_root(dir, prefix);
    for site in sites {
        let pages: Vec<(&str, SitePage)> =
            site.pages.iter().map(|(slug, page)| (slug.as_str(), page.clone())).collect();
        let assets: Vec<(&str, SiteAsset)> =
            site.assets.iter().map(|(name, a)| (name.as_str(), a.clone())).collect();
        emit_site(
            &base,
            &site.peer_id,
            &site.site_id,
            &site.manifest,
            &pages,
            &assets,
            &site.content,
            root.as_deref_mut(),
        )?;
        if let Some(theme) = &site.theme {
            write_entity(&base, &site.peer_id, &format!("sites/{}/theme", site.site_id), theme, root.as_deref_mut())?;
        }
    }
    // The per-peer `sites.list` enumeration artifact — the PEER-level sibling of
    // each site's `pages.list`. Every site_id a peer hosts, one per line. The
    // remote cache-awareness consumer (`app::EntityApp::precache_peer_sites`)
    // fetches this on boot to pre-cache all of a peer's site manifests, so the
    // directory rail lists every site BEFORE any has been visited (pages still
    // fetch lazily on click). pages.list enumerates pages; sites.list enumerates
    // sites.
    write_sites_lists(&base, sites)?;
    Ok(sites.len())
}

/// Write `{dir}/{peer}/sites.list` for every peer represented in `sites` —
/// sorted, deduped site ids, one per line (trailing newline). Grouped by peer
/// so a multi-peer publish emits one list under each peer's directory.
fn write_sites_lists(dir: &Path, sites: &[OwnedSite]) -> std::io::Result<()> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut by_peer: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for site in sites {
        by_peer
            .entry(site.peer_id.as_str())
            .or_default()
            .insert(site.site_id.as_str());
    }
    for (peer, ids) in by_peer {
        let mut body = ids.into_iter().collect::<Vec<_>>().join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        let path = dir.join(peer).join("sites.list");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, body)?;
    }
    Ok(())
}

/// Emit `manifest` + `pages` as a published static site rooted at `dir`,
/// addressed under `peer_id`/`site_id`. Creates parent dirs as needed.
#[allow(clippy::too_many_arguments)] // each argument is a distinct fact the caller already holds; a params struct would be built once and destructured once
pub fn emit_site(
    dir: &Path,
    peer_id: &str,
    site_id: &str,
    manifest: &SiteManifest,
    pages: &[(&str, SitePage)],
    assets: &[(&str, SiteAsset)],
    content: &[Entity],
    mut root: Option<&mut RootProjector>,
) -> std::io::Result<()> {
    write_entity(
        dir,
        peer_id,
        &format!("sites/{site_id}/manifest"),
        &manifest.to_entity(),
        root.as_deref_mut(),
    )?;
    for (slug, page) in pages {
        write_entity(
            dir,
            peer_id,
            &format!("sites/{site_id}/pages/{slug}"),
            &page.to_entity(),
            root.as_deref_mut(),
        )?;
    }
    // Asset entities + their `system/hash` pointers, at the site's
    // `assets/{name}` subgraph — what an embed `ref` resolves to. Same two-hop
    // shape as a page, so the HTTP consumer's `fetch_asset` reads them
    // identically. Content-addressing dedups identical bytes across sites.
    for (name, asset) in assets {
        write_entity(
            dir,
            peer_id,
            &format!("sites/{site_id}/assets/{name}"),
            &asset.to_entity(),
            root.as_deref_mut(),
        )?;
    }
    // The `system/content` closure behind every **pointer** asset above
    // (content-site §4's `[MUST]` — anything over EMBED §3's 16 KiB ceiling).
    //
    // **Hash-addressed, so `put_only` and not `record`.** These have no tree
    // key: a pointer names its blob by hash and binding it under a second
    // address would make the root commit to something the consumer already
    // reaches, and would publish the same bytes twice. `put_only` is the same
    // door the publisher's identity entity goes through, for the same reason.
    //
    // **With no projector there is nowhere for them to go**, and an asset
    // whose bytes are unreachable is worse than one that is merely large — so
    // that case writes them as loose content blobs rather than dropping them
    // (see [`write_content_blob`]).
    for entity in content {
        match root.as_deref_mut() {
            Some(r) => {
                r.put_only(entity);
            }
            None => write_content_blob(dir, entity)?,
        }
    }
    // The static `pages.list` listing artifact (the "static-origin floor" the
    // remote `.list` consumer reads — `discovery::children_from_slugs`). A
    // sibling of `manifest.bin`: every page slug, sorted, one per line. It is
    // NOT content-addressed (it's a derived index, not a tree entity), and is
    // covered by transport-trust like any served path. Lets a remote peer build
    // the sidebar + reach deep pages a CDN couldn't otherwise enumerate.
    write_pages_list(dir, peer_id, site_id, pages)?;
    Ok(())
}

/// Write `{dir}/{peer}/sites/{site}/pages.list` — sorted page slugs, one per
/// line (trailing newline). Empty-site → an empty file (still a valid listing).
fn write_pages_list(
    dir: &Path,
    peer_id: &str,
    site_id: &str,
    pages: &[(&str, SitePage)],
) -> std::io::Result<()> {
    let mut slugs: Vec<&str> = pages.iter().map(|(slug, _)| *slug).collect();
    slugs.sort_unstable();
    let mut body = slugs.join("\n");
    if !body.is_empty() {
        body.push('\n');
    }
    let path = dir.join(peer_id).join(format!("sites/{site_id}/pages.list"));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, body)
}

/// ⭐⭐ **Emit a publisher's §2 APPLICATION publication** — every minted
/// release, its payload and dataset indexes as content, `R13`'s detached
/// signature per release, and §2.4's one catalog over the lot
/// (`PROPOSAL-APP-CONVENTION-APPLICATION` §2.1 / §2.3 / §2.4 / §3 / R13).
///
/// This is what [`crate::domain::publish_axes::AppsAxis`] projects after `B-62`
/// increment 6c; [`emit_app_set`] below is the shape it replaces and lives on
/// only for the deployed-tree fixtures.
///
/// ## ⛔ The projector is REQUIRED, and that is the difference from `emit_app_set`
///
/// `emit_app_set` takes `Option<&mut RootProjector>` so a fixture can write a
/// tree with no signer. **This emitter cannot**, because R13 needs
/// [`RootProjector::sign_detached`]: a release published without its signature
/// reads back as `ExchangeDisposition::ListableOnly` at every consumer
/// (`crate::domain::apps::foreign`), which is *we could not attribute this* — so an
/// emitter that merely skipped the signature when handed `None` would produce an
/// **unattributable publication** and report success. The type refuses instead.
///
/// ## Write order, and it is a reader's order rather than a tidy one
///
/// Content, then releases, then signatures, **then the catalog last**. §2.4's
/// catalog is the convention's one and only mutable pointer and the thing a
/// reader starts from, so everything it names has to be on disk before it
/// appears: a consumer that polls mid-write otherwise fetches a catalog naming
/// releases that 404.
///
/// Returns the number of releases published.
pub fn emit_application(
    dir: &Path,
    peer_id: &str,
    minted: &[crate::domain::apps::mint::MintedApp],
    catalog: &crate::domain::apps::catalog::AppCatalog,
    dataset_files: &[crate::domain::apps::assets::IngestedBundle],
    prefix: &str,
    root: &mut RootProjector,
) -> Result<usize, String> {
    let base = super::paths::prefixed_root(dir, prefix);

    // 1. Every content entity the releases name: the payload blob + its chunks
    //    (R3 — a payload is never inline) and one `app/application/dataset-index`
    //    per declared bundle (§2.3). **Hash-addressed, so `put_only`** — binding
    //    them under a tree key as well would publish the same bytes twice and
    //    make the content address stop being the dedup. Same door, same reason,
    //    as an oversized site figure's blob.
    for entity in crate::domain::apps::mint::content_closure(minted) {
        root.put_only(&entity);
    }
    // 2. The dataset FILES. ⚠ Not in the mint's closure on purpose — they are
    //    already carried by `IngestedBundle::content`, and duplicating them
    //    would double every VM image in the projection (`apps::mint`'s note).
    for b in dataset_files {
        for entity in &b.content {
            root.put_only(entity);
        }
    }
    // 3. The releases, at §3's `app/application/releases/{id}/{release-hex}`.
    //    ⛔ The key comes from the RELEASE's own publisher, never from
    //    `peer_id` — R7's first structural answer, so there is no call here
    //    that could file a held app under ours.
    for app in minted {
        let key = crate::domain::apps::catalog::release_key(&app.release, &app.entity.content_hash);
        write_entity(&base, peer_id, &key, &app.entity, Some(root))
            .map_err(|e| format!("release {}: {e}", app.release.id))?;
        // 4. R13's detached signature, at the KERNEL's invariant pointer —
        //    `system/signature/{release-hex}`, keyed by the **release's** hash
        //    and not the signature entity's, because a signature keyed by its
        //    own hash is unfindable. `feed_publish::signature_entity` is the
        //    emitter `FEED-R2` already uses: same projector, same identity hash,
        //    same pointer, a different target. A second expression of *how this
        //    system signs one entity* is what C15 exists to stop.
        let sig = crate::domain::content_site::signed_root::signature_entity(root, &app.entity.content_hash)?;
        let sig_key = crate::domain::feed::signature_key(peer_id, &app.entity.content_hash);
        write_entity(&base, peer_id, &sig_key, &sig, Some(root))
            .map_err(|e| format!("release {} signature: {e}", app.release.id))?;
    }
    // 5. The catalog, last. See the doc above.
    write_entity(
        &base,
        peer_id,
        &crate::domain::apps::catalog::catalog_key(peer_id),
        &catalog.to_entity(),
        Some(root),
    )
    .map_err(|e| format!("application catalog: {e}"))?;
    Ok(minted.len())
}

/// Emit one app set (catalog + bundles) as published content data under
/// `{peer}/apps/{set}/…`, the same two-hop `.bin` shape as a site (so the HTTP
/// consumer resolves bundles exactly like assets). Generalizing the publish
/// emitter to a second data type: same `write_entity` primitive, a different
/// subgraph. `prefix` is the hosting scope (empty = root). Returns the bundle
/// count. Scope is the `apps/{set}/` subgraph only — never the whole peer tree.
///
/// ⏳ **The shape the writer flip LEFT** (`B-62` increment 6c): nothing in the
/// publish path calls this any more — [`emit_application`] above is what
/// `AppsAxis` projects. It stays for the deployed-tree fixtures and gates that
/// still have to produce the old shape (a returning profile holds it for as
/// long as `apps::catalog::DUAL_READ_UNTIL`), and it is deleted in the same
/// commit as the dual read.
#[allow(clippy::too_many_arguments)] // each argument is a distinct fact the caller already holds; a params struct would be built once and destructured once
#[cfg(test)]
pub fn emit_app_set(
    dir: &Path,
    peer_id: &str,
    set: &str,
    catalog: &crate::domain::apps::format::AppCatalog,
    bundles: &[(String, crate::domain::apps::format::AppBundle)],
    assets: &[crate::domain::apps::assets::IngestedBundle],
    prefix: &str,
    mut root: Option<&mut RootProjector>,
) -> std::io::Result<usize> {
    let base = super::paths::prefixed_root(dir, prefix);
    write_entity(
        &base,
        peer_id,
        &format!("apps/{set}/catalog"),
        &catalog.to_entity(),
        root.as_deref_mut(),
    )?;
    for (id, bundle) in bundles {
        write_entity(
            &base,
            peer_id,
            &format!("apps/{set}/bundles/{id}"),
            &bundle.to_entity(),
            root.as_deref_mut(),
        )?;
    }
    // Asset bundles: the index is the one tree-keyed entity per bundle, and the
    // files behind it are hash-addressed content — `put_only`, for the reason
    // the site-asset closure above gives. See `crate::domain::apps::assets`.
    for b in assets {
        for entity in &b.content {
            match root.as_deref_mut() {
                Some(r) => {
                    r.put_only(entity);
                }
                None => write_content_blob(&base, entity)?,
            }
        }
        write_entity(
            &base,
            peer_id,
            &format!("apps/{set}/assets/{}/{}", b.app_id, b.bundle),
            &b.index.to_entity(),
            root.as_deref_mut(),
        )?;
    }
    Ok(bundles.len())
}

/// Write one entity as a content blob (at its sharded content address)
/// plus a `system/hash` `.bin` pointer at its tree path.
///
/// **The single choke point the signed root is built from** (B14). Every entity
/// the projection emits passes through here, so recording it into `root` is what
/// makes the trie commit to *what was projected* rather than to what the source
/// tree happened to hold. `write_pages_list` / `write_sites_lists` deliberately
/// do NOT record: a `.list` is a derived index, not a tree entity, and is
/// covered by transport-trust like any served path.
pub fn write_entity(
    dir: &Path,
    peer_id: &str,
    tree_subpath: &str,
    ent: &Entity,
    root: Option<&mut RootProjector>,
) -> std::io::Result<()> {
    if let Some(r) = root {
        r.record(peer_id, tree_subpath, ent);
    }
    let hex = ent.content_hash.to_hex();
    // content/{aa}/{bb}/{hex66} = the bare hashable body.
    let blob_dir = dir.join("content").join(&hex[0..2]).join(&hex[2..4]);
    fs::create_dir_all(&blob_dir)?;
    fs::write(blob_dir.join(&hex), entity_ecf::ecf_for_hash(&ent.entity_type, &ent.data))?;

    // {peer_id}/{tree_subpath}.bin = the 2-key system/hash pointer.
    let bin_path = dir.join(peer_id).join(format!("{tree_subpath}.bin"));
    if let Some(parent) = bin_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let pointer = entity_ecf::ecf_for_hash_value(
        "system/hash",
        &entity_ecf::Value::Bytes(ent.content_hash.to_bytes()),
    );
    fs::write(bin_path, pointer)?;
    Ok(())
}

/// Write a **hash-addressed body with no tree key** — the `content/{aa}/{bb}/
/// {hex}` half of [`write_entity`] on its own.
///
/// This is what a site asset's `system/content` blob and chunks need: they are
/// reached by hash from inside the asset entity's `pointer` payload, never by
/// a path. With a [`RootProjector`] in hand `put_only` is the door (it also
/// gets the entity into the publisher's store, where `finish` re-emits it);
/// this is the projector-less fixture path, so the bytes still land where
/// `http_poll::content_url` looks for them.
pub(crate) fn write_content_blob(dir: &Path, ent: &Entity) -> std::io::Result<()> {
    let hex = ent.content_hash.to_hex();
    let blob_dir = dir.join("content").join(&hex[0..2]).join(&hex[2..4]);
    fs::create_dir_all(&blob_dir)?;
    fs::write(blob_dir.join(&hex), entity_ecf::ecf_for_hash(&ent.entity_type, &ent.data))?;
    Ok(())
}

/// Write a `system/hash` pointer at a tree path naming an **already-written**
/// body — the second key of a one-entity/two-key shape (the registry's by-name
/// index, B16). Deliberately separate from [`write_entity`]: emitting the body
/// again under a second key would publish the same bytes twice and make the
/// content address stop being the dedup.
pub fn write_hash_pointer(
    dir: &Path,
    peer_id: &str,
    tree_subpath: &str,
    hash: &entity_hash::Hash,
) -> std::io::Result<()> {
    let bin_path = dir.join(peer_id).join(format!("{tree_subpath}.bin"));
    if let Some(parent) = bin_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        bin_path,
        entity_ecf::ecf_for_hash_value(
            "system/hash",
            &entity_ecf::Value::Bytes(hash.to_bytes()),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::site_format::NavItem;
    use crate::domain::content_site::http_poll::{BinSource, Freshness, PollError};
    use crate::domain::content_site::resolver::resolve_closure_via;
    use crate::domain::content_site::location::Location;
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::Pin;

    /// A [`BinSource`] that reads files from an emitted fixture dir,
    /// resolving a URL `{origin}/{rel}` to `{root}/{rel}` — exactly what a
    /// same-origin static server does, but synchronous.
    struct FsBinSource {
        root: PathBuf,
        origin: String,
    }

    impl BinSource for FsBinSource {
        fn get(
            &self,
            url: String,
            _freshness: Freshness,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, PollError>>>> {
            let rel = url.strip_prefix(&self.origin).unwrap_or(&url).trim_start_matches('/');
            let path = self.root.join(rel);
            let r = fs::read(&path).map_err(|e| crate::domain::content_site::http_poll::poll_error_for_io(rel, &e));
            Box::pin(std::future::ready(r))
        }
    }

    fn block_on<F: Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
        fn raw() -> RawWaker {
            fn noop(_: *const ()) {}
            fn clone(_: *const ()) -> RawWaker {
                raw()
            }
            RawWaker::new(std::ptr::null(), &RawWakerVTable::new(clone, noop, noop, noop))
        }
        let waker = unsafe { Waker::from_raw(raw()) };
        let mut cx = Context::from_waker(&waker);
        let mut future = Box::pin(future);
        loop {
            if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    /// Emit the e2e remote-fixture site into `dist/remote-fixture/` (the
    /// dir the e2e's static server serves). Run on demand by the e2e
    /// harness BEFORE serving — keeps the fixture in lockstep with the
    /// encoder (no checked-in binary artifacts). Mirrors the boot hook in
    /// `app.rs` (`bills-labs-peer` / `labs`, root = `index`).
    ///
    /// `cargo test --bin entity-browser emit_e2e_fixture -- --ignored`
    #[test]
    #[ignore = "fixture generator; run by the e2e harness, not the unit suite"]
    fn emit_e2e_fixture() {
        let dir = Path::new("dist/remote-fixture");
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).unwrap();

        let manifest = SiteManifest::new(
            "labs",
            "Bill's Labs",
            "index",
            vec![
                NavItem::new("Home", "/index"),
                NavItem::new("Guide", "/guide/intro"),
            ],
        );
        let pages = [
            (
                "index",
                SitePage::markdown(
                    "Bill's Labs — Home",
                    "# Bill's Labs\n\nThis page was **fetched over HTTP-poll** from another \
                     peer's published site — content-addressed, hash-verified, rendered inside \
                     the same overlay. See the [Guide](./guide/intro).",
                ),
            ),
            (
                "guide/intro",
                SitePage::markdown("Guide: Intro", "# Guide\n\nA nested remote page."),
            ),
        ];
        emit_site(dir, crate::shell::app::REMOTE_FIXTURE_PEER, "labs", &manifest, &pages, &[], &[], None)
            .unwrap();
        eprintln!("emitted e2e fixture → {}", dir.display());
    }

    #[test]
    fn emit_owned_sites_produces_resolvable_content_data() {
        // The [B2] owned bridge: an OwnedSite (as read off the live tree) emits
        // the same two-hop content data, resolvable through the consumer.
        let dir = std::env::temp_dir().join("entity-browser-publish-owned-bin-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let site = OwnedSite {
            peer_id: "PEERX".into(),
            site_id: "demo".into(),
            manifest: SiteManifest::new("demo", "Owned Demo", "index", vec![NavItem::new("Home", "/index")]),
            pages: vec![
                ("index".into(), SitePage::markdown("Home", "# Owned\n\nFrom the tree.")),
                ("guide/intro".into(), SitePage::markdown("Intro", "# Intro\n\nNested.")),
            ],
            assets: Vec::new(),
            content: Vec::new(),
            theme: None,
        };
        let n = emit_owned_sites(&dir, std::slice::from_ref(&site), "", None).unwrap();
        assert_eq!(n, 1);

        // Both the content blob store and the peer-first pointer mirror exist.
        assert!(dir.join("content").is_dir(), "content blob store missing");
        assert!(dir.join("PEERX/sites/demo/manifest.bin").exists(), "manifest pointer missing");
        assert!(dir.join("PEERX/sites/demo/pages/guide/intro.bin").exists(), "nested page pointer missing");

        // And it resolves end-to-end through the two-hop consumer.
        let origin = "http://localhost:8092/x";
        let src = FsBinSource { root: dir.clone(), origin: origin.to_string() };
        let loc = Location { peer_id: Some("PEERX".into()), site_id: "demo".into(), page: "guide/intro".into() };
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("owned .bin resolves");
        assert_eq!(rp.manifest.title, "Owned Demo");
        assert_eq!(rp.page.title(), "Intro");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn emit_app_set_produces_resolvable_bundles() {
        use crate::domain::apps::format::{AppBundle, AppCatalog, AppEntry};
        use crate::domain::content_site::http_poll::{fetch_app_bundle, fetch_app_catalog};

        let dir = std::env::temp_dir().join("entity-browser-publish-apps-bin-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let catalog = AppCatalog {
            entries: vec![AppEntry {
                id: "calc".into(),
                name: "Calc".into(),
                description: "d".into(),
                saves: false,
                ..Default::default()
            }],
        };
        let bundles = vec![("calc".to_string(), AppBundle::new("<html>calc</html>"))];
        // Emit under the non-games "apps" set — proves the set is parameterized.
        let n = emit_app_set(&dir, "PEERG", "apps", &catalog, &bundles, &[], "", None).unwrap();
        assert_eq!(n, 1);
        assert!(dir.join("PEERG/apps/apps/catalog.bin").exists(), "catalog pointer missing");
        assert!(dir.join("PEERG/apps/apps/bundles/calc.bin").exists(), "bundle pointer missing");

        // Resolves end-to-end through the two-hop consumer.
        let origin = "http://localhost:8092/g";
        let src = FsBinSource { root: dir.clone(), origin: origin.to_string() };
        let cat_ent =
            block_on(fetch_app_catalog(&src, origin, "PEERG", "apps")).expect("catalog resolves");
        assert_eq!(AppCatalog::from_entity(&cat_ent).entries[0].id, "calc");
        let bundle_ent = block_on(fetch_app_bundle(&src, origin, "PEERG", "apps", "calc"))
            .expect("bundle resolves");
        assert_eq!(AppBundle::from_entity(&bundle_ent).html, "<html>calc</html>");

        let _ = fs::remove_dir_all(&dir);
    }

    /// An app's asset bundle published, then read back the way the Apps player
    /// reads it: the index through `ensure_current` (currency), every file by
    /// content hash through `ensure_content`, reassembled and length-checked.
    /// And a republish that changes one file moves the index pointer, while an
    /// unchanged republish does not.
    #[test]
    fn an_app_asset_bundle_publishes_and_fetches_back_by_key() {
        use crate::domain::apps::assets::{read_bundle_dir, resolve_entry, AssetIndex, IngestedBundle};
        use crate::domain::apps::format::{AppBundle, AppCatalog, AppEntry};
        use crate::domain::content_site::foreign_cache::{ensure_content, ensure_current, held_hash_at, Currency, ForeignArtifact};
        use crate::adapters::entity::peers::Peers;

        let root = std::env::temp_dir().join(format!("entity-browser-app-assets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src_dir = root.join("src/guest");
        fs::create_dir_all(src_dir.join("blobs")).unwrap();
        let big: Vec<u8> = (0..(3 * 1024 * 1024 + 11)).map(|i| (i * 7 % 251) as u8).collect();
        fs::write(src_dir.join("kernel"), &big).unwrap();
        fs::write(src_dir.join("blobs/one"), b"one").unwrap();
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();

        let publisher = Peers::new_direct().primary_peer_id().to_string();
        let catalog = AppCatalog {
            entries: vec![AppEntry {
                id: "vm".into(),
                name: "VM".into(),
                assets: vec!["guest".into()],
                ..Default::default()
            }],
        };
        let bundles = vec![("vm".to_string(), AppBundle::new("<html>vm</html>"))];
        let publish = |dir: &Path| {
            let (index, content) = read_bundle_dir(dir).unwrap();
            let b = IngestedBundle { app_id: "vm".into(), bundle: "guest".into(), index, content };
            emit_app_set(&out, &publisher, "apps", &catalog, &bundles, &[b], "", None).unwrap();
        };
        publish(&src_dir);
        assert!(out.join(format!("{publisher}/apps/apps/assets/vm/guest.bin")).exists());

        let origin = "http://publisher.example";
        let src = FsBinSource { root: out.clone(), origin: origin.to_string() };
        let reader = Peers::new_direct();
        let me = reader.primary_peer_id().to_string();
        let writer = reader.dispatch_handle(&me).unwrap();
        let what = ForeignArtifact::AppAssetIndex {
            peer: publisher.clone(),
            set: "apps".into(),
            id: "vm".into(),
            bundle: "guest".into(),
        };

        let fetched = block_on(ensure_current(&src, &writer, held_hash_at(&reader.folder_peer(&me), &what), origin, &what, entity_sdk::exchange::Trigger::Need));
        let Currency::Fetched(ent) = fetched else { panic!("first read must fetch: {fetched:?}") };
        let index = AssetIndex::from_entity(&ent).unwrap();
        for key in ["kernel", "blobs/one"] {
            let entry = index.entries[key];
            // Nothing is held until asked for: on demand, per file.
            assert!(writer.content_get(&entry.blob).is_none(), "{key} was fetched before it was asked for");
            block_on(ensure_content(&src, &writer, origin, &entry.blob)).unwrap();
        }
        assert_eq!(resolve_entry(&index.entries["kernel"], |h| writer.content_get(h)).unwrap(), big);
        assert_eq!(resolve_entry(&index.entries["blobs/one"], |h| writer.content_get(h)).unwrap(), b"one");

        // Unchanged republish: the pointer does not move, nothing is fetched.
        publish(&src_dir);
        let again = block_on(ensure_current(&src, &writer, held_hash_at(&reader.folder_peer(&me), &what), origin, &what, entity_sdk::exchange::Trigger::Need));
        assert!(matches!(again, Currency::Unchanged), "an unchanged bundle must not move: {again:?}");

        // A changed file moves the one pointer, and the new bytes come back.
        fs::write(src_dir.join("blobs/one"), b"one, revised").unwrap();
        publish(&src_dir);
        let moved = block_on(ensure_current(&src, &writer, held_hash_at(&reader.folder_peer(&me), &what), origin, &what, entity_sdk::exchange::Trigger::Need));
        let Currency::Fetched(ent) = moved else { panic!("a republished bundle must refetch: {moved:?}") };
        let index = AssetIndex::from_entity(&ent).unwrap();
        let entry = index.entries["blobs/one"];
        block_on(ensure_content(&src, &writer, origin, &entry.blob)).unwrap();
        assert_eq!(resolve_entry(&entry, |h| writer.content_get(h)).unwrap(), b"one, revised");

        let _ = fs::remove_dir_all(&root);
    }

    /// ⛔⛔ **`B-280`: a catalog the publisher dropped is unlisted, though its
    /// old files are still served.** The in-place upload deletes nothing, so
    /// the old `catalog.bin` pointer and its body still answer 200 after the
    /// republish. Only the signed root can say *not bound*, and once it says
    /// so the held copy goes. Before the root is asked, the stale pointer
    /// re-lists the old catalog forever (red on the pointer-only path).
    ///
    /// And the other direction, which must not move: an origin that does not
    /// answer keeps the held copy (`Withheld`/`Unreachable`, never `Unbound`).
    #[test]
    fn a_catalog_the_signed_root_no_longer_binds_is_unlisted_though_its_files_are_still_served() {
        use crate::adapters::entity::peers::Peers;
        use crate::domain::apps::format::{AppBundle, AppCatalog, AppEntry};
        use crate::domain::content_site::foreign_cache::{ensure_current, held_hash_at, Currency, ForeignArtifact};

        let out = std::env::temp_dir().join(format!("entity-browser-b280-{}", std::process::id()));
        let _ = fs::remove_dir_all(&out);
        fs::create_dir_all(&out).unwrap();
        let seed = 0xB2;
        let projector = || RootProjector::new(entity_crypto::Keypair::from_seed([seed; 32])).unwrap();

        // Publish 1: an app set, signed.
        let mut root = projector();
        let publisher = root.peer_id().to_string();
        let catalog = AppCatalog { entries: vec![AppEntry { id: "calc".into(), name: "Calc".into(), ..Default::default() }] };
        let bundles = vec![("calc".to_string(), AppBundle::new("<html>calc</html>"))];
        emit_app_set(&out, &publisher, "apps", &catalog, &bundles, &[], "", Some(&mut root)).unwrap();
        root.finish(&out).unwrap();

        let origin = "http://publisher.example";
        let src = FsBinSource { root: out.clone(), origin: origin.to_string() };
        let reader = Peers::new_direct();
        let me = reader.primary_peer_id().to_string();
        let writer = reader.dispatch_handle(&me).unwrap();
        let what = ForeignArtifact::AppCatalog { peer: publisher.clone(), set: "apps".into() };
        let held = || held_hash_at(&reader.folder_peer(&me), &what);

        let got = block_on(ensure_current(&src, &writer, held(), origin, &what, entity_sdk::exchange::Trigger::Need));
        assert!(matches!(got, Currency::Fetched(_)), "the bound catalog is fetched: {got:?}");
        let again = block_on(ensure_current(&src, &writer, held(), origin, &what, entity_sdk::exchange::Trigger::Need));
        assert!(matches!(again, Currency::Unchanged), "and is current the second time: {again:?}");

        // The origin goes quiet: the held copy stands.
        let dead = FsBinSource { root: out.join("nowhere"), origin: origin.to_string() };
        let quiet = block_on(ensure_current(&dead, &writer, held(), origin, &what, entity_sdk::exchange::Trigger::Need));
        assert!(matches!(quiet, Currency::Unavailable(_)), "silence is not a negative: {quiet:?}");
        assert!(reader.get_entity(&me, &what.store_path()).is_some(), "an origin that does not answer keeps the copy");

        // Publish 2: the same key, `apps = none`, uploaded in place — the old
        // catalog files stay on disk and are still served.
        let mut root = projector();
        let note = entity_entity::Entity::new("primitive/any", entity_ecf::to_ecf(&entity_ecf::text("no apps"))).unwrap();
        write_entity(&out, &publisher, "notes/about", &note, Some(&mut root)).unwrap();
        root.finish(&out).unwrap();
        assert!(out.join(format!("{publisher}/apps/apps/catalog.bin")).exists(), "the stale pointer is still served");

        let dropped = block_on(ensure_current(&src, &writer, held(), origin, &what, entity_sdk::exchange::Trigger::Need));
        assert!(matches!(dropped, Currency::Unbound), "the root no longer binds it: {dropped:?}");
        assert!(reader.get_entity(&me, &what.store_path()).is_none(), "and the held copy is gone, so it is unlisted");

        let _ = fs::remove_dir_all(&out);
    }

    /// ⛔⛔ **`B-326`: a signed root that answers and cannot be used never hands
    /// the decision to the unsigned pointer.** Three origins, each serving a
    /// valid pointer and body a pointer-only reader would keep:
    ///
    /// 1. an **older** root (a replay of publish 1): ordered below the floor, so
    ///    the origin is *behind* (DX §19-1a, §20-3) and the held copy is current,
    /// 2. a newer root whose **closure is withheld**: `incomplete` (DX §20-1),
    /// 3. **no root at all**, from a publisher this reader has seen signing:
    ///    unavailable, not the pointer,
    /// 4. and 5. ⭐ **the same two after a reload** (the tab's sessions dropped):
    ///    the floor and *seen signing* are the reader's persisted record
    ///    (`A-08g-1`), so neither resets with the tab.
    ///
    /// Each must leave the held catalog untouched. Red with the pre-`B-326`
    /// fallback (`Err(e) => …reading the pointer`): each fetches the origin's
    /// catalog and keeps it. 4 and 5 are red with the floor neither loaded nor
    /// persisted (the `B-326` 12-08 (e) state: a per-tab floor).
    #[test]
    fn a_signed_root_that_answers_and_cannot_be_used_never_falls_back_to_the_pointer() {
        use crate::adapters::entity::peers::Peers;
        use crate::domain::apps::format::{AppBundle, AppCatalog, AppEntry};
        use crate::domain::content_site::foreign_cache::{ensure_current, held_hash_at, Currency, ForeignArtifact};
        use crate::domain::content_site::http_poll::crack_pointer;
        use entity_sdk::exchange::{AttemptOutcome, Trigger};

        crate::domain::content_site::session_cache::reset();
        let base = std::env::temp_dir().join(format!("entity-browser-b326-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let mut root = RootProjector::new(entity_crypto::Keypair::from_seed([0x26; 32])).unwrap();
        let publisher = root.peer_id().to_string();
        // One projector, so each publish advances `seq`.
        let mut publish = |name: &str, app: &str| {
            let out = base.join(name);
            fs::create_dir_all(&out).unwrap();
            let catalog = AppCatalog { entries: vec![AppEntry { id: app.into(), name: app.into(), ..Default::default() }] };
            let bundles = vec![(app.to_string(), AppBundle::new("<html></html>"))];
            emit_app_set(&out, &publisher, "apps", &catalog, &bundles, &[], "", Some(&mut root)).unwrap();
            root.finish(&out).unwrap();
            out
        };
        let v1 = publish("v1", "old");
        let v2 = publish("v2", "current");
        let v3 = publish("v3", "withheld");

        let origin = "http://publisher.example";
        let at = |dir: &PathBuf| FsBinSource { root: dir.clone(), origin: origin.to_string() };
        let reader = Peers::new_direct();
        let me = reader.primary_peer_id().to_string();
        let writer = reader.dispatch_handle(&me).unwrap();
        let what = ForeignArtifact::AppCatalog { peer: publisher.clone(), set: "apps".into() };
        let ask = |src: &FsBinSource| {
            block_on(ensure_current(src, &writer, held_hash_at(&reader.folder_peer(&me), &what), origin, &what, Trigger::Need))
        };
        let held_names = || {
            let e = reader.get_entity(&me, &what.store_path()).expect("the held catalog stands");
            String::from_utf8_lossy(&e.data).to_string()
        };

        let got = ask(&at(&v2));
        assert!(matches!(got, Currency::Fetched(_)), "publish 2 is fetched through its root: {got:?}");
        assert!(held_names().contains("current"));

        // 1. A replayed older root: verified, and declined by our floor.
        let replay = ask(&at(&v1));
        assert!(matches!(&replay, Currency::Unchanged), "an older root is behind, and the held copy current: {replay:?}");
        assert!(held_names().contains("current"), "and the replay's pointer was not kept");
        let floor = reader
            .get_entity(&me, &crate::domain::content_site::cache::published_root_floor_path(&me, &publisher))
            .and_then(|e| crate::domain::content_site::cache::PublishedRootFloor::from_entity(&e))
            .expect("the accepted root's floor is persisted beside the held copy");
        assert_eq!(floor.seq, 1, "publish 2's seq, keyed by the publisher: {floor:?}");

        // 2. A newer root whose closure is withheld: every content blob but the
        // catalog's body and the signatures is gone, so the pointer path alone
        // would still serve publish 3's catalog.
        let pointer = |dir: &PathBuf, rel: &str| crack_pointer(&fs::read(dir.join(&publisher).join(rel)).unwrap()).unwrap();
        let mut keep: Vec<String> = vec![pointer(&v3, "apps/apps/catalog.bin").to_hex()];
        for sig in fs::read_dir(v3.join(&publisher).join("system/signature")).unwrap() {
            keep.push(crack_pointer(&fs::read(sig.unwrap().path()).unwrap()).unwrap().to_hex());
        }
        fn files(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() { files(&p, out) } else { out.push(p) }
            }
        }
        let mut content = Vec::new();
        files(&v3.join("content"), &mut content);
        let mut withheld = 0;
        for f in content {
            if !keep.iter().any(|k| f.file_name().is_some_and(|n| n.to_string_lossy() == *k)) {
                fs::remove_file(f).unwrap();
                withheld += 1;
            }
        }
        assert!(withheld > 0, "the fixture withholds part of the root's closure");
        let cut = ask(&at(&v3));
        assert!(
            matches!(&cut, Currency::Unavailable(o @ AttemptOutcome::Incomplete(_)) if o.is_terminal()),
            "a withheld closure is `incomplete`, terminal at this origin: {cut:?}"
        );
        assert!(held_names().contains("current"), "and the pointer's catalog was not kept");

        // 4. A reload: the tab's sessions are gone; the held copy and its floor
        // are not. The replay of publish 1 is still behind.
        crate::domain::content_site::session_cache::reset();
        let replay_after_reload = ask(&at(&v1));
        assert!(matches!(&replay_after_reload, Currency::Unchanged), "after a reload an older root is still behind: {replay_after_reload:?}");
        assert!(held_names().contains("current"), "and the replay was not kept after a reload");

        // 3. No root at all, from a publisher this reader has seen signing:
        // in this tab, and (5) after a reload, from the persisted record alone.
        fs::remove_file(v1.join(&publisher).join(crate::domain::content_site::paths::PUBLISHED_ROOT_REL)).unwrap();
        let unsigned = ask(&at(&v1));
        assert!(matches!(&unsigned, Currency::Unavailable(AttemptOutcome::Unheard)), "a withheld root is a silence: {unsigned:?}");
        assert!(held_names().contains("current"), "and the unsigned pointer was not read");
        crate::domain::content_site::session_cache::reset();
        let unsigned_after_reload = ask(&at(&v1));
        assert!(
            matches!(&unsigned_after_reload, Currency::Unavailable(AttemptOutcome::Unheard)),
            "after a reload a withheld root is still a silence: {unsigned_after_reload:?}"
        );
        assert!(held_names().contains("current"), "and the unsigned pointer was not read after a reload");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn emits_asset_blobs_that_fetch_back_through_the_consumer() {
        use crate::domain::content_site::http_poll::fetch_asset;
        let dir = std::env::temp_dir().join("entity-browser-publish-assets-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let site = OwnedSite {
            peer_id: "PEERX".into(),
            site_id: "demo".into(),
            manifest: SiteManifest::new("demo", "Demo", "index", vec![]),
            pages: vec![(
                "index".into(),
                SitePage::markdown("Home", "# H\n\n::embed[Fig]{ref=assets/figures/d.svg}"),
            )],
            assets: vec![(
                "figures/d.svg".into(),
                SiteAsset::inline("image/svg+xml", b"<svg/>".to_vec()),
            )],
            content: Vec::new(),
            theme: None,
        };
        emit_owned_sites(&dir, std::slice::from_ref(&site), "", None).unwrap();

        // The asset pointer + content blob landed at the assets/ leaf.
        assert!(
            dir.join("PEERX/sites/demo/assets/figures/d.svg.bin").exists(),
            "asset .bin pointer missing"
        );

        // And it round-trips through the consumer's asset two-hop.
        let origin = "http://localhost:8092/x";
        let src = FsBinSource { root: dir.clone(), origin: origin.to_string() };
        let ent = block_on(fetch_asset(&src, origin, "PEERX", "demo", "figures/d.svg"))
            .expect("asset two-hop resolves");
        let asset = SiteAsset::from_entity(&ent);
        assert_eq!(asset.media_type, "image/svg+xml");
        assert_eq!(asset.inline_bytes(), Some(&b"<svg/>"[..]));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn emits_pages_list_that_fetches_back_as_the_slug_set() {
        use crate::domain::content_site::http_poll::fetch_pages_list;

        let dir = std::env::temp_dir().join("entity-browser-pages-list-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let manifest = SiteManifest::new("labs", "Labs", "index", vec![NavItem::new("Home", "/index")]);
        let pages = [
            ("index", SitePage::markdown("Home", "# Home")),
            ("guide/intro", SitePage::markdown("Intro", "# Intro")),
            ("guide/advanced/internals", SitePage::markdown("Internals", "# Deep")),
        ];
        emit_site(&dir, "PEERB", "labs", &manifest, &pages, &[], &[], None).unwrap();

        // The static listing exists alongside the manifest, sorted, one per line.
        let listing = fs::read_to_string(dir.join("PEERB/sites/labs/pages.list")).unwrap();
        assert_eq!(listing, "guide/advanced/internals\nguide/intro\nindex\n");

        // And it fetches back through the consumer as exactly the slug set.
        let origin = "http://localhost:8092/x";
        let src = FsBinSource { root: dir.clone(), origin: origin.to_string() };
        let slugs = block_on(fetch_pages_list(&src, origin, "PEERB", "labs")).unwrap();
        assert_eq!(slugs, vec!["guide/advanced/internals", "guide/intro", "index"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn emits_sites_list_that_fetches_back_and_manifests_precache() {
        use crate::domain::content_site::http_poll::{fetch_manifest, fetch_sites_list};

        let dir = std::env::temp_dir().join("entity-browser-sites-list-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Two sites on ONE peer (the multi-site publish case) → one sites.list.
        let sites = vec![
            OwnedSite {
                peer_id: "PEERC".into(),
                site_id: "labs-main".into(),
                manifest: SiteManifest::new("labs-main", "Main", "index", vec![]),
                pages: vec![("index".into(), SitePage::markdown("Home", "# Main"))],
                assets: Vec::new(),
                content: Vec::new(),
                theme: None,
            },
            OwnedSite {
                peer_id: "PEERC".into(),
                site_id: "labs-research".into(),
                manifest: SiteManifest::new("labs-research", "Research", "index", vec![]),
                pages: vec![("index".into(), SitePage::markdown("Home", "# Research"))],
                assets: Vec::new(),
                content: Vec::new(),
                theme: None,
            },
        ];
        emit_owned_sites(&dir, &sites, "", None).unwrap();

        // The per-peer enumeration artifact: sorted site ids, one per line.
        let listing = fs::read_to_string(dir.join("PEERC/sites.list")).unwrap();
        assert_eq!(listing, "labs-main\nlabs-research\n");

        // It fetches back as the site set, and each listed manifest pre-caches
        // (the cache-awareness path: list → fetch manifest → directory shows it).
        let origin = "http://localhost:8092/x";
        let src = FsBinSource { root: dir.clone(), origin: origin.to_string() };
        let ids = block_on(fetch_sites_list(&src, origin, "PEERC")).unwrap();
        assert_eq!(ids, vec!["labs-main", "labs-research"]);
        for id in &ids {
            let m = block_on(fetch_manifest(&src, origin, "PEERC", id)).unwrap();
            assert_eq!(SiteManifest::from_entity(&m).site_id, *id, "manifest round-trips per listed site");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefix_nests_content_data_and_still_resolves() {
        // A non-empty prefix nests EVERY emitted path under `{dir}/{prefix}/…`,
        // and the consumer resolves it when the origin carries the same prefix.
        let dir = std::env::temp_dir().join("entity-browser-publish-owned-bin-prefix-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let site = OwnedSite {
            peer_id: "PEERX".into(),
            site_id: "demo".into(),
            manifest: SiteManifest::new("demo", "Owned Demo", "index", vec![NavItem::new("Home", "/index")]),
            pages: vec![("index".into(), SitePage::markdown("Home", "# Owned\n\nFrom the tree."))],
            assets: Vec::new(),
            content: Vec::new(),
            theme: None,
        };
        emit_owned_sites(&dir, std::slice::from_ref(&site), "hosted-peers/PEERX", None).unwrap();

        // Nothing at the un-prefixed root; everything under the prefix.
        assert!(!dir.join("content").exists(), "content leaked to root");
        assert!(!dir.join("PEERX").exists(), "pointer mirror leaked to root");
        assert!(dir.join("hosted-peers/PEERX/content").is_dir(), "content not nested");
        assert!(
            dir.join("hosted-peers/PEERX/PEERX/sites/demo/manifest.bin").exists(),
            "manifest pointer not nested"
        );

        // The origin carries the prefix → two-hop resolves unchanged.
        let origin = "http://localhost:8092/hosted-peers/PEERX";
        let src = FsBinSource { root: dir.join("hosted-peers/PEERX"), origin: origin.to_string() };
        let loc = Location { peer_id: Some("PEERX".into()), site_id: "demo".into(), page: String::new() };
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("prefixed .bin resolves");
        assert_eq!(rp.manifest.title, "Owned Demo");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn emit_to_disk_then_resolve_through_the_two_hop() {
        // Unique temp dir (no tempfile dep; clean + recreate).
        let dir = std::env::temp_dir().join("entity-browser-content-site-publish-fixture-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let (peer, site) = ("bills-labs-peer", "labs");
        let manifest = SiteManifest::new(
            "labs",
            "Bill's Labs",
            "index",
            vec![NavItem::new("Home", "/index"), NavItem::new("Deep", "/guide/intro")],
        );
        let pages = [
            ("index", SitePage::markdown("Home", "# Bill's Labs\n\nA **remote** site over HTTP-poll.")),
            ("guide/intro", SitePage::markdown("Guide", "# Guide\n\nA nested page.")),
        ];
        emit_site(&dir, peer, site, &manifest, &pages, &[], &[], None).unwrap();

        let origin = "http://localhost:8092/remote-fixture";
        let src = FsBinSource { root: dir.clone(), origin: origin.to_string() };

        // Root (empty page → manifest.root = index).
        let loc = Location { peer_id: Some(peer.into()), site_id: site.into(), page: String::new() };
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("root resolves from disk");
        assert_eq!(rp.manifest.title, "Bill's Labs");
        assert_eq!(rp.location.page, "index");
        assert!(rp.page.body.contains("remote"));

        // A nested page two-hop resolves from the on-disk layout.
        let loc = Location { peer_id: Some(peer.into()), site_id: site.into(), page: "guide/intro".into() };
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("nested page resolves");
        assert_eq!(rp.page.title(), "Guide");

        let _ = fs::remove_dir_all(&dir);
    }
}
