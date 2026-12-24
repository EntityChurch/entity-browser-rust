//! HTTP-poll consumer — the site- and app-specific half.
//!
//! **The mechanism moved to `published-host::http`** (`DESIGN-2026-12-07-g` §13, B-324 slice 4b): the
//! two-hop fetch and verify, `BinSource`, `Freshness`, `PollError`, the size admission. It is
//! re-exported here, so every `http_poll::` path still resolves. What stays is what names a site or
//! an app record (the URL builders and typed fetchers), and the page's `FetchBinSource`.

use entity_entity::Entity;
#[cfg(not(target_arch = "wasm32"))]
use entity_hash::Hash;

pub use entity_sdk_published::http::*;

/// HTTP URL of a site's `manifest.bin` leaf under a published origin —
/// `{origin}/{peer_id}/sites/{site_id}/manifest.bin`. This **mirrors the
/// raw tree path** ([`paths::manifest_path`](super::paths::manifest_path),
/// v0.5: `sites`, not `content/sites`), peer-first — it is what the
/// existing TREE_GET demux serves, NOT the prefix-first §11 URL projection
/// (`paths::static_permalink`, the legacy-web/static surface). Kept here (not in
/// `paths`) because it carries an http origin and appends the `.bin` poll
/// suffix.
pub fn manifest_bin_url(origin: &str, peer_id: &str, site_id: &str) -> String {
    tree_bin_url(origin, peer_id, &format!("sites/{site_id}/manifest"))
}

/// HTTP URL of a site page's `.bin` leaf under a published origin —
/// `{origin}/{peer_id}/sites/{site_id}/pages/{slug}.bin` (tree-path mirror,
/// peer-first; see [`manifest_bin_url`]).
pub fn page_bin_url(origin: &str, peer_id: &str, site_id: &str, slug: &str) -> String {
    tree_bin_url(origin, peer_id, &format!("sites/{site_id}/pages/{slug}"))
}

/// HTTP URL of a site asset's `.bin` leaf under a published origin —
/// `{origin}/{peer_id}/sites/{site_id}/assets/{name}.bin` (tree-path mirror,
/// peer-first; see [`manifest_bin_url`]). `name` is the asset's path under
/// `assets/` (`figures/x.png`), so the leaf is `assets/figures/x.png.bin`.
pub fn asset_bin_url(origin: &str, peer_id: &str, site_id: &str, name: &str) -> String {
    tree_bin_url(origin, peer_id, &format!("sites/{site_id}/assets/{name}"))
}

/// Fetch + decode a site asset entity over `src` (the asset two-hop). Returns
/// the `app/site-asset` entity (media type + bytes); the caller decodes it with
/// [`SiteAsset::from_entity`](crate::base::site_format::SiteAsset::from_entity). Same
/// verified two-hop the manifest/page closure runs.
pub async fn fetch_asset(
    src: &dyn BinSource,
    origin: &str,
    peer_id: &str,
    site_id: &str,
    name: &str,
) -> Result<Entity, PollError> {
    fetch_entity_two_hop(src, origin, &asset_bin_url(origin, peer_id, site_id, name)).await
}

/// HTTP URL of a site's static `pages.list` listing —
/// `{origin}/{peer_id}/sites/{site_id}/pages.list`. A **plain newline-delimited
/// slug list** (NOT a `.bin` entity — a one-hop fetch, no pointer/content
/// indirection), emitted by `publish_writer::write_pages_list`. The remote
/// `.list` floor that lets a CDN-hosted site expose its sidebar + deep pages.
pub fn pages_list_url(origin: &str, peer_id: &str, site_id: &str) -> String {
    format!("{}/{}/sites/{}/pages.list", origin.trim_end_matches('/'), peer_id, site_id)
}

/// Fetch + parse a site's `pages.list` over `src` (one hop). Returns the page
/// slugs (blank lines dropped). A missing/empty listing yields an empty Vec —
/// a site simply exposes no remote sidebar, never an error (the listing is an
/// optional enrichment, not part of the render closure).
pub async fn fetch_pages_list(
    src: &dyn BinSource,
    origin: &str,
    peer_id: &str,
    site_id: &str,
) -> Result<Vec<String>, PollError> {
    // A `.list` enumeration is a mutable tree node at a stable path → fresh.
    let bytes = src.get(pages_list_url(origin, peer_id, site_id), Freshness::Mutable).await?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
}

/// HTTP URL of a peer's static `sites.list` listing —
/// `{origin}/{peer_id}/sites.list`. The PEER-level enumeration artifact (the
/// sibling of each site's `pages.list`): the set of site ids a peer hosts, so a
/// remote consumer can list a peer's sites before visiting any. Emitted by
/// `publish_writer::write_sites_lists`.
pub fn sites_list_url(origin: &str, peer_id: &str) -> String {
    format!("{}/{}/sites.list", origin.trim_end_matches('/'), peer_id)
}

/// Fetch + parse a peer's `sites.list` over `src` (one hop). Returns the site
/// ids (blank lines dropped). A missing listing yields `Err` so the caller can
/// distinguish "peer exposes no enumeration" from "peer hosts zero sites" — the
/// pre-cache treats either as "nothing to pre-cache" (cache-awareness is an
/// optional enrichment, never required for a direct navigate to resolve).
pub async fn fetch_sites_list(
    src: &dyn BinSource,
    origin: &str,
    peer_id: &str,
) -> Result<Vec<String>, PollError> {
    // A `.list` enumeration is a mutable tree node at a stable path → fresh.
    let bytes = src.get(sites_list_url(origin, peer_id), Freshness::Mutable).await?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
}

/// HTTP URL of a peer's app-set catalog `.bin` leaf —
/// `{origin}/{peer_id}/apps/{set}/catalog.bin` (tree-path mirror, peer-first;
/// see [`manifest_bin_url`]). Same two-hop shape as a site manifest.
pub fn app_catalog_bin_url(origin: &str, peer_id: &str, set: &str) -> String {
    format!("{}/{}/apps/{}/catalog.bin", origin.trim_end_matches('/'), peer_id, set)
}

/// HTTP URL of an app-set bundle `.bin` leaf —
/// `{origin}/{peer_id}/apps/{set}/bundles/{id}.bin`. Same two-hop shape as a
/// site asset; the live Games/Apps window fetches this on click-through.
pub fn app_bundle_bin_url(origin: &str, peer_id: &str, set: &str, id: &str) -> String {
    format!("{}/{}/apps/{}/bundles/{}.bin", origin.trim_end_matches('/'), peer_id, set, id)
}

/// HTTP URL of an app's asset-bundle index `.bin` leaf —
/// `{origin}/{peer_id}/apps/{set}/assets/{id}/{bundle}.bin`. The one mutable
/// pointer a bundle has; every file under it is fetched by content hash
/// ([`content_url`]). See `crate::domain::apps::assets`.
pub fn app_asset_index_bin_url(origin: &str, peer_id: &str, set: &str, id: &str, bundle: &str) -> String {
    format!(
        "{}/{}/apps/{}/assets/{}/{}.bin",
        origin.trim_end_matches('/'),
        peer_id,
        set,
        id,
        bundle
    )
}

/// Fetch + decode an app-set catalog entity over `src` (the catalog two-hop).
/// Decode with [`AppCatalog::from_entity`](crate::domain::apps::format::AppCatalog::from_entity).
#[cfg(not(target_arch = "wasm32"))]
pub async fn fetch_app_catalog(
    src: &dyn BinSource,
    origin: &str,
    peer_id: &str,
    set: &str,
) -> Result<Entity, PollError> {
    fetch_entity_two_hop(src, origin, &app_catalog_bin_url(origin, peer_id, set)).await
}

/// Fetch + decode an app-set bundle entity over `src` (the bundle two-hop).
/// Decode with [`AppBundle::from_entity`](crate::domain::apps::format::AppBundle::from_entity).
#[cfg(not(target_arch = "wasm32"))]
pub async fn fetch_app_bundle(
    src: &dyn BinSource,
    origin: &str,
    peer_id: &str,
    set: &str,
    id: &str,
) -> Result<Entity, PollError> {
    fetch_entity_two_hop(src, origin, &app_bundle_bin_url(origin, peer_id, set, id)).await
}

/// Fetch + decode a site's manifest entity over `src` (the manifest two-hop).
/// The lightweight half of cache-awareness: pre-caching just the manifest is
/// enough for the directory to LIST a site; its pages fetch lazily on first
/// visit. Reuses the same verified two-hop the full closure resolve runs.
#[cfg(not(target_arch = "wasm32"))]
pub async fn fetch_manifest(
    src: &dyn BinSource,
    origin: &str,
    peer_id: &str,
    site_id: &str,
) -> Result<Entity, PollError> {
    fetch_entity_two_hop(src, origin, &manifest_bin_url(origin, peer_id, site_id)).await
}

/// The live [`BinSource`] — the browser's `fetch`, an adapter (`DESIGN-2026-12-08-j`: the page's port
/// hands it out, so it sits below the domain).
#[cfg(target_arch = "wasm32")]
pub use crate::adapters::browser::fetch_bin::FetchBinSource;

/// The in-memory published origin every native test drives.
///
/// **One publisher fixture, not one per module.** `foreign_cache`'s tests need
/// exactly this — a tree path whose pointer can be re-published to a new body —
/// and a second copy of it would be a second definition of what "published"
/// means, which is the shape of drift that makes two test suites agree with each
/// other while both drift from the producer.
#[cfg(test)]
pub(crate) mod fixture {
    use super::{content_url, HASH_POINTER_TYPE};
    use entity_entity::Entity;
    use std::collections::HashMap;

    /// An in-memory stand-in for a published static dir: URL → bytes.
    /// Built with the **same** `entity_ecf` encoders the Go `entity-publish`
    /// producer uses (`ecf_for_hash` / `ecf_for_hash_value`), so the bytes
    /// have **cross-impl parity** — this proves the mechanism *and* the
    /// wire shape. (Parity against a real wb-go publish is the live proof.)
    pub(crate) struct PublishedFixture {
        files: HashMap<String, Vec<u8>>,
        pub(crate) origin: String,
    }

    impl PublishedFixture {
        pub(crate) fn new(origin: &str) -> Self {
            Self { files: HashMap::new(), origin: origin.trim_end_matches('/').to_string() }
        }

        pub(crate) fn get(&self, url: &str) -> Option<&[u8]> {
            self.files.get(url).map(Vec::as_slice)
        }

        pub(crate) fn put(&mut self, url: impl Into<String>, bytes: Vec<u8>) {
            self.files.insert(url.into(), bytes);
        }

        /// "Publish" an entity: store its bare hashable body at the
        /// content-addressed URL, and place a `system/hash` `.bin` pointer
        /// at `tree_path`.
        ///
        /// Re-publishing a different entity at the same `tree_path` **moves the
        /// pointer and leaves the old body in place** — which is exactly what a
        /// real content hotfix does (it does not prune), and the reason a stale
        /// cached copy still resolves instead of 404-ing.
        pub(crate) fn publish(&mut self, tree_path: &str, ent: &Entity) {
            let h = ent.content_hash;
            // content body = bare 2-key hashable pre-image (Go EncodeHashable parity).
            self.put(content_url(&self.origin, &h), entity_ecf::ecf_for_hash(&ent.entity_type, &ent.data));
            // .bin = bare 2-key system/hash pointer, data = CBOR bstr of 33 bytes.
            let pointer = entity_ecf::ecf_for_hash_value(
                HASH_POINTER_TYPE,
                &entity_ecf::Value::Bytes(h.to_bytes()),
            );
            let url = format!("{}/{}", self.origin, tree_path.trim_start_matches('/'));
            self.put(url, pointer);
        }
    }

    /// A [`BinSource`] backed by a [`PublishedFixture`] — each URL's bytes as
    /// an immediately-ready future.
    ///
    /// **Lives here, beside the fixture, for the reason the module doc above
    /// gives: one publisher fixture, not one per module.** It was private to
    /// this file's own `tests` until `resolver`'s currency gate needed the same
    /// origin, and a second copy would be a second definition of what a
    /// published origin answers — which is the drift that makes two suites
    /// agree with each other while both drift from the producer.
    pub(crate) struct FixtureBinSource(pub(crate) PublishedFixture);

    impl super::BinSource for FixtureBinSource {
        fn get(
            &self,
            url: String,
            _freshness: super::Freshness,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, super::PollError>>>>
        {
            // **`NotFound`, not `Decode`.** A path a static origin does not
            // carry is a 404 — the one failure an origin *chooses* — and this
            // double used to report it as `Decode(format!("404 {url}"))`: a
            // string that says 404 while the variant says "the bytes were
            // unreadable". Harmless while everything downstream collapsed both
            // into `ManifestMissing`; the moment the decode point started
            // preserving the distinction (map-C2), a test double that lies
            // about which outcome it is producing makes the new behaviour
            // untestable — or, worse, quietly proves the opposite.
            let r = self.0.get(&url).map(<[u8]>::to_vec).ok_or(super::PollError::NotFound(404));
            Box::pin(std::future::ready(r))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use crate::base::site_format::{NavItem, SiteManifest, SitePage};
    use crate::domain::content_site::http_poll::fixture::PublishedFixture;
    use crate::domain::content_site::location::Location;
    use crate::domain::content_site::resolver::{resolve_closure_via, ResolveError};

    /// ⛔ `B-153` M14: **a cross-site fetch has a ceiling.** Over it, a declared
    /// `Content-Length` is refused before the body is read, and a body is refused
    /// before it is copied into wasm; the largest entity a publisher ships (a
    /// ~15 MB app bundle) and the 2 MiB chunk ceiling fit under it.
    #[test]
    fn a_cross_site_fetch_over_the_ceiling_is_refused() {
        let url = "https://example.org/content/abc";
        const { assert!(MAX_FETCH_BYTES >= 15_000_000 + (1 << 20), "a shipped bundle must fit") };
        assert_eq!(admit_declared(url, Some("1048576")), Ok(()));
        assert_eq!(admit_declared(url, Some(&MAX_FETCH_BYTES.to_string())), Ok(()), "exactly the ceiling");
        assert_eq!(admit_declared(url, None), Ok(()), "no header: the body check decides");
        assert_eq!(admit_declared(url, Some("not a number")), Ok(()));
        let err = admit_declared(url, Some(&(MAX_FETCH_BYTES + 1).to_string())).expect_err("declared over");
        assert!(matches!(&err, PollError::Decode(m) if m.contains("over the 32.0 MB") && m.contains(url)), "{err:?}");
        assert!(admit_body(url, 1 << 30).is_err(), "a gigabyte answer is refused before the copy");
        assert_eq!(admit_body(url, 15_000_000), Ok(()));
    }

    /// The exact two-hop the async `HttpPollResolver` will run, driven
    /// synchronously over the fixture (no async, no network): fetch the
    /// `.bin` pointer → crack → fetch content → verify → entity.
    fn two_hop(fx: &PublishedFixture, tree_path: &str) -> Result<Entity, PollError> {
        let bin_url = format!("{}/{}", fx.origin, tree_path.trim_start_matches('/'));
        let bin = fx.get(&bin_url).ok_or_else(|| PollError::Decode("404 .bin".into()))?;
        let h = crack_pointer(bin)?;
        let body = fx
            .get(&content_url(&fx.origin, &h))
            .ok_or_else(|| PollError::Decode("404 content".into()))?;
        verify_and_decode(body, &h)
    }

    /// **The census for [`PollError::is_terminal`]** — every variant, classified,
    /// with the count asserted so a sixth cannot be added and quietly inherit
    /// somebody's default.
    ///
    /// The predicate is what a retry ladder branches on, so the cost of getting
    /// it wrong runs both ways: calling a transient fault terminal turns a CDN
    /// hiccup into a permanently missing app, and calling a withheld artifact
    /// retryable is the ~9 s the Apps window used to spend on an answer that had
    /// already arrived (the design's R3).
    #[test]
    fn only_the_answer_an_origin_chooses_is_terminal() {
        let all = [
            PollError::Decode("truncated".into()),
            PollError::NotAPointer,
            PollError::BadPointer("31 bytes".into()),
            PollError::HashMismatch,
            PollError::NotFound(404),
            PollError::NotFound(410),
        ];
        let terminal: Vec<&PollError> = all.iter().filter(|e| e.is_terminal()).collect();
        assert_eq!(
            terminal.len(),
            2,
            "exactly the two NotFound spellings are terminal; got {terminal:?}"
        );
        assert!(terminal.iter().all(|e| matches!(e, PollError::NotFound(_))));

        // Stated the other way round, because this is the half that costs a user
        // an app rather than a few seconds: a corrupt or truncated body is a
        // transport fault wearing a content fault's name, and must be retried.
        assert!(!PollError::HashMismatch.is_terminal());
        assert!(!PollError::Decode("short read".into()).is_terminal());
    }

    /// DX §20-2 (arch `-08-m` `A-08g-3`): **a read that did not complete did not
    /// arrive.** A short read is *unheard*, never `Decode` (which the report
    /// calls *unreadable*, a fact about the publisher); a missing file is still
    /// the origin's *absent*. Red if `poll_error_for_io` goes back to `Decode`.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_read_that_did_not_complete_is_unheard_never_unreadable() {
        let short = std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "short read");
        assert!(matches!(poll_error_for_io("x.bin", &short), PollError::Unheard(_)));
        let gone = std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        assert!(matches!(poll_error_for_io("x.bin", &gone), PollError::NotFound(404)));
    }

    #[test]
    fn two_hop_resolves_published_manifest_and_page() {
        let origin = "http://localhost:9999";
        let (peer, site) = ("PEERB", "labs");
        let mut fx = PublishedFixture::new(origin);

        let manifest = SiteManifest::new(
            "labs",
            "Bill's Labs",
            "index",
            vec![NavItem::new("Home", "/index"), NavItem::new("Intro", "/intro")],
        );
        let page = SitePage::markdown("Intro", "# Intro\n\nWelcome to **Bill's Labs**.");

        fx.publish(&format!("{peer}/sites/{site}/manifest.bin"), &manifest.to_entity());
        fx.publish(&format!("{peer}/sites/{site}/pages/intro.bin"), &page.to_entity());

        // Manifest reconstitutes through the full two-hop + verify.
        let ent = two_hop(&fx, &format!("{peer}/sites/{site}/manifest.bin"))
            .expect("manifest two-hop resolves");
        assert_eq!(ent.entity_type, "app/site-manifest");
        assert_eq!(
            SiteManifest::from_entity(&ent),
            manifest,
            "reconstituted manifest equals the published one"
        );

        // Page too.
        let ent = two_hop(&fx, &format!("{peer}/sites/{site}/pages/intro.bin"))
            .expect("page two-hop resolves");
        assert_eq!(SitePage::from_entity(&ent), page);
    }

    #[test]
    fn canonical_reencode_matches_original_content_hash() {
        // The verify path canonical-re-encodes the embedded data value; for
        // our string/map/array content that MUST reproduce the producer's
        // hash exactly (no false rejection of valid content).
        let page = SitePage::markdown("Intro", "# Intro\n\nBody with a [link](./about).");
        let ent = page.to_entity();
        let body = entity_ecf::ecf_for_hash(&ent.entity_type, &ent.data);
        let decoded = verify_and_decode(&body, &ent.content_hash).expect("valid content verifies");
        assert_eq!(decoded.content_hash, ent.content_hash, "canonical re-encode preserves the hash");
        assert_eq!(SitePage::from_entity(&decoded), page);
    }

    #[test]
    fn tampered_content_is_rejected_by_hash_gate() {
        let origin = "http://localhost:9999";
        let mut fx = PublishedFixture::new(origin);
        let page = SitePage::markdown("Real", "# Real content");
        fx.publish("p.bin", &page.to_entity());

        // Learn the demanded hash + content URL from the pointer.
        let h = crack_pointer(fx.get(&format!("{origin}/p.bin")).unwrap()).unwrap();

        // A lying origin swaps the content for a different entity.
        let evil = SitePage::markdown("Evil", "# Malicious replacement").to_entity();
        fx.put(content_url(origin, &h), entity_ecf::ecf_for_hash(&evil.entity_type, &evil.data));

        // The hash gate rejects it — the bytes no longer hash to `h`.
        assert!(
            matches!(two_hop(&fx, "p.bin"), Err(PollError::HashMismatch)),
            "tampered content must fail the integrity gate"
        );
    }

    #[test]
    fn content_url_is_sharded_2_4() {
        let h = SitePage::markdown("x", "y").to_entity().content_hash;
        let hex = h.to_hex();
        assert_eq!(
            content_url("http://o/", &h),
            format!("http://o/content/{}/{}/{}", &hex[0..2], &hex[2..4], hex),
            "trailing origin slash trimmed; 2/2 shard prefix"
        );
        assert!(hex.starts_with("00"), "SHA-256 wire hex is 00-prefixed: {hex}");
        assert_eq!(hex.len(), 66, "33-byte wire form → 66 hex chars");
    }

    #[test]
    fn non_pointer_bin_is_rejected() {
        // A `.bin` that is a content body (the non-conformant one-hop) is
        // rejected — we require the system/hash pointer form.
        let ent = SitePage::markdown("x", "y").to_entity();
        let bytes = entity_ecf::ecf_for_hash(&ent.entity_type, &ent.data);
        assert!(matches!(crack_pointer(&bytes), Err(PollError::NotAPointer)));
    }

    #[test]
    fn garbage_bin_is_a_decode_error() {
        assert!(matches!(crack_pointer(&[0xff, 0x00, 0x13]), Err(PollError::Decode(_))));
    }

    // ===================================================================
    // Async closure orchestration — the path `HttpPollResolver` will run
    // inside `spawn_local`, here driven by a fixture BinSource + a minimal
    // native block_on (fixture futures are always Ready, so this never
    // truly pends).
    // ===================================================================

    use super::fixture::FixtureBinSource;

    /// Poll a future to completion on the current thread with a no-op
    /// waker. Sufficient because every fixture await is already Ready.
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

    #[test]
    fn async_closure_resolves_remote_site_root() {
        let origin = "http://labs.example";
        let (peer, site) = ("PEERB", "labs");
        let mut fx = PublishedFixture::new(origin);

        let manifest = SiteManifest::new(
            "labs",
            "Bill's Labs",
            "index",
            vec![NavItem::new("Home", "/index"), NavItem::new("About", "/about")],
        );
        fx.publish(&format!("{peer}/sites/{site}/manifest.bin"), &manifest.to_entity());
        fx.publish(
            &format!("{peer}/sites/{site}/pages/index.bin"),
            &SitePage::markdown("Home", "# Welcome to the Labs").to_entity(),
        );

        let src = FixtureBinSource(fx);
        // Empty page → the resolver reads the manifest's params.root (index).
        let loc = Location { peer_id: Some(peer.into()), site_id: site.into(), page: String::new() };
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("remote root resolves");

        assert_eq!(rp.location.peer_id.as_deref(), Some("PEERB"));
        assert_eq!(rp.location.page, "index", "root page came from manifest params.root");
        assert_eq!(rp.manifest.title, "Bill's Labs");
        assert_eq!(rp.page.title(), "Home");
        assert!(rp.page.body.contains("Welcome"));
    }

    /// **The decode point keeps the fact the origin gave it — map-C2.**
    ///
    /// An origin that *answers* 404 has told us something: its tree is intact
    /// and does not carry this site. An origin that says nothing has told us
    /// nothing. This used to be `map_err(|_| ManifestMissing)`, and every
    /// surface downstream then said "the source is unreachable" for both —
    /// which is false in the first case and is what a returning visitor to a
    /// withdrawn site was shown (cell #17).
    #[test]
    fn an_origin_that_answered_404_is_a_withdrawal_not_an_outage() {
        let origin = "http://empty.example";
        let src = FixtureBinSource(PublishedFixture::new(origin));
        let loc = Location { peer_id: Some("P".into()), site_id: "ghost".into(), page: String::new() };
        assert_eq!(
            block_on(resolve_closure_via(&src, origin, &loc)),
            Err(ResolveError::SiteWithdrawn),
            "the fixture ANSWERS 404 — that is the publisher's own statement about its tree"
        );
    }

    /// **N — and this is the direction to guard.** Relabelling every miss as a
    /// withdrawal would be worse than the bug it replaces: it turns a transient
    /// outage into a claim that the publisher deleted something.
    #[test]
    fn an_origin_that_said_nothing_is_never_a_withdrawal() {
        /// Every request fails the way a browser reports a refused or dropped
        /// connection (`fetch_bytes` maps a rejected `fetch()` to `Unheard`) —
        /// not a variant invented for the test.
        struct DeadOrigin;
        impl BinSource for DeadOrigin {
            fn get(
                &self,
                _url: String,
                _freshness: Freshness,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, PollError>>>>
            {
                Box::pin(std::future::ready(Err(PollError::Unheard(
                    "fetch failed: origin is offline".into(),
                ))))
            }
        }
        let loc = Location { peer_id: Some("P".into()), site_id: "labs".into(), page: String::new() };
        assert_eq!(
            block_on(resolve_closure_via(&DeadOrigin, "http://down.example", &loc)),
            Err(ResolveError::OriginUnreachable),
            "we heard nothing — we do not know what that publisher carries"
        );
    }

    #[test]
    fn async_closure_fetches_the_pages_embed_assets() {
        use crate::base::site_format::SiteAsset;
        let origin = "http://labs.example";
        let (peer, site) = ("PEERB", "labs");
        let mut fx = PublishedFixture::new(origin);
        fx.publish(
            &format!("{peer}/sites/{site}/manifest.bin"),
            &SiteManifest::new("labs", "Labs", "index", vec![]).to_entity(),
        );
        // The page body uses the canonical embed form (as ingest stores it).
        fx.publish(
            &format!("{peer}/sites/{site}/pages/index.bin"),
            &SitePage::markdown("Home", "# Home\n\n::embed[A figure]{ref=assets/figures/x.svg}")
                .to_entity(),
        );
        // …and its asset, at the assets/ leaf.
        fx.publish(
            &format!("{peer}/sites/{site}/assets/figures/x.svg.bin"),
            &SiteAsset::inline("image/svg+xml", b"<svg/>".to_vec()).to_entity(),
        );

        let src = FixtureBinSource(fx);
        let loc = Location { peer_id: Some(peer.into()), site_id: site.into(), page: String::new() };
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("resolves with closure");

        assert_eq!(rp.assets.len(), 1, "the page's one embed asset was fetched");
        assert_eq!(rp.assets[0].0, "figures/x.svg", "asset name = ref minus the assets/ prefix");
        assert_eq!(rp.assets[0].1.media_type, "image/svg+xml");
        assert_eq!(rp.assets[0].1.inline_bytes(), Some(&b"<svg/>"[..]));
    }

    /// ⭐ meta `-23-l` MB-23l-2: **a picture a page only LINKS is fetched from the origin with the page**, so
    /// the zoom viewer has it on a domain the reader reaches over HTTP. The fixture holds nothing locally: every
    /// byte comes through the origin's `.bin` routes. Falsify: drop `linked_picture_refs` from the walk ⇒
    /// one asset (the thumbnail), RED — what shipped in 0.12.0's `c48c2c65`, measured live by meta.
    #[test]
    fn a_picture_the_page_links_is_fetched_with_it_over_http() {
        use crate::base::site_format::SiteAsset;
        let origin = "http://gallery.example";
        let (peer, site) = ("PEERG", "gallery");
        let mut fx = PublishedFixture::new(origin);
        fx.publish(
            &format!("{peer}/sites/{site}/manifest.bin"),
            &SiteManifest::new("gallery", "Gallery", "index", vec![]).to_entity(),
        );
        fx.publish(
            &format!("{peer}/sites/{site}/pages/index.bin"),
            &SitePage::markdown(
                "Six looks",
                "[::embed[Terminal]{ref=assets/figures/t.png}](assets/figures/full.png) · [a page](other)",
            )
            .to_entity(),
        );
        for name in ["t.png", "full.png"] {
            fx.publish(
                &format!("{peer}/sites/{site}/assets/figures/{name}.bin"),
                &SiteAsset::inline("image/png", name.as_bytes().to_vec()).to_entity(),
            );
        }
        let src = FixtureBinSource(fx);
        let loc = Location { peer_id: Some(peer.into()), site_id: site.into(), page: String::new() };
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("resolves");
        let mut names: Vec<&str> = rp.assets.iter().map(|(n, _)| n.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["figures/full.png", "figures/t.png"], "the linked picture came with the page");
    }

    #[test]
    fn async_closure_missing_embed_asset_is_skipped_not_fatal() {
        let origin = "http://labs.example";
        let (peer, site) = ("PEERB", "labs");
        let mut fx = PublishedFixture::new(origin);
        fx.publish(
            &format!("{peer}/sites/{site}/manifest.bin"),
            &SiteManifest::new("labs", "Labs", "index", vec![]).to_entity(),
        );
        // Page references an asset that is NOT published.
        fx.publish(
            &format!("{peer}/sites/{site}/pages/index.bin"),
            &SitePage::markdown("Home", "::embed[Gone]{ref=assets/missing.png}").to_entity(),
        );

        let src = FixtureBinSource(fx);
        let loc = Location { peer_id: Some(peer.into()), site_id: site.into(), page: String::new() };
        // The page still resolves; the missing asset is simply absent (the image
        // degrades to its alt text), never a resolve failure.
        let rp = block_on(resolve_closure_via(&src, origin, &loc)).expect("page resolves anyway");
        assert!(rp.assets.is_empty(), "missing asset skipped, not fatal");
        assert!(rp.page.body.contains("::embed"), "page body intact");
    }

    #[test]
    fn async_closure_missing_page_is_page_error() {
        let origin = "http://labs.example";
        let (peer, site) = ("PEERB", "labs");
        let mut fx = PublishedFixture::new(origin);
        // Manifest present, but the requested page is not published.
        fx.publish(
            &format!("{peer}/sites/{site}/manifest.bin"),
            &SiteManifest::new("labs", "Labs", "index", vec![]).to_entity(),
        );
        let src = FixtureBinSource(fx);
        let loc = Location { peer_id: Some(peer.into()), site_id: site.into(), page: "ghost".into() };
        assert_eq!(
            block_on(resolve_closure_via(&src, origin, &loc)),
            Err(ResolveError::PageMissing)
        );
    }
}
