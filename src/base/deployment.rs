//! The names a deployment document and a session config share: the bundled
//! demo site's id, window type keys, and the registry pin. Pure values, moved
//! out of `session_config` and `window` (the shell) so the publisher, which
//! writes `/entity-deployment.json`, can name them (`PLAN-2026-11-20-a` P4).

/// The bundled demo site id — the default `home_site` content. Seeded by
/// [`ensure_demo_site`](crate::domain::content_site::demo_content::ensure_demo_site). This
/// is the *content* id, not a boot-path pointer: the app reaches it through
/// `home_site`, never a hard-coded constant.
pub const DEMO_SITE_ID: &str = "demo";

/// The window type the "show my site" posture boots maximized (the Site
/// Browser) — the publish default `--surface=window --window-type` and the
/// settings surface point at it. Must match a registered window type name
/// (`window_registry::standard_window_types`); the `site_browser_window_is_registered`
/// test pins it so a rename can't silently make the surface boot into the void.
/// This is the "maximized Site Browser" surface — chosen over the site overlay
/// for the default show-sites posture: it lives in the normal chrome (the user
/// can un-maximize, open other windows, browse the directory rail), so it's more
/// forgiving than the kiosk-like overlay. The overlay (`BootSurface::Site`) is
/// reserved for the locked-kiosk posture (surface=site + `site_mode.locked`).
// Native publish (`--window-type` default) + tests reference it; the wasm
// runtime doesn't call it directly anymore (the old `Profile::Site` preset did) —
// keep it as the canonical name, don't inline it.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // native-only: the publisher's `--window-type` default
// identity key: a WindowType name, displayed via `window.<slug>`
pub const SITE_BROWSER_WINDOW: &str = "Site Browser"; // i18n-ignore

/// A registry pin: **the one string a consumer holds a priori**, plus where that
/// registry is served from.
///
/// The peer-id is the whole of the trust decision — for Ed25519 canonical form
/// it *embeds* the 32-byte public key, so nothing is fetched to learn who the
/// registry is. The origin is trusted for nothing; it is only where bytes come
/// from, and every byte is checked against a hash chaining to a signature by the
/// pinned key. An empty origin means same-origin (the SPA expands it), matching
/// the `origins` map's convention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryPin {
    pub peer_id: String,
    pub origin: String,
}

impl RegistryPin {
    /// A deployment document's `name_registry_pin`, the one reading of it: boot
    /// seeds from it, and *Look up* reads another domain's (`B-412`). Dropped
    /// whole when the peer-id is missing — an origin alone is not a pin.
    pub fn from_deployment(doc: &serde_json::Map<String, serde_json::Value>) -> Option<Self> {
        let p = doc.get("name_registry_pin")?.as_object()?;
        let field = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let peer_id = field("peer_id");
        (!peer_id.is_empty()).then(|| RegistryPin { peer_id, origin: field("origin") })
    }
}

/// Resolve a possibly-legacy window-type key to its current canonical key. A
/// renamed type keeps its old key working here so stale **persisted references**
/// (a boot-surface `window_type` saved before the rename, a build-time
/// deployment config) still spawn. Add each rename as an arm; new callers use the
/// canonical key directly.
pub fn canonical_window_type(name: &str) -> &str {
    match name {
        // Renamed 2026-07-13: the System governance window (see
        // TERMINOLOGY-AND-WINDOWS.md).
        "System Backend" => "System Overview", // i18n-ignore — legacy→canonical type keys, not UI
        // Merged 2026-08-19: Games and Apps are one launcher with category
        // filters. A persisted workspace, a baked `ENTITY_STARTUP_WINDOW_TYPE`,
        // or a shell verb naming "Games" must still open something — without
        // this it resolves to no factory and silently opens nothing.
        "Games" => "Apps", // i18n-ignore — legacy→canonical type keys, not UI
        other => other,
    }
}
