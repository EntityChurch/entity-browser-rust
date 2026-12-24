//! Per-domain deployment config (boot-closure cut 2b).
//!
//! The architecture for *"one tool, published to N CDN domains, each with a
//! different home site / posture / origins"* is **one generic WASM bundle plus
//! a small per-domain config file fetched at boot** — NOT a 3.6M WASM rebuild
//! per domain. At boot the SPA `GET`s the well-known [`DEPLOYMENT_CONFIG_PATH`] from
//! its own origin; if served, it shapes the cold-boot config.
//!
//! ## Precedence (highest wins)
//!
//! 1. URL overrides (`?site=`, `?boot_window=` — dev/showcase, never persisted).
//! 2. **Durable persisted session config** (a returning user's own settings).
//! 3. **This fetched config** (the per-domain deployment posture).
//! 4. **Build-time defaults** (`ENTITY_STARTUP_SURFACE` + `ENTITY_HOME_*` —
//!    cut 2a, the testing path).
//! 5. Hard default (chrome, local demo).
//!
//! So a fetched config only shapes a **cold** boot (no durable config yet);
//! a returning user's persisted config always wins ([`crate::shell::app::EntityApp::boot_load`]
//! only fetches when the durable config is absent). The build-time env vars are
//! the *fallback under* the fetched config, not a competitor — a generic bundle
//! with empty `ENTITY_HOME_*` defers entirely to `/entity-deployment.json`.
//!
//! ## Honesty (D16)
//!
//! The fetch is read-only HTTP. Any failure — not served (404), unreachable,
//! unparseable — is a **silent fall-through** to the build-time defaults
//! ([`fetch`] returns `None`); it never blocks or fails boot. A default build
//! served without the file boots byte-identically to before this cut.
//!
//! The pure parse / apply / resolve logic is native-testable; only [`fetch`]
//! is wasm-only.

use std::collections::BTreeMap;

use crate::shell::session_config::{
    boot_default, boot_surface_from, home_origin_default, home_site_default, BootSurface,
    SessionConfig, SiteRef,
};

/// Well-known origin path the SPA fetches at boot. Emitted by
/// `make site --deployment-config` next to the published content.
pub const DEPLOYMENT_CONFIG_PATH: &str = "/entity-deployment.json";

/// A partial site-mode posture override — only the fields the deployment
/// config actually specified. Merged onto the base config's posture in
/// [`DeploymentConfig::apply_to`] (absent field = inherit the base).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteModeOverride {
    pub enabled: Option<bool>,
    pub show_toggle: Option<bool>,
    pub locked: Option<bool>,
}

impl SiteModeOverride {
    fn is_empty(&self) -> bool {
        self.enabled.is_none() && self.show_toggle.is_none() && self.locked.is_none()
    }
}

/// The parsed per-domain deployment config. Every field is optional so a
/// partial config is valid (it overrides only what it names; the rest comes
/// from the build-time defaults below it in the precedence chain).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeploymentConfig {
    /// The startup **surface** (`chrome` / `site` / `window`) — the primary
    /// axis that replaced the old `profile` preset. Absent = inherit the base
    /// (build-time) surface. Paired with `window_type` when `surface == "window"`.
    pub surface: Option<String>,
    /// The window type to boot maximized when `surface == "window"` (e.g.
    /// `"Site Browser"`). Ignored for other surfaces.
    pub window_type: Option<String>,
    /// **What that window is aimed at** — an `APP-CONVENTION-REFERENCE` §3.1
    /// address string (`entity+ref://{peer}/{path}`). Ignored for other surfaces.
    ///
    /// This is the one-field gap
    /// `DESIGN-2026-09-12-BROWSING-WITHOUT-PRIVILEGING-A-CONVENTION` §2 measured:
    /// before it, a deployment could boot the Feed window and had **no way to say
    /// whose feed**, because the surface carried a window kind and a peer and no
    /// address. Zero parsed keys here named a convention, and that is still true
    /// — this one names an *address*, which is the generic form.
    ///
    /// Unparseable → dropped with a log line, and the window still opens. A
    /// deployer who mis-typed an address should get their viewer, not chrome.
    pub window_target: Option<String>,
    /// **What a first visit opens** (`B-134` increment 2, the link design's
    /// §4): `[{"open": "app:sudoku"}, {"layout": "reading"}]` — the same steps
    /// a `?open=` / `?layout=` link takes, in order, read by
    /// [`crate::domain::open_link::expand`]. Applied once, on a profile's **first**
    /// visit, after the `surface`: by the second, the windows are the person's
    /// and restoring them is what a return visit does. Unknown steps are
    /// dropped at parse with a log line (MUST-ignore, design §1).
    pub startup: Vec<crate::domain::open_link::Step>,
    /// **Named step lists** a `?layout=<name>` link, a `startup` step, or
    /// another layout applies. Read live from the document every boot and
    /// stored nowhere, so a deployer who edits one changes what the next link
    /// opens.
    pub layouts: BTreeMap<String, Vec<crate::domain::open_link::Step>>,
    /// The startup site — where a `Site` boot lands / the home toggle opens.
    pub home_site: Option<SiteRef>,
    /// `target-peer-id → HTTP origin` — where each hosting peer's published
    /// artifacts live. Seeds the site-origin registry so the resolver
    /// HTTP-polls them. An empty origin string = same-origin (relative fetch),
    /// the common CDN case where the SPA and the static tree share a domain.
    pub origins: BTreeMap<String, String>,
    /// Partial overlay-posture override (merged onto the profile preset).
    pub site_mode: SiteModeOverride,
    /// Phase-1 fast-paint kill switch override.
    pub fast_paint: Option<bool>,
    /// Capability-posture override (MAP §10 item 1b): force peer creation
    /// on/off independent of the surface, so a `chrome` deployment can still
    /// disable creation without becoming a locked site. Merges onto the base
    /// config like `site_mode`.
    pub peer_creation_enabled: Option<bool>,
    /// **This resolver's own ceiling on a name binding's lifetime, in ms** —
    /// `EXTENSION-REGISTRY` §6a's resolver-side TTL bound (1.11).
    ///
    /// A deployment knob rather than a constant because arch writes no number
    /// and neither do we: there is no defensible one, and baking one in makes
    /// every unconfigured deployment *look* configured. Absent = no ceiling
    /// declared, which is conformant (§6a makes it a MAY, and a MUST only once
    /// declared) and is what we ship.
    ///
    /// It is the half that protects **us**: a ceiling the registry enforces
    /// cannot defend a consumer against that registry. Setting it shortens the
    /// window in which a withheld revocation still resolves across a cold start
    /// — the one bound our per-session `seq` floor cannot supply.
    pub name_resolver_max_ttl_ms: Option<u64>,
    /// **The registry this deployment seeds as a pin** — `EXTENSION-REGISTRY`
    /// §7.4's *"preloaded Entity System Registry"*, which is the whole distance
    /// between "we built a naming system" and "a user who types nothing can use
    /// it".
    ///
    /// `{"peer_id": "...", "origin": "..."}`. The peer-id is the trust decision
    /// and the only required half (canonical form embeds the public key); an
    /// empty/absent origin means same-origin, like the `origins` map. A pin with
    /// no peer-id is **dropped**, not completed from the origin: pinning an
    /// origin would trust the origin, which is the one thing this chain never
    /// does.
    pub name_registry_pin: Option<crate::shell::session_config::RegistryPin>,
    /// **`retired-peer-id → replacement-peer-id`, declared by the deployer** —
    /// the succession the client cannot infer.
    ///
    /// The home peer's re-key is inferable because `home_site.peer_id` is a
    /// *single slot*: a new value in it means the old one was replaced, and
    /// that inference is what `session_config::decide_home` already runs. The
    /// `origins` map has no such property — a key disappearing while another
    /// appears is ambiguous between *"A re-keyed to B"* and *"tenant A left as
    /// tenant B joined"*, and guessing wrong writes a supersession that rewrites
    /// every stored reference to a peer that is alive. That is F2's brick with a
    /// wider trigger, which is why this is **declared and never inferred**
    /// (`DESIGN-RESILIENCE…` §1.1f item 1).
    ///
    /// The deployer is the only party who knows, and they are also the party the
    /// re-key belongs to. The home-peer inference stays as the one case that
    /// works without this field — it is the deployed one, and this field does
    /// not replace it.
    ///
    /// Two malformed shapes are dropped at parse rather than defended against
    /// downstream, matching [`crate::adapters::storage::peer_supersession::record`]'s own rules: an
    /// entry with an empty side, and a self-loop (`A → A`).
    pub superseded: BTreeMap<String, String>,
    /// ⭐ **`apps_only` — publishers in `origins` this domain lists for their
    /// APPS only** (`B-257` chunk 4, design §5 Q2). Each is registered and on
    /// My apps like any other, but boot does not fetch its **sites**
    /// (`warm_peer_sites`), so listing a publisher's apps does not fill this
    /// domain's Site Browser with that publisher's sites (`B-80`). A peer named
    /// here and absent from `origins` means nothing. Boot writes it onto the
    /// origin rows, so it holds on a boot that reads no document. Set it with `publish
    /// --register-apps-origin=PEER@ORIGIN`.
    pub apps_only: std::collections::BTreeSet<String>,
    /// **`app_theme` — this domain's default app theme** (meta `-21-o` BR-21o-2): a compiled-in theme's
    /// name (a hand-set palette or one of papers' site styles). A default on a load where the person has
    /// chosen none; their choice always wins (`theme_tokens::effective_theme`). An unknown name is ignored
    /// there, so a document naming a theme a later build drops still boots. Set it with
    /// `publish --app-theme=NAME`.
    pub app_theme: Option<String>,
}

impl DeploymentConfig {
    /// Parse a deployment config from JSON. Tolerant: unknown keys are
    /// ignored, missing/empty fields stay `None`, and a `home_site` without a
    /// non-empty `site` id is dropped (the overlay always needs a site to point
    /// at). Returns `None` only when the document isn't a JSON object at all —
    /// the caller treats that as "no config" (D16 silent fall-through).
    pub fn parse(json: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(json).ok()?;
        let obj = value.as_object()?;
        let mut cfg = DeploymentConfig::default();

        // The surface axis (`chrome` / `site` / `window`) + its window type.
        // Kept as strings and validated at apply time (`boot_surface_from` is
        // garbage-tolerant → unknown falls back to Chrome), mirroring how every
        // other field here is tolerant of partial/unknown input.
        if let Some(s) = obj.get("surface").and_then(|v| v.as_str()) {
            let s = s.trim();
            if !s.is_empty() {
                cfg.surface = Some(s.to_string());
            }
        }
        if let Some(w) = obj.get("window_type").and_then(|v| v.as_str()) {
            let w = w.trim();
            if !w.is_empty() {
                cfg.window_type = Some(w.to_string());
            }
        }
        // Kept as a STRING here and parsed at apply time, like `surface` and
        // `window_type` beside it: this struct is what the document said, and
        // deciding whether it is readable belongs with the other validation.
        if let Some(t) = obj.get("window_target").and_then(|v| v.as_str()) {
            let t = t.trim();
            if !t.is_empty() {
                cfg.window_target = Some(t.to_string());
            }
        }

        // The startup steps and the named layouts (`B-134` inc. 2) — the link
        // vocabulary, so `open_link` reads them, and the publisher's read-back
        // calls the same function.
        (cfg.startup, cfg.layouts) = crate::domain::open_link::deployment_links(obj);

        if let Some(hs) = obj.get("home_site").and_then(|v| v.as_object()) {
            let field = |k: &str| hs.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let site = field("site");
            if !site.is_empty() {
                cfg.home_site = Some(SiteRef {
                    peer_id: field("peer"),
                    id: site,
                    loc: field("loc"),
                });
            }
        }

        if let Some(origins) = obj.get("origins").and_then(|v| v.as_object()) {
            for (peer, origin) in origins {
                if let Some(o) = origin.as_str() {
                    cfg.origins.insert(peer.clone(), o.trim().to_string());
                }
            }
        }

        if let Some(list) = obj.get("apps_only").and_then(|v| v.as_array()) {
            cfg.apps_only =
                list.iter().filter_map(|v| v.as_str()).map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect();
        }

        if let Some(sm) = obj.get("site_mode").and_then(|v| v.as_object()) {
            cfg.site_mode = SiteModeOverride {
                enabled: sm.get("enabled").and_then(|v| v.as_bool()),
                show_toggle: sm.get("show_toggle").and_then(|v| v.as_bool()),
                locked: sm.get("locked").and_then(|v| v.as_bool()),
            };
        }

        cfg.app_theme =
            obj.get("app_theme").and_then(|v| v.as_str()).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);

        cfg.fast_paint = obj.get("fast_paint").and_then(|v| v.as_bool());
        cfg.peer_creation_enabled = obj.get("peer_creation_enabled").and_then(|v| v.as_bool());
        // A zero or negative ceiling is dropped rather than honored: it would
        // expire every binding instantly and read as "the registry is broken",
        // which is the same failure shape as emitting `ttl` in seconds.
        cfg.name_resolver_max_ttl_ms =
            obj.get("name_resolver_max_ttl_ms").and_then(|v| v.as_u64()).filter(|ms| *ms > 0);

        // The §7.4 preload. Tolerant like everything else here, and dropped
        // whole when the peer-id is missing — an origin alone is not a pin.
        cfg.name_registry_pin = crate::base::deployment::RegistryPin::from_deployment(obj);

        // Declared succession (§1.1f item 1). Tolerant like `origins`, and
        // filtered on the way in: an empty side or a self-loop is not a
        // supersession, and admitting one here would make `resolve`'s
        // cycle guard load-bearing for a case the document could simply not
        // have expressed.
        if let Some(sup) = obj.get("superseded").and_then(|v| v.as_object()) {
            for (retired, replacement) in sup {
                let Some(replacement) = replacement.as_str() else {
                    continue;
                };
                let retired = retired.trim();
                let replacement = replacement.trim();
                if retired.is_empty() || replacement.is_empty() || retired == replacement {
                    continue;
                }
                cfg.superseded.insert(retired.to_string(), replacement.to_string());
            }
        }

        Some(cfg)
    }

    /// **The peer this document names as its home publisher**, or `""` when it
    /// declines to say (including the empty-`peer` sentinel, which means *this
    /// profile's own peer* and is not a claim about the domain).
    ///
    /// The affirmation half of `peer_supersession::revalidate`'s input. Pure and
    /// named rather than inlined at the call site because getting it wrong
    /// deletes correct supersession records, which is the failure that leaves no
    /// trace.
    ///
    /// **Deliberately not the `origins` keys.** An `origins` entry says
    /// *reachable here*, and a retired peer stays reachable through a re-key
    /// transition on purpose — so treating one as an affirmation of currency
    /// contradicts the record the re-key just wrote. See
    /// [`crate::adapters::storage::peer_supersession::stale_against_declared`], which has the
    /// measurement.
    pub fn affirmed_home(&self) -> &str {
        self.home_site.as_ref().map(|h| h.peer_id.as_str()).unwrap_or("")
    }

    /// Whether this config carries anything actionable. An object that parsed
    /// but named nothing we understand is treated as "no config."
    pub fn is_empty(&self) -> bool {
        self.surface.is_none()
            && self.window_type.is_none()
            && self.startup.is_empty()
            && self.layouts.is_empty()
            && self.home_site.is_none()
            && self.origins.is_empty()
            && self.site_mode.is_empty()
            && self.fast_paint.is_none()
            && self.name_resolver_max_ttl_ms.is_none()
            && self.name_registry_pin.is_none()
            && self.peer_creation_enabled.is_none()
            && self.superseded.is_empty()
            && self.apps_only.is_empty()
            && self.app_theme.is_none()
    }


    /// Apply this deployment config over a `base` session config (the build
    /// default), producing the cold-boot config. A named `surface` sets the boot
    /// surface (with `window_type` for `window`); a named `home_site` overrides
    /// the startup site; `site_mode` fields merge onto the base posture;
    /// `fast_paint` / `peer_creation_enabled` override their fields. Anything the
    /// config doesn't name is inherited from `base` — there is no preset bundling
    /// anymore, so a locked kiosk spells out `surface`+`site_mode`+
    /// `peer_creation_enabled` explicitly (what publish emits). The caller
    /// re-derives the runtime `active` flag from the resulting `boot_surface`.
    pub fn apply_to(&self, base: SessionConfig) -> SessionConfig {
        let mut cfg = base;
        if let Some(home) = &self.home_site {
            cfg.home_site = home.clone();
            // **Stamp the provenance here, not at the call sites.** This is the
            // deployment's own writer — every path by which a document reaches
            // a `SessionConfig` goes through it — so the mark cannot be
            // forgotten by a caller added later (AP44). Its twin is
            // `session_config::set_home_site`, which stamps `User`.
            cfg.home_site_source = crate::shell::session_config::HomeSource::Deployment;
        }
        if self.name_resolver_max_ttl_ms.is_some() {
            cfg.name_resolver_max_ttl_ms = self.name_resolver_max_ttl_ms;
        }
        if self.name_registry_pin.is_some() {
            cfg.name_registry_pin = self.name_registry_pin.clone();
        }
        self.apply_posture_to(cfg)
    }

    /// **The posture half, gated per field on who set it** — `surface`,
    /// `site_mode`, `fast_paint`, `peer_creation_enabled`.
    ///
    /// # Why this is its own function — `BACKLOG.md` B-21
    ///
    /// `DESIGN-RESILIENCE…` §4.2 puts posture on the **publisher-owned** side and
    /// states the rule: *refresh every publisher-owned field that is not marked
    /// overridden, on every boot.* That rule needs to run on **every** boot that
    /// read a document, and `apply_to` runs on exactly one — the `FirstContact`
    /// arm. So the posture half is split out and called from both places, which
    /// is the only way there is **one** expression of *which posture fields are
    /// adopted and when* (C15). Inlining the per-field gates at the warm-boot
    /// call site instead would be the second expression, and the two would drift
    /// the first time a field was added.
    ///
    /// **What this replaced was a boot-ordinal heuristic**
    /// (`Refreshed::FirstContactOnly`): posture reached a profile only if it had
    /// never read a document. That asks *has this profile visited?* as a proxy
    /// for *did the user set this field?*, and the proxy is wrong at the end that
    /// matters — a visitor who never opened Settings had the deployer's own
    /// defaults frozen as though they had chosen them, so no later publish could
    /// correct a live domain for anybody who had ever loaded the page. D25: *a
    /// heuristic on the value is not provenance.*
    ///
    /// Idempotent, so the `FirstContact` arm applying the whole document and the
    /// warm-boot block applying posture again is not a conflict.
    pub fn apply_posture_to(&self, base: SessionConfig) -> SessionConfig {
        use crate::shell::session_config::posture;
        let mut cfg = base;
        let overridden = |f: &str| cfg.posture_overrides.is_overridden(f);
        // A named surface sets the boot surface directly; an unnamed one keeps
        // the build default's. The target peer is "" (system, resolved at boot)
        // — a per-domain config can't bake a runtime peer-id.
        if let Some(kind) = &self.surface {
            if !overridden(posture::SURFACE) {
                let wt = self.window_type.clone().unwrap_or_default();
                let target = self.window_target.clone().unwrap_or_default();
                cfg.boot_surface = boot_surface_from(kind, "", &wt, &target);
            }
        }
        if let Some(b) = self.site_mode.enabled {
            if !overridden(posture::SITE_MODE_ENABLED) {
                cfg.site_mode.enabled = b;
            }
        }
        if let Some(b) = self.site_mode.show_toggle {
            if !overridden(posture::SITE_MODE_SHOW_TOGGLE) {
                cfg.site_mode.show_toggle = b;
            }
        }
        if let Some(b) = self.site_mode.locked {
            if !overridden(posture::SITE_MODE_LOCKED) {
                cfg.site_mode.locked = b;
            }
        }
        if let Some(fp) = self.fast_paint {
            if !overridden(posture::FAST_PAINT) {
                cfg.fast_paint = fp;
            }
        }
        if let Some(pce) = self.peer_creation_enabled {
            if !overridden(posture::PEER_CREATION_ENABLED) {
                cfg.peer_creation_enabled = pce;
            }
        }
        cfg
    }

    /// **Posture this document declares that this profile will NOT adopt** —
    /// compared field-by-field against the profile that is actually booting.
    ///
    /// ⚠ **As of B-21 this means "the user overrode it", not "you have visited
    /// before".** It is called AFTER `apply_posture_to`, so every field the user
    /// did not set has already been adopted and cannot appear here; what is left
    /// is exactly the user's own choices. The implementation did not change —
    /// comparing *declared* against *effective* was already the self-guarding
    /// shape, and it kept being right when the rule under it was replaced. That
    /// is the argument for writing a report against observed state instead of
    /// against a classification.
    ///
    /// Each entry is `(field, declared, effective)`, and only fields where the
    /// two genuinely differ are returned: a declaration the profile already
    /// agrees with is not withheld from anybody and saying so would bury the
    /// rows that matter.
    ///
    /// # Why this exists
    ///
    /// `BACKLOG.md` **B-21**. The census is deliberate — posture is *not*
    /// routing, and a returning user may have changed how the app opens, which a
    /// later publish must not undo. **What was not deliberate is that nothing
    /// said so.** The boot log read `deployment-config: applied
    /// /entity-deployment.json surface = Some("window")`, which a deployer
    /// reasonably reads as *applied*, while the live domain declared
    /// `site_mode.show_toggle: false` against a profile logging
    /// `show_toggle = true`. ⚠ That line is emitted by `read_document` at FETCH
    /// time and means *served and parsed*; it is load-bearing as a gate marker
    /// (`tests/e2e_phase2_barrier_census.rs` pins the string, `rekey_scenario`
    /// asserts it) so it is not reworded here — this is the missing second half
    /// rather than a correction of the first.
    ///
    /// **A declaration that was read and then not adopted should say it was not
    /// adopted.** That is the whole claim; whether first-contact-only is the
    /// right rule for `site_mode` specifically is a separate, open question for
    /// the operator (B-21), and this reports today's behaviour either way.
    pub fn posture_not_adopted(
        &self,
        cfg: &crate::shell::session_config::SessionConfig,
    ) -> Vec<(&'static str, String, String)> {
        let mut out: Vec<(&'static str, String, String)> = Vec::new();

        // `surface`, `window_type` and `window_target` are one adoption branch
        // in `apply_to`, so they are compared as one value: reporting three rows
        // for a single withheld decision would overstate it.
        if let Some(kind) = &self.surface {
            let wt = self.window_type.clone().unwrap_or_default();
            let target = self.window_target.clone().unwrap_or_default();
            let declared =
                crate::shell::session_config::boot_surface_from(kind, "", &wt, &target);
            if declared != cfg.boot_surface {
                out.push((
                    "surface",
                    declared.describe(),
                    cfg.boot_surface.describe(),
                ));
            }
        }
        let mut flag = |name: &'static str, declared: Option<bool>, effective: bool| {
            if let Some(d) = declared {
                if d != effective {
                    out.push((name, d.to_string(), effective.to_string()));
                }
            }
        };
        flag("site_mode.enabled", self.site_mode.enabled, cfg.site_mode.enabled);
        flag("site_mode.show_toggle", self.site_mode.show_toggle, cfg.site_mode.show_toggle);
        flag("site_mode.locked", self.site_mode.locked, cfg.site_mode.locked);
        flag("fast_paint", self.fast_paint, cfg.fast_paint);
        flag(
            "peer_creation_enabled",
            self.peer_creation_enabled,
            cfg.peer_creation_enabled,
        );
        out
    }
}

// -- Shared resolution helpers (deployment config OVER build-time env) --------
//
// Used by both `boot_load` (post-peer config spine) and `boot_fast_paint`
// (pre-peer paint), so the precedence is defined once. Each takes an
// `Option<&DeploymentConfig>` (the fetch result) and falls back to the cut-2a
// build-time env defaults when the config is absent or silent on that field.

/// The effective startup site: the deployment config's `home_site`, else the
/// build-time `ENTITY_HOME_*` default (else the bundled local demo).
pub fn resolve_home_site(deployment: Option<&DeploymentConfig>) -> SiteRef {
    deployment
        .and_then(|d| d.home_site.clone())
        .unwrap_or_else(home_site_default)
}

/// The effective HTTP origin for `peer_id`: the deployment config's `origins`
/// entry, else the build-time `ENTITY_HOME_ORIGIN`. `None` = unknown (the home
/// won't resolve over HTTP unless its origin is registered elsewhere).
pub fn resolve_home_origin(deployment: Option<&DeploymentConfig>, peer_id: &str) -> Option<String> {
    deployment
        .and_then(|d| d.origins.get(peer_id).cloned())
        .or_else(home_origin_default)
}

/// Whether the effective deployment boots into the site overlay — the
/// deployment config's `surface`, else the build-time surface (`boot_default`).
/// This is what lets a **generic chrome bundle** fast-paint the site when the
/// per-domain config says `surface: "site"`, without a rebuild.
pub fn resolve_boots_into_site(deployment: Option<&DeploymentConfig>) -> bool {
    match deployment.and_then(|d| d.surface.as_deref()) {
        Some(kind) => boot_surface_from(kind, "", "", "") == BootSurface::Site,
        None => boot_default().active_from_boot_surface(),
    }
}

/// The SPA's own origin (`window.location.origin`), or `None` if unavailable.
/// The concrete value an empty / `self` configured origin expands to — so a
/// published config can say "this domain" without baking the domain in.
#[cfg(target_arch = "wasm32")]
pub fn same_origin() -> Option<String> {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .filter(|s| !s.is_empty())
}

/// Expand a configured origin to a concrete fetch base. An empty string or the
/// literal `self` means "this SPA's own origin" — the portable same-origin CDN
/// case (`make site --deployment-config` emits `""` when no cross-origin
/// `--live` is given), expanded here to `window.location.origin` at runtime. A
/// **root-relative** origin (`/{prefix}`) is the same-origin case **with a
/// hosting prefix**: a peer published under `{PREFIX}` on this very domain — so
/// it expands to `{own-origin}/{prefix}` (`make site --prefix=… ` without
/// `--live`). Any other value (a concrete `https://…`, e.g. a cross-origin host
/// or `{https://host}/{prefix}`) passes through. `None` only if same-origin is
/// wanted but unavailable.
#[cfg(target_arch = "wasm32")]
pub fn expand_origin(origin: &str) -> Option<String> {
    match origin.trim() {
        "" | "self" => same_origin(),
        rel if rel.starts_with('/') => {
            same_origin().map(|o| format!("{}{}", o.trim_end_matches('/'), rel))
        }
        concrete => Some(concrete.to_string()),
    }
}

/// **What the origin said when we asked for its deployment document.**
///
/// The read used to collapse four different things into one `None`: a 404, a
/// document that parsed but declared nothing, bytes we could not read, and
/// hearing nothing at all inside D23's deadline. **Only the first two are facts
/// about the deployment**; the last is a fact about the network and the third is
/// a fact about some bytes. Flattening them is the same conflation that runs
/// through this whole audit — `put_if_absent` could not tell *the user set this*
/// from *we wrote it last boot*, and a presence check could not tell *I have a
/// current copy* from *I have a copy* (D24). Here it means the line an incident
/// gets debugged from cannot say which happened.
///
/// **Note what this deliberately does NOT do.** The dossier that asked for this
/// also proposed *"a 404, once recorded, does not re-probe every boot."* That is
/// rejected, and stating why is the point of writing it down: a durable record
/// that the origin has no document, written because the origin said so once and
/// never re-examined, is **AP30 exactly** — and it would re-create the wedge one
/// layer up, because a deployment that ADDS `/entity-deployment.json` later
/// would never reach a returning profile. It would also undo map-B2, which
/// landed one commit ago specifically to make every warm boot re-read. The
/// efficiency it was reaching for is already delivered by boot's
/// `!config_was_absent` guard, which stops the *second* read within one boot —
/// the only re-probe that was ever real.
#[allow(clippy::large_enum_variant)] // built once per boot read and matched immediately, never stored in bulk; boxing adds an allocation for nothing
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentRead {
    /// The origin served a document that declares something we can use.
    Served(DeploymentConfig),
    /// **The origin answered, and it has no deployment document.** A **404 or
    /// 410**, or a document that parsed and declared nothing actionable. A
    /// *fact about the deployment*: it is generic-bundle-on-build-time-defaults
    /// by choice.
    ///
    /// **Only 404/410, and this is the line the first version of this enum got
    /// wrong** — it mapped every non-2xx here, so a 502 from a CDN reported as
    /// *"this deployment runs on build-time defaults by choice"*, which is a
    /// false claim about the deployer's intent and the wrong instruction to an
    /// operator. That is the exact conflation B3 exists to remove, one status
    /// family over. `PollError::NotFound` states the same rule for the content
    /// path and states it first; this is now consistent with it.
    NoDocument { status: u16 },
    /// **The origin answered with a failure** — a 5xx, a proxy error. It
    /// answered, so this is not [`Unheard`](Self::Unheard); but a server fault
    /// says *nothing* about whether a document exists, so it is not
    /// [`NoDocument`](Self::NoDocument) either. Retryable, like every origin
    /// fault that is not a deliberate 404.
    ///
    /// **No longer carries 403** — see [`Refused`](Self::Refused).
    OriginError { status: u16 },
    /// **The origin answered `403`: it will not serve this to us.**
    ///
    /// Split out of [`OriginError`](Self::OriginError) on 2026-09-11, adopting
    /// the replication proposal's finer taxonomy after we told them our five
    /// states were finer than their four — **they were finer than us here, and a
    /// correction you offered is one you owe.**
    ///
    /// The distinction is *whose fact it is*, which is the same axis every other
    /// arm of this enum is on: a 5xx is **the source's operation** and sends an
    /// operator to the origin's logs; a 403 is **the asker's authority** and
    /// sends them to the deployment's access rules. Two destinations, and an
    /// operator handed the wrong one goes and reads a healthy server's logs.
    ///
    /// ⚠ **403 only, deliberately.** 401 stays an `OriginError`: *you have not
    /// authenticated* is an invitation to try differently, and folding it in
    /// would make this arm mean *"anything about credentials"* rather than the
    /// one thing the taxonomy names. Widening is the direction that loses a
    /// distinction, and a row nobody has met yet is a row to leave alone.
    Refused { status: u16 },
    /// The origin answered with bytes we could not read. A fact about the
    /// **bytes** — a truncated or half-written file, a proxy error page served
    /// with a 200 — never a fact about whether a document exists.
    Unreadable { status: u16 },
    /// **Nothing was heard**: unreachable, aborted, or D23's deadline expired.
    /// A fact about nothing at all, and the one outcome from which no durable
    /// conclusion may ever be drawn (AP30 corollary (a)).
    Unheard,
}

impl DocumentRead {
    /// The usable config, if there is one. The shape every existing caller
    /// wants; the distinction above is for the caller that needs to *report*.
    pub fn into_config(self) -> Option<DeploymentConfig> {
        match self {
            Self::Served(cfg) => Some(cfg),
            _ => None,
        }
    }

    /// The same thing without consuming the read — for a caller that needs both
    /// the config *and* the outcome it arrived by, which is every caller that
    /// reports rather than acts.
    pub fn config(&self) -> Option<&DeploymentConfig> {
        match self {
            Self::Served(cfg) => Some(cfg),
            _ => None,
        }
    }

    /// A short stable tag for a structured log field — `served` / `not-served` /
    /// `unreadable` / `unheard`.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Served(_) => "served",
            Self::NoDocument { .. } => "not-served",
            Self::OriginError { .. } => "origin-error",
            Self::Refused { .. } => "refused",
            Self::Unreadable { .. } => "unreadable",
            Self::Unheard => "unheard",
        }
    }

    /// **Did the origin answer at all?** Literally: was there an HTTP response.
    /// True for everything but [`Unheard`](Self::Unheard).
    #[cfg_attr(not(test), allow(dead_code))] // the literal question, pinned by tests; no surface asks it yet
    pub fn origin_answered(&self) -> bool {
        !matches!(self, Self::Unheard)
    }

    /// **Is this a statement that the deployment has no document?**
    ///
    /// The *only* fact a caller may ever act on or write down, and it is
    /// narrower than "the origin answered": a 502 answered, and said nothing
    /// about whether a document exists. True for [`NoDocument`](Self::NoDocument)
    /// alone.
    ///
    /// Even then — see the module note — this may be **reported**, never
    /// cached: a deployment that adds `/entity-deployment.json` later must
    /// reach a returning profile (AP30).
    pub fn declares_no_document(&self) -> bool {
        matches!(self, Self::NoDocument { .. })
    }

    /// The sentence a human debugging an incident reads. **Each outcome says
    /// something different**, and that is the deliverable: the previous single
    /// `None` produced one line for a domain that ships no config on purpose and
    /// for a domain that could not be reached, which are opposite problems.
    pub fn describe(&self) -> String {
        match self {
            Self::Served(_) => format!("{DEPLOYMENT_CONFIG_PATH} applied"),
            Self::NoDocument { status } => format!(
                "the origin answered {status}: it serves no {DEPLOYMENT_CONFIG_PATH} — this \
                 deployment runs on build-time defaults by choice"
            ),
            Self::OriginError { status } => format!(
                "the origin answered {status} for {DEPLOYMENT_CONFIG_PATH} — a server fault, \
                 which says NOTHING about whether this deployment has a document"
            ),
            Self::Refused { status } => format!(
                "the origin answered {status} for {DEPLOYMENT_CONFIG_PATH} — it has one and \
                 will not serve it to us, which is an access rule and NOT a server fault"
            ),
            Self::Unreadable { status } => format!(
                "the origin answered {status} with a {DEPLOYMENT_CONFIG_PATH} we could not \
                 read — the file is malformed, not absent"
            ),
            Self::Unheard => format!(
                "no answer for {DEPLOYMENT_CONFIG_PATH} within the boot deadline — \
                 unreachable or too slow, and NOT evidence that the origin has none"
            ),
        }
    }
}

/// Classify a bounded read of the deployment document. **Pure** — the whole
/// point of the split, so every outcome has a native test rather than only the
/// one a browser happened to produce.
///
/// `None` in means the bounded read gave us nothing: unreachable, aborted, or
/// the deadline. That is [`DocumentRead::Unheard`] and nothing else.
pub fn classify(resp: Option<crate::adapters::browser::net::BoundedResponse>) -> DocumentRead {
    let Some(resp) = resp else {
        return DocumentRead::Unheard;
    };
    if !resp.ok {
        // **Only 404/410 mean "there is none".** Everything else the origin can
        // answer with — a 403, a 500, a 502, a proxy page — says nothing about
        // whether a document exists, and calling it a deliberate absence turns a
        // transient origin problem into a claim about the deployer's intent.
        // Same rule, same reason, and the same wording as `PollError::NotFound`
        // on the content path.
        return match resp.status {
            404 | 410 => DocumentRead::NoDocument { status: resp.status },
            // **403 is the asker's authority, not the source's operation.** See
            // `DocumentRead::Refused` — adopted from the replication proposal's
            // six-outcome taxonomy, which is finer than ours on exactly this
            // status and nowhere else.
            403 => DocumentRead::Refused { status: resp.status },
            status => DocumentRead::OriginError { status },
        };
    }
    match DeploymentConfig::parse(&resp.text) {
        // Parsed and declares something we act on.
        Some(cfg) if !cfg.is_empty() => DocumentRead::Served(cfg),
        // Parsed and declares nothing. The origin ANSWERED and has, in every
        // sense that matters to a boot, no deployment document — same outcome as
        // a 404 and the same fact about the deployment.
        Some(_) => DocumentRead::NoDocument { status: resp.status },
        // Not a JSON object at all.
        None => DocumentRead::Unreadable { status: resp.status },
    }
}

/// Fetch and parse the per-domain deployment config from the SPA's own origin.
/// Read-only, best-effort: any failure (not served, unreachable, unparseable,
/// or an empty/unrecognized doc) returns `None` and the build-time defaults
/// stand (D16 — never blocks or fails boot).
///
/// **Bounded (D23, C1).** This is called from `boot_load`, which is awaited
/// before the rAF loop starts and before the frozen-frame watchdog installs, so
/// an unbounded await here is a blank page with no watchdog and no exit — not a
/// slow boot. It used to be a bare `window.fetch_with_str`, which *rejects*
/// promptly on a refused connection (why offline boot mostly worked) and
/// *never returns* on an origin that accepts and never answers. Both call sites
/// — the cold-boot `durable.is_none()` read and the warm-boot routing reconcile
/// — go through this one function, so this deadline covers the whole boot path;
/// the enumeration behind that claim is design §4A, and its falsifier is G1
/// (`boot_survives_a_blackholed_deployment_config`), which was observed red
/// before this line changed.
///
/// A timeout is deliberately indistinguishable from "not served": both mean the
/// build-time defaults stand for this boot, which is the behaviour D16 already
/// promises and every caller already handles.
#[cfg(target_arch = "wasm32")]
pub async fn fetch() -> Option<DeploymentConfig> {
    read_document().await.into_config()
}

/// The three-state read: ask the origin, classify what it said, and **say which
/// of the four things happened** before handing back the answer.
///
/// [`fetch`] is the thin `Option` wrapper over this for the callers that only
/// want the config. A caller that needs to *report* — the boot log, a future
/// operator surface — takes the [`DocumentRead`] and keeps the distinction.
#[cfg(target_arch = "wasm32")]
pub async fn read_document() -> DocumentRead {
    let out = classify(
        crate::adapters::browser::net::fetch_text_bounded(
            DEPLOYMENT_CONFIG_PATH,
            crate::adapters::browser::net::BOOT_FETCH_DEADLINE_MS,
        )
        .await,
    );
    // The levels differ because the audiences do. `Unheard` is WARN: on a
    // healthy origin it does not happen, and when it does it is the single most
    // useful line in a "the page was blank" report. `NoDocument` is DEBUG
    // because it is the normal state of a build served without the file — a
    // WARN there would be the same cried-wolf failure C1 just fixed one surface
    // over. `Unreadable` is WARN because somebody published a broken file.
    match &out {
        DocumentRead::Served(cfg) => tracing::info!(
            outcome = out.label(),
            surface = ?cfg.surface.as_deref(),
            home_site = ?cfg.home_site.as_ref().map(|h| h.id.as_str()),
            origins = cfg.origins.len(),
            "deployment-config: applied {DEPLOYMENT_CONFIG_PATH}"
        ),
        DocumentRead::NoDocument { .. } => tracing::debug!(
            outcome = out.label(),
            "deployment-config: {} — using build-time defaults",
            out.describe()
        ),
        DocumentRead::OriginError { .. } => tracing::warn!(
            outcome = out.label(),
            "deployment-config: {}",
            out.describe()
        ),
        // WARN, like a fault, because the consequence is identical — this
        // profile boots on build-time defaults — and the *destination* is what
        // differs: an operator reading this goes to the deployment's access
        // rules, not to the origin's error log.
        DocumentRead::Refused { .. } => tracing::warn!(
            outcome = out.label(),
            "deployment-config: {}",
            out.describe()
        ),
        DocumentRead::Unreadable { .. } => tracing::warn!(
            outcome = out.label(),
            "deployment-config: served but unparseable — {}",
            out.describe()
        ),
        DocumentRead::Unheard => tracing::warn!(
            outcome = out.label(),
            deadline_ms = crate::adapters::browser::net::BOOT_FETCH_DEADLINE_MS,
            "deployment-config: {} (D23: a deadline is a state the boot proceeds from)",
            out.describe()
        ),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── The provenance census — AP49's enforcement point ─────────────────────
    //
    // **Every field a deployment can declare gets classified, and the count is
    // asserted**, so adding one to this document forces the question that was
    // never asked about `home_site`: *if the end user has also set this, whose
    // value wins on the next boot, and how does the code tell them apart?*
    //
    // This is a census rather than a structural guarantee because the answer is
    // genuinely per-field — and a census you have not falsified reports what you
    // hoped, so `Owned::User` is only claimed where a mechanism exists and can
    // be named.

    /// Who owns a field once the end user has also expressed a preference about
    /// it, and by what mechanism the code can tell.
    #[derive(Debug, PartialEq, Eq)]
    enum Owned {
        /// The deployer's, always. The end user has no way to set it, so there
        /// is nothing to conflate.
        DeployerOnly,
        /// **Both can set it, and a mechanism distinguishes them.** Name the
        /// mechanism in the row — a row claiming this with nothing behind it is
        /// the defect this census exists to make impossible.
        UserMayOverride(&'static str),
        // **`AdoptedOnlyOnFirstContact` was removed by B-21, and the removal is
        // the finding.** It meant *both can set it and nothing distinguishes
        // them*, and it was only ever legal for a field never adopted over an
        // established value — i.e. a field frozen on first contact because there
        // was no mark to consult. `PostureOverrides` is that mark, so the
        // category is empty: every field here now either has a mechanism or is
        // the deployer's alone. A variant kept for a case that no longer exists
        // is a classification nothing can be, and the next reader would spend
        // the same hour deciding it does not apply.
    }

    /// **Does a warm boot re-read this field from the document, and by what?**
    ///
    /// The second axis, added after the ownership one had been green for two
    /// days over two fields that were never refreshed at all. `Owned` asks
    /// *whose value wins*; it does not ask *does the deployer's value ever
    /// arrive*, and the two fields that answered the first question correctly
    /// (`name_registry_pin` — `PinSource`; `name_resolver_max_ttl_ms` —
    /// deployer-only) were exactly the two whose refresh was broken. A census
    /// with one column reports on the column it has.
    ///
    /// The rule this encodes is R1's, and it is the trust boundary from
    /// `DESIGN-RESILIENCE…` §8: **routing facts may be adopted on every warm
    /// boot; preferences may not.** So each row also says which side of that
    /// line it is on, and a row claiming `EveryWarmBoot` names the code that
    /// does it.
    #[derive(Debug, PartialEq, Eq)]
    enum Refreshed {
        /// Re-read from the document on every boot that obtained one. Name the
        /// mechanism.
        EveryWarmBoot(&'static str),
        // **`FirstContactOnly` was removed by B-21, and so is the last field
        // that was it.** It said *reaches only a profile that has never read a
        // document, because adopting it later would overwrite something the end
        // user is entitled to have changed* — which is the right CONCERN behind
        // the wrong TEST. "Has this profile visited?" is not "did the user set
        // this field?", and using the first as a proxy for the second withheld
        // the deployer's own untouched defaults from every returning visitor.
        // Design §4.2's provenance axis is the test; `PostureOverrides` records
        // it; `apply_posture_to` consults it per field.
        //
        // So this axis is now constant, and THAT is the statement: **there is no
        // declared field a deployer cannot correct on a live domain.** The
        // protection moved off the field and onto the mark, where it can be
        // true of one field at a time.
    }

    /// Name a census row after the struct field it is about, consuming the
    /// binding so the two cannot drift. See the `deny(unused_variables)` note.
    fn field_of<T>(name: &'static str, _binding: &T) -> &'static str {
        name
    }

    /// `B-257` chunk 4: `apps_only` parses beside `origins`. Boot writes it onto
    /// the origin rows (`origins::adopt_deployment_origin`), and the warm paths
    /// read it there (`origins::site_warm_targets`).
    #[test]
    fn an_apps_only_publisher_is_not_warmed_for_its_sites() {
        let cfg = DeploymentConfig::parse(
            r#"{"origins": {"2KSite": "", "2KApps": "https://apps.example"}, "apps_only": ["2KApps", " ", 7]}"#,
        )
        .expect("parses");
        assert_eq!(cfg.apps_only.iter().collect::<Vec<_>>(), vec!["2KApps"], "a blank or a non-string is dropped");
        assert_eq!(cfg.origins.len(), 2, "still registered");
        assert!(!DeploymentConfig::parse(r#"{"apps_only": ["2KA"]}"#).unwrap().is_empty());
    }

    /// BR-21o-2: `app_theme` is the domain's default app theme — a trimmed name, a blank or a non-string none.
    #[test]
    fn app_theme_parses_as_the_domains_default() {
        let cfg = DeploymentConfig::parse(r#"{"app_theme": " billslab "}"#).expect("parses");
        assert_eq!(cfg.app_theme.as_deref(), Some("billslab"));
        assert!(!cfg.is_empty(), "a document naming only a theme still says something");
        for doc in [r#"{"app_theme": ""}"#, r#"{"app_theme": 7}"#, r#"{}"#] {
            assert_eq!(DeploymentConfig::parse(doc).unwrap().app_theme, None, "{doc}");
        }
    }

    /// `B-134` inc. 2: `startup` and `layouts` parse into the link's steps; an
    /// unknown step is dropped and the document still stands.
    #[test]
    fn startup_and_layouts_parse_into_steps() {
        use crate::domain::open_link::Step;
        let cfg = DeploymentConfig::parse(
            r#"{"startup": [{"open": "app:sudoku"}, {"arrange": "grid"}, {"layout": "reading"}],
                "layouts": {"reading": [{"open": "entity+ref://2KPub/sites/blog"}], " ": [], "solo": "app:x"}}"#,
        )
        .unwrap();
        assert_eq!(cfg.startup, [Step::Open("app:sudoku".into()), Step::Layout("reading".into())]);
        assert_eq!(cfg.layouts.get("reading"), Some(&vec![Step::Open("entity+ref://2KPub/sites/blog".into())]));
        assert_eq!(cfg.layouts.get("solo"), Some(&vec![]), "not an array: an empty layout, not a dropped document");
        assert!(!cfg.layouts.contains_key(""), "a blank name is no name");
        assert!(!cfg.is_empty());
        assert!(!DeploymentConfig::parse(r#"{"layouts": {"a": [{"open": "app:x"}]}}"#).unwrap().is_empty());
    }

    /// The census. One row per `DeploymentConfig` field, in declaration order.
    ///
    /// **The compiler is the first half of this census, and it was not until
    /// 2026-09-07.** This test used to assert `rows.len() == 9` against the
    /// literal directly above it, while its own comment claimed *"a field added
    /// to `DeploymentConfig` without a row here fails"*. It did not — nothing
    /// connected `rows` to the struct, so a tenth field would have been
    /// classified by nobody and the census would have stayed green saying so.
    /// Exactly the shape the Doctor roster's `all.len() == 3` had, in the census
    /// D25 was ratified on.
    ///
    /// Closed with two compile-time steps and one assertion, so the loop has no
    /// manual link left in it:
    ///
    /// 1. The **exhaustive destructure** below: a new `DeploymentConfig` field
    ///    is `error[E0027]` here, naming the field.
    /// 2. **`deny(unused_variables)`**: binding it and not listing it in
    ///    `declared` is a second compile error.
    /// 3. `rows.len() == declared.len()`: listing it and not classifying it
    ///    fails the test.
    #[test]
    #[deny(unused_variables)]
    fn every_deployment_declared_field_says_who_owns_it() {
        let DeploymentConfig {
            surface,
            window_type,
            window_target,
            startup,
            layouts,
            home_site,
            origins,
            site_mode,
            fast_paint,
            peer_creation_enabled,
            name_resolver_max_ttl_ms,
            name_registry_pin,
            superseded,
            apps_only,
            app_theme,
        } = DeploymentConfig::default();

        // Every field the document may declare, named from its own binding.
        let declared: Vec<&str> = vec![
            field_of("surface", &surface),
            field_of("window_type", &window_type),
            field_of("window_target", &window_target),
            field_of("startup", &startup),
            field_of("layouts", &layouts),
            field_of("home_site", &home_site),
            field_of("origins", &origins),
            field_of("site_mode", &site_mode),
            field_of("fast_paint", &fast_paint),
            field_of("peer_creation_enabled", &peer_creation_enabled),
            field_of("name_resolver_max_ttl_ms", &name_resolver_max_ttl_ms),
            field_of("name_registry_pin", &name_registry_pin),
            field_of("superseded", &superseded),
            field_of("apps_only", &apps_only),
            field_of("app_theme", &app_theme),
        ];

        let rows: Vec<(&str, Owned, Refreshed)> = vec![
            (
                "surface",
                Owned::UserMayOverride(
                    "session_config::PostureOverrides — `surface` is marked by \
                     set_boot_surface (the Settings \"Startup surface\" picker, the one \
                     durable surface writer a user can reach); read per field by \
                     apply_posture_to",
                ),
                Refreshed::EveryWarmBoot(
                    "DeploymentConfig::apply_posture_to, in boot_phase2 — gated on a \
                     document being read, then on the override mark per field. Posture is \
                     publisher-owned (design §4.2); what protects the end user is the mark, \
                     not the fact that they have visited before (B-21)",
                ),
            ),
            (
                "window_type",
                Owned::UserMayOverride("with `surface` — one adoption branch, one mark"),
                Refreshed::EveryWarmBoot("with `surface`"),
            ),
            (
                "window_target",
                Owned::UserMayOverride("with `surface` — it is read by the same \
                     apply_posture_to branch and has no separate adoption path"),
                Refreshed::EveryWarmBoot(
                    "with `surface`. ⚠ **The row that used to sit here argued the opposite**, \
                     on the ground that *a reader who has since navigated elsewhere in that \
                     window must not be dragged back by a later publish*. That conflated two \
                     things: where the app OPENS next boot (this field) and where the reader \
                     has NAVIGATED (window nav state, which is not stored here and is not \
                     touched by this). A deployer moving their startup address is correcting \
                     their own deployment; a reader who deliberately chose a startup surface \
                     has the `surface` mark, which covers this field with it",
                ),
            ),
            (
                "startup",
                Owned::DeployerOnly,
                Refreshed::EveryWarmBoot(
                    "read live from the document in boot_phase2 and stored nowhere, so a \
                     changed list reaches every visitor whose first visit comes after it. \
                     What it DOES — open windows — runs on a first visit only \
                     (config_was_absent and nothing to restore): after that the windows are \
                     the person's, and their restore is not the deployer's to reopen over",
                ),
            ),
            (
                "layouts",
                Owned::DeployerOnly,
                Refreshed::EveryWarmBoot(
                    "read live from the document in boot_phase2 and stored nowhere; a \
                     `?layout=` link or a `startup` step expands it on the boot it arrives",
                ),
            ),
            (
                "home_site",
                Owned::UserMayOverride(
                    "session_config::HomeSource — stamped `User` by set_home_site, \
                     `Deployment` by apply_to; read by decide_home",
                ),
                Refreshed::EveryWarmBoot(
                    "session_config::decide_home — AdoptDeclared adopts, KeptUserChoice \
                     reports and keeps",
                ),
            ),
            (
                "origins",
                Owned::UserMayOverride(
                    "content_site::origins `source: deployment | user`, with \
                     Adoption::KeptUserOverride",
                ),
                Refreshed::EveryWarmBoot(
                    "content_site::origins::adopt_deployment_origin, in boot_phase2's \
                     registration loop — gated on a document being read, not on the home",
                ),
            ),
            (
                "site_mode",
                Owned::UserMayOverride(
                    "session_config::PostureOverrides — `site_mode.show_toggle` is marked by \
                     toggle_show_toggle (a live Settings checkbox). `site_mode.enabled` and \
                     `site_mode.locked` have NO user control today, so they are never marked \
                     and always refresh; `locked` is read-only in the UI pending the \
                     locked-surface SAFETY work, and if that ships it marks here",
                ),
                Refreshed::EveryWarmBoot(
                    "apply_posture_to, per sub-field. This is the field B-21 was observed on: \
                     the live domain declared `show_toggle: false` against a profile logging \
                     `true`, and under the old rule no publish could ever reach it",
                ),
            ),
            (
                "fast_paint",
                Owned::UserMayOverride(
                    "session_config::PostureOverrides — marked by toggle_fast_paint. The \
                     checkbox is not rendered today (held seam), so in practice nothing marks \
                     it and it always refreshes; the mark is on the WRITER so re-surfacing \
                     the control cannot forget it (AP44)",
                ),
                Refreshed::EveryWarmBoot("apply_posture_to"),
            ),
            (
                "peer_creation_enabled",
                Owned::DeployerOnly,
                Refreshed::EveryWarmBoot(
                    "apply_posture_to. Capability posture (MAP §10 item 1b) with no user \
                     control at all, so there is nothing to conflate and nothing to mark — \
                     which is why it is the clearest case of the old rule being wrong: \
                     first-contact-only froze a value no user could ever have set",
                ),
            ),
            (
                "name_resolver_max_ttl_ms",
                Owned::DeployerOnly,
                Refreshed::EveryWarmBoot(
                    "session_config::decide_routing_refresh, in boot_phase2 — the §6a \
                     resolver ceiling is a routing fact and protects the consumer against \
                     the registry, so a deployer tightening it must reach returning profiles",
                ),
            ),
            (
                "name_registry_pin",
                Owned::UserMayOverride(
                    "session_config::pinned_registry — the user's mirror above the \
                     deployment's seed, PinSource::{User, Deployment}",
                ),
                Refreshed::EveryWarmBoot(
                    "session_config::decide_routing_refresh, in boot_phase2 — refreshes the \
                     DEPLOYMENT's seed only; the user's pin outranks it at every read",
                ),
            ),
            (
                "superseded",
                Owned::DeployerOnly,
                Refreshed::EveryWarmBoot(
                    "peer_supersession::adopt_declared, in boot_phase2 — succession IS the \
                     routing fact that must reach a returning profile, since a profile that \
                     never booted resolves the live peer anyway and only a returning one \
                     holds the dead id",
                ),
            ),
            (
                "apps_only",
                Owned::DeployerOnly,
                Refreshed::EveryWarmBoot(
                    "origins::adopt_deployment_origin, in boot_load — written onto each \
                     origin row (`for: apps`) and taken off when the document drops it; \
                     origins::site_warm_targets reads the rows",
                ),
            ),
            (
                "app_theme",
                Owned::UserMayOverride(
                    "theme_tokens::THEME_LS_KEY — the person's choice, written only by \
                     settings::set_app_theme (Settings' App theme, the Theme Editor's Use this \
                     theme); theme_tokens::effective_theme reads it first, so the domain's is \
                     drawn only where the person has chosen none (BR-21o-2)",
                ),
                Refreshed::EveryWarmBoot(
                    "EntityApp::boot_document_read → theme_tokens::adopt_deployment_theme, on a \
                     served document or a declared none; mirrored to DEPLOYMENT_THEME_LS_KEY \
                     for the next first paint, never into the person's key",
                ),
            ),
        ];

        // The gate, and it is measured against the STRUCT now rather than
        // against the literal above it.
        assert_eq!(
            rows.len(),
            declared.len(),
            "a field was added to or removed from DeploymentConfig without classifying it. \
             MODEL-STAKEHOLDERS-AND-OWNERSHIP §5: answer 1 (which role owns it) and 5 (who \
             can fix it) before shipping — and say whether a warm boot re-reads it"
        );
        for field in &declared {
            assert!(
                rows.iter().any(|(f, ..)| f == field),
                "`{field}` is a field of DeploymentConfig with no census row"
            );
        }

        // No row may claim a mechanism it does not name, on EITHER axis.
        for (field, owned, refreshed) in &rows {
            match owned {
                Owned::UserMayOverride(m) => assert!(
                    !m.trim().is_empty(),
                    "{field} claims an ownership mechanism without naming one — that is the \
                     shape the census exists to catch"
                ),
                Owned::DeployerOnly => {}
            }
            let Refreshed::EveryWarmBoot(m) = refreshed;
            assert!(
                !m.trim().is_empty(),
                "{field} does not say whether a warm boot re-reads it, or why not. A \
                 deployer-owned value nobody re-reads is a correct publish that never \
                 reaches a returning profile — the `origins` CDN-move bug, once per field"
            );
        }

        // …and the two fields the reconcile adopts over an ESTABLISHED value
        // must both be `UserMayOverride`. This is the assertion that would have
        // failed before the AP49 fix.
        for field in ["home_site", "name_registry_pin"] {
            let row = rows.iter().find(|(f, ..)| *f == field).expect("row present");
            assert!(
                matches!(row.1, Owned::UserMayOverride(_)),
                "{field} is adopted on a WARM boot over a value the user may have set, and \
                 nothing distinguishes the two. That is AP49, and it is how a deliberate \
                 setting gets silently overwritten"
            );
        }

        // **The second axis's own assertion, and the one that would have failed
        // before this fix.** Every field the design classifies as a ROUTING fact
        // must be re-read on a warm boot. `name_registry_pin` was reachable only
        // through `HomeDecision::AdoptDeclared` (an unrelated trigger) and
        // `name_resolver_max_ttl_ms` through no warm path at all, while both sat
        // in a census that was green because it only asked who owned them.
        for field in ["home_site", "origins", "name_registry_pin", "name_resolver_max_ttl_ms"] {
            let row = rows.iter().find(|(f, ..)| *f == field).expect("row present");
            assert!(
                matches!(row.2, Refreshed::EveryWarmBoot(_)),
                "{field} is a ROUTING fact (design §8: routing may be adopted, preferences \
                 may not), so a deployment that changes it must reach a profile that has \
                 already booted. AP36 — put the guard on the decision, not the acquisition"
            );
        }
    }
    use crate::shell::session_config::{BootSurface, DEMO_SITE_ID};

    #[test]
    fn parse_full_config() {
        // A locked-kiosk config now spells out surface + site_mode +
        // peer_creation_enabled explicitly (no preset bundling).
        let json = r#"{
            "surface": "site",
            "home_site": { "peer": "labs-peer", "site": "labs", "loc": "intro" },
            "origins": { "labs-peer": "https://labs.example" },
            "site_mode": { "enabled": true, "show_toggle": false, "locked": true },
            "peer_creation_enabled": false,
            "fast_paint": false
        }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(cfg.surface.as_deref(), Some("site"));
        assert_eq!(
            cfg.home_site,
            Some(SiteRef { peer_id: "labs-peer".into(), id: "labs".into(), loc: "intro".into() })
        );
        assert_eq!(cfg.origins.get("labs-peer").map(String::as_str), Some("https://labs.example"));
        assert_eq!(cfg.site_mode.show_toggle, Some(false));
        assert_eq!(cfg.site_mode.locked, Some(true));
        assert_eq!(cfg.peer_creation_enabled, Some(false));
        assert_eq!(cfg.fast_paint, Some(false));
    }

    #[test]
    fn parse_window_surface_carries_window_type() {
        let json = r#"{ "surface": "window", "window_type": "Site Browser" }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(cfg.surface.as_deref(), Some("window"));
        assert_eq!(cfg.window_type.as_deref(), Some("Site Browser"));
    }

    #[test]
    fn parse_is_tolerant_of_partial_and_unknown() {
        // Only a surface; unknown keys ignored; empty home_site site dropped.
        let json = r#"{ "surface": "window", "mystery": 7, "home_site": { "peer": "p" } }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(cfg.surface.as_deref(), Some("window"));
        assert!(cfg.home_site.is_none(), "home_site with no site id is dropped");
        assert!(cfg.origins.is_empty());
        assert!(cfg.site_mode.is_empty());
    }

    /// The declared-succession field (§1.1f item 1) — the deployer saying what
    /// no client can infer from a map.
    #[test]
    fn parse_reads_declared_succession() {
        let json = r#"{
            "origins": { "2KOld": "https://cdn.example", "2KNew": "https://cdn.example" },
            "superseded": { "2KOld": "2KNew" }
        }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(cfg.superseded.get("2KOld").map(String::as_str), Some("2KNew"));
        assert!(
            cfg.origins.contains_key("2KOld"),
            "the retired peer keeps its origin through the transition — that is the \
             ordinary shape, and why `hosted` is not `current`"
        );
    }

    /// Two shapes a document could carry that are not successions, dropped at
    /// the parse rather than defended against downstream. A self-loop admitted
    /// here would make `resolve`'s cycle guard load-bearing for an input the
    /// document had no business expressing.
    #[test]
    fn a_self_loop_or_an_empty_side_is_not_a_declared_succession() {
        let json = r#"{ "superseded": { "2KA": "2KA", "2KB": "", "": "2KC", "2KD": "2KE" } }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(
            cfg.superseded.keys().collect::<Vec<_>>(),
            vec!["2KD"],
            "only the well-formed pair survives, got {:?}",
            cfg.superseded
        );
    }

    /// The affirmation half of revalidation's input, and the one expression
    /// whose being wrong deletes correct records silently.
    ///
    /// **The `origins` entry is the trap and it is asserted here**: a domain
    /// that re-keyed keeps routing to the retired peer on purpose, so an
    /// `origins` key is not evidence of currency.
    #[test]
    fn the_affirmed_home_is_the_home_peer_and_not_an_origins_key() {
        let json = r#"{
            "home_site": { "peer": "2KNew", "site": "demo" },
            "origins": { "2KOld": "", "2KNew": "/beta" },
            "superseded": { "2KOldTenant": "2KTenant" }
        }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(cfg.affirmed_home(), "2KNew");
    }

    /// The empty `home_site.peer_id` is the *own peer* sentinel, not a claim
    /// about the domain, and a document with no `home_site` affirms nobody.
    /// Both must read as "declined to say", or a malformed record matches.
    #[test]
    fn a_document_that_names_no_home_affirms_nobody() {
        let sentinel =
            DeploymentConfig::parse(r#"{ "home_site": { "peer": "", "site": "demo" } }"#).unwrap();
        assert_eq!(sentinel.affirmed_home(), "");
        let silent = DeploymentConfig::parse(r#"{ "surface": "chrome" }"#).unwrap();
        assert_eq!(silent.affirmed_home(), "");
    }

    /// A document carrying *only* a succession is not an empty document — it
    /// declares the one routing fact a returning profile cannot derive.
    #[test]
    fn a_document_that_only_declares_succession_is_not_empty() {
        let cfg = DeploymentConfig::parse(r#"{ "superseded": { "2KA": "2KB" } }"#).unwrap();
        assert!(!cfg.is_empty());
    }

    #[test]
    fn parse_rejects_non_object() {
        assert!(DeploymentConfig::parse("not json").is_none());
        assert!(DeploymentConfig::parse("[1,2,3]").is_none());
        assert!(DeploymentConfig::parse("42").is_none());
        // A valid-but-empty object parses to an `is_empty` config.
        assert!(DeploymentConfig::parse("{}").unwrap().is_empty());
    }

    /// The §6a resolver ceiling is a **deployment** knob, and a nonsense value
    /// is dropped rather than honored.
    ///
    /// Zero is the trap worth a test: honored literally it expires every
    /// binding the instant it resolves, and the operator sees "no binding for
    /// this name" — indistinguishable from a bad signature, a revocation, or a
    /// broken registry. Exactly the failure shape as emitting `ttl` in seconds
    /// instead of ms, which is how we learned to look for it.
    #[test]
    fn the_resolver_ceiling_is_read_from_the_deployment_and_zero_is_dropped() {
        let cfg = DeploymentConfig::parse(r#"{"name_resolver_max_ttl_ms": 3600000}"#).unwrap();
        assert_eq!(cfg.name_resolver_max_ttl_ms, Some(3_600_000));
        assert!(!cfg.is_empty(), "a ceiling alone is actionable config");

        // Applied onto a base config, it reaches the durable spine — which is
        // what a warm boot reads, since a returning profile never re-fetches
        // the deployment doc.
        let applied = cfg.apply_to(SessionConfig::default());
        assert_eq!(applied.name_resolver_max_ttl_ms, Some(3_600_000));

        for bad in [r#"{"name_resolver_max_ttl_ms": 0}"#, r#"{"name_resolver_max_ttl_ms": -5}"#] {
            let cfg = DeploymentConfig::parse(bad).unwrap();
            assert_eq!(cfg.name_resolver_max_ttl_ms, None, "dropped: {bad}");
        }

        // Absent = no ceiling declared, which is conformant and is what we ship.
        let cfg = DeploymentConfig::parse(r#"{"surface": "site"}"#).unwrap();
        assert_eq!(cfg.name_resolver_max_ttl_ms, None);
        assert_eq!(cfg.apply_to(SessionConfig::default()).name_resolver_max_ttl_ms, None);
    }

    /// **B-21 — a posture declaration this profile will not adopt is reported.**
    ///
    /// ⚠ **The reason a field lands here changed with B-21.** It used to be
    /// *this profile has visited before*; it is now *the user set this field*.
    /// The profile below therefore carries the override marks explicitly — under
    /// the old rule a bare returning profile was enough, and that is precisely
    /// the bug (`a_pre_provenance_profile_has_no_overrides_so_posture_refreshes`
    /// is the other side of it).
    #[test]
    fn posture_a_warm_boot_will_not_adopt_is_reported() {
        use crate::shell::session_config::posture;
        let dc = DeploymentConfig::parse(
            r#"{"surface": "window", "window_type": "Site Browser",
                 "site_mode": {"show_toggle": false}, "peer_creation_enabled": false}"#,
        )
        .unwrap();

        // A returning profile that disagrees on all three — and whose user
        // actually set them, which is what now makes them theirs.
        let mut profile = SessionConfig {
            boot_surface: crate::shell::session_config::BootSurface::Chrome,
            peer_creation_enabled: true,
            ..SessionConfig::default()
        };
        profile.site_mode.show_toggle = true;
        profile.posture_overrides.mark(posture::SURFACE);
        profile.posture_overrides.mark(posture::SITE_MODE_SHOW_TOGGLE);
        profile.posture_overrides.mark(posture::PEER_CREATION_ENABLED);

        let withheld = dc.posture_not_adopted(&profile);
        let fields: Vec<&str> = withheld.iter().map(|(f, _, _)| *f).collect();
        assert!(fields.contains(&"surface"), "got {fields:?}");
        assert!(fields.contains(&"site_mode.show_toggle"), "got {fields:?}");
        assert!(fields.contains(&"peer_creation_enabled"), "got {fields:?}");

        // Each row carries BOTH values, because "declared X" without "you have
        // Y" does not tell a deployer whether to change the document or accept
        // the profile.
        let toggle = withheld.iter().find(|(f, _, _)| *f == "site_mode.show_toggle").unwrap();
        assert_eq!((toggle.1.as_str(), toggle.2.as_str()), ("false", "true"));

        // `surface`/`window_type`/`window_target` are ONE adoption branch in
        // `apply_to`, so they report as one row — three rows for one withheld
        // decision would overstate it.
        assert_eq!(
            fields.iter().filter(|f| **f == "surface").count(),
            1,
            "the surface triple must report as a single row: {fields:?}"
        );
        assert!(!fields.contains(&"window_type"), "folded into `surface`: {fields:?}");
    }

    /// **B-21, THE FIX — the live defect, and a deployer can now correct it.**
    ///
    /// Measured 2026-09-22 on `entitychurchfoundation.org`: the document declares
    /// `site_mode.show_toggle: false` while an existing profile logs
    /// `show_toggle = true`, and **no publish could ever reach that profile**.
    /// The profile had never opened Settings, so the `true` it was holding was
    /// the *deployer's own build default* being protected from the deployer.
    ///
    /// This is the assertion the whole change exists for: no override mark →
    /// the declaration is adopted on a warm boot.
    #[test]
    fn the_live_defect_a_deployer_can_now_correct_show_toggle_on_a_returning_profile() {
        let dc = DeploymentConfig::parse(r#"{"site_mode": {"show_toggle": false}}"#).unwrap();

        // The returning profile exactly as observed: toggle shown, and no record
        // of anybody having chosen that.
        let mut profile = SessionConfig::default();
        profile.site_mode.show_toggle = true;
        assert!(profile.posture_overrides.is_empty(), "nobody set it");

        let after = dc.apply_posture_to(profile);
        assert!(
            !after.site_mode.show_toggle,
            "a posture field the user never set is the deployer's to change on every warm \
             boot (design §4.2). Under the old first-contact-only rule this stayed `true` \
             forever and no publish could correct the domain"
        );
        assert!(
            dc.posture_not_adopted(&after).is_empty(),
            "and having adopted it, there is nothing to warn about"
        );
    }

    /// **The other half: an override is honoured, and ONLY for its own field.**
    ///
    /// Per-field marking rather than one posture-wide freeze is the entire
    /// difference between this and the old rule. A user who hides the status-bar
    /// toggle must not thereby freeze `peer_creation_enabled`, which they cannot
    /// even see — that coupling is what made a single visit lock a whole
    /// deployment.
    #[test]
    fn an_override_protects_only_its_own_field() {
        use crate::shell::session_config::posture;
        let dc = DeploymentConfig::parse(
            r#"{"site_mode": {"show_toggle": false, "enabled": false},
                 "peer_creation_enabled": false, "fast_paint": false}"#,
        )
        .unwrap();

        let mut profile = SessionConfig::default();
        // The user hid the toggle, and touched nothing else.
        profile.site_mode.show_toggle = true;
        profile.posture_overrides.mark(posture::SITE_MODE_SHOW_TOGGLE);

        let after = dc.apply_posture_to(profile);
        assert!(after.site_mode.show_toggle, "the user's own choice survives");
        assert!(!after.site_mode.enabled, "a sibling sub-field they did not set refreshes");
        assert!(!after.peer_creation_enabled, "an unrelated field refreshes");
        assert!(!after.fast_paint, "so does this one");

        // And the report names exactly the one field that was withheld.
        let fields: Vec<&str> =
            dc.posture_not_adopted(&after).iter().map(|(f, _, _)| *f).collect();
        assert_eq!(fields, vec!["site_mode.show_toggle"], "got {fields:?}");
    }

    /// **A profile written before posture provenance existed has no marks, so
    /// every posture field refreshes** — the migration, and it is deliberately
    /// the permissive direction.
    ///
    /// The alternative (absent mark ⇒ assume the user chose it) freezes exactly
    /// the strand being fixed, and would make this change a no-op for every
    /// profile already in the field — which is all of them. `HomeSource` made
    /// the same call for the same reason, and the cost is stated rather than
    /// hidden: a user who flipped a posture checkbox under an older build is not
    /// protected until they flip it again. One checkbox, one click to restore,
    /// against a deployer who otherwise cannot correct a live domain at all.
    #[test]
    fn a_pre_provenance_profile_has_no_overrides_so_posture_refreshes() {
        use crate::shell::session_config::{PostureOverrides, SessionConfig as SC};
        let dc = DeploymentConfig::parse(
            r#"{"surface": "site", "site_mode": {"show_toggle": false, "locked": true},
                 "peer_creation_enabled": false}"#,
        )
        .unwrap();

        // What an older record decodes to. `from_entity` starts from
        // `default()` and only assigns on a key it finds, so a record written
        // before the key existed lands here — the same structural argument the
        // pin and the resolver ceiling make one field over.
        assert!(
            PostureOverrides::default().is_empty()
                && PostureOverrides::from_wire("").is_empty(),
            "an absent or empty key is not evidence the user chose anything"
        );
        let mut decoded = SC::default();
        decoded.site_mode.show_toggle = true;
        assert!(decoded.posture_overrides.is_empty());

        let after = dc.apply_posture_to(decoded);
        assert!(!after.site_mode.show_toggle, "the deployer can correct it");
        assert!(after.site_mode.locked, "and set a posture nobody had");
        assert!(!after.peer_creation_enabled);
    }

    /// The property the call site depends on: **after a real adoption there is
    /// nothing to report, so no warm/cold branch is needed at the caller.**
    ///
    /// Without this, the obvious reading of `posture_not_adopted` is "list what
    /// the document declares", which would fire on the first-contact path that
    /// genuinely *does* apply the whole document — a warning on the one boot
    /// where everything worked, which is how an operator learns to ignore a log.
    #[test]
    fn nothing_is_reported_once_the_posture_has_actually_been_applied() {
        let dc = DeploymentConfig::parse(
            r#"{"surface": "window", "window_type": "Site Browser",
                 "site_mode": {"show_toggle": false}, "fast_paint": false,
                 "peer_creation_enabled": false}"#,
        )
        .unwrap();

        // Exactly what the FirstContact arm does.
        let applied = dc.apply_to(SessionConfig::default());

        assert!(
            dc.posture_not_adopted(&applied).is_empty(),
            "a document compared against a profile it was just applied to must report \
             nothing withheld — otherwise the cold path warns about itself. Got: {:?}",
            dc.posture_not_adopted(&applied)
        );

        // And a document that declares no posture at all is silent against any
        // profile — silence in the document is not a withheld declaration.
        let routing_only = DeploymentConfig::parse(
            r#"{"origins": {"2KAbc": "https://example.test"}}"#,
        )
        .unwrap();
        assert!(routing_only.posture_not_adopted(&SessionConfig::default()).is_empty());
    }

    /// **The §7.4 preload reaches the durable spine, and an origin alone is not
    /// a pin.**
    ///
    /// The `apply_to` half is the one that matters and is easy to skip: a pin
    /// that lived only in the fetched document would seed a cold boot and vanish
    /// on every warm one, because a returning profile never re-fetches
    /// `/entity-deployment.json` (D16) — a default that works exactly once, in
    /// the direction nobody tests [AP22].
    #[test]
    fn the_registry_pin_is_read_from_the_deployment_and_reaches_the_durable_config() {
        let json = r#"{
            "surface": "site",
            "name_registry_pin": { "peer_id": "2KRegistryPeer", "origin": "https://reg.example" }
        }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        let pin = cfg.name_registry_pin.clone().expect("the pin parses");
        assert_eq!(pin.peer_id, "2KRegistryPeer");
        assert_eq!(pin.origin, "https://reg.example");

        let applied = cfg.apply_to(SessionConfig::default());
        assert_eq!(applied.name_registry_pin, Some(pin), "the pin must ride the durable config");

        // An origin with no peer-id is dropped WHOLE rather than completed from
        // the origin: a pin is a key, and pinning an origin would trust the
        // origin — the one thing neither hop of this chain ever does.
        let orphan =
            DeploymentConfig::parse(r#"{"name_registry_pin": {"origin": "https://reg.example"}}"#)
                .unwrap();
        assert_eq!(orphan.name_registry_pin, None);
        assert!(orphan.is_empty(), "a pin with no peer-id is not actionable config");

        // A pin alone IS actionable — it is the whole §7.4 deliverable.
        let alone =
            DeploymentConfig::parse(r#"{"name_registry_pin": {"peer_id": "2KOnlyThis"}}"#).unwrap();
        assert!(!alone.is_empty());
        assert_eq!(
            alone.name_registry_pin.unwrap().origin,
            "",
            "an absent origin means same-origin, like the origins map"
        );

        // Absent = no pin, which is what a generic build ships: fail-closed.
        let none = DeploymentConfig::parse(r#"{"surface": "site"}"#).unwrap();
        assert_eq!(none.name_registry_pin, None);
        assert_eq!(none.apply_to(SessionConfig::default()).name_registry_pin, None);
    }

    #[test]
    fn apply_surface_sets_boot_surface_and_site_mode_merges() {
        // A locked-site config over a chrome build default = boots-into-site,
        // locked (the generic-bundle-on-a-locked-domain case). site_mode is now
        // explicit (no preset), and it merges onto the base — an unnamed field
        // (`enabled`) stays the base's `true`.
        let cfg = DeploymentConfig {
            surface: Some("site".into()),
            site_mode: SiteModeOverride { show_toggle: Some(false), locked: Some(true), ..Default::default() },
            ..Default::default()
        };
        let out = cfg.apply_to(SessionConfig::default());
        assert_eq!(out.boot_surface, BootSurface::Site);
        assert!(!out.site_mode.show_toggle, "explicit override");
        assert!(out.site_mode.locked, "explicit override");
        assert!(out.site_mode.enabled, "unnamed field inherited from base");
    }

    #[test]
    fn apply_window_surface_carries_type() {
        let cfg = DeploymentConfig {
            surface: Some("window".into()),
            window_type: Some("Site Browser".into()),
            ..Default::default()
        };
        let out = cfg.apply_to(SessionConfig::default());
        assert_eq!(
            out.boot_surface,
            BootSurface::Window { peer_id: String::new(), window_type: "Site Browser".into(), target: None }
        );
    }

    #[test]
    fn peer_creation_override_merges_independent_of_surface() {
        // A `chrome` deployment that still disables peer creation — capability is
        // orthogonal to surface (MAP §5).
        let json = r#"{ "surface": "chrome", "peer_creation_enabled": false }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(cfg.peer_creation_enabled, Some(false));
        let out = cfg.apply_to(SessionConfig::default());
        assert_eq!(out.boot_surface, BootSurface::Chrome, "still chrome-first");
        assert!(!out.peer_creation_enabled, "creation disabled by override");

        // Absent override → inherits the base's `true` (no preset to seed false).
        let site = DeploymentConfig { surface: Some("site".into()), ..Default::default() };
        assert!(site.apply_to(SessionConfig::default()).peer_creation_enabled);
    }

    #[test]
    fn apply_without_surface_keeps_base_posture() {
        // No surface → base surface untouched; only home_site overridden.
        let cfg = DeploymentConfig {
            home_site: Some(SiteRef { peer_id: "h".into(), id: "labs".into(), loc: String::new() }),
            ..Default::default()
        };
        let base = SessionConfig::default(); // chrome-first
        let out = cfg.apply_to(base.clone());
        assert_eq!(out.boot_surface, base.boot_surface, "surface inherited from base");
        assert_eq!(out.home_site.id, "labs");
    }

    #[test]
    fn resolve_home_site_prefers_deployment() {
        let dc = DeploymentConfig {
            home_site: Some(SiteRef { peer_id: "h".into(), id: "labs".into(), loc: String::new() }),
            ..Default::default()
        };
        assert_eq!(resolve_home_site(Some(&dc)).id, "labs");
        // No config → build-time default (demo on a default build).
        assert_eq!(resolve_home_site(None).id, DEMO_SITE_ID);
    }

    #[test]
    fn resolve_home_origin_prefers_deployment_then_env() {
        let mut dc = DeploymentConfig::default();
        dc.origins.insert("h".into(), "https://h.example".into());
        assert_eq!(resolve_home_origin(Some(&dc), "h").as_deref(), Some("https://h.example"));
        // A peer the config doesn't list falls to the env default (None on a
        // default build with ENTITY_HOME_ORIGIN unset).
        assert_eq!(resolve_home_origin(Some(&dc), "other"), home_origin_default());
        assert_eq!(resolve_home_origin(None, "h"), home_origin_default());
    }

    #[test]
    fn parse_and_resolve_multi_peer_origins() {
        // A deployment that federates content from MORE than one hosting peer:
        // the config carries several `origins`, and `resolve_home_origin` picks
        // the right one per target peer (boot_load registers them all). The home
        // is on one peer; another peer's site cross-links in from a third origin.
        let json = r#"{
            "surface": "site",
            "home_site": { "peer": "peer-a", "site": "labs", "loc": "" },
            "origins": {
                "peer-a": "https://a.example",
                "peer-b": "https://b.example",
                "peer-c": ""
            }
        }"#;
        let cfg = DeploymentConfig::parse(json).unwrap();
        assert_eq!(cfg.origins.len(), 3, "all three peer origins parsed");
        assert_eq!(resolve_home_origin(Some(&cfg), "peer-a").as_deref(), Some("https://a.example"));
        assert_eq!(resolve_home_origin(Some(&cfg), "peer-b").as_deref(), Some("https://b.example"));
        // A same-origin ("") entry resolves to "" here (the wasm `expand_origin`
        // turns it into window.location.origin at the call site); the key fact is
        // it's present and distinct per peer.
        assert_eq!(resolve_home_origin(Some(&cfg), "peer-c").as_deref(), Some(""));
        // A peer the config doesn't name falls back to the env default.
        assert_eq!(resolve_home_origin(Some(&cfg), "peer-z"), home_origin_default());
    }

    #[test]
    fn resolve_home_origin_passes_through_a_base_path_origin() {
        // The "change-prefix" / non-root deployment: when the SPA is served under
        // a sub-path (e.g. https://host/app/) the same-origin "" shortcut can't be
        // used (window.location.origin drops the path), so the config gives an
        // explicit base-path origin. It must pass through verbatim so the resolver
        // builds `{base}/{peer}/sites/...` under the sub-path.
        let mut dc = DeploymentConfig::default();
        dc.origins.insert("peer-a".into(), "https://host.example/app".into());
        assert_eq!(
            resolve_home_origin(Some(&dc), "peer-a").as_deref(),
            Some("https://host.example/app"),
            "base-path origin is not rewritten — subpath deployments resolve under it"
        );
    }

    // ── The three-state read (map-B3) ─────────────────────────────────────
    //
    // These are native because [`classify`] is pure — the split exists so every
    // outcome has a test instead of only the one a browser happened to produce.

    fn answered(status: u16, body: &str) -> Option<crate::adapters::browser::net::BoundedResponse> {
        Some(crate::adapters::browser::net::BoundedResponse {
            status,
            ok: (200..300).contains(&status),
            text: body.to_string(),
        })
    }

    /// **P — one variant per outcome, and each is a different KIND of fact.**
    #[test]
    fn every_outcome_of_a_document_read_has_its_own_variant() {
        // Served: the origin answered and declared something.
        let served = classify(answered(200, r#"{"surface":"site"}"#));
        assert!(matches!(served, DocumentRead::Served(_)), "got {served:?}");
        assert_eq!(served.clone().into_config().unwrap().surface.as_deref(), Some("site"));

        // 404: a FACT about the deployment — it serves no document, by choice.
        assert_eq!(classify(answered(404, "")), DocumentRead::NoDocument { status: 404 });
        assert_eq!(classify(answered(410, "")), DocumentRead::NoDocument { status: 410 });
        // Served-but-declares-nothing is the same fact by a different route.
        assert_eq!(classify(answered(200, "{}")), DocumentRead::NoDocument { status: 200 });

        // **And NOT any other non-2xx.** The first version of `classify` mapped
        // every `!ok` to `NoDocument`, so a CDN 502 reported as "this deployment
        // runs on build-time defaults BY CHOICE" — a false claim about the
        // deployer's intent, and the exact conflation this enum exists to
        // remove, one status family over. Found auditing this session's own
        // work; `PollError::NotFound` had already written the rule down.
        for status in [500u16, 502, 503] {
            assert_eq!(
                classify(answered(status, "")),
                DocumentRead::OriginError { status },
                "a {status} says NOTHING about whether a document exists"
            );
        }
        // ⭐ **And a 403 is not a fault either.** Split out on 2026-09-11,
        // adopting the replication proposal's six-outcome taxonomy — which is
        // finer than ours on exactly this status. The axis is the one every
        // other arm here is on: *whose fact is it.* A 5xx is the source's
        // operation; a 403 is the asker's authority, and an operator handed the
        // first goes and reads a healthy server's logs.
        assert_eq!(classify(answered(403, "")), DocumentRead::Refused { status: 403 });
        // **401 deliberately stays a fault.** *You have not authenticated* is an
        // invitation to try differently; widening this arm to mean "anything
        // about credentials" would lose the one thing it names.
        assert_eq!(classify(answered(401, "")), DocumentRead::OriginError { status: 401 });

        // A fact about the BYTES, never about whether a document exists. A
        // truncated or half-written file, or a proxy error page served 200.
        assert_eq!(
            classify(answered(200, "{ this is not json")),
            DocumentRead::Unreadable { status: 200 }
        );

        // Nothing heard: unreachable, aborted, or D23's deadline. A fact about
        // nothing, and the only outcome from which no conclusion may be drawn.
        assert_eq!(classify(None), DocumentRead::Unheard);
    }

    /// **N2 — a deadline expiry must be distinguishable from a 404, in the line
    /// an incident is debugged from.**
    ///
    /// This is the whole deliverable. The previous single `None` produced one
    /// outcome for a domain that ships no config on purpose and for a domain
    /// nobody could reach — opposite problems, one message. Asserted on the
    /// rendered sentence rather than on the variant, because the variant being
    /// distinct is worth nothing if both render the same words.
    #[test]
    fn a_deadline_does_not_read_like_a_404() {
        let not_served = classify(answered(404, ""));
        let unheard = classify(None);
        let unreadable = classify(answered(200, "nonsense"));

        let origin_error = classify(answered(502, ""));
        let all = [&not_served, &unheard, &unreadable, &origin_error];
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert_ne!(a.describe(), b.describe(), "{a:?} vs {b:?} render the same words");
                assert_ne!(a.label(), b.label(), "{a:?} vs {b:?} share a structured field");
            }
        }
        assert!(
            origin_error.describe().contains("says NOTHING"),
            "a server fault must not read as a statement about the deployment: {}",
            origin_error.describe()
        );
        // And each says the RIGHT thing, not merely a different thing.
        assert!(
            not_served.describe().contains("by choice"),
            "a 404 is the deployment's decision: {}",
            not_served.describe()
        );
        assert!(
            unheard.describe().contains("NOT evidence"),
            "a deadline must not read as 'the origin has none': {}",
            unheard.describe()
        );
        assert!(
            unreadable.describe().contains("malformed, not absent"),
            "unreadable bytes are not an absent document: {}",
            unreadable.describe()
        );
    }

    /// **The only distinction a caller may branch on**: did the origin answer?
    ///
    /// Everything else is reporting. This is the line between a fact about the
    /// deployment and a fact about the network, and it is what stops a future
    /// caller from writing down "this origin has no document" because a boot
    /// happened to time out (AP30 corollary (a)).
    #[test]
    fn only_a_404_is_a_fact_about_the_deployment() {
        // `origin_answered` is the literal question: was there an HTTP response.
        assert!(classify(answered(200, r#"{"surface":"site"}"#)).origin_answered());
        assert!(classify(answered(404, "")).origin_answered());
        assert!(classify(answered(502, "")).origin_answered());
        assert!(classify(answered(200, "broken")).origin_answered());
        assert!(!classify(None).origin_answered(), "a deadline is not an answer");

        // **And it is NOT the predicate a caller may act on.** A 502 answered
        // and said nothing about whether a document exists. Only `NoDocument`
        // is a statement about the deployment — which is why the useful
        // predicate is narrower than "did it answer", and why conflating them
        // is what the first version of this enum did.
        assert!(classify(answered(404, "")).declares_no_document());
        assert!(classify(answered(200, "{}")).declares_no_document());
        for other in [
            classify(answered(200, r#"{"surface":"site"}"#)),
            classify(answered(502, "")),
            classify(answered(403, "")),
            classify(answered(200, "broken")),
            classify(None),
        ] {
            assert!(
                !other.declares_no_document(),
                "{other:?} is not the deployment saying it has no document"
            );
        }

        // And only `Served` yields a config — nothing else may shape a boot,
        // which `into_config` enforces at the type level rather than by
        // convention.
        assert!(classify(answered(404, "")).into_config().is_none());
        assert!(classify(answered(502, "")).into_config().is_none());
        assert!(classify(answered(200, "broken")).into_config().is_none());
        assert!(classify(None).into_config().is_none());
    }

    #[test]
    fn resolve_boots_into_site_from_surface() {
        let site = DeploymentConfig { surface: Some("site".into()), ..Default::default() };
        assert!(resolve_boots_into_site(Some(&site)), "surface=site boots into the site");
        let chrome = DeploymentConfig { surface: Some("chrome".into()), ..Default::default() };
        assert!(!resolve_boots_into_site(Some(&chrome)), "chrome is not the overlay");
        let window = DeploymentConfig { surface: Some("window".into()), ..Default::default() };
        assert!(!resolve_boots_into_site(Some(&window)), "window is a non-overlay surface");
        // No config → the build default's posture (chrome on a default build).
        assert_eq!(resolve_boots_into_site(None), boot_default().active_from_boot_surface());
    }
}
