//! [A] The subgraph reader — read a real site off the **live tree**.
//!
//! The emitters ([`super::static_export`] `.html`, [`super::publish_writer`]
//! `.bin`) render from an in-memory site model. This module produces that
//! model from a peer's actual tree, so "publish" exports your *real* state,
//! not a hand-built fixture. It is the single source the emitters share —
//! one read, N projections (the publish-pipeline map §3, workstream [A]).
//!
//! **Recursive, not lazy.** Browsing uses [`super::discovery`]'s one-level
//! `.list` to avoid materializing a huge tree. Publishing is the opposite:
//! we want *every* page, including nested sections (`guide/advanced/
//! internals`), so we scan the whole `pages/` prefix in one pass. The slug
//! is the full path after the prefix — nested paths come through whole.
//!
//! Arm-aware via [`Peers`] accessors (Direct reads the store index; Worker
//! reads the cache mirror, fed only for subscribed prefixes — a publish that
//! wants a not-yet-observed site must subscribe first, same caveat as
//! discovery). Reads are L0/sync; no dispatch, no network. Cross-peer reads
//! (fetch a *remote* peer's site to republish) are the deferred HTTP-poll
//! job — this reads the **bound peer's own** sites.

// The reader is arm-neutral, and its only consumers are the native export and publish paths.
#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeSet;

use crate::base::site_format::{SiteAsset, SiteManifest, SitePage, SITE_ASSET_TYPE, SITE_PAGE_TYPE};
use super::paths;
use entity_sdk_port::port::HostPeer;
use crate::adapters::entity::port_write::PortWrite;

/// A whole site read off the tree — owned (vs the borrowing
/// [`super::static_export::ExportSite`] the emitter consumes), because the
/// data comes from decoding entities, not from `'static` literals. Pages are
/// `(slug, page)` with the **full** slug (`guide/advanced/internals`),
/// sorted for deterministic, byte-stable export output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedSite {
    pub peer_id: String,
    pub site_id: String,
    pub manifest: SiteManifest,
    pub pages: Vec<(String, SitePage)>,
    /// The site's embedded assets — `(name, asset)` where `name` is the path
    /// under `assets/` (`figures/x.png`). These are the closure an embed `ref`
    /// pulls in; carried so publish/cache emit the bytes alongside the pages.
    ///
    /// **An asset here may hold no bytes.** Above EMBED §3's 16 KiB ceiling it
    /// carries a `pointer` and its bytes live in [`Self::content`].
    pub assets: Vec<(String, SiteAsset)>,
    /// The `system/content` blob + chunk entities every pointer asset above
    /// resolves through, deduped by hash.
    ///
    /// **This is what makes an `OwnedSite` self-contained**, and that is the
    /// point: the two consumers want different halves of the same fact — the
    /// projector needs the *entities* to emit beside the asset, the static
    /// exporter needs the *bytes* to write to disk — and neither should have
    /// to be handed a store to get them. It is not a second copy of anything;
    /// a pointer asset's bytes exist here and nowhere else in this struct.
    pub content: Vec<entity_entity::Entity>,
    /// The `app/theme` record the manifest names (`APP-CONVENTION-THEME` §6.2), as the publisher's
    /// entity — the site's look travels with the site.
    pub theme: Option<entity_entity::Entity>,
}

/// Read one site (manifest + every page) off `peer_id`'s tree. Returns
/// `None` when there is no manifest at the site's manifest path — i.e. the
/// site doesn't exist (or isn't local/observed yet). A site with a manifest
/// but no pages reads back as `Some` with an empty `pages` (a valid, if
/// empty, site — the caller decides whether that's worth exporting).
pub fn read_site(port: &dyn HostPeer, site_id: &str) -> Option<OwnedSite> {
    let peer_id = &port.peer_id();
    let manifest = port.read(&paths::manifest_path(peer_id, site_id)).entity()
        .map(|e| SiteManifest::from_entity(&e))?;

    // One full scan of the pages prefix → every page slug (nested included).
    // tree_listing yields concrete entity paths; the slug is the remainder
    // after the prefix. Dedup + sort via a BTreeSet for stable output.
    let prefix = paths::pages_prefix(peer_id, site_id);
    let mut slugs: BTreeSet<String> = BTreeSet::new();
    for entry in port.list(&prefix) {
        if let Some(rest) = entry.path.strip_prefix(&prefix) {
            let slug = rest.trim_start_matches('/');
            if !slug.is_empty() {
                slugs.insert(slug.to_string());
            }
        }
    }

    let mut pages = Vec::with_capacity(slugs.len());
    for slug in slugs {
        // Confirm the entity is actually a page (the prefix scan could in
        // principle surface a non-page entity placed under pages/); skip
        // anything that isn't, so export never emits a mis-typed body.
        if let Some(e) = port.read(&paths::page_path(peer_id, site_id, &slug)).entity() {
            if e.entity_type == SITE_PAGE_TYPE {
                pages.push((slug, SitePage::from_entity(&e)));
            }
        }
    }

    // The asset subgraph — `assets/{name}` entities (content-addressed bytes).
    // Same full-prefix scan as pages; the name is the remainder after the
    // prefix (`figures/x.png`). An embed `ref` resolves against this set.
    let aprefix = paths::assets_prefix(peer_id, site_id);
    let mut anames: BTreeSet<String> = BTreeSet::new();
    for entry in port.list(&aprefix) {
        if let Some(rest) = entry.path.strip_prefix(&aprefix) {
            let name = rest.trim_start_matches('/');
            if !name.is_empty() {
                anames.insert(name.to_string());
            }
        }
    }
    let mut assets = Vec::with_capacity(anames.len());
    for name in anames {
        if let Some(e) = port.read(&paths::asset_path(peer_id, site_id, &name)).entity() {
            if e.entity_type == SITE_ASSET_TYPE {
                assets.push((name, SiteAsset::from_entity(&e)));
            }
        }
    }

    // The pointer assets' blob closures, gathered from the peer's content
    // store so the site travels whole. A pointer we cannot resolve is
    // **skipped, not fatal**: the asset entity is still published (a consumer
    // on a different origin may hold the blob), and refusing the whole site
    // because one figure's closure is missing would turn a missing image into
    // a missing site — the same direction D24 refuses for a cache.
    let mut content: Vec<entity_entity::Entity> = Vec::new();
    let mut seen = BTreeSet::new();
    let legacy: Vec<&str> =
        assets.iter().filter(|(_, a)| a.from_legacy_encoding).map(|(n, _)| n.as_str()).collect();
    if !legacy.is_empty() {
        // One line for the whole site rather than one per asset: a papers
        // site has hundreds, and a report nobody can read is not a report.
        tracing::info!(
            site = %site_id,
            count = legacy.len(),
            first = %legacy[0],
            "site assets are in the RETIRED pre-A-27 encoding — republishing this site \
             re-emits them in the declared shape"
        );
    }
    for (name, asset) in &assets {
        let Some(blob) = asset.pointer() else { continue };
        match crate::adapters::storage::asset_store::blob_closure_via(&blob, |h| port.content_by_hash(h)) {
            Ok(entities) => {
                for e in entities {
                    if seen.insert(e.content_hash) {
                        content.push(e);
                    }
                }
            }
            Err(why) => tracing::warn!(
                site = %site_id,
                asset = %name,
                blob = %blob.to_hex(),
                %why,
                "site asset pointer could not be resolved from the local content store"
            ),
        }
    }

    let theme = entity_sdk_site::web::theme_path(&manifest, &paths::site_prefix(peer_id, site_id))
        .and_then(|p| port.read(&p).entity())
        .filter(|e| e.entity_type == entity_sdk_site::theme::THEME_TYPE);
    Some(OwnedSite {
        peer_id: peer_id.to_string(),
        site_id: site_id.to_string(),
        manifest,
        pages,
        assets,
        content,
        theme,
    })
}

/// Read **every** site under `peer_id` — the publish-all sweep. Discovers
/// site ids via the same `.list` primitive the site picker uses
/// ([`super::discovery::list_sites`]), then reads each. Sites that fail to
/// read (no manifest) are dropped. Order follows `list_sites` (sorted).
pub fn read_all_sites(port: &dyn HostPeer) -> Vec<OwnedSite> {
    super::discovery::list_sites(port)
        .into_iter()
        .filter_map(|site_id| read_site(port, &site_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;
    use crate::base::site_format::NavItem;
    use crate::shell::views::content_site::{ensure_demo_site, DEMO_SITE_ID};

    /// The bundled deep demo site, seeded into a real tree, must read back
    /// whole: the manifest, every flat page, AND the nested guide pages
    /// (`guide/intro`, `guide/install`, `guide/advanced/internals`). This is
    /// the recursive property the lazy `.list` browse path deliberately
    /// doesn't have — publishing needs the full closure.
    #[test]
    fn reads_bundled_demo_site_with_nested_pages_off_the_tree() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        ensure_demo_site(&peers.folder_peer(&pid));

        let site = read_site(&peers.folder_peer(&pid), DEMO_SITE_ID).expect("demo site reads");
        assert_eq!(site.manifest.title, "Entity Demo Site");
        assert_eq!(site.site_id, DEMO_SITE_ID);

        let slugs: Vec<&str> = site.pages.iter().map(|(s, _)| s.as_str()).collect();
        // Flat pages.
        assert!(slugs.contains(&"index"), "pages: {slugs:?}");
        assert!(slugs.contains(&"about"));
        assert!(slugs.contains(&"theory"));
        // Nested section pages — the recursive read (NOT one-level lazy).
        assert!(slugs.contains(&"guide/intro"), "nested guide page missing: {slugs:?}");
        assert!(slugs.contains(&"guide/install"));
        assert!(
            slugs.contains(&"guide/advanced/internals"),
            "3-level-deep page missing: {slugs:?}"
        );

        // Bodies actually decoded (not empty husks).
        let index = site.pages.iter().find(|(s, _)| s == "index").unwrap();
        assert!(index.1.body.contains("Welcome to the Entity Demo Site"));
    }

    #[test]
    fn missing_site_reads_none() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        assert!(read_site(&peers.folder_peer(&pid), "ghost").is_none());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn read_all_sweeps_every_site_under_a_peer() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let ctx = peers.test_seed_ctx(&pid);

        // Two sites on one peer, seeded via real L0 writes.
        ensure_demo_site(&peers.folder_peer(&pid));
        let info = SiteManifest::new(
            "entity-info",
            "Entity Info",
            "index",
            vec![NavItem::new("Overview", "/index")],
        );
        ctx.store()
            .put_async(&paths::manifest_path(&pid, "entity-info"), info.to_entity())
            .await
            .expect("seed the manifest");
        ctx.store()
            .put_async(
                &paths::page_path(&pid, "entity-info", "index"),
                SitePage::markdown("Overview", "# Info\n\nBack to [Demo](site:demo/index).").to_entity(),
            )
            .await
            .expect("seed the page");

        let mut sites = read_all_sites(&peers.folder_peer(&pid));
        sites.sort_by(|a, b| a.site_id.cmp(&b.site_id));
        let ids: Vec<&str> = sites.iter().map(|s| s.site_id.as_str()).collect();
        assert!(ids.contains(&DEMO_SITE_ID), "swept site ids: {ids:?}");
        assert!(ids.contains(&"entity-info"), "swept site ids: {ids:?}");

        // The second site's single page came through with its cross-link body.
        let info_site = sites.iter().find(|s| s.site_id == "entity-info").unwrap();
        assert_eq!(info_site.pages.len(), 1);
        assert!(info_site.pages[0].1.body.contains("site:demo/index"));
    }
}
