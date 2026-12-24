//! The site surface's owner group (`PLAN-2026-11-20-a` P6, slice 3): the Site
//! Mode overlay applied to the DOM each frame, its render, and the boot's
//! fire-and-forget refresh of every registered origin's manifests.
//!
//! Its state is [`SiteSurface`], one field of [`EntityApp`] (plan §3b Q2). Only
//! the overlay is `pub(super)`: boot and action dispatch navigate it. The rest
//! is reached through the methods below, so who may change the visible surface
//! is answered here.

#[cfg(target_arch = "wasm32")]
use super::EntityApp;
#[cfg(target_arch = "wasm32")]
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// The Site Mode surface's state.
#[cfg(target_arch = "wasm32")]
pub(super) struct SiteSurface {
    /// Closures for the always-on status-bar Site Mode toggle (light DOM,
    /// outside the shadow root). Kept alive for the page lifetime —
    /// dropping the app drops these (D12). Wired once at boot; never read
    /// again (the field IS the keep-alive, hence the `_`).
    _toggle_closures: crate::shell::windowing::window::ClosureVec,
    /// Last session config applied to the DOM, so [`SiteSurface::apply`]
    /// only touches the container class / toggle when it actually
    /// changed (cheap idempotent guard against per-frame churn).
    ///
    /// **Not a cache of the tree** (P6 audit 2, 2026-11-23): `session_config::read`
    /// runs every frame and this is compared against it, so a stale or cold read
    /// converges on the next frame. It records what the DOM SHOWS, which is the
    /// one thing `ToggleSiteMode` must negate (the visible surface, not the
    /// stored flag a `?site=` override desyncs from it).
    last_state: Option<crate::shell::session_config::SessionConfig>,
    /// The Site Mode overlay surface — renders the active content site
    /// into `#site-layer` while the overlay is active. `Some` whenever
    /// the DOM renderer initialized. Distinct from any Content Site
    /// *window*: app-level nav state, reuses the same renderer.
    pub(super) overlay: Option<crate::shell::dom::site_overlay::SiteOverlay>,
    /// Set when a `?site=` deep link booted us straight into the site overlay
    /// ([F3]). Forces the overlay on for THIS session without touching the
    /// durable config (ephemeral, like the `?boot_window=` maximize override) —
    /// `SiteSurface::apply` ORs this into the per-frame `active`, so a normal
    /// reload (no `?site=`) honors the persisted surface.
    deeplink_active: bool,
    /// Set when an `?open=` link opened a window at boot ([`SiteSurface::set_aside_for_link`]): the overlay is
    /// off for THIS session so the window the link names is what the visitor sees. Never persisted, so a plain
    /// reload honours the deployment's surface. A `?site=` hold and a locked deployment both win over it.
    link_aside: bool,
    /// Set when the URL carries `?chrome=1` ([`chrome_override`]) — the operator
    /// escape out of a locked (strict-site) deployment. Forces the chrome
    /// surface + exposes the toggle + bypasses the lock guard for this session
    /// only (never persisted), so a kiosk lock is never a one-way door. Read
    /// synchronously at construction so it's honored from the very first frame,
    /// even before `boot_load` resolves the durable config.
    chrome_override: bool,
}

/// `?chrome=1` — the **operator escape hatch** out of a locked (strict-site)
/// deployment. A kiosk lock (`site_mode.locked`, no toggle) is correct for a
/// shipped content site, but without an escape it's a one-way door: if the
/// home goes unreachable, or the author just wants to reach Settings, there is
/// no discoverable way back to chrome (the BUG-1 strand, inverted). This flag
/// forces the chrome surface + exposes the toggle + bypasses the lock guard for
/// **this session only** — never persisted (mirrors `?boot_window=` / `?site=`,
/// read at boot, never written durably). So a locked deployment is always
/// recoverable: append `?chrome=1` to the URL → land in chrome → fix the config.
#[cfg(target_arch = "wasm32")]
fn chrome_override() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|s| {
            s.trim_start_matches('?')
                .split('&')
                .any(|part| matches!(part, "chrome=1" | "chrome" | "unlock=1" | "unlock"))
        })
        .unwrap_or(false)
}

#[cfg(target_arch = "wasm32")]
impl SiteSurface {
    /// `toggle_closures` keep the status-bar toggle wired by
    /// `dom::util::wire_site_toggle`; `overlay` is `None` without a DOM.
    pub(super) fn new(
        toggle_closures: crate::shell::windowing::window::ClosureVec,
        overlay: Option<crate::shell::dom::site_overlay::SiteOverlay>,
    ) -> Self {
        Self {
            _toggle_closures: toggle_closures,
            last_state: None,
            overlay,
            deeplink_active: false,
            link_aside: false,
            // Read the escape hatch synchronously at boot so it's honored from
            // the first frame (a locked deployment must be recoverable even if
            // boot_load is slow / the home is unreachable).
            chrome_override: chrome_override(),
        }
    }

    /// Is the site (not chrome) the surface the DOM shows now? The last
    /// APPLIED state, which is what a toggle must negate.
    pub(super) fn showing_site(&self) -> bool {
        self.last_state.as_ref().is_some_and(|s| s.active)
    }

    /// `?chrome=1` is in force this session.
    pub(super) fn chrome_override(&self) -> bool {
        self.chrome_override
    }

    /// Hold the overlay on for this session (a `?site=` deep link), if there
    /// is an overlay to hold.
    pub(super) fn hold_deeplink(&mut self) {
        self.deeplink_active = self.overlay.is_some();
    }

    /// Set the overlay aside for this session: an `?open=` link opened a window (the link's own intent).
    pub(super) fn set_aside_for_link(&mut self) {
        self.link_aside = true;
    }

    /// An explicit toggle releases the `?site=` hold and an `?open=` link's set-aside (see `ToggleSiteMode`).
    pub(super) fn release_deeplink(&mut self) {
        self.deeplink_active = false;
        self.link_aside = false;
    }
}

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// Fire-and-forget cache-awareness: for each registered foreign origin,
    /// fetch its `sites.list` and bring the MANIFEST of every site it lists **up
    /// to date** — written into MY store at the natural
    /// `/{foreign}/sites/{site}/manifest` cached-foreign address + a provenance
    /// record, exactly like the resolver's on-navigate write-through
    /// ([`crate::domain::content_site::resolver`] `persist_to_cache`), but eagerly and
    /// for ALL sites. This is what lets [`crate::domain::content_site::discovery::scan_local_sites`]
    /// enumerate a freshly-published peer's whole site set so the directory rail
    /// shows every site up front. Manifest-only (lightweight); page bodies fetch
    /// lazily on first visit. Borrows nothing across the await — grabs a
    /// `'static` writer handle + the origin roster first (the
    /// `refresh_site_index` pattern).
    ///
    /// # It used to skip manifests it already held, and that was the defect
    ///
    /// The sync snapshot taken up front used to be a **presence set**, and a
    /// site in it was skipped outright — so a returning profile's directory rail
    /// showed whatever titles it first saw, for the life of the profile, while
    /// its sibling [`crate::domain::content_site::discovery::warm_peer_sites`] refetched
    /// every manifest unconditionally. Two functions that each other's comments
    /// call siblings, disagreeing about when a copy is current.
    ///
    /// The snapshot is now a **pin set** ([`foreign_cache::held_set`]): the
    /// per-site request that says whether anything moved is always issued (58
    /// bytes, `no-store`), and only the *body* is skipped when it did not. Blast
    /// radius of the old behaviour, stated because it is smaller than it sounds:
    /// page bodies were never affected — `resolve_closure_via` is a pure-network
    /// two-hop — so what went stale was the directory listing, not the content.
    pub(super) fn precache_origin_sites(&self, me: &str) {
        use crate::domain::content_site::foreign_cache::{self, Currency, ForeignArtifact};
        use crate::domain::content_site::{cache, discovery, http_poll, origins};

        // Not a publisher the deployment lists for its apps only (`B-257`
        // chunk 4) — the same filter `warm_peer_sites`' caller uses.
        let origins_list =
            origins::site_warm_targets(&self.peer_manager, me, origins::list_origins(&self.peer_manager, me));
        // What we currently hold, as PINS rather than as a presence set — see
        // the doc comment. Foreign sites only; our own are not fetched over HTTP.
        let held_artifacts: Vec<ForeignArtifact> =
            discovery::scan_local_sites(&self.peer_manager, me)
                .into_iter()
                .filter(|r| !r.owned)
                .flat_map(|r| discovery::with_theme(r.peer, r.site))
                .collect();
        let held = foreign_cache::held_set(&self.peer_manager.folder_peer(me), &held_artifacts);
        let Some(writer) = self.peer_manager.dispatch_handle(me) else {
            return;
        };
        let me = me.to_string();
        wasm_bindgen_futures::spawn_local(async move {
            let src = http_poll::FetchBinSource;
            for (foreign, origin) in origins_list {
                if foreign == me {
                    continue; // owned sites are already local
                }
                let Ok(site_ids) = http_poll::fetch_sites_list(&src, &origin, &foreign).await
                else {
                    tracing::debug!(peer = %foreign, "precache: peer exposes no sites.list — skipping enumeration");
                    continue;
                };
                let (mut fetched, mut current) = (0usize, 0usize);
                for site in &site_ids {
                    discovery::refresh_held_theme(
                        &src, &writer, &held, &origin, &foreign, site, entity_sdk::exchange::Trigger::Startup,
                    )
                    .await;
                    let what =
                        ForeignArtifact::Manifest { peer: foreign.clone(), site: site.clone() };
                    match foreign_cache::ensure_current(
                        &src,
                        &writer,
                        held.get(&what),
                        &origin,
                        &what,
                        entity_sdk::exchange::Trigger::Startup,
                    )
                    .await
                    {
                        // `ensure_current` wrote the manifest; the provenance
                        // record is ours to keep beside it — it is what the rail
                        // reads for "which host served this", and (see
                        // `warm_site_writes`) it is the dirty signal every Site
                        // Browser watches unconditionally.
                        //
                        // Written only on a real change: rewriting an unchanged
                        // record every boot is a durable write per site per boot
                        // that nothing decides on (D9), and it would flip every
                        // open Site Browser dirty on every boot.
                        Currency::Fetched(manifest_ent) => {
                            fetched += 1;
                            let prov = cache::CacheProvenance {
                                last_reconciled: super::now_ms().unwrap_or(0.0) as u64,
                                pinned_root_hash: cache::manifest_hash_hex(&manifest_ent),
                                source_transport: origin.clone(),
                            };
                            writer.put_detached(
                                cache::provenance_path(&me, &foreign, site),
                                prov.to_entity(),
                            );
                        }
                        Currency::Unchanged => current += 1,
                        Currency::NotKept(e) => tracing::warn!(
                            peer = %foreign, site = %site, error = %e,
                            "precache: the fetched manifest was not kept"
                        ),
                        Currency::Unavailable(o) => tracing::debug!(
                            peer = %foreign, site = %site, outcome = ?o,
                            "precache: manifest check failed — the copy we hold stands"
                        ),
                        // A manifest is not resolved through the root yet (`B-280`'s second half).
                        Currency::Unbound => tracing::info!(peer = %foreign, site = %site, "precache: the signed root does not bind this manifest"),
                        // A timer's answer; the boot sweep runs at start-up.
                        Currency::NotLooked => {}
                    }
                }
                // Printed unconditionally, including the zero case: this is the
                // boot sweep's price, and a measurement that only speaks when it
                // is interesting cannot tell a cheap sweep from one that did not
                // run (the standing "a budget prints on success" rule).
                tracing::info!(
                    peer = %foreign, fetched, current, listed = site_ids.len(),
                    "precache: {fetched} manifest(s) fetched, {current} already current"
                );
            }
        });
    }

}

#[cfg(target_arch = "wasm32")]
impl SiteSurface {
    /// Apply the site-overlay surface to the DOM: container mode class +
    /// status-bar toggle (visibility + symbol). Cheap idempotent guard:
    /// no-ops when the config is unchanged since last frame. The overlay
    /// *content* is rendered separately
    /// ([`EntityApp::render_site_overlay`]).
    ///
    /// Maximize is **independent** of this: a maximized window is a
    /// `position: fixed` full-viewport surface (the `.maximized` CSS rule)
    /// that covers everything — including the status bar — on top, and you
    /// can only maximize from windowed chrome, so the two surfaces never
    /// fight. This stays site-only.
    pub(super) fn apply(&mut self, peers: &Peers) {
        let pid = peers.system_peer_id().to_string();
        let mut cfg = crate::shell::session_config::read(peers, &pid);
        // A `?site=` deep link ([F3]) forces the overlay on for this session,
        // without persisting — OR it into the per-frame `active` read.
        if self.deeplink_active {
            cfg.active = true;
        } else if self.link_aside && !cfg.site_mode.locked {
            // An `?open=` link's window, not the site, is what this visit asked for. Not over a locked
            // (strict-site) deployment: that has no road back to the site, and `?chrome=1` is its escape.
            cfg.active = false;
        }
        // `?chrome=1` ([`chrome_override`]) is the operator escape from a locked
        // deployment: force the chrome surface AND expose the toggle/site so the
        // operator can reach Settings (and dip back into the site if they want).
        // Ephemeral — only mutates this per-frame read, never the durable config.
        // Wins over the deep-link force above (an explicit "get me out").
        if self.chrome_override {
            cfg.active = false;
            cfg.site_mode.enabled = true;
            cfg.site_mode.show_toggle = true;
            // The escape forces the CHROME surface for this per-frame read, so
            // the toggle-visibility gate below re-exposes the toggle even for a
            // Window/Site deployment (the operator explicitly asked for chrome).
            cfg.boot_surface = crate::shell::session_config::BootSurface::Chrome;
        }
        if self.last_state.as_ref() == Some(&cfg) {
            return;
        }
        crate::shell::dom::util::set_container_mode(if cfg.active {
            "mode-site"
        } else {
            "mode-dom"
        });
        // In Site Mode the overlay fills the whole page — hide the status
        // bar so it reads as a real site; the "Exit Site" control lives in
        // the rendered site's nav bar (see dom::content_site, Overlay host).
        // The status-bar toggle is the chrome-side site entry point — shown
        // only when the toggle is exposed AND a site is actually available
        // (no site configured ⇒ inert, so it can't drop you into an empty
        // surface).
        crate::shell::dom::util::set_status_bar_visible(!cfg.active);
        crate::shell::dom::util::set_site_toggle(cfg.status_toggle_visible(), cfg.active);
        self.last_state = Some(cfg);
    }
}

#[cfg(target_arch = "wasm32")]
impl EntityApp {

    /// Render the active content site into `#site-layer` (the overlay's
    /// own equality guard skips no-op rebuilds). Called each frame while
    /// the overlay is active.
    pub(super) fn render_site_overlay(&mut self) {
        let Some(dom) = self.dom.as_ref() else {
            return;
        };
        let sink = dom.action_sink();
        let repaint = dom.repaint_handle();
        if let Some(overlay) = self.site.overlay.as_mut() {
            overlay.render(&self.peer_manager, sink, repaint);
        }
    }
}
