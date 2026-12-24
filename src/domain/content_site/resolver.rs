//! The content resolver seam — format ⊥ transport.
//!
//! A [`ContentResolver`] turns a [`Location`] into a [`ResolvedPage`].
//! The model calls it on navigate; the renderer only ever reads the
//! resolved result (cached). This is the seam that lets transports swap
//! underneath without touching the renderer:
//!
//! - [`LocalTreeResolver`] (P0) reads the peer's own tree synchronously
//!   and returns [`ResolveOutcome::Ready`].
//! - A future cross-peer / HTTP-poll resolver kicks off an async fetch
//!   internally (cloning handles + `spawn_local`, the same way
//!   `Peers::put_and_wait` builds a `'static` future), writes the
//!   result into the shared site cache on completion, fires a repaint,
//!   and returns [`ResolveOutcome::Pending`]. The model treats the
//!   cache as the source of truth either way.
//!
//! Returning `Ready`/`Pending` (rather than a boxed future) matches
//! this codebase's idiom: a sync render loop reading a cache that
//! background work fills — exactly the Knowledge Base shape.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use entity_entity::Entity;
use entity_hash::Hash;

use super::discovery::ChildEntry;
use super::http_poll::{
    fetch_asset, fetch_content, fetch_entity_two_hop, fetch_pages_list, manifest_bin_url, page_bin_url, BinSource,
    PollError,
};
use crate::base::site_format::{SiteManifest, SitePage};
use super::location::Location;
use super::paths;
use crate::base::obtained::Obtained;
use crate::adapters::entity::peers::Peers;
use crate::base::ids::RepaintFn;
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// A fully-resolved page ready to render: the page itself plus the
/// site manifest (for nav/chrome) and the concrete location reached.
///
/// ⭐ **The three decoded values are [`Obtained`], not bare structs, and that is
/// load-bearing for the cache write-through.** Each derefs to the value a
/// renderer wants and additionally carries the publisher's own entity when the
/// value came over the wire, so [`MultiResolver::persist_to_cache`] can store
/// *their* bytes rather than our re-encoding of the fields we happen to model.
/// See [`crate::base::obtained`] for what the re-encode was measured to cost — the
/// short version is that it moves the entity's address, and the address is what
/// D24's currency check compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPage {
    /// The concrete location reached (root resolved to a page slug).
    pub location: Location,
    pub manifest: Obtained<SiteManifest>,
    pub page: Obtained<SitePage>,
    /// The page's embed assets `(name, asset)` — the closure the HTTP arm
    /// fetched alongside the page so they can be written through to MY store
    /// (where [`crate::shell::dom::content_site::make_asset_resolver`] finds them).
    /// **Empty for local/cached resolves**: those assets already live in the
    /// store (ingest / a prior write-through), so the renderer reads them
    /// directly — only the remote HTTP arm carries bytes here. Excluded from
    /// nothing (it's part of `Eq`), but it's transient: written through once
    /// then the durable store is the source of truth.
    pub assets: Vec<(String, Obtained<crate::base::site_format::SiteAsset>)>,
    /// The `system/content` blob + chunk entities behind any **pointer**
    /// asset in [`Self::assets`], fetched over the same origin.
    ///
    /// **Fetched here because this is the only arm that can.** Resolving a
    /// pointer is a hash-addressed GET per closure member, and the renderer's
    /// asset resolver is a synchronous closure inside a render pass — it
    /// cannot await, so a pointer that has not been fetched by the time the
    /// page renders is a figure that does not appear. Same write-through
    /// contract as `assets`: land them in MY store once, then the durable
    /// store answers.
    pub content: Vec<entity_entity::Entity>,
    /// The site's look (`APP-CONVENTION-THEME` §6.2), read from the same source as the page.
    pub look: SiteLook,
}

/// A site's `app/theme` record (the publisher's entity) and its first `text/css` sheet, compiled for
/// the page document (`entity_sdk_site::web`). Both `None` for a site that names no theme.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteLook {
    pub theme: Option<Entity>,
    pub sheet: Option<String>,
}

impl SiteLook {
    /// Read through `read` (an entity at a full tree path) under `pid`'s copy of the site; a sheet held as
    /// a pointer resolves through `content` (a content entity by hash).
    fn via(
        manifest: &SiteManifest,
        pid: &str,
        site: &str,
        read: &dyn Fn(&str) -> Option<Entity>,
        content: &dyn Fn(&Hash) -> Option<Entity>,
    ) -> Self {
        let prefix = paths::site_prefix(pid, site);
        let read_inline = |p: &str| with_pointer_bytes(read(p)?, content);
        let Some(look) = entity_sdk_site::web::site_look(manifest, &prefix, &read_inline) else { return Self::default() };
        let theme = entity_sdk_site::web::theme_path(manifest, &prefix).and_then(|p| read(&p));
        Self { theme, sheet: look.sheet }
    }
}

/// A site asset held as a **pointer**, handed to `site_look` as the same asset inline — the bytes reassembled
/// from `content` — and every other entity as it is. `site_look` compiles a sheet only from inline bytes, and a
/// sheet over 16 KiB is a pointer (content-site §4): papers' are ~26 KB, so without this every themed site drew
/// its values and lost its sheet (meta `-21-o` BR-21o-1, `B-436`). For the compile only: what is cached stays the
/// publisher's entity. A pointer whose closure is not held stays a pointer, and `site_look` reports it wanted.
fn with_pointer_bytes(entity: Entity, content: &dyn Fn(&Hash) -> Option<Entity>) -> Option<Entity> {
    use crate::base::site_format::{AssetPayload, SiteAsset, SITE_ASSET_TYPE};
    if entity.entity_type != SITE_ASSET_TYPE {
        return Some(entity);
    }
    let asset = SiteAsset::from_entity(&entity);
    if !matches!(asset.payload, AssetPayload::Pointer(_)) {
        return Some(entity);
    }
    match crate::adapters::storage::asset_store::resolve(&asset, content) {
        Ok(bytes) => Some(SiteAsset::inline(asset.media_type, bytes).to_entity()),
        Err(_) => Some(entity),
    }
}

/// Why a resolve failed.
///
/// **Three of these used to be one.** `ManifestMissing` was returned whether the
/// origin had *answered* "that is not here", or had not answered at all, or had
/// never been asked because the manifest simply was not in our tree — and every
/// surface downstream therefore said the same sentence for all three. Measured
/// (`a_pulled_demo_site_is_reported_not_blank`, brick-matrix cell #17): a
/// returning visitor to a site its publisher had **withdrawn** was told *"This
/// site's source is unreachable"*, which is false — the source answered
/// perfectly and no longer carries the site — and a first-time visitor was told
/// to *"open it there, or find it in the Registry Browser"* about **this
/// deployment's own publisher, on the origin they were already looking at**.
///
/// The fact was never missing: [`PollError::NotFound`](super::http_poll::PollError::NotFound)
/// carries it, its own doc comment says *"collapsing the two is how 'withheld'
/// and 'unreachable' arrive as the same value"*, and `resolve_closure_via` then
/// discarded it with `map_err(|_| ManifestMissing)`. Same shape as D24's: a
/// mechanism that was already right, bypassed one layer up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveError {
    /// No manifest entity at the site's manifest path, **and nobody was asked**
    /// — the local-tree and durable-cache arms. Says nothing about any origin.
    ManifestMissing,
    /// **The origin answered, and it does not carry this site.** A 404/410 on
    /// the manifest pointer: the publisher's tree is intact and this site is not
    /// in it. A *fact about the publisher*, not about the network — which is
    /// what makes "the source is unreachable" the wrong sentence for it.
    SiteWithdrawn,
    /// **We asked an origin and heard nothing usable** — a network failure, a
    /// 5xx, a decode failure, a truncated pointer. A fact about the network, and
    /// never evidence about what the publisher does or does not carry.
    /// Distinct from [`Unreachable`](Self::Unreachable), which is *no origin to
    /// ask in the first place*.
    OriginUnreachable,
    /// No page entity at the requested (or root) page path.
    PageMissing,
    /// The Location names a remote peer with **no resolvable route** — no
    /// origin is registered for it and it isn't in the local tree — and the
    /// grace window for a route to appear has elapsed. Reported instead of
    /// spinning on `loading` forever, so an unknown/unreachable peer is an
    /// honest, bounded error (the predictability fix). Distinct from a
    /// *registered* origin that fails to fetch (that path errors via the
    /// HTTP-poll failure backoff).
    Unreachable,
    /// ⛔ **The page is held in this browser and its body could not be read**
    /// (`B-153` M9) — a fact about this device's storage, never about the
    /// publisher or the network. It was an endless `Pending`.
    PageUnreadable,
}

/// The result of beginning a resolve.
///
/// `Ready` is a large variant (a whole `ResolvedPage` — manifest + page,
/// each with their string-keyed maps) next to an empty `Pending`. We
/// intentionally do **not** box it: this enum is a **transient
/// per-navigation return** — built once when the user navigates,
/// immediately matched, and dropped. It is never stored in bulk, so the
/// variant-size optimization clippy suggests would only add a heap
/// allocation on the resolve path for no benefit.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum ResolveOutcome {
    /// Resolved synchronously (local transport).
    Ready(Result<ResolvedPage, ResolveError>),
    /// An async transport began a fetch; the cache will be filled and a
    /// repaint fired when it completes.
    Pending,
}

/// The transport seam. Implementors fetch a page for a location.
pub trait ContentResolver {
    /// Begin resolving `loc`. See [`ResolveOutcome`].
    fn resolve_page(&self, peers: &Peers, loc: &Location) -> ResolveOutcome;

    /// List the immediate children of `loc`'s site under the page-prefix
    /// `under` (`""` = page root, `"guide/"` = the Guide section),
    /// body-free — for the sidebar + section-index listings. Default:
    /// empty; the local resolver overrides with a tree scan, and the
    /// HTTP-poll arm with the fetched `pages.list` (`children_from_slugs`).
    fn list_children(&self, _peers: &Peers, _loc: &Location, _under: &str) -> Vec<ChildEntry> {
        Vec::new()
    }

    /// The site manifest for `loc` if it is durably available **without** the
    /// page — for the O3 manifest-pinned shell (render the chrome when a
    /// page is ephemeral + offline). Default `None` (no shell); the
    /// [`MultiResolver`] overrides it to read from the durable cache.
    ///
    /// **With the site's look, from the same store**, so the shell drawn while a page loads is in the site's
    /// theme: without it every click on a themed foreign site flashed our default look until the page arrived
    /// (the operator's 12-22 walk).
    fn manifest_only(&self, _peers: &Peers, _loc: &Location) -> Option<(Obtained<SiteManifest>, SiteLook)> {
        None
    }
}

/// Resolves pages from the bound peer's own tree (sync L0 reads).
pub struct LocalTreeResolver;

impl ContentResolver for LocalTreeResolver {
    fn resolve_page(&self, peers: &Peers, loc: &Location) -> ResolveOutcome {
        ResolveOutcome::Ready(resolve_local(peers, loc))
    }

    fn list_children(&self, peers: &Peers, loc: &Location, under: &str) -> Vec<ChildEntry> {
        let pid: &str = loc.peer_id.as_deref().unwrap_or_else(|| peers.primary_peer_id());
        super::discovery::list_child_pages(peers, pid, &loc.site_id, under)
    }
}

/// How a resolver reads a PAGE entity: `(peer, path) -> entity`. The local
/// resolver reads synchronously; [`MultiResolver`] reads through
/// `entity_for_render`, because a page over the large-body line is on disk
/// (`B-153`) and a synchronous read of it answered `PageMissing` — or, for a
/// page with children, a generated section index in the real page's place.
type PageRead<'a> = &'a dyn Fn(&str, &str) -> Option<Entity>;

fn resolve_local(peers: &Peers, loc: &Location) -> Result<ResolvedPage, ResolveError> {
    resolve_local_via(peers, loc, &|pid, path| peers.get_entity(pid, path))
}

fn resolve_local_via(peers: &Peers, loc: &Location, read_page: PageRead<'_>) -> Result<ResolvedPage, ResolveError> {
    let pid: &str = loc.peer_id.as_deref().unwrap_or_else(|| peers.primary_peer_id());

    // `decoded_from`, not `authored`: these entities came out of a store, and a
    // store holds foreign trees as well as ours (the write-through lands a
    // publisher's site at their own path). Keeping the bytes costs a clone and
    // means a value read here can be written back anywhere without becoming our
    // re-encoding of it.
    let manifest = peers
        .get_entity(pid, &paths::manifest_path(pid, &loc.site_id))
        .map(|e| Obtained::decoded_from(e, SiteManifest::from_entity))
        .ok_or(ResolveError::ManifestMissing)?;

    // Empty page → the manifest's declared root page (params.root).
    let page_slug = if loc.page.is_empty() {
        manifest.root().to_string()
    } else {
        loc.page.clone()
    };

    let page = match read_page(pid, &paths::page_path(pid, &loc.site_id, &page_slug)) {
        Some(e) => Obtained::decoded_from(e, SitePage::from_entity),
        None => {
            // No page entity here. If the path is a *section* (has child
            // pages), render a generated section-index listing them instead
            // of a not-found error — so an intermediate path (e.g. `guide`,
            // reached from a breadcrumb or sidebar) is a real destination.
            // Flows through the normal page path, so it gets the site's nav
            // + breadcrumbs + sidebar for free, and its links rewrite like
            // any markdown.
            let children =
                super::discovery::list_child_pages(peers, pid, &loc.site_id, &format!("{page_slug}/"));
            if children.is_empty() {
                return Err(ResolveError::PageMissing);
            }
            // **Ours.** No publisher wrote this page — we synthesize it from the
            // child listing — so there are no author bytes to preserve and our
            // encoding is the canonical one for it. `authored` says that; it is
            // not a fallback for bytes we lost.
            Obtained::authored(section_index_page(&page_slug, &children))
        }
    };

    Ok(ResolvedPage {
        location: Location {
            peer_id: Some(pid.to_string()),
            site_id: loc.site_id.clone(),
            page: page_slug,
        },
        look: SiteLook::via(&manifest, pid, &loc.site_id, &|p| peers.get_entity(pid, p), &|h| peers.content_by_hash(pid, h)),
        manifest,
        page,
        assets: Vec::new(), // local: assets already in the store (ingest)
        content: Vec::new(), // ditto for their blob closures
    })
}

/// Build a synthetic "section index" page: a heading + a markdown list of
/// links to the section's immediate children. The renderer turns it into
/// HTML and rewrites the links like any page. Shared by the local resolver
/// (children from the tree scan) and the HTTP-poll arm (children from a
/// fetched `pages.list`), so a remote intermediate path is a real destination
/// too — identical chrome either way.
pub(super) fn section_index_page(section_slug: &str, children: &[ChildEntry]) -> SitePage {
    let title = section_slug
        .rsplit('/')
        .next()
        .map(super::location::humanize)
        .unwrap_or_else(|| section_slug.to_string());
    let mut body = format!("# {title}\n\n");
    for child in children {
        let label = super::location::humanize(&child.name);
        // Root-absolute in-site link: this index is rendered *on* the section
        // page, so a `./`-relative link would double the section prefix under
        // directory-relative resolution. `/{slug}` is depth-safe from any page.
        body.push_str(&format!("- [{label}](/{section_slug}/{})\n", child.name));
    }
    SitePage::markdown(&title, &body)
}

/// A shared, late-bound repaint handle. The model owns the cell and fills
/// it from the render path (the handle isn't available at construction);
/// the async resolver fires it when a remote fetch lands.
pub type RepaintCell = Rc<RefCell<Option<RepaintFn>>>;

/// The transport router (mirrors `transport::MultiConnector`). It does
/// **not** dispatch — it classifies a [`Location`] and picks a resolver:
///
/// - a peer with a **registered HTTP origin** (the site-origin registry,
///   [`super::origins`]) → [`HttpPollResolver`] (async, `Pending`);
/// - everything else (the local/bound peer, or an unreachable remote) →
///   [`LocalTreeResolver`] (sync `Ready`).
///
/// This IS the "translate a click into HTTP-poll" decision, made entirely
/// at the app layer — the engine is downstream (the cache), never the
/// router. A live cross-peer (ws) arm slots in here later (P3).
pub struct MultiResolver {
    our_peer_id: String,
    local: LocalTreeResolver,
    http: HttpPollResolver,
    /// When we first saw each unregistered-remote Location with no local hit.
    /// After [`UNREACHABLE_GRACE_MS`] with still no route, the Location reports
    /// [`ResolveError::Unreachable`] instead of an endless `Pending`.
    pending_since: RefCell<HashMap<Location, f64>>,
    /// Page Locations whose body we've already **decided** about this session
    /// (written through if kept, or left ephemeral if manifest-pinned). Guards
    /// against re-deciding the same page every frame while the Worker-arm cache
    /// mirror catches up to the async `dispatch_write` — the in-memory HTTP
    /// cache keeps serving `Ready` in that window, and without this guard each
    /// frame would re-`seed_write` (or re-read the keep pref). Session-scoped,
    /// so a `keep_offline` toggle takes effect on the next session/reload or on
    /// not-yet-visited pages — not retroactively mid-session.
    persisted: RefCell<HashSet<Location>>,
    /// `(foreign, site)` pairs whose **manifest** + provenance we've written
    /// through. The manifest is the mutable ref + the enumerable anchor, so it
    /// is persisted **unconditionally** (O3 manifest-pinned, §5) — once per
    /// site, not once per page or per frame.
    manifest_persisted: RefCell<HashSet<(String, String)>>,
    /// Shared repaint signal — used to DRIVE the unreachable grace: the
    /// origin-less Pending branch has no fetch to self-fire a repaint, so it
    /// schedules a one-shot repaint past the grace to bound the spinner (BUG-2,
    /// [`Self::schedule_grace_repaint`]). The same cell the `http` arm holds.
    repaint: RepaintCell,
    /// Pages over the large-body line, read from disk off the render (`B-153`).
    warm: crate::adapters::entity::dispatch_ext::WarmClosures,
}

impl MultiResolver {
    #[cfg(test)]
    pub fn new(our_peer_id: String, repaint: RepaintCell) -> Self {
        Self::for_window(our_peer_id, repaint, None)
    }

    /// A resolver whose fetches are reported to `note` — the System Monitor's
    /// count for one window ([`super::http_poll::CountingSource`]).
    pub fn for_window(our_peer_id: String, repaint: RepaintCell, note: Option<super::http_poll::FetchNote>) -> Self {
        Self {
            our_peer_id,
            local: LocalTreeResolver,
            http: HttpPollResolver::new(repaint.clone(), note),
            pending_since: RefCell::new(HashMap::new()),
            persisted: RefCell::new(HashSet::new()),
            manifest_persisted: RefCell::new(HashSet::new()),
            repaint,
            warm: crate::adapters::entity::dispatch_ext::WarmClosures::new(),
        }
    }

    /// A page reader that warms a large page instead of reading it synchronously,
    /// and the state it raises when a held page has no body to give: still being
    /// read (answer `Pending`; the repaint fires when it lands), or unreadable
    /// (answer [`ResolveError::PageUnreadable`], never an endless `Pending`).
    fn page_reader<'a>(&'a self, peers: &'a Peers) -> (impl Fn(&str, &str) -> Option<Entity> + 'a, Rc<std::cell::Cell<PageWait>>) {
        use crate::adapters::entity::dispatch_ext::ForRender;
        let wait = Rc::new(std::cell::Cell::new(PageWait::No));
        let flag = wait.clone();
        let read = move |pid: &str, path: &str| {
            let repaint = self.repaint.clone();
            match crate::adapters::entity::dispatch_ext::read_for_render(peers, pid, path, &self.warm, move || {
                if let Some(rp) = repaint.borrow().clone() {
                    rp();
                }
            }) {
                ForRender::Ready(e) => Some(e),
                ForRender::Loading => {
                    flag.set(PageWait::Loading);
                    None
                }
                ForRender::Unreadable => {
                    flag.set(PageWait::Unreadable);
                    None
                }
                ForRender::Absent => None,
            }
        };
        (read, wait)
    }

    /// The local tree, read through [`Self::page_reader`].
    fn resolve_owned(&self, peers: &Peers, loc: &Location) -> ResolveOutcome {
        let (read, wait) = self.page_reader(peers);
        let resolved = resolve_local_via(peers, loc, &read);
        match wait.get() {
            PageWait::Loading => ResolveOutcome::Pending,
            PageWait::Unreadable => ResolveOutcome::Ready(Err(ResolveError::PageUnreadable)),
            PageWait::No => ResolveOutcome::Ready(resolved),
        }
    }

    /// Page bodies held warm right now: what a release is measured by, in a test.
    #[cfg(test)]
    fn warm_held(&self) -> usize {
        self.warm.held()
    }

    /// Schedule a one-shot repaint just past the unreachable grace so a Pending
    /// origin-less Location is actually re-evaluated and bounded to
    /// `Unreachable` (→ cached shell) by the reactive frame loop, instead of
    /// spinning on "Loading…" forever (BUG-2). One-shot via
    /// `Closure::once_into_js` (self-cleaning, no `forget()` leak). Native has
    /// no timer/clock — no-op (it never trips the grace anyway).
    #[cfg(target_arch = "wasm32")]
    fn schedule_grace_repaint(&self) {
        use wasm_bindgen::closure::Closure;
        use wasm_bindgen::JsCast;
        let repaint = self.repaint.clone();
        let cb = Closure::once_into_js(move || {
            if let Some(rp) = repaint.borrow().clone() {
                rp();
            }
        });
        if let Some(win) = web_sys::window() {
            // A small margin past the grace so `grace_elapsed` is definitely
            // true when the repaint-driven frame re-reads the clock.
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                cb.unchecked_ref(),
                UNREACHABLE_GRACE_MS as i32 + 250,
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn schedule_grace_repaint(&self) {}

    /// Write a freshly-fetched remote page through to MY durable store — the
    /// **manifest-pinned** caching browse (§3 + O3, §5). Foreign authored
    /// content (Category A) lands at its natural universal path
    /// `/{foreign}/sites/{S}/...` in my store (§2, byte-faithful — **which it
    /// genuinely is as of 2026-09-16 and was not before**: this comment said so
    /// while the three writes below re-encoded from the decoded struct. See
    /// [`crate::base::obtained`]), with the
    /// **manifest** always persisted (the mutable ref + the enumerable anchor —
    /// it keeps a visited site in `list_all_sites` + navigable across reloads)
    /// and the **page body persisted only when the site is "kept offline"**
    /// (the `keep_offline` preference). Default manifest-pinned leaves page
    /// bodies ephemeral — re-fetched on demand off the browser HTTP cache (§10).
    /// The SDK-tier provenance record (under `/{me}/system/cache/...`, the
    /// field-split §4) rides with the always-on manifest write. Guarded so each
    /// step runs at most once per session, not once per frame.
    fn persist_to_cache(&self, peers: &Peers, loc: &Location, rp: &ResolvedPage, origin: &str) {
        if self.persisted.borrow().contains(loc) {
            return;
        }
        let Some(foreign) = rp.location.peer_id.as_deref() else {
            return; // not a foreign page — nothing to cache cross-namespace
        };
        let site = &rp.location.site_id;
        let me = &self.our_peer_id;

        // §4b loud guard ("silent write-drops are the dangerous failure mode").
        // A cross-namespace cache write needs a well-formed foreign peer-id: the
        // Worker-arm L1 `tree.put` REJECTS a malformed peer-segment and
        // `seed_write`/`dispatch_write` then drop the failure silently — so the
        // cache would quietly stop persisting and look fine until a reload loses
        // the site (exactly the trap P1 closed, sneaking back invisibly). Real
        // cross-peer links always carry real ids, so this never fires in
        // production; if it ever does, make it LOUD and skip — marking the
        // Location persisted so it doesn't re-fire every frame.
        // (`is_peer_id` is the same Base58/46-char rule the write path enforces:
        // `entity_entity::EntityUri` core/entity/src/lib.rs.)
        if !entity_entity::EntityUri::is_peer_id(foreign) {
            tracing::error!(
                foreign = %foreign,
                site = %site,
                "site-cache write SKIPPED — foreign peer-id is not valid \
                 Base58/46-char; a malformed cross-namespace write would be \
                 dropped silently (DESIGN-PEER-GENERAL-SITE-CACHE §4b)"
            );
            self.persisted.borrow_mut().insert(loc.clone());
            return;
        }

        // Manifest + provenance: ALWAYS (manifest-pinned), once per site.
        // `Obtained::entity` — the PUBLISHER's bytes, not our re-encoding of the
        // fields we model. This path and `foreign_cache::ensure_current` write
        // the SAME key (`ForeignArtifact::Manifest::store_path`), and that one
        // compares the stored `content_hash` against the origin's hop-1 pointer
        // to decide whether anything changed — so a rewritten copy here makes
        // every currency check downstream answer `Fetched` forever.
        let manifest_entity = rp.manifest.entity();
        let site_key = (foreign.to_string(), site.clone());
        if self.manifest_persisted.borrow_mut().insert(site_key) {
            peers.seed_write(me, paths::manifest_path(foreign, site), manifest_entity.clone());
            // The SDK-tier freshness ledger (under MY namespace; never synced).
            let prov = super::cache::CacheProvenance {
                last_reconciled: now_ms() as u64,
                pinned_root_hash: super::cache::manifest_hash_hex(&manifest_entity),
                source_transport: origin.to_string(),
            };
            super::cache::write_provenance(&peers.folder_peer(me), foreign, site, &prov);
            // NOTE: we deliberately do NOT seed the origin registry here. The
            // handoff suggested it, but `persist_to_cache` is only reached from
            // the HTTP-fetch success path, which already required a registered
            // origin (`get_origin` Some at the `resolve_page` route split) — so
            // at cache time the origin is ALWAYS present and a seed would be a
            // guaranteed no-op. The real "loading forever" fix is driving the
            // grace + rendering the cached shell while Pending (BUG-2, see
            // `MultiResolver::schedule_grace_repaint` + the model's Pending
            // branch), not a redundant origin write.
        }

        // Embed assets the page pulls in (its closure, fetched by the HTTP arm).
        // Written through ALWAYS — not gated on keep_offline — because the
        // renderer resolves `<img>` from the durable store
        // ([`crate::shell::dom::content_site::make_asset_resolver`]), so a
        // manifest-pinned site must still have its visible images present to
        // render this frame. Site-subgraph-bound at the foreign's natural
        // `/{foreign}/sites/{site}/assets/{name}` path (in MY store);
        // content-addressed, so identical bytes dedup. Bounded: just the
        // current page's embeds, not the whole site.
        // ⛔ The closure KEPT before any asset or page binding names it (`B-165`; `-18-b`: a binding is
        // observable from its commit and not before), so the bindings are written after the content
        // answers, off this pass. The renderer already tolerates the gap: an asset not yet bound renders
        // nothing and the window repaints when its binding lands, exactly as the Worker arm's dispatched
        // writes always have.
        let mut bindings: Vec<(String, entity_entity::Entity)> = Vec::new();
        for (name, asset) in &rp.assets {
            // **Do not write through a payload we could not use.**
            //
            // ⚠ This guard used to exist because the cache stored
            // `asset.to_entity()` — a re-encode from the decoded struct — so an
            // arm we did not understand was dropped on the way in and the
            // cached copy claimed to be a complete asset carrying nothing. The
            // write is [`Obtained::entity`] now, i.e. the publisher's own bytes,
            // so that specific loss is gone and an unreadable arm would be
            // stored faithfully rather than hollowed out.
            //
            // **The guard stays anyway, and the reason changed.** The renderer
            // resolves `<img>` from the durable store synchronously; an asset we
            // cannot resolve renders nothing whether its bytes are faithful or
            // not. Writing it would put a row at that path which
            // `resolve_from_my_store` then answers from — a cache hit that can
            // never produce a figure, with no network arm behind it. Skipping
            // leaves no entry, so the next visit re-fetches and a build that
            // *does* understand the arm can use it. Fidelity fixed the
            // correctness half; availability is why the skip survives.
            if asset.inline_bytes().is_none() && asset.pointer().is_none() {
                tracing::warn!(
                    site = %site,
                    asset = %name,
                    "asset payload not usable by this build — not cached, so the next visit \
                     re-fetches rather than resolving an asset we cannot render"
                );
                continue;
            }
            bindings.push((paths::asset_path(foreign, site, name), asset.entity()));
        }

        // The site's look: its record beside the manifest, so a cached visit reads it back
        // (`resolve_from_my_store`); its sheets are among the assets above.
        if let Some(theme) = &rp.look.theme {
            bindings.push((paths::theme_path(foreign, site), theme.clone()));
        }

        // Page body: only when this site is "kept offline" (full caching, O3).
        // The pref is read once per page-Location then guarded; a later keep
        // toggle takes effect on the next session/reload or unvisited pages.
        if super::prefs::read_prefs(&peers.folder_peer(me), foreign, site).keep_offline {
            bindings.push((paths::page_path(foreign, site, &rp.location.page), rp.page.entity()));
        }
        match peers.dispatch_handle(me) {
            Some(writer) => {
                let content = rp.content.clone();
                let site = site.clone();
                crate::adapters::entity::dispatch_ext::run_local(async move {
                    for entity in content {
                        if let Err(why) = writer.content_put_kept(entity).await {
                            tracing::warn!(site = %site, %why, "site cache: a content entity was not kept — \
                                 its assets and page are not cached, so the next visit re-fetches");
                            return;
                        }
                    }
                    for (path, entity) in bindings {
                        writer.put_detached(path, entity);
                    }
                });
            }
            None => tracing::warn!(peer = %me, "site cache: no writer for this peer — assets and page not cached"),
        }

        self.persisted.borrow_mut().insert(loc.clone());
    }
}

/// Resolve a foreign [`Location`] from **MY** store — selector = my peer, path =
/// the foreign peer's natural `/{foreign}/sites/...` address (the §2
/// selector/path split). This is the durable **cache hit**: when the
/// write-through (§3) has landed the manifest + page, a navigate / reload /
/// offline read resolves here without touching the network. Returns `Err` on
/// any miss so the caller falls through to an HTTP fetch — no section-index
/// synthesis here (a cache miss just re-fetches online; the synthesized index
/// is the owned-tree resolver's job). Mirrors [`resolve_local`]'s empty-page →
/// `manifest.root()` rule.
fn resolve_from_my_store(
    peers: &Peers,
    my_peer_id: &str,
    loc: &Location,
    read_page: PageRead<'_>,
) -> Result<ResolvedPage, ResolveError> {
    let Some(foreign) = loc.peer_id.as_deref() else {
        // A bound-peer (None) Location is the owned-tree case, not a foreign
        // cache read — let the normal local arm handle it.
        return Err(ResolveError::ManifestMissing);
    };
    // The cached copy IS the publisher's entity (that is what the write-through
    // stores now), so carry it forward rather than decoding into a struct whose
    // re-encoding would differ. This arm feeds `persist_to_cache`'s `persisted`
    // guard and the renderer; both are read-only, but a value that loses its
    // bytes here would lose them for anything downstream that ever writes.
    let manifest = peers
        .get_entity(my_peer_id, &paths::manifest_path(foreign, &loc.site_id))
        .map(|e| Obtained::decoded_from(e, SiteManifest::from_entity))
        .ok_or(ResolveError::ManifestMissing)?;
    let page_slug = if loc.page.is_empty() {
        manifest.root().to_string()
    } else {
        loc.page.clone()
    };
    let page = read_page(my_peer_id, &paths::page_path(foreign, &loc.site_id, &page_slug))
        .map(|e| Obtained::decoded_from(e, SitePage::from_entity))
        .ok_or(ResolveError::PageMissing)?;
    Ok(ResolvedPage {
        location: Location {
            peer_id: Some(foreign.to_string()),
            site_id: loc.site_id.clone(),
            page: page_slug,
        },
        look: SiteLook::via(
            &manifest,
            foreign,
            &loc.site_id,
            &|p| peers.get_entity(my_peer_id, p),
            &|h| peers.content_by_hash(my_peer_id, h),
        ),
        manifest,
        page,
        assets: Vec::new(), // cached foreign: assets already written through to my store
        content: Vec::new(), // ditto for their blob closures
    })
}

/// Why a page read through [`MultiResolver::page_reader`] gave no entity for a
/// page that is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageWait {
    No,
    Loading,
    Unreadable,
}

/// Grace before an unregistered remote (no origin ever resolved, not local)
/// is reported [`ResolveError::Unreachable`] rather than spinning on `loading`.
/// Long enough to absorb the Worker-arm async origin-registry write (finding
/// #2 — sub-second); short enough that a genuinely-unknown peer surfaces an
/// honest error promptly.
const UNREACHABLE_GRACE_MS: f64 = 8000.0;

/// Has the unreachable grace elapsed? Pure (testable without a clock).
fn grace_elapsed(first_seen_ms: f64, now: f64) -> bool {
    now - first_seen_ms >= UNREACHABLE_GRACE_MS
}

impl ContentResolver for MultiResolver {
    fn resolve_page(&self, peers: &Peers, loc: &Location) -> ResolveOutcome {
        // ⛔ `B-153` M10: **what is warmed is what is shown.** Every render
        // resolves its page, so release each body the last resolve did not ask
        // for: a large page visited once is not held until the window closes,
        // and a page whose read failed is read again when it is next visited.
        self.warm.sweep();
        // Remote peer. We never look up an origin for our own peer (that
        // content is local).
        if let Some(pid) = loc.peer_id.as_deref() {
            if pid != self.our_peer_id {
                // Durable cache hit FIRST — the foreign site, written through to
                // my store on a prior fetch (§3), resolves from there with no
                // network. Read-before-route: a cache hit needs no origin, so a
                // reload/offline read works even if the route was since dropped.
                // This is what dissolves the "exit site ⇒ can't get back" trap.
                let (read, wait) = self.page_reader(peers);
                if let Ok(rp) = resolve_from_my_store(peers, &self.our_peer_id, loc, &read) {
                    self.pending_since.borrow_mut().remove(loc);
                    return ResolveOutcome::Ready(Ok(rp));
                }
                // Held in my store and still being read from disk (or not readable
                // from it): not a miss, so not a fetch either.
                match wait.get() {
                    PageWait::Loading => return ResolveOutcome::Pending,
                    PageWait::Unreadable => return ResolveOutcome::Ready(Err(ResolveError::PageUnreadable)),
                    PageWait::No => {}
                }
                if let Some(origin) = super::origins::get_origin(peers, &self.our_peer_id, pid) {
                    self.pending_since.borrow_mut().remove(loc); // a route appeared
                    // Cache miss → fetch over HTTP-poll; on a completed fetch,
                    // write the result through to the durable tree cache so the
                    // next read short-circuits above (reload-safe + offline).
                    let outcome = self.http.resolve(loc, &origin);
                    if let ResolveOutcome::Ready(Ok(rp)) = &outcome {
                        self.persist_to_cache(peers, loc, rp, &origin);
                    }
                    return outcome;
                }
                // Remote peer, no origin registered (yet). It may still be a
                // locally-hosted backend peer whose tree we can read, so try
                // local first. If that misses, we hold `Pending` (loading) for
                // a GRACE window — NOT a hard error: on the Worker arm the
                // origin-registry write is async, so the first frames see no
                // origin and a hard error would flash a misleading "manifest
                // missing" before the write lands. But we no longer wait
                // forever: once the grace elapses with still no route, we
                // report `Unreachable` so an unknown/unreachable peer is an
                // honest, bounded error rather than an endless spinner
                // (the predictability fix; finding #2 + the review). Native
                // (now_ms()==0) never trips the grace, matching the no-clock
                // convention the HTTP cache uses.
                return match self.resolve_owned(peers, loc) {
                    ResolveOutcome::Pending => ResolveOutcome::Pending,
                    ResolveOutcome::Ready(Ok(rp)) => {
                        self.pending_since.borrow_mut().remove(loc);
                        ResolveOutcome::Ready(Ok(rp))
                    }
                    _ => {
                        let now = now_ms();
                        let (first, newly_pending) = {
                            let mut pending = self.pending_since.borrow_mut();
                            match pending.get(loc).copied() {
                                Some(first) => (first, false),
                                None => {
                                    pending.insert(loc.clone(), now);
                                    (now, true)
                                }
                            }
                        };
                        // First time this Location goes Pending — DRIVE the
                        // grace. The reactive frame loop only re-renders on a
                        // trigger (subscription fire / repaint); the HTTP arm
                        // self-fires on fetch completion, but this origin-less
                        // branch has none, so without a nudge the window would
                        // sit on "Loading…" forever and never reach the grace
                        // bound (BUG-2). Schedule a one-shot repaint past the
                        // grace so the next frame flips Pending → Unreachable
                        // (→ cached shell). No-op on native (no timer/clock).
                        if newly_pending {
                            self.schedule_grace_repaint();
                        }
                        if now > 0.0 && grace_elapsed(first, now) {
                            ResolveOutcome::Ready(Err(ResolveError::Unreachable))
                        } else {
                            ResolveOutcome::Pending
                        }
                    }
                };
            }
        }
        self.resolve_owned(peers, loc)
    }

    fn list_children(&self, peers: &Peers, loc: &Location, under: &str) -> Vec<ChildEntry> {
        // Same arm routing as resolve_page: a registered remote → the
        // HTTP-poll arm (now backed by the fetched `pages.list`); everything
        // else → the local tree scan.
        if let Some(pid) = loc.peer_id.as_deref() {
            if pid != self.our_peer_id {
                if let Some(origin) = super::origins::get_origin(peers, &self.our_peer_id, pid) {
                    return self.http.list_children(loc, under, &origin);
                }
            }
        }
        self.local.list_children(peers, loc, under)
    }

    /// The manifest for `loc` if durably available **without** the page — MY
    /// store for a cached foreign site (the §2 selector/path split), or the
    /// bound peer's tree for a local site. Backs the O3 manifest-pinned shell:
    /// when a manifest-pinned site's page is ephemeral + the origin is
    /// unreachable, the surface still renders the chrome (title + nav) instead
    /// of a bare error — a visited site never strands you on its shell.
    ///
    /// ⭐ **Else the manifest and look a fetch this session has brought** (`B-457`): on a first visit nothing
    /// is held, and the page's figures arrive well after the site's look, so the shell is drawn in that look
    /// from the moment it is in rather than in ours until the page lands.
    fn manifest_only(&self, peers: &Peers, loc: &Location) -> Option<(Obtained<SiteManifest>, SiteLook)> {
        let (selector, site_peer) = match loc.peer_id.as_deref() {
            Some(foreign) if foreign != self.our_peer_id => (self.our_peer_id.as_str(), foreign),
            _ => (self.our_peer_id.as_str(), self.our_peer_id.as_str()),
        };
        let Some(manifest) = peers
            .get_entity(selector, &paths::manifest_path(site_peer, &loc.site_id))
            .map(|e| Obtained::decoded_from(e, SiteManifest::from_entity))
        else {
            return self.http.shell(loc);
        };
        // `persist_to_cache` keeps a foreign site's record and sheets beside its manifest.
        let look = SiteLook::via(
            &manifest,
            site_peer,
            &loc.site_id,
            &|p| peers.get_entity(selector, p),
            &|h| peers.content_by_hash(selector, h),
        );
        // ⛔ The boot's warm (`discovery::warm_peer_sites`, `precache_origin_sites`) holds a site's MANIFEST and
        // not its record, so a first visit found a manifest with no look and drew the shell in ours until the
        // page landed: measured on entitysystem.org, 1.5 s of it. What this session's fetch brought fills it.
        if look.theme.is_none() {
            if let Some((_, fetched)) = self.http.shell(loc).filter(|(_, l)| l.theme.is_some()) {
                return Some((manifest, fetched));
            }
        }
        Some((manifest, look))
    }
}

/// Backoff before a failed Location is re-fetched. A *transient* failure
/// (network blip, origin not ready, momentary 404) must not permanently
/// brick a Location: we hold the error for this window (so we render it +
/// don't hammer the origin every frame), then the next resolve retries.
/// Short enough that a user re-click a moment later retries; long enough
/// that an idle error page doesn't storm the origin. Report finding #1.
const RETRY_BACKOFF_MS: f64 = 4000.0;

/// `Date.now()` millis (wall clock). Native has no `fetch()`/clock and
/// never runs the live path, so it reads 0.0 — tests drive the state
/// machine via [`HttpPollResolver::seed`]/[`seed_failed`](HttpPollResolver::seed_failed).
#[cfg(target_arch = "wasm32")]
fn now_ms() -> f64 {
    js_sys::Date::now()
}
#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> f64 {
    0.0
}

/// One entry in the HTTP-poll closure cache. `Done` is large (a whole
/// `ResolvedPage`) next to the small `Loading`/`Failed` variants, but
/// boxing would not help steady state: a `Loading` entry converges to
/// `Done` within a frame or two, so the map is dominated by `Done`
/// regardless — same rationale as [`ResolveOutcome`].
#[allow(clippy::large_enum_variant)]
enum CacheState {
    /// A `spawn_local` fetch is in flight; render `loading`.
    Loading,
    /// The fetch succeeded; render the page (cached for the session).
    Done(ResolvedPage),
    /// The fetch failed. We render the error until `retry_at_ms`, then the
    /// next resolve drops back to a fresh fetch — so a transient failure
    /// is recoverable rather than permanent (report finding #1). The error
    /// is **not** cached past the backoff.
    Failed { error: ResolveError, retry_at_ms: f64 },
}

/// One entry in the per-site `pages.list` cache. The slug list powers the
/// remote sidebar + section indexes (`children_from_slugs`); like the page
/// cache it's `Loading → Done`, with a short backoff on failure so a missing
/// listing (an optional enrichment) is retryable without storming the origin.
enum ListState {
    Loading,
    Done(Vec<String>),
    Failed { retry_at_ms: f64 },
}

/// What a site's shell is drawn from: its manifest and its look.
type Shell = (Obtained<SiteManifest>, SiteLook);

/// Key for the `pages.list` cache: `(peer_id, site_id)`. A site's listing is
/// shared across all its pages, so it is keyed by the site, not the Location.
type SiteKey = (String, String);

/// Resolves a remote site over static HTTP-poll. On a cache miss it marks
/// the Location `Loading`, kicks off the two-hop closure fetch in a
/// `spawn_local`, and returns `Pending`; on completion it fills the cache
/// and fires the repaint, so the next frame reads `Ready` from cache. The
/// model is unchanged — it just re-reads the outcome each frame. The
/// cache is in-memory (per surface); promoting it to a tree-backed cache
/// under the remote qualified path (closure design §5) is a later
/// durability step.
///
/// A second cache (`lists`) holds each site's fetched `pages.list` slug set,
/// filled lazily the first time the sidebar asks for children — same
/// background-fetch-then-repaint shape as the page cache.
pub struct HttpPollResolver {
    cache: Rc<RefCell<HashMap<Location, CacheState>>>,
    lists: Rc<RefCell<HashMap<SiteKey, ListState>>>,
    /// Each site's manifest and look as a fetch brought them, before its page was in (`B-457`): what the
    /// shell drawn while a page loads is made of when nothing is held for the site yet. Session-only, as
    /// `cache` is; the durable copy is `persist_to_cache`'s.
    shells: Rc<RefCell<HashMap<SiteKey, Shell>>>,
    repaint: RepaintCell,
    note: Option<super::http_poll::FetchNote>,
}

impl HttpPollResolver {
    fn new(repaint: RepaintCell, note: Option<super::http_poll::FetchNote>) -> Self {
        Self {
            cache: Rc::new(RefCell::new(HashMap::new())),
            lists: Rc::new(RefCell::new(HashMap::new())),
            shells: Rc::new(RefCell::new(HashMap::new())),
            repaint,
            note,
        }
    }

    fn resolve(&self, loc: &Location, origin: &str) -> ResolveOutcome {
        // Decide from the current cache state whether to serve a cached
        // result or (re)start a fetch. The immutable borrow is dropped
        // before any mutable re-borrow below.
        let start_fetch = {
            let cache = self.cache.borrow();
            match cache.get(loc) {
                Some(CacheState::Loading) => return ResolveOutcome::Pending,
                Some(CacheState::Done(rp)) => return ResolveOutcome::Ready(Ok(rp.clone())),
                Some(CacheState::Failed { error, retry_at_ms }) => {
                    if now_ms() < *retry_at_ms {
                        // Still within backoff — show the error, don't refetch.
                        return ResolveOutcome::Ready(Err(*error));
                    }
                    true // backoff elapsed → retry
                }
                None => true, // first sight of this Location → fetch
            }
        };
        if start_fetch {
            self.cache.borrow_mut().insert(loc.clone(), CacheState::Loading);
            self.spawn_fetch(loc.clone(), origin.to_string());
        }
        ResolveOutcome::Pending
    }

    /// Children under `under` for a remote site, from its fetched `pages.list`.
    /// Cache hit (`Done`) → reduce the slug set with
    /// [`super::discovery::children_from_slugs`]; miss → kick a background
    /// fetch + repaint and return empty for now (next frame fills the sidebar),
    /// mirroring [`Self::resolve`]'s Pending shape. Loading / in-backoff failure
    /// → empty (no sidebar yet / this listing isn't available).
    fn list_children(&self, loc: &Location, under: &str, origin: &str) -> Vec<ChildEntry> {
        let key: SiteKey = (loc.peer_id.clone().unwrap_or_default(), loc.site_id.clone());
        let have: Option<Vec<String>> = {
            let lists = self.lists.borrow();
            match lists.get(&key) {
                Some(ListState::Done(slugs)) => Some(slugs.clone()),
                Some(ListState::Loading) => return Vec::new(),
                Some(ListState::Failed { retry_at_ms }) if now_ms() < *retry_at_ms => {
                    return Vec::new()
                }
                _ => None, // absent, or an expired failure → (re)fetch
            }
        };
        match have {
            Some(slugs) => super::discovery::children_from_slugs(&slugs, under),
            None => {
                self.lists.borrow_mut().insert(key.clone(), ListState::Loading);
                self.spawn_list_fetch(key, origin.to_string());
                Vec::new()
            }
        }
    }

    /// Fetch the site's `pages.list` (browser only); on completion fill the
    /// list cache and fire the repaint so the sidebar re-renders populated.
    #[cfg(target_arch = "wasm32")]
    fn spawn_list_fetch(&self, key: SiteKey, origin: String) {
        let lists = self.lists.clone();
        let repaint = self.repaint.clone();
        let src = super::http_poll::CountingSource::new(super::http_poll::FetchBinSource, self.note.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let (peer, site) = (&key.0, &key.1);
            let state =
                match super::http_poll::fetch_pages_list(&src, &origin, peer, site)
                    .await
                {
                    Ok(slugs) => ListState::Done(slugs),
                    Err(_) => ListState::Failed { retry_at_ms: now_ms() + RETRY_BACKOFF_MS },
                };
            lists.borrow_mut().insert(key, state);
            if let Some(rp) = repaint.borrow().clone() {
                rp();
            }
        });
    }

    /// Native builds have no `fetch()` — tests pre-seed the list cache via
    /// [`Self::seed_list`].
    #[cfg(not(target_arch = "wasm32"))]
    fn spawn_list_fetch(&self, _key: SiteKey, _origin: String) {}

    /// The manifest and look a fetch has brought for `loc`'s site, if one has (`B-457`).
    fn shell(&self, loc: &Location) -> Option<(Obtained<SiteManifest>, SiteLook)> {
        self.shells.borrow().get(&(loc.peer_id.clone().unwrap_or_default(), loc.site_id.clone())).cloned()
    }

    #[cfg(test)]
    fn seed_shell(&self, loc: &Location, manifest: SiteManifest, look: SiteLook) {
        let key = (loc.peer_id.clone().unwrap_or_default(), loc.site_id.clone());
        self.shells.borrow_mut().insert(key, (Obtained::authored(manifest), look));
    }

    #[cfg(test)]
    fn seed_list(&self, peer_id: &str, site_id: &str, slugs: Vec<String>) {
        self.lists
            .borrow_mut()
            .insert((peer_id.to_string(), site_id.to_string()), ListState::Done(slugs));
    }

    /// Spawn the two-hop closure fetch (browser only). On completion fill
    /// the cache and fire the repaint so the render loop re-reads `Ready`.
    #[cfg(target_arch = "wasm32")]
    fn spawn_fetch(&self, loc: Location, origin: String) {
        let cache = self.cache.clone();
        let shells = self.shells.clone();
        let repaint = self.repaint.clone();
        let src = super::http_poll::CountingSource::new(super::http_poll::FetchBinSource, self.note.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let key: SiteKey = (loc.peer_id.clone().unwrap_or_default(), loc.site_id.clone());
            let on_look = |manifest: &Obtained<SiteManifest>, look: &SiteLook| {
                shells.borrow_mut().insert(key.clone(), (manifest.clone(), look.clone()));
                if let Some(rp) = repaint.borrow().clone() {
                    rp();
                }
            };
            let result = resolve_closure_with(&src, &origin, &loc, &on_look).await;
            let state = match result {
                Ok(rp) => CacheState::Done(rp),
                // Don't cache the error past a short backoff — a transient
                // failure must be retryable (finding #1).
                Err(error) => CacheState::Failed { error, retry_at_ms: now_ms() + RETRY_BACKOFF_MS },
            };
            cache.borrow_mut().insert(loc, state);
            if let Some(rp) = repaint.borrow().clone() {
                rp();
            }
        });
    }

    /// Native builds have no `fetch()`/executor — the live path is
    /// browser-only. The Location stays `Loading`; tests pre-seed the
    /// cache via [`Self::seed`] to exercise the Ready/Pending machine.
    #[cfg(not(target_arch = "wasm32"))]
    fn spawn_fetch(&self, _loc: Location, _origin: String) {}

    #[cfg(test)]
    fn seed(&self, loc: Location, result: Result<ResolvedPage, ResolveError>) {
        let state = match result {
            Ok(rp) => CacheState::Done(rp),
            // Seeded errors never expire (INFINITY backoff) so a test can
            // assert the in-backoff render; the live path uses a real clock.
            Err(error) => CacheState::Failed { error, retry_at_ms: f64::INFINITY },
        };
        self.cache.borrow_mut().insert(loc, state);
    }

    #[cfg(test)]
    fn seed_failed(&self, loc: Location, error: ResolveError, retry_at_ms: f64) {
        self.cache.borrow_mut().insert(loc, CacheState::Failed { error, retry_at_ms });
    }
}

// ---------------------------------------------------------------------------
// The page half of a static-origin fetch. It was in `http_poll`, which made the transport depend on
// the page model (`ResolvedPage`, `section_index_page`, `discovery`); `http_poll` is the HTTP road
// now, and this is the reader built on it (`PLAN-2026-11-20-a` P4, *the `http_poll` split*).
// ---------------------------------------------------------------------------

/// Resolve the **render closure** (manifest + page) for `loc` over a
/// [`BinSource`] rooted at `origin` — the async orchestration an
/// `HttpPollResolver` runs in a `spawn_local`. Two two-hops: the manifest
/// (whose `params.root` names the landing page when `loc.page` is empty),
/// then the page, then the page's **embed-asset closure** (each `::embed` ref
/// in the page body → that asset's two-hop bytes). It deliberately fetches
/// **only** that closure — not siblings, not a path→hash index, not the site's
/// other assets (the scale discipline, closure design §2). Asset fetches are
/// **best-effort**: a missing/failed asset is skipped (the image degrades to
/// its alt text), never fatal to the page resolve.
pub async fn resolve_closure_via(
    src: &dyn BinSource,
    origin: &str,
    loc: &Location,
) -> Result<ResolvedPage, ResolveError> {
    resolve_closure_with(src, origin, loc, &|_, _| {}).await
}

/// [`resolve_closure_via`], telling `on_look` the manifest and the site's look as soon as both are in hand —
/// before the page's figures — so the shell drawn while the page loads is the site's (`B-457`).
///
/// ⛔ **Every fetch that does not need another's answer is in flight at once** (`B-457`, the operator on
/// entitysystem.org: *"it just seems slow"*). The page and the look go together once the manifest is in; then
/// every figure, each its own chain. Measured on the live site before (Firefox, a fast link): **45 requests one
/// after another, the page at 8.7 s**, the frame in our default colours for seven of them.
pub async fn resolve_closure_with(
    src: &dyn BinSource,
    origin: &str,
    loc: &Location,
    on_look: &dyn Fn(&Obtained<SiteManifest>, &SiteLook),
) -> Result<ResolvedPage, ResolveError> {
    let pid = loc.peer_id.clone().unwrap_or_default();

    // **The decode point, and the fact this used to throw away.** `PollError`
    // already separates "the origin ANSWERED and it is not here" (404/410 — the
    // one outcome an origin *chooses*) from every retryable failure; its own doc
    // comment says collapsing the two is how "withheld" and "unreachable" arrive
    // as the same value. This was `map_err(|_| ManifestMissing)`, which did
    // exactly that, and every surface downstream then had to guess.
    let manifest_ent = fetch_entity_two_hop(src, origin, &manifest_bin_url(origin, &pid, &loc.site_id))
        .await
        .map_err(|e| match e {
            PollError::NotFound(_) => ResolveError::SiteWithdrawn,
            // A 5xx, a dropped connection, a truncated pointer, a hash mismatch:
            // we do not know what the publisher carries, and must not say we do.
            _ => ResolveError::OriginUnreachable,
        })?;
    // ⭐ **The publisher's entity travels with the decoded view.** This is the
    // one arm that holds somebody else's bytes, and until 2026-09-16 it decoded
    // them and dropped them three stack frames before the cache write-through
    // re-encoded from the struct. See [`crate::base::obtained`] for the measurement.
    let manifest = Obtained::decoded_from(manifest_ent, SiteManifest::from_entity);

    let page_slug = if loc.page.is_empty() { manifest.root().to_string() } else { loc.page.clone() };

    // The page, then its figures: they need only the page, never the look.
    let page = async {
        let page = match fetch_entity_two_hop(src, origin, &page_bin_url(origin, &pid, &loc.site_id, &page_slug)).await {
            Ok(page_ent) => Obtained::decoded_from(page_ent, SitePage::from_entity),
            Err(_) => {
                // No page entity here. If the static `pages.list` shows this slug
                // is a SECTION (has descendant pages), render a generated
                // section-index — same as the local resolver — so a remote
                // intermediate path (reached from a breadcrumb/sidebar) is a real
                // destination, not a dead end. Otherwise it's genuinely missing.
                let slugs = fetch_pages_list(src, origin, &pid, &loc.site_id).await.unwrap_or_default();
                let children = super::discovery::children_from_slugs(&slugs, &format!("{page_slug}/"));
                if children.is_empty() {
                    return Err(ResolveError::PageMissing);
                }
                // Ours — synthesized from the slug listing, not served by anyone.
                Obtained::authored(section_index_page(&page_slug, &children))
            }
        };
        // The embed-asset closure: each `::embed` ref in the body → the asset's
        // two-hop bytes, so the cache write-through can land them in MY store where
        // the renderer's resolver reads them. Site-local refs only
        // (`asset_name_from_ref` gates external/escaping refs). Best-effort.
        // ⭐ And each picture it LINKS (meta `-23-l`): a gallery thumbnail's whole picture, which the zoom
        // viewer opens only when held here; an embed alone left every gallery link dead on an HTTP domain.
        let mut names: Vec<String> = Vec::new();
        for reference in super::embed::embed_refs(&page.body).into_iter().chain(super::embed::linked_picture_refs(&page.body)) {
            if let Some(name) = super::paths::asset_name_from_ref(&reference) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        let figures =
            join_all(names.into_iter().map(|name| Box::pin(fetch_figure(src, origin, &pid, &loc.site_id, name)) as Fetched<'_, Option<Figure>>).collect())
                .await;
        Ok((page, figures))
    };
    let look = async {
        let fetched = fetch_look(src, origin, &pid, &loc.site_id, &manifest, &|look| on_look(&manifest, look)).await;
        // Again with the sheet: the page drawn in the shell takes it.
        if fetched.look.sheet.is_some() {
            on_look(&manifest, &fetched.look);
        }
        fetched
    };
    let (page, look) = join2(page, look).await;
    let (page, figures) = page?;
    let FetchedLook { look, mut assets, mut content } = look;
    let mut have: HashSet<Hash> = content.iter().map(|e| e.content_hash).collect();
    for (name, asset, entities) in figures.into_iter().flatten() {
        content.extend(entities.into_iter().filter(|e| have.insert(e.content_hash)));
        if !assets.iter().any(|(n, _)| *n == name) {
            assets.push((name, asset));
        }
    }

    Ok(ResolvedPage {
        location: Location { peer_id: Some(pid), site_id: loc.site_id.clone(), page: page_slug },
        look,
        manifest,
        page,
        assets,
        content,
    })
}

type Fetched<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + 'a>>;

/// A site asset by name, decoded, and the blob closure that holds its bytes.
type Figure = (String, Obtained<crate::base::site_format::SiteAsset>, Vec<Entity>);

/// Await every future at once and return their outputs in order. The crate has no `futures` dependency
/// (`program_host::host::join_writes` is the other hand-rolled join).
async fn join_all<T>(mut futures: Vec<Fetched<'_, T>>) -> Vec<T> {
    let mut out: Vec<Option<T>> = futures.iter().map(|_| None).collect();
    std::future::poll_fn(move |cx| {
        let mut pending = false;
        for (slot, f) in out.iter_mut().zip(futures.iter_mut()) {
            if slot.is_none() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => *slot = Some(v),
                    std::task::Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            return std::task::Poll::Pending;
        }
        std::task::Poll::Ready(out.iter_mut().map(|s| s.take().expect("every slot is filled")).collect())
    })
    .await
}

/// Two futures at once.
async fn join2<A, B>(a: impl std::future::Future<Output = A>, b: impl std::future::Future<Output = B>) -> (A, B) {
    let (mut a, mut b) = (std::pin::pin!(a), std::pin::pin!(b));
    let (mut ra, mut rb) = (None, None);
    std::future::poll_fn(move |cx| {
        if ra.is_none() {
            if let std::task::Poll::Ready(v) = a.as_mut().poll(cx) {
                ra = Some(v);
            }
        }
        if rb.is_none() {
            if let std::task::Poll::Ready(v) = b.as_mut().poll(cx) {
                rb = Some(v);
            }
        }
        match (ra.is_some(), rb.is_some()) {
            (true, true) => std::task::Poll::Ready((ra.take().unwrap(), rb.take().unwrap())),
            _ => std::task::Poll::Pending,
        }
    })
    .await
}

/// One site asset and, for a pointer, its blob's closure. Best-effort: `None` when the origin cannot serve the
/// asset, and the asset without its bytes when it cannot serve the closure.
async fn fetch_figure(
    src: &dyn BinSource,
    origin: &str,
    pid: &str,
    site: &str,
    name: String,
) -> Option<Figure> {
    // Not a durable copy (D24, `tools/foreign-cache-lint.sh`): the closure is resolved for this render
    // and nothing here reads or writes a store, so there is no staleness to model. Counted in the
    // lint's baseline since it moved out of `http_poll`, which the lint exempts.
    let ent = fetch_asset(src, origin, pid, site, &name).await.ok()?;
    let asset = Obtained::decoded_from(ent, crate::base::site_format::SiteAsset::from_entity);
    if asset.from_legacy_encoding {
        // Reported at the FETCH, once per asset, never in the render
        // loop — a papers page has twenty figures and would emit
        // twenty lines a frame. This is the instrument behind the
        // legacy read: without it, "is that arm still load-bearing?"
        // has no answer short of grepping every origin.
        tracing::info!(
            peer = %pid,
            site = %site,
            asset = %name,
            "site asset served in the RETIRED pre-A-27 encoding — the origin has not \
             republished since the pointer arm landed"
        );
    }
    // A pointer asset's bytes are a second fetch — the blob, then
    // every chunk it names. Best-effort like the asset itself: a
    // figure whose closure the origin cannot serve leaves the page
    // rendering without it, which is what the `None` arm of
    // `rewrite_images` already draws.
    let mut entities = Vec::new();
    if let Some(blob) = asset.pointer() {
        match fetch_blob_closure_together(src, origin, &blob).await {
            Ok(got) => entities = got,
            Err(e) => tracing::warn!(
                asset = %name,
                blob = %blob.to_hex(),
                error = %e,
                "asset pointer closure not served by the origin"
            ),
        }
    }
    Some((name, asset, entities))
}

/// `published::http::fetch_blob_closure` with its chunks fetched together: the blob, then every chunk it
/// names at once. That one asks for them one after another, which on entitysystem.org held a sheet of four
/// chunks for half a second.
///
/// Counted in `tools/foreign-cache-lint.sh`'s baseline for the figure fetch's reason: a pure-network resolve,
/// no store read or write; the durable copy is `persist_to_cache`'s. ◻ `published::http::fetch_blob_closure` should
/// fetch its chunks together itself, and this go (`B-462`).
async fn fetch_blob_closure_together(src: &dyn BinSource, origin: &str, blob: &Hash) -> Result<Vec<Entity>, PollError> {
    let blob_ent = fetch_content(src, origin, blob).await?;
    let chunks = entity_sdk_files::blob::chunk_hashes_of(&blob_ent).map_err(PollError::Decode)?;
    let fetched = join_all(chunks.iter().map(|h| Box::pin(fetch_content(src, origin, h)) as Fetched<'_, _>).collect()).await;
    std::iter::once(Ok(blob_ent)).chain(fetched).collect()
}

/// What [`fetch_look`] brings: the look, and the sheet assets and their bytes it fetched to compile it.
struct FetchedLook {
    look: SiteLook,
    assets: Vec<(String, Obtained<crate::base::site_format::SiteAsset>)>,
    content: Vec<Entity>,
}

/// The site's look over HTTP: the record the manifest names, then each sheet asset it asks for
/// (its `@import`s and `url()`s inside the site), round by round, each round's assets at once. What is
/// fetched is returned beside the look, so the cache write-through lands the sheets with the figures and a
/// cached visit compiles the same sheet.
///
/// `on_record` is told the look as soon as the record is in, before any sheet: the frame's colours are the
/// record's values, and a sheet is a round trip or three more (on entitysystem.org, half a second of the
/// shell in our colours).
async fn fetch_look(
    src: &dyn BinSource,
    origin: &str,
    pid: &str,
    site: &str,
    manifest: &SiteManifest,
    on_record: &dyn Fn(&SiteLook),
) -> FetchedLook {
    let mut out = FetchedLook { look: SiteLook::default(), assets: Vec::new(), content: Vec::new() };
    let prefix = paths::site_prefix(pid, site);
    let Some(path) = entity_sdk_site::web::theme_path(manifest, &prefix) else {
        on_record(&out.look);
        return out;
    };
    let key = path.trim_start_matches(&format!("/{pid}/")).to_string();
    let Ok(theme) = fetch_entity_two_hop(src, origin, &super::http_poll::tree_bin_url(origin, pid, &key)).await else {
        on_record(&out.look);
        return out;
    };
    on_record(&SiteLook { theme: Some(theme.clone()), sheet: None });
    let mut held: HashMap<String, Entity> = HashMap::from([(path, theme.clone())]);
    let mut have: HashSet<Hash> = HashSet::new();
    let mut tried: HashSet<String> = HashSet::new();
    let mut sheet = None;
    for _ in 0..=entity_sdk_site::web::IMPORT_DEPTH {
        let content = &out.content;
        let held_content = |h: &Hash| content.iter().find(|e| &e.content_hash == h).cloned();
        let read = |p: &str| with_pointer_bytes(held.get(p).cloned()?, &held_content);
        let Some(look) = entity_sdk_site::web::site_look(manifest, &prefix, &read) else { break };
        sheet = look.sheet;
        let wanted: Vec<String> = look.report.wanted.iter()
            .filter_map(|w| w.strip_prefix("assets/"))
            .filter(|n| tried.insert(n.to_string()))
            .map(str::to_string)
            .collect();
        if wanted.is_empty() {
            break;
        }
        // Counted in `tools/foreign-cache-lint.sh`'s baseline for the figure fetch's reason above: a
        // pure-network resolve, no store read. The record above it has its currency at the warm
        // sweep (`ForeignArtifact::SiteTheme`); a sheet is a site asset by name, as a figure is.
        // A sheet over 16 KiB is a pointer: its bytes are the blob's closure, which `fetch_figure` fetches.
        let round = join_all(wanted.into_iter().map(|name| Box::pin(fetch_figure(src, origin, pid, site, name)) as Fetched<'_, Option<Figure>>).collect()).await;
        for (name, asset, entities) in round.into_iter().flatten() {
            out.content.extend(entities.into_iter().filter(|e| have.insert(e.content_hash)));
            held.insert(format!("{prefix}assets/{name}"), asset.entity());
            out.assets.push((name, asset));
        }
    }
    out.look = SiteLook { theme: Some(theme), sheet };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::site_format::{NavItem, SiteAsset, SiteManifest, SitePage};

    /// Seed a minimal site (manifest + two pages) into a peer's tree via
    /// L0 store puts, then return the peer id.
    async fn seed_church_site(peers: &Peers) -> String {
        let pid = peers.primary_peer_id().to_string();
        let ctx = peers.test_seed_ctx(&pid);

        let manifest = SiteManifest::new(
            "church",
            "Entity Church Foundation",
            "index",
            vec![NavItem::new("Home", "/index"), NavItem::new("About", "/about")],
        );
        ctx.store()
            .put_async(&paths::manifest_path(&pid, "church"), manifest.to_entity())
            .await
            .expect("seed write");
        ctx.store()
            .put_async(
                &paths::page_path(&pid, "church", "index"),
                SitePage::markdown("Home", "# Welcome\n\nSee [About](./about).").to_entity(),
            )
            .await
            .expect("seed write");
        ctx.store()
            .put_async(
                &paths::page_path(&pid, "church", "about"),
                SitePage::markdown("About", "# About us").to_entity(),
            )
            .await
            .expect("seed write");
        pid
    }

    #[tokio::test(flavor = "current_thread")]
    async fn resolves_root_page_when_page_empty() {
        let peers = Peers::new_direct();
        let pid = seed_church_site(&peers).await;

        let loc = Location { peer_id: Some(pid), site_id: "church".into(), page: String::new() };
        match LocalTreeResolver.resolve_page(&peers, &loc) {
            ResolveOutcome::Ready(Ok(rp)) => {
                assert_eq!(rp.location.page, "index", "empty page resolves to manifest root");
                assert_eq!(rp.manifest.title, "Entity Church Foundation");
                assert_eq!(rp.manifest.nav.len(), 2);
                assert_eq!(rp.page.title(), "Home");
                assert!(rp.page.body.contains("Welcome"));
            }
            other => panic!("expected Ready(Ok), got {other:?}"),
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn resolves_named_page() {
        let peers = Peers::new_direct();
        let pid = seed_church_site(&peers).await;

        let loc = Location { peer_id: Some(pid), site_id: "church".into(), page: "about".into() };
        match LocalTreeResolver.resolve_page(&peers, &loc) {
            ResolveOutcome::Ready(Ok(rp)) => {
                assert_eq!(rp.page.title(), "About");
                assert!(rp.page.body.contains("About us"));
            }
            other => panic!("expected Ready(Ok), got {other:?}"),
        }
    }

    #[test]
    fn missing_manifest_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let loc = Location { peer_id: Some(pid), site_id: "nonexistent".into(), page: String::new() };
        match LocalTreeResolver.resolve_page(&peers, &loc) {
            ResolveOutcome::Ready(Err(ResolveError::ManifestMissing)) => {}
            other => panic!("expected ManifestMissing, got {other:?}"),
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn missing_page_errors() {
        let peers = Peers::new_direct();
        let pid = seed_church_site(&peers).await;
        let loc = Location { peer_id: Some(pid), site_id: "church".into(), page: "ghost".into() };
        match LocalTreeResolver.resolve_page(&peers, &loc) {
            ResolveOutcome::Ready(Err(ResolveError::PageMissing)) => {}
            other => panic!("expected PageMissing, got {other:?}"),
        }
    }

    // -- MultiResolver routing --------------------------------------------

    fn repaint_cell() -> RepaintCell {
        Rc::new(RefCell::new(None))
    }

    /// A local site whose pages `big-a` and `big-b` are kept on disk, over
    /// `store` — cold (`make_cold`), or held and unreadable (`make_unreadable`).
    fn large_page_site(
        store: std::sync::Arc<entity_store::testing::ColdBodiesStore>,
        unreadable: bool,
    ) -> (Peers, String) {
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        peers.seed_write(&pid, paths::manifest_path(&pid, "s"), SiteManifest::new("s", "S", "big-a", vec![]).to_entity());
        for slug in ["big-a", "big-b"] {
            let page = SitePage::markdown(slug, "x".repeat(4096)).to_entity();
            if unreadable {
                store.make_unreadable(page.content_hash);
            } else {
                store.make_cold(page.content_hash);
            }
            peers.seed_write(&pid, paths::page_path(&pid, "s", slug), page);
        }
        (peers, pid)
    }

    fn page(pid: &str, slug: &str) -> Location {
        Location { peer_id: Some(pid.to_string()), site_id: "s".into(), page: slug.into() }
    }

    /// ⛔ `B-153` M10, under B-161: **the resolver holds no page itself.** A
    /// large page is read through the SDK's copy — the awaited load, answered
    /// at once on native, never the synchronous `get` — and the window's own
    /// warm set holds nothing for it (the copy is bounded process-wide).
    #[test]
    fn the_resolver_releases_a_large_page_once_it_is_left() {
        let cold = std::sync::Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = large_page_site(cold, false);
        let mr = MultiResolver::new(pid.clone(), repaint_cell());
        for slug in ["big-a", "big-b"] {
            for _ in 0..3 {
                assert!(matches!(mr.resolve_page(&peers, &page(&pid, slug)), ResolveOutcome::Ready(Ok(_))), "{slug} renders");
            }
        }
        assert_eq!(mr.warm_held(), 0, "the window holds no page");
    }

    /// ⛔ `B-153` M9: **a held page whose body cannot be read is an error, not an
    /// endless `Pending`** — and not *page missing*, which it is not.
    #[test]
    fn a_held_page_that_cannot_be_read_is_an_error_not_pending_forever() {
        let (peers, pid) = large_page_site(std::sync::Arc::new(entity_store::testing::ColdBodiesStore::new()), true);
        let mr = MultiResolver::new(pid.clone(), repaint_cell());
        for _ in 0..3 {
            assert!(
                matches!(mr.resolve_page(&peers, &page(&pid, "big-a")), ResolveOutcome::Ready(Err(ResolveError::PageUnreadable))),
                "every render says it could not be read"
            );
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn multi_resolver_uses_local_for_bound_peer_and_none() {
        let peers = Peers::new_direct();
        let pid = seed_church_site(&peers).await;
        let mr = MultiResolver::new(pid.clone(), repaint_cell());

        // peer == our peer → local sync resolve.
        let loc = Location { peer_id: Some(pid.clone()), site_id: "church".into(), page: String::new() };
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Ready(Ok(_))));

        // peer == None → local.
        let loc = Location { peer_id: None, site_id: "church".into(), page: String::new() };
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Ready(Ok(_))));
    }

    #[test]
    fn multi_resolver_routes_registered_remote_to_http_arm() {
        let peers = Peers::new_direct();
        let our = peers.primary_peer_id().to_string();
        // A remote peer with a registered origin.
        crate::domain::content_site::origins::set_origin(&peers, &our, "PEERB", "http://labs.example");
        let mr = MultiResolver::new(our, repaint_cell());

        let loc = Location { peer_id: Some("PEERB".into()), site_id: "labs".into(), page: String::new() };
        // First touch → HTTP arm marks Loading + (native) no fetch → Pending.
        assert!(
            matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Pending),
            "a registered remote routes to the HTTP-poll arm (Pending)"
        );

        // Simulate the fetch landing by seeding the http cache, then the
        // next resolve reads Ready from cache — the model's per-frame
        // re-read path.
        let resolved = ResolvedPage {
            location: loc.clone(),
            manifest: Obtained::authored(SiteManifest::new("labs", "Labs", "index", vec![])),
            page: Obtained::authored(SitePage::markdown("Home", "# hi")),
            assets: Vec::new(),
            content: Vec::new(),
            look: Default::default(),
        };
        mr.http.seed(loc.clone(), Ok(resolved));
        match mr.resolve_page(&peers, &loc) {
            ResolveOutcome::Ready(Ok(rp)) => assert_eq!(rp.manifest.title, "Labs"),
            other => panic!("expected Ready from cache, got {other:?}"),
        }
    }

    /// `B-457`: on a first visit nothing is held, so the shell drawn while the page loads is made of what the
    /// fetch brought first, the manifest and the look; a held manifest still wins.
    #[test]
    fn a_first_visits_shell_is_the_manifest_and_look_the_fetch_brought() {
        let peers = Peers::new_direct();
        let our = peers.primary_peer_id().to_string();
        // A real foreign peer id: tree paths validate the peer segment.
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &our, &foreign, "http://labs.example");
        let mr = MultiResolver::new(our, repaint_cell());
        let loc = Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: String::new() };
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Pending));
        assert!(mr.manifest_only(&peers, &loc).is_none(), "nothing held and nothing fetched");

        let theme = entity_sdk_site::theme::Theme::from_json(r#"{"title":"T","values":{}}"#).unwrap().to_entity();
        let look = SiteLook { theme: Some(theme.clone()), sheet: None };
        mr.http.seed_shell(&loc, SiteManifest::new("labs", "Labs", "index", vec![]), look);
        let (manifest, look) = mr.manifest_only(&peers, &loc).expect("the fetched shell");
        assert_eq!((manifest.title.as_str(), look.theme), ("Labs", Some(theme)));
        let other = Location { site_id: "other".into(), ..loc.clone() };
        assert!(mr.manifest_only(&peers, &other).is_none(), "per site");

        // The boot's warm holds the manifest and not the record: the held manifest, the fetched look.
        let me = peers.primary_peer_id().to_string();
        peers.seed_write(&me, paths::manifest_path(&foreign, "labs"), SiteManifest::new("labs", "Held", "index", vec![]).to_entity());
        let (manifest, look) = mr.manifest_only(&peers, &loc).expect("the held manifest");
        assert_eq!((manifest.title.as_str(), look.theme.is_some()), ("Held", true), "with the look the fetch brought");
    }

    #[test]
    fn multi_resolver_unregistered_remote_is_pending_not_local_error() {
        let peers = Peers::new_direct();
        let our = peers.primary_peer_id().to_string();
        let mr = MultiResolver::new(our, repaint_cell());
        // No origin registered for PEERX and the remote site isn't in our
        // local tree → `Pending` (loading), NOT a misleading local
        // ManifestMissing. This avoids the Worker-arm "local-error flash"
        // before the async origin-registry write lands (finding #2). Native
        // has no clock (now_ms()==0), so the grace never trips here.
        let loc = Location { peer_id: Some("PEERX".into()), site_id: "x".into(), page: String::new() };
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Pending));
    }

    // -- Peer-general durable cache (write-through + cache-read, §2/§3) ----

    #[tokio::test(flavor = "current_thread")]
    async fn cached_foreign_site_resolves_from_my_store_without_origin() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let mr = MultiResolver::new(me.clone(), repaint_cell());
        // A REAL foreign peer-id: tree paths validate the peer-segment format,
        // so the cache lives at a real `/{foreign}/...` path (as in production).
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        let foreign = foreign.as_str();

        // Seed a foreign peer's site INTO MY store at its natural universal
        // path — exactly what the write-through lands. (L0 seed; the store
        // keys on the full path with no peer-segment validation, §2.)
        let ctx = peers.test_seed_ctx(&me);
        ctx.store()
            .put_async(
                &paths::manifest_path(foreign, "blog"),
                SiteManifest::new("blog", "Bob's Blog", "index", vec![NavItem::new("Home", "/index")])
                    .to_entity(),
            )
            .await
            .expect("seed write");
        ctx.store()
            .put_async(
                &paths::page_path(foreign, "blog", "index"),
                SitePage::markdown("Home", "# Hi from Bob").to_entity(),
            )
            .await
            .expect("seed write");

        // No origin registered — a durable cache hit needs none (read-before-
        // route). This is the reload / exit-and-return / offline path.
        let loc = Location { peer_id: Some(foreign.into()), site_id: "blog".into(), page: String::new() };
        match mr.resolve_page(&peers, &loc) {
            ResolveOutcome::Ready(Ok(rp)) => {
                assert_eq!(rp.manifest.title, "Bob's Blog");
                assert_eq!(rp.location.page, "index", "empty page → manifest root from the cached manifest");
                assert!(rp.page.body.contains("Bob"));
            }
            other => panic!("expected a durable cache hit, got {other:?}"),
        }
    }

    /// Seed an HTTP-arm fetch result for a labs/index Location into `mr` and
    /// drive the resolve that fires the write-through. Shared by the
    /// manifest-pinned-default and kept-offline tests.
    fn drive_labs_fetch(mr: &MultiResolver, peers: &Peers, foreign: &str) -> Location {
        let loc = Location { peer_id: Some(foreign.to_string()), site_id: "labs".into(), page: String::new() };
        assert!(matches!(mr.resolve_page(peers, &loc), ResolveOutcome::Pending));
        mr.http.seed(
            loc.clone(),
            Ok(ResolvedPage {
                location: Location { peer_id: Some(foreign.to_string()), site_id: "labs".into(), page: "index".into() },
                manifest: Obtained::authored(SiteManifest::new("labs", "Labs", "index", vec![])),
                page: Obtained::authored(SitePage::markdown("Home", "# hi from labs")),
                assets: Vec::new(),
                content: Vec::new(),
                look: Default::default(),
            }),
        );
        assert!(matches!(mr.resolve_page(peers, &loc), ResolveOutcome::Ready(Ok(_))));
        loc
    }

    #[test]
    fn fetch_writes_manifest_through_but_page_ephemeral_by_default() {
        // O3 manifest-pinned DEFAULT: the manifest (the enumerable anchor +
        // mutable ref) + provenance write through, the PAGE BODY does NOT.
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &me, &foreign, "http://labs.example");
        let mr = MultiResolver::new(me.clone(), repaint_cell());
        let loc = drive_labs_fetch(&mr, &peers, &foreign);

        assert!(
            peers.get_entity(&me, &paths::manifest_path(&foreign, "labs")).is_some(),
            "manifest ALWAYS written through (manifest-pinned)"
        );
        assert!(
            peers.get_entity(&me, &paths::page_path(&foreign, "labs", "index")).is_none(),
            "page body NOT written by default — ephemeral, re-fetched on demand"
        );
        let prov = crate::domain::content_site::cache::read_provenance(&peers.folder_peer(&me), &foreign, "labs")
            .expect("provenance recorded with the always-on manifest write");
        assert_eq!(prov.source_transport, "http://labs.example");
        assert!(!prov.pinned_root_hash.is_empty(), "manifest hash pinned");

        // The site is durably ENUMERABLE (manifest present), and the manifest
        // resolves on a cold resolver — but the ephemeral page re-fetches
        // (Pending here: fresh in-memory cache, native = no fetch).
        let mr2 = MultiResolver::new(me.clone(), repaint_cell());
        assert!(
            mr2.manifest_only(&peers, &loc).is_some(),
            "manifest durably enumerable on reload (the shell anchor)"
        );
        assert!(
            matches!(mr2.resolve_page(&peers, &loc), ResolveOutcome::Pending),
            "ephemeral page re-fetches on a cold resolver (manifest-pinned)"
        );
    }

    // -- Byte fidelity of the write-through (see `crate::base::obtained`) -----------

    /// Build a site manifest entity **by hand**, the way a conformant publisher
    /// that is not us would emit it.
    ///
    /// ⭐ **Not `SiteManifest::new(..).to_entity()`, and that is the whole
    /// difference between these gates and a green no-op.** A fixture our own
    /// encoder produced round-trips losslessly by construction, so every
    /// assertion below would pass with the defect fully present — the
    /// `feed_mirror` control-arm lesson (*a gate whose fixtures your own encoder
    /// produced is testing your encoder against itself*), arriving in the
    /// subsystem where the loss was live.
    ///
    /// ECF canonicalizes map keys by (length, then lexical) and the encoder gets
    /// no say, so `pairs` is given in that order rather than relying on the
    /// order they are written.
    fn foreign_manifest_entity(pairs: Vec<(&str, &str)>) -> entity_entity::Entity {
        let mut kv: Vec<(entity_ecf::Value, entity_ecf::Value)> = pairs
            .into_iter()
            .map(|(k, v)| (entity_ecf::Value::Text(k.into()), entity_ecf::text(v)))
            .collect();
        kv.sort_by(|a, b| {
            let (x, y) = (a.0.as_text().unwrap_or(""), b.0.as_text().unwrap_or(""));
            x.len().cmp(&y.len()).then(x.cmp(y))
        });
        entity_entity::Entity::new(
            "app/site-manifest",
            entity_ecf::to_ecf(&entity_ecf::Value::Map(kv)),
        )
        .expect("canonical ECF")
    }

    /// Drive the write-through with a manifest we did **not** author, and read
    /// back what landed in the store.
    fn cache_roundtrip(origin_entity: entity_entity::Entity) -> (entity_entity::Entity, entity_entity::Entity) {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &me, &foreign, "http://labs.example");
        let mr = MultiResolver::new(me.clone(), repaint_cell());

        let loc =
            Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: String::new() };
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Pending));
        mr.http.seed(
            loc.clone(),
            Ok(ResolvedPage {
                location: Location {
                    peer_id: Some(foreign.clone()),
                    site_id: "labs".into(),
                    page: "index".into(),
                },
                // The arm under test: the publisher's entity, decoded for
                // rendering and carried for storage.
                manifest: Obtained::decoded_from(origin_entity.clone(), SiteManifest::from_entity),
                page: Obtained::authored(SitePage::markdown("Home", "# hi")),
                assets: Vec::new(),
                content: Vec::new(),
                look: Default::default(),
            }),
        );
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Ready(Ok(_))));

        let stored = peers
            .get_entity(&me, &paths::manifest_path(&foreign, "labs"))
            .expect("the manifest always writes through (manifest-pinned)");
        (origin_entity, stored)
    }

    /// **A publisher's entity is stored as the publisher emitted it**, including
    /// the parts this build does not model.
    ///
    /// V7 §2.6 makes an unknown field MUST-ignore on *read*, which
    /// `SiteManifest::from_entity`'s `_ => {}` correctly does. It does not
    /// license re-emitting the value without it and calling that the
    /// publisher's site.
    #[test]
    fn a_publishers_manifest_is_cached_with_the_fields_we_do_not_model() {
        let (origin, stored) = cache_roundtrip(foreign_manifest_entity(vec![
            ("site_id", "labs"),
            ("title", "Labs"),
            ("root", "index"),
            // A field no version of this build has ever modelled.
            ("theme_hint", "dark"),
        ]));

        assert_eq!(stored.data, origin.data, "the cached bytes ARE the publisher's bytes");
        assert!(
            String::from_utf8_lossy(&stored.data).contains("theme_hint"),
            "a field we cannot read survives being cached — measured before the \
             fix as 52 bytes in, 30 bytes out, with `theme_hint` gone"
        );
    }

    /// ⭐ **The arm that makes this a defect rather than a forward-compatibility
    /// nicety: it contains no unknown field at all.**
    ///
    /// A one-page site emits no `nav` — `APP-CONVENTION-SEMANTIC-CONTENT-SITE`
    /// §4 makes it optional and the convention says title-only is conformant —
    /// and our encoder emits `nav: []` unconditionally. So an ordinary,
    /// fully-understood, entirely conformant publisher was having their manifest
    /// rewritten (measured: 25 bytes in, 30 out) with nothing exotic anywhere in
    /// the picture. Same shape as the `gpin4-joint` finding (*same absence, two
    /// encodings*), where it cost a fixture note; here it cost the address.
    #[test]
    fn a_conformant_publisher_who_emits_no_nav_is_not_rewritten() {
        let (origin, stored) =
            cache_roundtrip(foreign_manifest_entity(vec![("site_id", "labs"), ("title", "Labs")]));

        assert_eq!(
            stored.data, origin.data,
            "no unknown field is involved — we simply must not ADD a key the \
             publisher omitted"
        );
        assert!(
            !String::from_utf8_lossy(&stored.data).contains("nav"),
            "and `nav: []` is the key we were adding"
        );
    }

    /// ⭐⭐ **The consequence, and it is not the fidelity.**
    ///
    /// This write and [`foreign_cache::ensure_current`] land at the SAME tree key
    /// (`ForeignArtifact::Manifest::store_path` is `paths::manifest_path`), and
    /// D24's currency check decides *did anything change* by comparing the
    /// stored entity's `content_hash` against the origin's 58-byte hop-1
    /// pointer. A rewritten copy's hash can never equal the pointer it came
    /// from, so before this fix `ensure_current` answered `Fetched` on every
    /// sweep, forever, for any publisher whose encoding differed from ours by
    /// one optional key — the pointer mechanism defeated not by a missing
    /// trigger (the failure D24 was written about) but by **a sibling writer at
    /// the same path putting bytes the trigger cannot recognise**.
    ///
    /// ⇒ *When two code paths write the same tree key, they owe the same bytes.*
    #[test]
    fn the_cached_manifests_address_is_the_one_a_currency_check_compares() {
        let (origin, stored) = cache_roundtrip(foreign_manifest_entity(vec![
            ("site_id", "labs"),
            ("title", "Labs"),
            ("theme_hint", "dark"),
        ]));

        assert_eq!(
            stored.content_hash, origin.content_hash,
            "the held hash equals the publisher's — so hop 1 can answer \
             `Unchanged` and hop 2 never runs"
        );
        // And the falsifier for the three gates above, spelled out so none of
        // them can go vacuous behind a codec that happened to be lossless: the
        // re-encode really does move the address.
        let rewritten = SiteManifest::from_entity(&origin).to_entity();
        assert_ne!(
            rewritten.content_hash, origin.content_hash,
            "re-encoding from the decoded view — what this path used to store — \
             produces a DIFFERENT address, which is what made every currency \
             check miss"
        );
    }

    /// ⭐⭐ **THE CONSEQUENCE, not the mechanism: after browsing a foreign site,
    /// D24's currency check answers `Unchanged`.**
    ///
    /// The three gates above assert the cached *address* is the publisher's,
    /// which is the arithmetic. This one runs the actual interaction the defect
    /// broke — browse a site over the HTTP arm, then ask
    /// [`foreign_cache::ensure_current`] whether it is current, against the same
    /// origin, with no republish in between. Before the fix it answered
    /// `Fetched` here and would have gone on answering `Fetched` forever,
    /// because the bytes in the store were ours and the pointer was theirs.
    ///
    /// **Two writers, one key.** `persist_to_cache` writes
    /// `paths::manifest_path`; `ForeignArtifact::Manifest::store_path` **is**
    /// `paths::manifest_path`. Nothing connects them but the path, which is why
    /// neither module's own tests could see the disagreement.
    #[test]
    fn a_browsed_site_is_current_when_the_sweep_asks_about_it() {
        use crate::domain::content_site::foreign_cache::{ensure_current, held_hash_at, Currency, ForeignArtifact};
        use crate::domain::content_site::http_poll::fixture::{FixtureBinSource, PublishedFixture};

        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        let origin = "http://labs.example";
        crate::domain::content_site::origins::set_origin(&peers, &me, &foreign, origin);

        // The publisher's manifest — built by hand, carrying a field we do not
        // model, so our encoder cannot reproduce it. A fixture from
        // `SiteManifest::new(..)` would make this gate pass with the defect
        // fully present.
        let published = foreign_manifest_entity(vec![
            ("site_id", "labs"),
            ("title", "Labs"),
            ("theme_hint", "dark"),
        ]);
        let mut fx = PublishedFixture::new(origin);
        // `.bin` — the tree-leaf pointer suffix `tree_bin_url` builds. Without
        // it the sweep asks for a URL the fixture does not carry and the gate
        // reds on `Unavailable(NotFound(404))`, which looks like the subject and
        // is a rig fault.
        fx.publish(&format!("{foreign}/sites/labs/manifest.bin"), &published);
        let src = FixtureBinSource(fx);

        // 1. Browse it. The HTTP arm decodes for rendering and the write-through
        //    lands a copy at the publisher's path in our tree.
        let mr = MultiResolver::new(me.clone(), repaint_cell());
        let loc =
            Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: String::new() };
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Pending));
        mr.http.seed(
            loc.clone(),
            Ok(ResolvedPage {
                location: Location {
                    peer_id: Some(foreign.clone()),
                    site_id: "labs".into(),
                    page: "index".into(),
                },
                manifest: Obtained::decoded_from(published.clone(), SiteManifest::from_entity),
                page: Obtained::authored(SitePage::markdown("Home", "# hi")),
                assets: Vec::new(),
                content: Vec::new(),
                look: Default::default(),
            }),
        );
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Ready(Ok(_))));

        // 2. The sweep asks the origin whether anything moved. Nothing has.
        let what = ForeignArtifact::Manifest { peer: foreign.clone(), site: "labs".into() };
        assert!(
            peers.get_entity(&me, &paths::manifest_path(&foreign, "labs")).is_some(),
            "anti-vacuity: the browse must have left a copy at the key the sweep \
             reads, or `ensure_current` is answering about an empty store and \
             `Fetched` would be the correct answer to a different question"
        );
        let held = held_hash_at(&peers.folder_peer(&me), &what);

        let verdict = crate::domain::feed::feed_read::block_on(ensure_current(
            &src,
            &peers.dispatch_handle(&me).expect("writer"),
            held,
            origin,
            &what,
            entity_sdk::exchange::Trigger::Need,
        ));
        assert!(
            matches!(verdict, Currency::Unchanged),
            "browsing a site then sweeping it must cost ONE 58-byte pointer, not \
             a full re-fetch — got {verdict:?}. A `Fetched` here is D24's \
             mechanism defeated by a sibling writer at the same key."
        );
    }

    #[test]
    fn kept_offline_site_writes_page_through_and_serves_fully_on_reload() {
        // "Keep this site" (keep_offline pref) promotes to full caching: the
        // page body persists too, so a cold resolver serves the whole page
        // offline — the original write-through proof, now opt-in.
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &me, &foreign, "http://labs.example");
        // Keep BEFORE browsing → the page body is written on fetch.
        crate::domain::content_site::prefs::update_prefs(&peers.folder_peer(&me), &foreign, "labs", |p| {
            p.keep_offline = true
        });

        let mr = MultiResolver::new(me.clone(), repaint_cell());
        let loc = drive_labs_fetch(&mr, &peers, &foreign);

        assert!(
            peers.get_entity(&me, &paths::page_path(&foreign, "labs", "index")).is_some(),
            "kept site persists the page body (full offline)"
        );
        // A cold resolver serves the entire page from the durable tree — no net.
        let mr2 = MultiResolver::new(me.clone(), repaint_cell());
        match mr2.resolve_page(&peers, &loc) {
            ResolveOutcome::Ready(Ok(rp)) => assert!(rp.page.body.contains("labs")),
            other => panic!("kept site serves fully offline on reload, got {other:?}"),
        }
    }

    #[test]
    fn fetched_embed_assets_write_through_to_my_store_always() {
        // The Stage-4 asset closure: a remote page's embed assets (carried in
        // ResolvedPage.assets by the HTTP arm) are written through to MY store at
        // the foreign's natural assets path — UNCONDITIONALLY (not gated on
        // keep_offline), because the renderer resolves <img> from the store, so a
        // manifest-pinned site still needs its images present.
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &me, &foreign, "http://labs.example");
        let mr = MultiResolver::new(me.clone(), repaint_cell());
        let loc = Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: String::new() };
        mr.http.seed(
            loc.clone(),
            Ok(ResolvedPage {
                location: Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: "index".into() },
                manifest: Obtained::authored(SiteManifest::new("labs", "Labs", "index", vec![])),
                page: Obtained::authored(SitePage::markdown("Home", "# hi\n\n::embed[Fig]{ref=assets/figures/x.svg}")),
                assets: vec![(
                    "figures/x.svg".into(),
                    Obtained::authored(SiteAsset::inline("image/svg+xml", b"<svg/>".to_vec())),
                )],
                content: Vec::new(), // inline asset — no blob closure to carry
                look: Default::default(),
            }),
        );
        // Drive the resolve that fires the write-through.
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Ready(Ok(_))));

        // The asset landed in MY store at the foreign's natural assets path, so
        // the renderer's store-backed resolver will find it.
        let cached = peers
            .get_entity(&me, &paths::asset_path(&foreign, "labs", "figures/x.svg"))
            .expect("embed asset written through to my store");
        let asset = SiteAsset::from_entity(&cached);
        assert_eq!(asset.media_type, "image/svg+xml");
        assert_eq!(asset.inline_bytes(), Some(&b"<svg/>"[..]));
        // …even though the page body itself is ephemeral (manifest-pinned default).
        assert!(
            peers.get_entity(&me, &paths::page_path(&foreign, "labs", "index")).is_none(),
            "page body still ephemeral by default; only the asset closure persists"
        );
    }

    #[test]
    fn write_through_runs_once_not_every_frame() {
        // The `persisted` guard: re-resolving a cached Location must not keep
        // re-seeding. We assert idempotence via the guard set indirectly — a
        // second resolve still returns the same Ready without error, and the
        // provenance timestamp path stays stable (one record).
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &me, &foreign, "http://labs.example");
        let mr = MultiResolver::new(me.clone(), repaint_cell());
        let loc = Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: String::new() };
        mr.http.seed(
            loc.clone(),
            Ok(ResolvedPage {
                location: Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: "index".into() },
                manifest: Obtained::authored(SiteManifest::new("labs", "Labs", "index", vec![])),
                page: Obtained::authored(SitePage::markdown("Home", "# hi")),
                assets: Vec::new(),
                content: Vec::new(),
                look: Default::default(),
            }),
        );
        // Drive several frames; the guard makes the persist a no-op after #1.
        for _ in 0..3 {
            assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Ready(Ok(_))));
        }
        assert!(mr.persisted.borrow().contains(&loc), "Location marked persisted once");
        assert_eq!(mr.persisted.borrow().len(), 1, "exactly one cached Location");
    }

    #[test]
    fn malformed_foreign_peer_id_skips_cache_write_loudly_not_silently() {
        // §4b: reads DON'T validate the peer-segment but the Worker-arm write
        // path does — a malformed foreign id would have its cross-namespace
        // write dropped SILENTLY (the dangerous failure mode: cache looks fine
        // until a reload loses it). The `persist_to_cache` guard turns that into
        // a skip (the render still serves the in-memory HTTP cache) + a loud
        // error log, and marks the Location persisted so it doesn't re-fire.
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let foreign = "bills-labs-peer".to_string(); // NOT 46-char Base58
        crate::domain::content_site::origins::set_origin(&peers, &me, &foreign, "http://labs.example");
        let mr = MultiResolver::new(me.clone(), repaint_cell());
        let loc = Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: String::new() };
        mr.http.seed(
            loc.clone(),
            Ok(ResolvedPage {
                location: Location { peer_id: Some(foreign.clone()), site_id: "labs".into(), page: "index".into() },
                manifest: Obtained::authored(SiteManifest::new("labs", "Labs", "index", vec![])),
                page: Obtained::authored(SitePage::markdown("Home", "# hi")),
                assets: Vec::new(),
                content: Vec::new(),
                look: Default::default(),
            }),
        );

        // The render still succeeds off the in-memory HTTP cache (reads tolerate
        // the malformed id)…
        assert!(matches!(mr.resolve_page(&peers, &loc), ResolveOutcome::Ready(Ok(_))));

        // …but NOTHING was written cross-namespace under the malformed segment.
        assert!(
            peers.get_entity(&me, &paths::manifest_path(&foreign, "labs")).is_none(),
            "no cross-namespace write under a malformed foreign peer-id"
        );
        // Provenance (within MY valid namespace) is skipped too — the persist
        // short-circuited before any write.
        assert!(
            crate::domain::content_site::cache::read_provenance(&peers.folder_peer(&me), &foreign, "labs").is_none(),
            "provenance skipped along with the content write"
        );
        // Guarded: marked persisted so the skip doesn't re-fire each frame.
        assert!(mr.persisted.borrow().contains(&loc), "guard marks the Location persisted once");
    }

    #[test]
    fn unreachable_grace_is_bounded_not_infinite() {
        // The grace decision is pure + clock-injected (the live path feeds
        // js_sys::Date::now()). Under the window → keep loading; past it →
        // report Unreachable instead of spinning forever (predictability fix).
        let t0 = 1_000_000.0;
        assert!(!grace_elapsed(t0, t0), "fresh: still loading");
        assert!(!grace_elapsed(t0, t0 + UNREACHABLE_GRACE_MS - 1.0), "within grace: loading");
        assert!(grace_elapsed(t0, t0 + UNREACHABLE_GRACE_MS), "past grace: unreachable");
    }

    #[test]
    fn multi_resolver_remote_list_children_uses_fetched_pages_list() {
        let peers = Peers::new_direct();
        let our = peers.primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &our, "PEERB", "http://labs.example");
        let mr = MultiResolver::new(our, repaint_cell());
        let loc = Location { peer_id: Some("PEERB".into()), site_id: "labs".into(), page: String::new() };

        // First touch with no listing cached → empty (a background fetch is
        // kicked; native is a no-op, so it stays empty here — Loading shape).
        assert!(mr.list_children(&peers, &loc, "").is_empty());

        // Simulate the `pages.list` fetch landing.
        mr.http.seed_list(
            "PEERB",
            "labs",
            vec!["index".into(), "guide/intro".into(), "guide/advanced/internals".into()],
        );

        // Top level: the `guide` section + the `index` leaf, from the slugs.
        let top = mr.list_children(&peers, &loc, "");
        let guide = top.iter().find(|c| c.name == "guide").expect("guide section");
        assert!(guide.is_section && !guide.is_page, "guide is a section");
        assert!(top.iter().any(|c| c.name == "index" && c.is_page), "index leaf: {top:?}");

        // Descend one level — the nested page is reachable without a local tree.
        let guide_children = mr.list_children(&peers, &loc, "guide/");
        assert!(guide_children.iter().any(|c| c.name == "intro" && c.is_page));
        assert!(guide_children.iter().any(|c| c.name == "advanced" && c.is_section));
    }

    #[test]
    fn http_failed_within_backoff_renders_error_then_retries_after() {
        let repaint = repaint_cell();
        let http = HttpPollResolver::new(repaint, None);
        let loc = Location { peer_id: Some("PEERB".into()), site_id: "labs".into(), page: String::new() };

        // Within backoff (retry_at in the future) → render the cached error,
        // do NOT refetch.
        http.seed_failed(loc.clone(), ResolveError::PageMissing, f64::INFINITY);
        assert!(matches!(
            http.resolve(&loc, "http://labs.example"),
            ResolveOutcome::Ready(Err(ResolveError::PageMissing)),
        ));

        // Backoff elapsed (retry_at in the past) → drop back to a fresh
        // fetch (Loading → Pending), so a transient failure is recoverable.
        http.seed_failed(loc.clone(), ResolveError::PageMissing, -1.0);
        assert!(
            matches!(http.resolve(&loc, "http://labs.example"), ResolveOutcome::Pending),
            "an expired failure retries instead of staying a permanent error"
        );
    }

    #[test]
    fn section_index_links_are_root_absolute() {
        // The generated section index is rendered *on* the section page; its
        // child links MUST be root-absolute (`/{section}/{child}`) so that
        // directory-relative body resolution does not double the prefix on a
        // nested section (e.g. `guide/advanced` → `guide/guide/advanced/...`).
        let children = vec![
            ChildEntry { name: "intro".into(), is_page: true, is_section: false },
            ChildEntry { name: "advanced".into(), is_page: false, is_section: true },
        ];
        let page = section_index_page("guide", &children);
        assert!(page.body.contains("(/guide/intro)"), "child link not root-absolute: {}", page.body);
        assert!(page.body.contains("(/guide/advanced)"), "section link not root-absolute: {}", page.body);
        assert!(!page.body.contains("(./"), "no `./`-relative links may leak: {}", page.body);
    }

    /// A themed site whose sheet is over 16 KiB, published the way papers' are: the record beside the
    /// manifest, the sheet a POINTER asset, its blob closure at the content URLs.
    fn pointer_sheet_site() -> (
        crate::domain::content_site::http_poll::fixture::PublishedFixture,
        SiteManifest,
        Entity,
        crate::adapters::storage::asset_store::StagedAsset,
        String,
    ) {
        use crate::domain::content_site::http_poll::{content_url, fixture::PublishedFixture};
        let pid = "2Kpublisher";
        let mut fx = PublishedFixture::new("http://o");
        let mut manifest = SiteManifest::new("s", "S", "index", vec![]);
        manifest.theme = Some("/theme".into());
        let theme = entity_sdk_site::theme::Theme::from_json(
            r##"{"title":"T","values":{"background":"#0f1318"},"sheets":[{"ref":"assets/theme/theme.css","media_type":"text/css"}]}"##,
        )
        .unwrap()
        .to_entity();
        let css = ".graph-paper{color:#ff7a2e}\n".repeat(1000);
        let store: std::sync::Arc<dyn entity_store::ContentStore> = std::sync::Arc::new(entity_store::MemoryContentStore::new());
        let staged = crate::adapters::storage::asset_store::stage("text/css", css.clone().into_bytes(), &store).unwrap();
        assert!(staged.asset.pointer().is_some(), "the fixture must be the pointer case it exists for");
        fx.publish(&format!("{pid}/sites/s/theme.bin"), &theme);
        fx.publish(&format!("{pid}/sites/s/assets/theme/theme.css.bin"), &staged.asset.to_entity());
        for e in &staged.content {
            fx.put(content_url("http://o", &e.content_hash), entity_ecf::ecf_for_hash(&e.entity_type, &e.data));
        }
        (fx, manifest, theme, staged, css)
    }

    /// ⛔ **meta `-21-o` BR-21o-1 (`B-436`): a site's sheet over 16 KiB never reached the window.** `site_look`
    /// compiles only inline bytes; a pointer came back *wanted*, `fetch_look` fetched the asset — the same
    /// pointer — and gave up, so every papers site drew its values on the renderer's page look. The static
    /// export, reading the source, drew it right, which is why the two disagreed.
    #[test]
    fn a_sheet_held_as_a_pointer_is_fetched_and_compiled() {
        let (fx, manifest, theme, _, css) = pointer_sheet_site();
        let src = crate::domain::content_site::http_poll::fixture::FixtureBinSource(fx);
        let FetchedLook { look, assets, content } =
            crate::domain::feed::feed_read::block_on(fetch_look(&src, "http://o", "2Kpublisher", "s", &manifest, &|_| {}));
        assert_eq!(look.theme, Some(theme));
        let sheet = look.sheet.expect("the pointer sheet compiles");
        assert!(sheet.contains(".graph-paper{color:#ff7a2e}"), "the publisher's sheet, not the renderer's");
        assert!(sheet.len() >= css.len());
        assert!(!content.is_empty(), "the sheet's closure joins `content`, so the cache keeps it");
        assert!(assets.iter().any(|(n, a)| n == "theme/theme.css" && a.pointer().is_some()), "cached as published");
    }

    /// ⛔ **The operator on entitysystem.org, 12-22 (aa): the first load was slow and drawn in our colours.** The
    /// live home's 9 figures came one request after another, 45 in a row, and the look after them: the page at
    /// 8.7 s. Every figure is now in flight at once, and the look is told to the shell before any figure lands.
    #[test]
    fn a_pages_figures_are_fetched_together_and_the_look_comes_first() {
        use crate::base::site_format::SiteAsset;
        use std::cell::{Cell, RefCell};
        let (mut fx, manifest, theme, _, _) = pointer_sheet_site();
        let figures = 6;
        let body: String = (0..figures).map(|i| format!("::embed[f]{{ref=assets/figures/f{i}.svg}}\n\n")).collect();
        fx.publish("2Kpublisher/sites/s/manifest.bin", &manifest.to_entity());
        fx.publish("2Kpublisher/sites/s/pages/index.bin", &SitePage::markdown("Home", &body).to_entity());
        for i in 0..figures {
            let svg = SiteAsset::inline("image/svg+xml", format!("<svg id='{i}'/>").into_bytes());
            fx.publish(&format!("2Kpublisher/sites/s/assets/figures/f{i}.svg.bin"), &svg.to_entity());
        }

        // Each request answers on its second poll, as a network does after a round trip, and the peak of
        // requests outstanding together is recorded.
        struct Slow {
            fx: crate::domain::content_site::http_poll::fixture::FixtureBinSource,
            open: Rc<Cell<usize>>,
            peak: Rc<Cell<usize>>,
            done: Rc<RefCell<Vec<String>>>,
        }
        impl BinSource for Slow {
            fn get(
                &self,
                url: String,
                f: super::super::http_poll::Freshness,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, PollError>>>> {
                let mut answer = Some(self.fx.get(url.clone(), f));
                let (open, peak, done) = (self.open.clone(), self.peak.clone(), self.done.clone());
                open.set(open.get() + 1);
                peak.set(peak.get().max(open.get()));
                let mut polled = false;
                Box::pin(std::future::poll_fn(move |cx| {
                    if !std::mem::replace(&mut polled, true) {
                        cx.waker().wake_by_ref();
                        return std::task::Poll::Pending;
                    }
                    let mut inner = answer.take().expect("polled once more after ready");
                    let std::task::Poll::Ready(r) = inner.as_mut().poll(cx) else { unreachable!("the fixture is ready") };
                    open.set(open.get() - 1);
                    done.borrow_mut().push(url.clone());
                    std::task::Poll::Ready(r)
                }))
            }
        }
        let (open, peak, done) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)), Rc::new(RefCell::new(Vec::new())));
        let src = Slow {
            fx: crate::domain::content_site::http_poll::fixture::FixtureBinSource(fx),
            open,
            peak: peak.clone(),
            done: done.clone(),
        };
        // Each time the shell is told: (figures landed by then, the sheet in hand).
        let told = RefCell::new(Vec::new());
        let on_look = |m: &Obtained<SiteManifest>, look: &SiteLook| {
            assert_eq!(m.title, "S");
            assert_eq!(look.theme.as_ref(), Some(&theme), "the look told to the shell is the site's");
            let figures = done.borrow().iter().filter(|u| u.contains("/figures/")).count();
            told.borrow_mut().push((figures, look.sheet.is_some()));
        };
        let loc = Location { peer_id: Some("2Kpublisher".into()), site_id: "s".into(), page: String::new() };
        let rp = crate::domain::feed::feed_read::block_on(resolve_closure_with(&src, "http://o", &loc, &on_look))
            .expect("resolves");

        assert_eq!(rp.assets.iter().filter(|(n, _)| n.starts_with("figures/")).count(), figures, "every figure");
        assert!(rp.look.sheet.is_some(), "and the sheet");
        let told = told.into_inner();
        assert_eq!(told.first(), Some(&(0, false)), "the record reached the shell first, before its sheet and any figure");
        assert_eq!(told.last(), Some(&(figures, true)), "and the sheet after it, the figures not waiting on it: {told:?}");
        assert!(peak.get() >= figures, "the figures were in flight together: peak {} for {figures}", peak.get());
    }

    /// The cached visit: the record and the pointer asset at their paths in my store, the closure in my content
    /// store — the same sheet as the first visit, and none without the closure (a pointer stays wanted).
    #[test]
    fn a_cached_pointer_sheet_compiles_from_the_content_store() {
        let (_, manifest, theme, staged, _) = pointer_sheet_site();
        let prefix = paths::site_prefix("2Kpublisher", "s");
        let held: HashMap<String, Entity> = HashMap::from([
            (format!("{prefix}theme"), theme),
            (format!("{prefix}assets/theme/theme.css"), staged.asset.to_entity()),
        ]);
        let read = |p: &str| held.get(p).cloned();
        let closure = |h: &Hash| staged.content.iter().find(|e| &e.content_hash == h).cloned();
        let look = SiteLook::via(&manifest, "2Kpublisher", "s", &read, &closure);
        assert!(look.sheet.is_some_and(|s| s.contains(".graph-paper")), "compiled from the held closure");
        let none = SiteLook::via(&manifest, "2Kpublisher", "s", &read, &|_| None);
        assert!(none.theme.is_some() && none.sheet.is_none(), "no closure: the values, and no sheet");
    }
}
