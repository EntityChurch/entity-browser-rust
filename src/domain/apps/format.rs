//! Entity formats for the embedded-app (games) convention.
//!
//! Mirrors `site_format` (the content-site vocabulary): each type is a thin CBOR wrapper over an
//! [`Entity`] with a stable `app/...` type tag, a lossy `from_entity` returning
//! a default on garbage, and a deterministic `to_entity` (so identical bundles
//! content-address to the same store blob and dedup).
//!
//! Three types:
//! - [`AppCatalog`] — the index: one [`AppEntry`] per app (`id/name/desc/saves`).
//! - [`AppBundle`] — a single self-contained `.html` bundle (the iframe source).
//! - [`AppSave`] — opaque per-app save state (a JSON string; treated as a blob).

use entity_entity::Entity;

/// The catalog key an app sets to `true` to ask for the person's files (`crate::domain::apps::app_fs`). Here,
/// not in `app_fs`, because the codec reads it and `app_fs` is built on `apps`.
pub const FS_MANIFEST_KEY: &str = "x-fs";

/// Catalog entity type — the app index for a set (e.g. games).
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub const APP_CATALOG_TYPE: &str = "app/app-catalog";
/// Bundle entity type — one self-contained `.html` app.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub const APP_BUNDLE_TYPE: &str = "app/app-bundle";
/// Save-state entity type — opaque per-app persisted state.
pub const APP_SAVE_TYPE: &str = "app/app-save";

/// A per-app preferred-size hint (entity-apps' catalog `size`), read per-axis.
/// `Some(n)` on an axis = cap the stage to `n` CSS px (and center); `None` =
/// fill that axis. The whole hint absent (`AppEntry::size == None`) = the host's
/// per-set default. See `dom::games` for how the stage consumes it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppSize {
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// One catalog entry, matching entity-apps' `dist/index.json` shape. The first
/// four fields are required; `category`/`glyph`/`icon`/`size` are optional
/// presentation hints (older catalogs omit them → `None`, nothing breaks).
/// `icon` carries only the inline-SVG `body` (we support `type:"svg"`); the
/// host wraps it in a sanitized 24×24 viewBox.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub saves: bool,
    pub category: Option<String>,
    pub glyph: Option<String>,
    pub icon: Option<String>,
    pub size: Option<AppSize>,
    /// The entity-apps `type` string (`canvas-game`, `tool`, an L5
    /// [`super::paths::APP_TYPE_L5`], …). Used at ingest to split apps into sets
    /// ([`super::paths::set_for_type`]) and retained here so the host can pick
    /// the delivery mode per app (an L5 WASM-peer payload loads via `src`, not
    /// `srcdoc`). `None` on older catalogs that predate the field.
    pub app_type: Option<String>,
    /// The app opted in to the host's file verbs (catalog key
    /// [`crate::domain::apps::app_files::MANIFEST_KEY`], `x-files`). A **local extension**
    /// until entity-apps rules on the contract — see `app_files`. `false` for
    /// every catalog that does not carry the key, which is every catalog today.
    pub files: bool,
    /// The asset bundles the app reads by key (catalog key
    /// [`crate::domain::apps::assets::MANIFEST_KEY`], `x-assets`). A **local extension**,
    /// like `files`. Empty for every catalog that does not carry the key, and an
    /// empty list encodes to the pre-existing catalog bytes.
    pub assets: Vec<String>,
    /// The app keeps working files through the host (catalog key
    /// [`crate::domain::apps::workspace::MANIFEST_KEY`], `x-workspace`). A **local
    /// extension**, like `files`; `false` encodes to the pre-existing bytes.
    pub workspace: bool,
    /// The app asks for the person's files (catalog key
    /// [`FS_MANIFEST_KEY`], `x-fs`; entity-apps `HOST-FILES.md`).
    /// `false` encodes to the pre-existing bytes, like `files`.
    pub fs: bool,
    /// The network origins the app intends to contact, per element kind
    /// ([`REACH_KEY`]). **[`crate::domain::apps::app_reach::Reach::DENY`] for every catalog
    /// that does not carry the key, which is every catalog shipped today** —
    /// and a denying reach encodes to the pre-existing bytes.
    ///
    /// This is the one field on this entry that is **not** a local extension:
    /// it is `PROPOSAL-APP-CONVENTION-APPLICATION` §7's `reach`, built against
    /// while the proposal is a draft (its header invites exactly that). The
    /// final home is `requests.reach` on a *release* rather than a key on a
    /// catalog entry, so this spelling moves when the release type lands; what
    /// does not move is the value's shape, which is why the enforcement in
    /// `app_reach` is written against the shape and not against the location.
    pub reach: crate::domain::apps::app_reach::Reach,
    /// The **code capabilities** the app declared it requires (today: catalog
    /// keys [`crate::domain::apps::app_reach::EVAL_KEY`], [`crate::domain::apps::app_reach::WASM_KEY`] and
    /// [`crate::domain::apps::app_reach::WORKER_KEY`]). Default
    /// [`Requires::NONE`](crate::domain::apps::app_reach::Requires::NONE) — no capability
    /// beyond what the payload format itself forces — and a `NONE` requires
    /// encodes to the pre-existing catalog bytes.
    ///
    /// **A second axis, not a corner of `reach`.** `reach` says *where*; this
    /// says *what it may do with code*. `entity-apps` puts `x-eval` at the top
    /// level of a manifest, sibling to `reach`, and that is the structure —
    /// `app_reach`'s module doc has the argument. A `Requires` rather than a
    /// bare `bool` because §2.1's `requires` is a list and this entry is what
    /// it decodes into when its vocabulary lands.
    pub requires: crate::domain::apps::app_reach::Requires,
    /// APPLICATION DRAFT 7 am. 1's `tags` — open lowercase words, `key:value`
    /// facets among them ([`crate::domain::apps::facets`], `B-146`). **Empty for every
    /// catalog that does not carry the key**, and an empty list encodes as an
    /// absent key, so a catalog without tags keeps its pre-existing bytes.
    pub tags: Vec<String>,
}

/// The catalog key carrying §7's reach declaration.
///
/// **No `x-` prefix, deliberately.** The draft's §6 rules that these names are
/// standard once they are in a convention and renames the deployed `x-`
/// families once, there. The `x-` keys on this entry keep theirs because they
/// are still local extensions; this one is not.
///
/// **This is the spelling we WRITE** — one canonical spelling on the wire.
/// [`REACH_KEY_X`] is the second one we *read*, and only out of a source
/// manifest.
pub const REACH_KEY: &str = "reach";

/// The catalog / release key carrying an app's tags (`B-146`; APPLICATION
/// DRAFT 7 am. 1). One spelling, shared by the deployed entry, §2.1's release
/// and §2.4's catalog entry.
pub const TAGS_KEY: &str = "tags";

/// Decode a `tags` array: every **text** element, normalized
/// ([`crate::domain::apps::facets::normalize`]). A non-text element is dropped and a
/// non-array value reads as no tags — lossy and never a refusal, because tags
/// are presentation and decide nothing that runs.
pub fn decode_tags(v: &ciborium::Value) -> Vec<String> {
    match v.as_array() {
        Some(items) => crate::domain::apps::facets::normalize(items.iter().filter_map(|x| x.as_text())),
        None => Vec::new(),
    }
}

/// The same declaration under the `x-` family — **the only spelling the deployed
/// producer can carry today**, and an interim.
///
/// `entity-apps`' `build.py` copies a closed allowlist of ten contract keys into
/// `dist/index.json` **plus every `x-`-prefixed key, as a family**. Anything
/// else an app declares is **dropped**. So an app author who writes `reach:` in
/// a manifest today sees it silently vanish before it reaches any host — which
/// is the exact failure that seat already found once (*"a comment claiming a
/// factoring is not the factoring"*), from the other side.
///
/// So we read both: `reach` for the day their allowlist carries it, `x-reach`
/// for today, when it costs them nothing — which is what the `x-` prefix is
/// for, in their own words: *"the point of the prefix is that the sixth needs no
/// change here."* We never **write** this spelling.
///
/// ⏳ **Retire this when `reach` is in their `CATALOG_KEYS`** (routed
/// 2026-10-20). Tolerance on input is cheap and the safe direction; a second
/// spelling we emitted would be drift.
#[cfg(not(target_arch = "wasm32"))]
pub const REACH_KEY_X: &str = "x-reach";

/// The app catalog — the list rendered as the launcher grid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppCatalog {
    pub entries: Vec<AppEntry>,
}

impl AppCatalog {
    pub fn from_entity(entity: &Entity) -> Self {
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let map = match value.as_map() {
            Some(m) => m,
            None => return Self::default(),
        };
        let mut out = Self::default();
        for (k, v) in map {
            if k.as_text() == Some("entries") {
                if let Some(arr) = v.as_array() {
                    for item in arr {
                        out.entries.push(decode_entry(item));
                    }
                }
            }
        }
        out
    }

    /// ⭐ **Can this catalog say `wasm` and `worker` at all?** — derived from
    /// its own entries, which is the only input that cannot drift (`AP77`). The
    /// one bit [`crate::domain::apps::app_reach::Requires::granted_for_deployed`] needs to
    /// decide whether an absent declaration means *said no* or *could not say*.
    #[cfg(any(test, feature = "demo-apps"))]
    pub fn vocabulary(&self) -> crate::domain::apps::app_reach::CatalogVocabulary {
        crate::domain::apps::app_reach::CatalogVocabulary::of(self.entries.iter().map(|e| &e.requires))
    }

    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn to_entity(&self) -> Entity {
        let items: Vec<entity_ecf::Value> = self.entries.iter().map(encode_entry).collect();
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("entries".into()),
            entity_ecf::Value::Array(items),
        )]));
        Entity::new(APP_CATALOG_TYPE, data).unwrap()
    }
}

/// Encode one entry to a CBOR map. Required fields always; the optional hints
/// only when present, in a fixed key order — so a catalog with no hints encodes
/// byte-identically to the pre-hint format (no content-hash churn) and the
/// round-trip is stable.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
fn encode_entry(e: &AppEntry) -> entity_ecf::Value {
    let mut fields = vec![
        (entity_ecf::Value::Text("id".into()), entity_ecf::text(&e.id)),
        (entity_ecf::Value::Text("name".into()), entity_ecf::text(&e.name)),
        (
            entity_ecf::Value::Text("description".into()),
            entity_ecf::text(&e.description),
        ),
        (
            entity_ecf::Value::Text("saves".into()),
            entity_ecf::Value::Bool(e.saves),
        ),
    ];
    if let Some(c) = &e.category {
        fields.push((entity_ecf::Value::Text("category".into()), entity_ecf::text(c)));
    }
    if let Some(g) = &e.glyph {
        fields.push((entity_ecf::Value::Text("glyph".into()), entity_ecf::text(g)));
    }
    if let Some(i) = &e.icon {
        fields.push((entity_ecf::Value::Text("icon".into()), entity_ecf::text(i)));
    }
    if let Some(s) = &e.size {
        // A 2-key map; an axis is an Integer when capped, omitted when "fill".
        let mut axes = Vec::new();
        if let Some(w) = s.width {
            axes.push((entity_ecf::Value::Text("width".into()), entity_ecf::integer(w as i64)));
        }
        if let Some(h) = s.height {
            axes.push((entity_ecf::Value::Text("height".into()), entity_ecf::integer(h as i64)));
        }
        fields.push((entity_ecf::Value::Text("size".into()), entity_ecf::Value::Map(axes)));
    }
    // Appended LAST + only when present, so a catalog without it encodes
    // byte-identically to the pre-`app_type` format (no content-hash churn).
    if let Some(t) = &e.app_type {
        fields.push((entity_ecf::Value::Text("type".into()), entity_ecf::text(t)));
    }
    // Only when TRUE, and after `type`, for the same reason as `type`: a catalog
    // whose apps never opted in encodes byte-identically to one written before
    // the key existed. An explicit `false` is the same fact as an absent key and
    // gets the same bytes.
    if e.files {
        fields.push((
            entity_ecf::Value::Text(crate::domain::apps::app_files::MANIFEST_KEY.into()),
            entity_ecf::Value::Bool(true),
        ));
    }
    // Only when non-empty, for the same reason as `files`.
    if !e.assets.is_empty() {
        fields.push((
            entity_ecf::Value::Text(crate::domain::apps::assets::MANIFEST_KEY.into()),
            entity_ecf::Value::Array(e.assets.iter().map(entity_ecf::text).collect()),
        ));
    }
    // Only when true, last, for the same reason as `files`.
    if e.workspace {
        fields.push((
            entity_ecf::Value::Text(crate::domain::apps::workspace::MANIFEST_KEY.into()),
            entity_ecf::Value::Bool(true),
        ));
    }
    // Only when TRUE, like `files`.
    if e.fs {
        fields.push((
            entity_ecf::Value::Text(FS_MANIFEST_KEY.into()),
            entity_ecf::Value::Bool(true),
        ));
    }
    // Last, and only when the app declared some reach: an app that reaches no
    // network is the overwhelming majority (33 of the 37 apps `entity-apps`
    // master catalogues use no network API at all), and those must keep the
    // pre-existing bytes.
    if !e.reach.is_offline() || e.reach.links {
        fields.push((
            entity_ecf::Value::Text(REACH_KEY.into()),
            crate::domain::apps::app_reach::encode(&e.reach),
        ));
    }
    // Last, and only when the app asked: 2 of the 55 entries declare `x-eval`,
    // 5 `x-wasm` and 6 `x-worker`, so the rest keep the bytes they had before
    // these keys existed. Same rule as `files`/`assets`/`workspace`/`reach`
    // above — an explicit "no" is the same fact as an absent key and gets the
    // same bytes.
    //
    // ⭐⭐ **All three are encoded, and that is what makes `B-82` reach the
    // player.** The declaration enters at `apps::ingest` from
    // `dist/index.json`, but the surface that grants a returning profile's CSP
    // reads `app/app-catalog` **out of the tree** — so a key the ingest parses
    // and this encoder drops is a narrowing that works at `--ingest-apps` time
    // and silently reverts on the next boot. ⛔ **Do not "tidy" these into the
    // decoder only.** The round-trip is the contract:
    // `an_entry_round_trips_every_code_capability_through_the_tree`.
    //
    // ⚠ **Byte stability comes from a key being ABSENT, not from where it is
    // pushed.** `entity_ecf::to_ecf` canonicalizes map keys — sorted by encoded
    // length, then lexicographically (`core/ecf/src/encoder.rs:314`) — so the
    // order of these three `push`es never reaches the wire. What keeps a
    // catalog that declares only `x-eval` encoding to its pre-`AP-16` bytes is
    // that `x-wasm` and `x-worker` are **not emitted at all** when false, which
    // is the same rule `files`/`assets`/`workspace`/`reach` follow above.
    // `B-146`: only when non-empty, for `assets`' reason — a catalog whose
    // publisher wrote no tags keeps the bytes it had before the key existed.
    if !e.tags.is_empty() {
        fields.push((
            entity_ecf::Value::Text(TAGS_KEY.into()),
            entity_ecf::Value::Array(e.tags.iter().map(entity_ecf::text).collect()),
        ));
    }
    for (declared, key) in [
        (e.requires.eval, crate::domain::apps::app_reach::EVAL_KEY),
        (e.requires.wasm, crate::domain::apps::app_reach::WASM_KEY),
        (e.requires.worker, crate::domain::apps::app_reach::WORKER_KEY),
    ] {
        if declared {
            fields.push((entity_ecf::Value::Text(key.into()), entity_ecf::Value::Bool(true)));
        }
    }
    entity_ecf::Value::Map(fields)
}

fn decode_entry(item: &ciborium::Value) -> AppEntry {
    let mut e = AppEntry::default();
    if let Some(map) = item.as_map() {
        for (k, v) in map {
            match k.as_text() {
                Some("id") => e.id = v.as_text().unwrap_or("").to_string(),
                Some("name") => e.name = v.as_text().unwrap_or("").to_string(),
                Some("description") => e.description = v.as_text().unwrap_or("").to_string(),
                Some("saves") => e.saves = v.as_bool().unwrap_or(false),
                Some("category") => e.category = v.as_text().map(str::to_string),
                Some("glyph") => e.glyph = v.as_text().map(str::to_string),
                Some("icon") => e.icon = v.as_text().map(str::to_string),
                Some("size") => e.size = decode_size(v),
                Some("type") => e.app_type = v.as_text().map(str::to_string),
                Some(TAGS_KEY) => e.tags = decode_tags(v),
                Some(crate::domain::apps::app_files::MANIFEST_KEY) => e.files = v.as_bool().unwrap_or(false),
                Some(crate::domain::apps::assets::MANIFEST_KEY) => e.assets = decode_bundle_names(v),
                Some(crate::domain::apps::workspace::MANIFEST_KEY) => e.workspace = v.as_bool().unwrap_or(false),
                Some(FS_MANIFEST_KEY) => e.fs = v.as_bool().unwrap_or(false),
                Some(REACH_KEY) => {
                    e.reach = crate::domain::apps::app_reach::decode(v).unwrap_or(crate::domain::apps::app_reach::Reach::DENY)
                }
                // Only a CBOR `true` grants it. Anything else — a text "true",
                // a 1, a map — decodes to no capability, which is the safe
                // direction and the same lossy-narrowing rule the rest of this
                // decoder follows (the catalog is untrusted input; the
                // publisher-side check that a wrong value is an ERROR lives in
                // `apps::ingest`).
                Some(crate::domain::apps::app_reach::EVAL_KEY) => {
                    e.requires.eval = v.as_bool().unwrap_or(false)
                }
                Some(crate::domain::apps::app_reach::WASM_KEY) => {
                    e.requires.wasm = v.as_bool().unwrap_or(false)
                }
                Some(crate::domain::apps::app_reach::WORKER_KEY) => {
                    e.requires.worker = v.as_bool().unwrap_or(false)
                }
                _ => {}
            }
        }
    }
    e
}

/// Decode an `x-assets` list: every element that is a valid bundle name, in
/// order, without duplicates. A malformed element is dropped rather than failing
/// the entry — the catalog is untrusted input and the other apps in it still run;
/// the app simply gets `not-declared` for a bundle it spelled wrong.
fn decode_bundle_names(v: &ciborium::Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in v.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        if let Some(name) = item.as_text() {
            if crate::domain::apps::assets::valid_bundle_name(name) && !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// Decode a `size` value (`{width?,height?}` map) into an [`AppSize`]. A missing
/// or non-integer axis → `None` (fill). Returns `None` if `v` isn't a map.
fn decode_size(v: &ciborium::Value) -> Option<AppSize> {
    let map = v.as_map()?;
    let mut size = AppSize::default();
    for (k, av) in map {
        let n = av.as_integer().and_then(|i| u32::try_from(i128::from(i)).ok());
        match k.as_text() {
            Some("width") => size.width = n,
            Some("height") => size.height = n,
            _ => {}
        }
    }
    Some(size)
}

/// A single self-contained `.html` app bundle (the iframe `srcdoc`/`src` source).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppBundle {
    pub html: String,
}

impl AppBundle {
    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn new(html: impl Into<String>) -> Self {
        Self { html: html.into() }
    }

    pub fn from_entity(entity: &Entity) -> Self {
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let mut out = Self::default();
        if let Some(map) = value.as_map() {
            for (k, v) in map {
                if k.as_text() == Some("html") {
                    out.html = v.as_text().unwrap_or("").to_string();
                }
            }
        }
        out
    }

    #[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("html".into()),
            entity_ecf::text(&self.html),
        )]));
        Entity::new(APP_BUNDLE_TYPE, data).unwrap()
    }
}

/// Opaque per-app save state. The host treats `state` as an opaque JSON string
/// (the app's `serialize()` output); we never reach into it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppSave {
    pub state: String,
}

impl AppSave {
    pub fn new(state: impl Into<String>) -> Self {
        Self { state: state.into() }
    }

    pub fn from_entity(entity: &Entity) -> Self {
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let mut out = Self::default();
        if let Some(map) = value.as_map() {
            for (k, v) in map {
                if k.as_text() == Some("state") {
                    out.state = v.as_text().unwrap_or("").to_string();
                }
            }
        }
        out
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("state".into()),
            entity_ecf::text(&self.state),
        )]));
        Entity::new(APP_SAVE_TYPE, data).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_round_trips() {
        let c = AppCatalog {
            entries: vec![
                AppEntry {
                    id: "tic-tac-toe".into(),
                    name: "Tic-Tac-Toe".into(),
                    description: "X and O".into(),
                    saves: true,
                    ..Default::default()
                },
                AppEntry {
                    id: "war".into(),
                    name: "War".into(),
                    description: "flip and compare".into(),
                    saves: false,
                    ..Default::default()
                },
            ],
        };
        let c2 = AppCatalog::from_entity(&c.to_entity());
        assert_eq!(c, c2);
        assert_eq!(c.to_entity().entity_type, APP_CATALOG_TYPE);
    }

    #[test]
    fn entry_presentation_hints_round_trip() {
        let c = AppCatalog {
            entries: vec![
                AppEntry {
                    id: "audio-lab".into(),
                    name: "Audio Lab".into(),
                    description: "bench".into(),
                    saves: false,
                    category: Some("audio".into()),
                    glyph: Some("🎛️".into()),
                    icon: Some("<path d='M6 4v16'/>".into()),
                    size: Some(AppSize { width: Some(460), height: Some(600) }),
                    app_type: Some("tool".into()),
                    tags: vec!["maturity:labs".into(), "synth".into()],
                    files: true,
                    assets: vec!["guest".into(), "packages".into()],
                    workspace: true,
                    fs: true,
                    reach: crate::domain::apps::app_reach::Reach::DENY,
                    requires: crate::domain::apps::app_reach::Requires { eval: true, ..crate::domain::apps::app_reach::Requires::NONE },
                },
                // width-only cap (height fills), and no hints at all.
                AppEntry {
                    id: "beat-maker".into(),
                    name: "Beat Maker".into(),
                    description: "seq".into(),
                    saves: true,
                    size: Some(AppSize { width: Some(680), height: None }),
                    ..Default::default()
                },
                AppEntry {
                    id: "war".into(),
                    name: "War".into(),
                    description: "cards".into(),
                    saves: true,
                    ..Default::default()
                },
            ],
        };
        assert_eq!(AppCatalog::from_entity(&c.to_entity()), c);
    }

    #[test]
    fn hintless_entry_encodes_identically_to_pre_hint_format() {
        // A catalog carrying no optional hints must content-address to the same
        // bytes it did before the hint fields existed (no hash churn on deploys
        // whose catalog predates them).
        let bare = AppCatalog {
            entries: vec![AppEntry {
                id: "war".into(),
                name: "War".into(),
                description: "cards".into(),
                saves: true,
                ..Default::default()
            }],
        };
        // Hand-built pre-hint encoding (the 4 required keys only).
        let legacy = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("entries".into()),
            entity_ecf::Value::Array(vec![entity_ecf::Value::Map(vec![
                (entity_ecf::Value::Text("id".into()), entity_ecf::text("war")),
                (entity_ecf::Value::Text("name".into()), entity_ecf::text("War")),
                (entity_ecf::Value::Text("description".into()), entity_ecf::text("cards")),
                (entity_ecf::Value::Text("saves".into()), entity_ecf::Value::Bool(true)),
            ])]),
        )]));
        assert_eq!(bare.to_entity().data, legacy);

        // And an app that did not opt in to files is the same bytes: `files:
        // false` must not add a key, or every catalog re-addresses on upgrade.
        let explicit_false = AppCatalog {
            entries: vec![AppEntry { files: false, ..bare.entries[0].clone() }],
        };
        assert_eq!(explicit_false.to_entity().data, legacy);

        // Nor does an empty `assets` list.
        let no_assets = AppCatalog {
            entries: vec![AppEntry { assets: Vec::new(), ..bare.entries[0].clone() }],
        };
        assert_eq!(no_assets.to_entity().data, legacy);

        // Nor does a DENYING reach. 46 of the 52 built bundles reach no
        // network, so the default posture must not re-address a single catalog.
        let denied = AppCatalog {
            entries: vec![AppEntry {
                reach: crate::domain::apps::app_reach::Reach::DENY,
                ..bare.entries[0].clone()
            }],
        };
        assert_eq!(denied.to_entity().data, legacy);

        // Nor does an app that requires no code capability — 50 of the 52.
        let plain = AppCatalog {
            entries: vec![AppEntry {
                requires: crate::domain::apps::app_reach::Requires::NONE,
                ..bare.entries[0].clone()
            }],
        };
        assert_eq!(plain.to_entity().data, legacy);
    }

    /// **`AE-1` on the wire.** The declaration survives the catalog round-trip
    /// under the key the producer actually ships, by literal — a rename is
    /// caught here rather than by two apps quietly losing their console.
    #[test]
    fn an_eval_declaration_is_encoded_under_the_extension_key_and_only_when_set() {
        let opted = AppCatalog {
            entries: vec![AppEntry {
                id: "runner".into(),
                requires: crate::domain::apps::app_reach::Requires { eval: true, ..crate::domain::apps::app_reach::Requires::NONE },
                ..Default::default()
            }],
        };
        let data = opted.to_entity().data;
        let v: ciborium::Value = ciborium::from_reader(data.as_slice()).unwrap();
        let entry = &v.as_map().unwrap()[0].1.as_array().unwrap()[0];
        let keys: Vec<&str> = entry.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text()).collect();
        assert!(keys.contains(&"x-eval"), "declaration not encoded under x-eval: {keys:?}");
        assert_eq!(AppCatalog::from_entity(&opted.to_entity()), opted);

        // A hand-built entry whose value is not a CBOR boolean grants nothing:
        // the reader narrows, and the publisher-side error is `apps::ingest`'s.
        for junk in [entity_ecf::text("true"), entity_ecf::integer(1)] {
            let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
                entity_ecf::Value::Text("entries".into()),
                entity_ecf::Value::Array(vec![entity_ecf::Value::Map(vec![
                    (entity_ecf::Value::Text("id".into()), entity_ecf::text("runner")),
                    (entity_ecf::Value::Text("x-eval".into()), junk),
                ])]),
            )]));
            let decoded = AppCatalog::from_entity(&Entity::new(APP_CATALOG_TYPE, data).unwrap());
            assert!(
                decoded.entries[0].requires.is_plain(),
                "a non-boolean x-eval granted the code capability"
            );
        }
    }

    /// ⭐⭐ **`B-82`'s wire gate, and the one that makes the narrowing reach a
    /// returning profile at all.**
    ///
    /// All three code capabilities survive the catalog round-trip under the keys
    /// the producer ships. ⛔ **This is not decoration.** The declaration enters
    /// at `apps::ingest` from `dist/index.json`, but the surface that grants a
    /// returning profile's CSP reads `app/app-catalog` **out of the tree** — so
    /// a key the ingest parses and the encoder drops is a narrowing that works
    /// once, at `--ingest-apps` time, and silently reverts on the next boot. The
    /// symptom would be *"it worked when I published it"*, which is the hardest
    /// shape of this bug to find.
    ///
    /// ⚠ It also pins the **byte stability** rule: an entry declaring only
    /// `x-eval` must encode exactly as it did before the other two keys
    /// existed, or 55 published releases change hash for nothing.
    #[test]
    fn an_entry_round_trips_every_code_capability_through_the_tree() {
        use crate::domain::apps::app_reach::Requires;

        for declared in [
            Requires { eval: true, wasm: false, worker: false },
            Requires { eval: false, wasm: true, worker: false },
            Requires { eval: false, wasm: false, worker: true },
            Requires { eval: false, wasm: true, worker: true },
            Requires { eval: true, wasm: true, worker: true },
        ] {
            let before = AppCatalog {
                entries: vec![AppEntry {
                    id: "alpine".into(),
                    requires: declared,
                    ..Default::default()
                }],
            };
            let after = AppCatalog::from_entity(&before.to_entity());
            assert_eq!(after, before, "{declared:?} did not survive the tree");
            assert_eq!(after.entries[0].requires, declared, "{declared:?}");
        }

        // The keys are the producer's own spellings, by literal — a rename is
        // caught here rather than by six apps quietly losing a capability.
        let all = AppCatalog {
            entries: vec![AppEntry {
                id: "iade".into(),
                requires: Requires { eval: true, wasm: true, worker: true },
                ..Default::default()
            }],
        };
        let data = all.to_entity().data;
        let v: ciborium::Value = ciborium::from_reader(data.as_slice()).unwrap();
        let entry = &v.as_map().unwrap()[0].1.as_array().unwrap()[0];
        let keys: Vec<&str> =
            entry.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text()).collect();
        for key in ["x-eval", "x-wasm", "x-worker"] {
            assert!(keys.contains(&key), "{key} is not on the wire: {keys:?}");
        }

        // ⛔ **Byte stability, as bytes.** An entry declaring only `x-eval` must
        // encode to exactly the bytes it encoded to before `x-wasm`/`x-worker`
        // existed, and an entry declaring nothing to the bytes it had before
        // any of the three did — otherwise 55 published releases change hash
        // for a key none of them carries.
        let keys_of = |requires: Requires| -> Vec<String> {
            let catalog = AppCatalog {
                entries: vec![AppEntry { id: "x".into(), requires, ..Default::default() }],
            };
            let data = catalog.to_entity().data;
            let v: ciborium::Value = ciborium::from_reader(data.as_slice()).unwrap();
            v.as_map().unwrap()[0].1.as_array().unwrap()[0]
                .as_map()
                .unwrap()
                .iter()
                .filter_map(|(k, _)| k.as_text())
                .map(str::to_string)
                .collect()
        };
        let plain = keys_of(Requires::NONE);
        for key in ["x-eval", "x-wasm", "x-worker"] {
            assert!(
                !plain.contains(&key.to_string()),
                "an app that declared nothing carries {key}: {plain:?}"
            );
        }
        // `eval` alone adds exactly one key, and it is the one it always added.
        // ⚠ Asserted as a SET, not by position: ECF sorts map keys by encoded
        // length then lexicographically, so `x-eval` lands between `saves` and
        // `x-worker` and never at the end.
        let eval_only = keys_of(Requires { eval: true, ..Requires::NONE });
        assert_eq!(
            eval_only.len(),
            plain.len() + 1,
            "an eval-only entry's key set moved: {eval_only:?} vs {plain:?}"
        );
        assert!(eval_only.contains(&"x-eval".to_string()), "{eval_only:?}");
        for key in ["x-wasm", "x-worker"] {
            assert!(
                !eval_only.contains(&key.to_string()),
                "an eval-only entry carries {key}, which moves 55 release hashes: {eval_only:?}"
            );
        }
    }

    /// A declared reach survives the catalog round-trip, under the key §7
    /// spells, with the origins normalized on the way in.
    #[test]
    fn a_declared_reach_is_encoded_under_the_convention_key_and_round_trips() {
        use crate::domain::apps::app_reach::{Origins, Reach};
        let declared = Reach {
            connect: Some(Origins::Listed(vec!["https://api.weather.gov".into()])),
            image: Some(Origins::Listed(vec!["https://gibs.earthdata.nasa.gov".into()])),
            media: Some(Origins::Any),
            links: false,
        };
        let c = AppCatalog {
            entries: vec![AppEntry { id: "weather".into(), reach: declared.clone(), ..Default::default() }],
        };
        let data = c.to_entity().data;
        let v: ciborium::Value = ciborium::from_reader(data.as_slice()).unwrap();
        let entry = &v.as_map().unwrap()[0].1.as_array().unwrap()[0];
        let keys: Vec<&str> = entry.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text()).collect();
        // By literal, not by the constant, so a rename is caught here.
        assert!(keys.contains(&"reach"), "reach not encoded under its key: {keys:?}");
        assert_eq!(AppCatalog::from_entity(&c.to_entity()).entries[0].reach, declared);
    }

    #[test]
    fn an_assets_declaration_is_encoded_under_the_extension_key_and_bad_names_are_dropped() {
        let opted = AppCatalog {
            entries: vec![AppEntry { id: "vm".into(), assets: vec!["guest".into()], ..Default::default() }],
        };
        let data = opted.to_entity().data;
        let v: ciborium::Value = ciborium::from_reader(data.as_slice()).unwrap();
        let entry = &v.as_map().unwrap()[0].1.as_array().unwrap()[0];
        let keys: Vec<&str> = entry.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text()).collect();
        assert!(keys.contains(&"x-assets"), "declaration not encoded under x-assets: {keys:?}");
        assert_eq!(AppCatalog::from_entity(&opted.to_entity()), opted);

        // A hand-built entry whose list carries junk keeps only the valid names.
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("entries".into()),
            entity_ecf::Value::Array(vec![entity_ecf::Value::Map(vec![
                (entity_ecf::Value::Text("id".into()), entity_ecf::text("vm")),
                (
                    entity_ecf::Value::Text("x-assets".into()),
                    entity_ecf::Value::Array(vec![
                        entity_ecf::text("guest"),
                        entity_ecf::text("../up"),
                        entity_ecf::integer(3),
                        entity_ecf::text("guest"),
                        entity_ecf::text("pkgs"),
                    ]),
                ),
            ])]),
        )]));
        let decoded = AppCatalog::from_entity(&Entity::new(APP_CATALOG_TYPE, data).unwrap());
        assert_eq!(decoded.entries[0].assets, vec!["guest".to_string(), "pkgs".to_string()]);
    }

    #[test]
    fn a_files_opt_in_is_encoded_under_the_extension_key_and_only_when_set() {
        let opted = AppCatalog {
            entries: vec![AppEntry { id: "vm".into(), files: true, ..Default::default() }],
        };
        let data = opted.to_entity().data;
        let v: ciborium::Value = ciborium::from_reader(data.as_slice()).unwrap();
        let entry = &v.as_map().unwrap()[0].1.as_array().unwrap()[0];
        let keys: Vec<&str> = entry.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text()).collect();
        // By literal: the wire key, not the constant, so a rename is caught.
        assert!(keys.contains(&"x-files"), "opt-in not encoded under x-files: {keys:?}");
        assert_eq!(AppCatalog::from_entity(&opted.to_entity()), opted);
    }

    #[test]
    fn bundle_round_trips_and_dedups() {
        let a = AppBundle::new("<html><body>hi</body></html>");
        let a2 = AppBundle::from_entity(&a.to_entity());
        assert_eq!(a, a2);
        // identical bundles content-address to identical bytes (store dedup).
        let b = AppBundle::new("<html><body>hi</body></html>");
        assert_eq!(a.to_entity().data, b.to_entity().data);
        assert_eq!(a.to_entity().entity_type, APP_BUNDLE_TYPE);
    }

    #[test]
    fn save_round_trips() {
        let s = AppSave::new(r#"{"score":42}"#);
        let s2 = AppSave::from_entity(&s.to_entity());
        assert_eq!(s, s2);
        assert_eq!(s.to_entity().entity_type, APP_SAVE_TYPE);
    }

    #[test]
    fn garbage_decodes_to_default() {
        let junk = Entity::new(APP_CATALOG_TYPE, vec![0xff, 0x00, 0x13]).unwrap();
        assert_eq!(AppCatalog::from_entity(&junk), AppCatalog::default());
    }
}
