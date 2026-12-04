//! Ingest an `entity-apps` `dist/` directory into the embedded-app formats.
//!
//! Mirrors `content_site::ingest`: a pure disk→entities reader (no peer/tree
//! coupling) so it's native-testable and reusable by both the publish pipeline
//! (disk→`.bin`) and an in-app importer. The `dist/` shape is:
//! ```text
//! dist/index.json     [{ id, name, description, saves, type }, …]  (the catalog)
//! dist/<id>.html      one self-contained bundle per entry
//! ```
//!
//! Entries are **split into app-sets by their `type`** ([`paths::set_for_type`]):
//! `canvas-game` → the `games` set, everything else (tool, calendar, …) → the
//! `apps` set. A single `dist/` therefore yields one [`IngestedApps`] per set.

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use crate::domain::apps::format::{AppBundle, AppCatalog};
#[cfg(not(target_arch = "wasm32"))]
use crate::domain::apps::format::{AppEntry, AppSize};
#[cfg(not(target_arch = "wasm32"))]
use crate::domain::apps::paths;
#[cfg(not(target_arch = "wasm32"))]
use crate::adapters::entity::peers::Peers;

/// Parse a catalog `size` value (`{ "width": N|null, "height": N|null }`) into
/// an [`AppSize`]. A missing/null/non-positive axis → `None` ("fill that axis").
/// `size` absent (or not an object) → `None` (the host's per-set default).
#[cfg(not(target_arch = "wasm32"))]
fn parse_size(v: Option<&serde_json::Value>) -> Option<AppSize> {
    let obj = v?.as_object()?;
    let axis = |k: &str| {
        obj.get(k)
            .and_then(|x| x.as_u64())
            .filter(|n| *n > 0)
            .and_then(|n| u32::try_from(n).ok())
    };
    let size = AppSize {
        width: axis("width"),
        height: axis("height"),
    };
    // All-null/absent axes carry no information beyond the default — collapse to
    // `None` so such an entry encodes identically to a hint-less one.
    if size.width.is_none() && size.height.is_none() {
        None
    } else {
        Some(size)
    }
}

/// Parse a catalog `x-assets` value. Absent → no bundles. **Present and wrong
/// is an error at ingest** (unlike the decoder, which drops junk): ingest is
/// authoring, and a publisher who misspelled a bundle name wants to hear it
/// here, not from an app that answers `not-declared` in production.
#[cfg(not(target_arch = "wasm32"))]
fn parse_bundle_names(v: Option<&serde_json::Value>) -> Result<Vec<String>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let arr = v
        .as_array()
        .ok_or_else(|| format!("{} must be an array of bundle names", crate::domain::apps::assets::MANIFEST_KEY))?;
    let mut out: Vec<String> = Vec::new();
    for item in arr {
        let name = item.as_str().filter(|n| crate::domain::apps::assets::valid_bundle_name(n)).ok_or_else(|| {
            format!("{} holds an invalid bundle name: {item}", crate::domain::apps::assets::MANIFEST_KEY)
        })?;
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    Ok(out)
}

/// Parse the manifest's **three** code-capability declarations (`x-eval`,
/// `x-wasm`, `x-worker` today; §2.1's `requires` list when the rename lands).
/// All absent → [`Requires::NONE`](crate::domain::apps::app_reach::Requires::NONE).
///
/// **Present and wrong is an error**, like `parse_reach` and for the inverse
/// reason: a value we cannot read means *no capability*, the app's console
/// stops evaluating, and the symptom is the app looking broken rather than the
/// manifest looking wrong. The publisher is the only party who can tell those
/// apart, and only while the manifest is open — which is here.
///
/// ⚠ **A truthy-looking non-boolean is the case this is really about.**
/// `"x-eval": "true"` is the mistake a hand-edited manifest makes, and silently
/// reading it as `false` would deny the capability while *looking* declared
/// from the publisher's side.
///
/// ⭐ **`x-wasm` / `x-worker` joined on 2026-11-05** (`B-82`, on `AP-16`). Before
/// that only `eval` was read here and the other two were the dated widening's
/// business at the call sites; now the publisher declares them and this is where
/// they enter. ⛔ **Nothing is inferred from bytes** — §7's *declared, never
/// derived*, `APP-22` being the check that forbids exactly that. The six-app
/// population is the publisher's own derivation, not ours.
///
/// ⚠ **Not `null`-filled, verified rather than assumed.** `build.py` writes
/// `{k: m.get(k) for k in CATALOG_KEYS}` and then `entry.update(... if
/// k.startswith(CATALOG_PREFIX))` — so a `CATALOG_KEYS` member is emitted for
/// every app (as `null` when absent) while an `x-` key is emitted **only when
/// present**. That asymmetry is what cost `B-69` a whole corpus refusal on
/// `reach`, so each key here is read `null`-tolerantly anyway.
#[cfg(not(target_arch = "wasm32"))]
fn parse_requires(
    item: &serde_json::Value,
    app_id: &str,
) -> Result<crate::domain::apps::app_reach::Requires, String> {
    use crate::domain::apps::app_reach::{EVAL_KEY, WASM_KEY, WORKER_KEY};

    // `null` is absent, for `parse_reach`'s reason — and written even where
    // `build.py` cannot produce it today, because a hand-written `index.json`
    // can, and because the whole future of these keys is to stop being `x-`
    // keys (→ `requires`, §5.1) and join a list that is serialized differently.
    let flag = |key: &str| -> Result<bool, String> {
        let Some(v) = item.get(key).filter(|v| !v.is_null()) else { return Ok(false) };
        v.as_bool().ok_or_else(|| {
            format!(
                "app '{app_id}': {key} must be a boolean (it is a code-capability declaration, \
                 not a list of origins)"
            )
        })
    };

    Ok(crate::domain::apps::app_reach::Requires {
        eval: flag(EVAL_KEY)?,
        wasm: flag(WASM_KEY)?,
        worker: flag(WORKER_KEY)?,
    })
}

/// Parse a manifest `reach` value into `PROPOSAL-APP-CONVENTION-APPLICATION`
/// §7's shape. Absent → [`Reach::DENY`](crate::domain::apps::app_reach::Reach::DENY).
///
/// **Present and wrong is an error**, for `parse_bundle_names`' reason and a
/// sharper one: a mistyped origin here does not fail loudly at run time, it
/// *denies* — and a denial looks exactly like the app being broken. The
/// publisher is the only party who can tell the two apart, and only while the
/// manifest is open.
#[cfg(not(target_arch = "wasm32"))]
fn parse_reach(v: Option<&serde_json::Value>, app_id: &str) -> Result<crate::domain::apps::app_reach::Reach, String> {
    use crate::domain::apps::app_reach::{normalize_origin, Origins, Reach};
    // ⛔⛔ **A JSON `null` IS ABSENT HERE, and reading it as present-and-wrong
    // refused the whole corpus** (found 2026-11-03 by building `entity-apps`
    // master `8a665467` and publishing it — `B-69`).
    //
    // `build.py` writes its catalog as `{k: m.get(k) for k in CATALOG_KEYS}`,
    // so **every key in that closed list is emitted for every app**, as `null`
    // when the manifest does not carry it. `reach` joined `CATALOG_KEYS` the
    // same day we started reading it, which put `"reach": null` on **48 of the
    // 55 entries** — and this parser's *"present and wrong is an error"* rule
    // then stopped `publish --ingest-apps` on the first app alphabetically,
    // with a message about element kinds. ⚠ The rule is right and the reading
    // was wrong: `null` is how their serializer spells *this app declared
    // nothing*, which is `Reach::DENY`.
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(Reach::DENY) };
    let map = v
        .as_object()
        .ok_or_else(|| format!("app '{app_id}': reach must be an object of element kinds"))?;
    let mut out = Reach::DENY;
    for (key, val) in map {
        if key == "links" {
            out.links = val
                .as_bool()
                .ok_or_else(|| format!("app '{app_id}': reach.links must be a boolean"))?;
            continue;
        }
        let slot = match key.as_str() {
            "connect" => &mut out.connect,
            "media" => &mut out.media,
            "image" => &mut out.image,
            // Unknown kinds are NOT ignored here. A publisher who wrote
            // `script:` meant something, and ignoring it publishes a narrower
            // policy than they declared with no way to notice.
            other => return Err(format!("app '{app_id}': reach has no element kind '{other}'")),
        };
        if val.as_str() == Some("any") {
            *slot = Some(Origins::Any);
            continue;
        }
        let arr = val.as_array().ok_or_else(|| {
            format!("app '{app_id}': reach.{key} must be an array of origins or the string \"any\"")
        })?;
        let mut origins: Vec<String> = Vec::new();
        for item in arr {
            let raw = item
                .as_str()
                .ok_or_else(|| format!("app '{app_id}': reach.{key} holds a non-string origin"))?;
            let o = normalize_origin(raw)
                .map_err(|e| format!("app '{app_id}': reach.{key} origin {raw:?} is invalid ({e:?})"))?;
            if !origins.contains(&o) {
                origins.push(o);
            }
        }
        // An empty array is the same fact as an absent kind; one spelling.
        *slot = (!origins.is_empty()).then_some(Origins::Listed(origins));
    }
    Ok(out)
}

/// Hosts a bundle names in its own bytes — supplementary context for the
/// undeclared-reach warning below. Scheme-prefixed literals only, deduplicated,
/// in order.
///
/// **Deliberately not a refusal and deliberately not a declaration.** Measured
/// over the 37 catalogued bundles: `alpine`, `kolibri`, `tinycore` and `eterm`
/// carry third-party hosts that are **provenance shown in the UI** (`home:`,
/// `source:`, a licence header) and one that is a *parser base*
/// (`http://mirror.invalid/`) which is never fetched. A gate that failed on a
/// literal would refuse four apps for displaying an attribution. So this
/// reports and the publisher decides — which is also the only honest reading,
/// because the origins of three apps are not literals at all (one reads them
/// from its dataset, three from a URL the person types at run time).
///
/// ⚠⚠ **AND THIS FUNCTION'S OUTPUT IS STILL NOT A CENSUS. Scored 2026-10-25**
/// against *their own* two-sided declaration (`test/run.js` `NETWORKED`, the
/// origin table arch's correction 5 named), over `entity-apps` master
/// `8997239d` **built fresh** — 41 of 41 bundles present:
///
/// | | |
/// |---|---|
/// | fires on | `alpine` · `kolibri` · `tinycore` · `weather` · `world-weather` · `world-radio` · `iptv` |
/// | actually reaches | `weather` · `world-weather` · `world-radio` · `iptv` |
/// | | **precision 4/7 · recall 4/4** |
///
/// So on this corpus it misses nothing, and the three false positives are the
/// hedge above working exactly as documented — they survive minification
/// because they are *displayed* strings, not comments.
///
/// ⛔ **But the host LIST is not the app's reach, and that is the part to carry
/// forward.** `world-radio` is caught here by **two** hosts (a map ground and a
/// vendored CDN comment) while the app plays ~14,000 broadcasters whose
/// addresses live in its `x-assets` dataset and appear nowhere in its bytes.
/// A detector that fires for the wrong reason still scores as a hit. ⇒ **reach
/// is a property of what an app will do with data it has not loaded yet, not of
/// its bytes** — it has to be declared, and `"any"` is the honest declaration
/// for that class rather than a cop-out (the convention's §7).
///
/// ⚠ **The 2026-10-20 packet that got this wrong did not get it wrong HERE.**
/// It read a `dist/` built at an older commit, in which `iptv`, `world-radio`
/// and `world-weather` did not exist, and named this function's four survivors
/// as the affected set. **The instrument was fine; the corpus was stale.**
/// `method-how-we-measure.md`.
#[cfg(not(target_arch = "wasm32"))]
fn hosts_named_in(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for scheme in ["https://", "http://", "wss://", "ws://"] {
        let mut rest = html;
        while let Some(i) = rest.find(scheme) {
            rest = &rest[i + scheme.len()..];
            let host: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
                .collect();
            // Our own origins, the schema/licence boilerplate, and anything
            // that is plainly not a host.
            let boring = host.is_empty()
                || !host.contains('.')
                || host.ends_with("w3.org")
                || host.ends_with("mozilla.org")
                || host.ends_with("creativecommons.org")
                || host == "localhost"
                || host.starts_with("127.")
                || host.ends_with(".invalid")
                || host.ends_with(".local");
            if !boring && !out.contains(&host) {
                out.push(host);
            }
        }
    }
    out
}

/// The catalog + every bundle read from a `dist/` directory. The catalog is the
/// index; `bundles` pairs each `id` with its self-contained HTML.
#[derive(Default)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub struct IngestedApps {
    pub catalog: AppCatalog,
    pub bundles: Vec<(String, AppBundle)>,
    /// Every declared asset bundle that was found, with its content closure.
    /// See [`crate::domain::apps::assets`].
    pub assets: Vec<crate::domain::apps::assets::IngestedBundle>,
    /// ⭐⭐ **The three declarations the DEPLOYED tree shape has nowhere to
    /// put**, per app id — §2.1's required `version`, plus `x-opens` and
    /// `x-mounts`. See [`crate::domain::apps::mint::SourceDeclarations`].
    ///
    /// ⛔ **Populated by [`read_dist`] and by nothing else.** They live only in
    /// `dist/source/{apps,games}/{id}/manifest.json`, and
    /// [`crate::domain::apps::read::read_app_set`] rebuilds an `IngestedApps` from
    /// `app/app-catalog` + `app/app-bundle`, which carry none of them. So this
    /// map is **empty on the tree-read path by construction**, the mint refuses
    /// by name ([`crate::domain::apps::mint::MintError::NoSourceDeclarations`]), and
    /// the operator is told to pass `--ingest-apps=<dist>`.
    ///
    /// ⚠ **This is why the publish stopped round-tripping the apps axis
    /// through the tree** (`resolve_publish_source`): the write-then-read-back
    /// that every other axis does is lossy *here*, and it loses exactly the
    /// field §2.1 makes required. The tree write still happens — a publish is a
    /// projection of a tree — and these three travel beside it.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the publisher's half (native); a browser never builds it
    pub declarations: BTreeMap<String, crate::domain::apps::mint::SourceDeclarations>,
    /// How many of this set's entries declared a reach, and how many this
    /// instrument is blind to. Carried rather than only logged, so a gate can
    /// assert the blind spot is still being counted.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the publisher's half (native); a browser never builds it
    pub reach: ReachTally,
}

/// The reach census for one app-set, counted during [`read_dist`].
///
/// Two things no per-app warning can say, and both were wanted the day a packet
/// quoted a census nobody had totalled:
///
/// - **How many apps run denied at all.** The per-app lines are a filtered
///   subset (only the ones naming a host), so counting them answers a different
///   question from *"how many of this set will have no network."*
/// - **How many this instrument has nothing to say about** (`silent`): no
///   declaration and no host in their bytes. On `entity-apps` master
///   `8997239d` that population is **zero** — every reaching app names at least
///   one host — so this is not counted because it has bitten us. It is counted
///   because an app whose origins live entirely in a dataset is one manifest
///   away at any time, and **a zero you measured is a different claim from a
///   number nobody kept.** A gate asserting it stays zero would be asserting a
///   property of somebody else's tree.
#[derive(Default, Debug, PartialEq, Eq)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "demo-apps")), allow(dead_code))] // the publisher and the demo fixtures build it; a shipped browser only reads
pub struct ReachTally {
    /// Entries carrying a `reach` declaration (of any width, including `"any"`).
    pub declared: usize,
    /// Entries with no `reach` — every one of them runs under `Reach::DENY`.
    pub undeclared: usize,
    /// Of `undeclared`, those that also name no host in their own text. This
    /// instrument has **nothing to say** about these, in either direction.
    pub silent: usize,
}

impl ReachTally {
    #[cfg(not(target_arch = "wasm32"))]
    fn total(&self) -> usize {
        self.declared + self.undeclared
    }
}

/// One ingested app-set keyed by set id (`games` / `apps`), each with its own
/// catalog + bundles. A `BTreeMap` so iteration order is stable (set ids sort).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the publisher's half (native); a browser never builds it
pub type IngestedSets = BTreeMap<String, IngestedApps>;

/// Read an entity-apps `dist/` directory, splitting entries into app-sets by
/// their `type`. Skips catalog entries whose `<id>.html` is missing (logged),
/// so a partial `dist/` still yields the bundles present. Empty sets are
/// omitted from the returned map.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_dist(dir: &Path) -> Result<IngestedSets, String> {
    let index_json = dir.join("index.json");
    let txt = std::fs::read_to_string(&index_json)
        .map_err(|e| format!("read {}: {e}", index_json.display()))?;
    let parsed: serde_json::Value =
        serde_json::from_str(&txt).map_err(|e| format!("parse index.json: {e}"))?;
    let arr = parsed
        .as_array()
        .ok_or_else(|| "index.json is not a JSON array".to_string())?;

    let mut sets: IngestedSets = BTreeMap::new();
    for item in arr {
        let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if id.is_empty() {
            continue;
        }
        let app_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let set = paths::set_for_type(app_type);
        let entry = AppEntry {
            id: id.clone(),
            name: item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string(),
            description: item
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            saves: item.get("saves").and_then(|v| v.as_bool()).unwrap_or(false),
            category: item
                .get("category")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            glyph: item.get("glyph").and_then(|v| v.as_str()).map(str::to_string),
            // We support `icon: { type: "svg", body }` — keep only the body.
            icon: item
                .get("icon")
                .filter(|i| i.get("type").and_then(|t| t.as_str()) == Some("svg"))
                .and_then(|i| i.get("body"))
                .and_then(|b| b.as_str())
                .map(str::to_string),
            size: parse_size(item.get("size")),
            // Retain the `type` so the host can pick a delivery mode per app
            // (L5 payloads load via `src`); empty `type` → `None`.
            app_type: (!app_type.is_empty()).then(|| app_type.to_string()),
            // The file-verb opt-in. Only a JSON `true` opts in: a string "true",
            // a 1, or an absent key all leave the app on the unchanged host.
            files: item
                .get(crate::domain::apps::app_files::MANIFEST_KEY)
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            assets: parse_bundle_names(item.get(crate::domain::apps::assets::MANIFEST_KEY))?,
            // Only a JSON `true`, like `files`.
            workspace: item
                .get(crate::domain::apps::workspace::MANIFEST_KEY)
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            // `x-fs`: only a JSON `true`, like `files`.
            fs: item.get(crate::domain::apps::format::FS_MANIFEST_KEY).and_then(|v| v.as_bool()).unwrap_or(false),
            // §7's reach declaration. **A declared origin we cannot parse
            // stops the ingest**, unlike every optional hint above, and unlike
            // the reader in `app_reach::decode` which drops it: a publisher who
            // mistyped an origin would otherwise publish a catalog that denies
            // the host it meant to reach, and find out from a user. The reader
            // narrows silently because the catalog is untrusted input; the
            // PUBLISHER is us, at a desk, with the file open.
            // Read under the convention's name first, then under the
            // deployed producer's only available spelling — see `parse_reach`.
            reach: parse_reach(
                item.get(crate::domain::apps::format::REACH_KEY)
                    .or_else(|| item.get(crate::domain::apps::format::REACH_KEY_X)),
                &id,
            )?,
            // The code axis — all three words. Read here rather than dropped:
            // until 2026-11-03 `x-eval` reached the ingest and was thrown away
            // with every other unknown key, so `iade` and `runner` were
            // published with a policy that refuses the one thing they are for.
            // `x-wasm`/`x-worker` joined 2026-11-05 (`B-82`) and retire a
            // widening that had been granting both to all 55 apps.
            requires: parse_requires(item, &id)?,
            // `B-146`: the manifest's `tags`, when it carries them — every
            // string element, normalized. Absent, `null` or not an array is no
            // tags (presentation, never a reason to stop the ingest).
            tags: item
                .get(crate::domain::apps::format::TAGS_KEY)
                .and_then(|v| v.as_array())
                .map(|a| crate::domain::apps::facets::normalize(a.iter().filter_map(|x| x.as_str())))
                .unwrap_or_default(),
        };

        let html_path = dir.join(format!("{id}.html"));
        match std::fs::read_to_string(&html_path) {
            Ok(html) => {
                // ⚠ **The one place a publisher can still fix this.** An app
                // that declares no reach runs under `Reach::DENY` and cannot
                // contact the network (`crate::domain::apps::app_reach`) — which is right,
                // and which looks exactly like the app being broken. The bytes
                // are open in front of us here, so say so here rather than
                // leaving it to a user's bug report.
                let offline = entry.reach.is_offline();
                let mut text_silent = false;
                if offline {
                    let hosts = hosts_named_in(&html);
                    if hosts.is_empty() {
                        text_silent = true;
                    } else {
                        tracing::warn!(
                            id = %id,
                            hosts = %hosts.join(" "),
                            "ingest: this bundle names outside hosts and declares no `reach`, so \
                             the host will DENY all of them (connect/image/media). If any of these \
                             is a real fetch, declare it per element kind in the manifest; if they \
                             are attribution or provenance text, nothing is wrong."
                        );
                    }
                }
                // Asset bundles live beside the bundle as `<id>.assets/<name>/`.
                // A DECLARED bundle whose directory is missing stops the ingest:
                // unlike a missing `<id>.html` (the entry is simply absent), the
                // app would be published and then fail at the first key it asks
                // for, far from the packaging mistake that caused it.
                let mut ingested = Vec::new();
                for bundle in &entry.assets {
                    let bdir = dir.join(format!("{id}.assets")).join(bundle);
                    let (index, content) = crate::domain::apps::assets::read_bundle_dir(&bdir)
                        .map_err(|e| format!("app '{id}' declares asset bundle '{bundle}': {e}"))?;
                    ingested.push(crate::domain::apps::assets::IngestedBundle {
                        app_id: id.clone(),
                        bundle: bundle.clone(),
                        index,
                        content,
                    });
                }
                let into = sets.entry(set.to_string()).or_default();
                if offline {
                    into.reach.undeclared += 1;
                    into.reach.silent += usize::from(text_silent);
                } else {
                    into.reach.declared += 1;
                }
                // §8's `version` row, plus `x-opens` and `x-mounts`: read from
                // the app's own source manifest beside the catalog, because the
                // catalog (`index.json`) does not carry any of the three.
                // **Absent is recorded as absent, not as a default** — the mint
                // refuses an app with no manifest by name rather than inventing
                // a version, and a `None` here is what reaches that refusal.
                if let Some(decls) = crate::domain::apps::mint::read_source_declarations(dir, &id) {
                    into.declarations.insert(id.clone(), decls);
                }
                into.bundles.push((id.clone(), AppBundle::new(html)));
                into.catalog.entries.push(entry);
                into.assets.extend(ingested);
            }
            Err(e) => {
                // A catalog entry without its bundle is skipped, not fatal.
                tracing::warn!(id = %id, error = %e, "ingest: bundle html missing, skipping entry");
            }
        }
    }
    for (set, ing) in &sets {
        let t = &ing.reach;
        if t.undeclared > 0 {
            tracing::warn!(
                set = %set,
                undeclared = t.undeclared,
                of = t.total(),
                text_silent = t.silent,
                "ingest: apps declaring no `reach` run with connect/image/media DENIED. The \
                 per-app warnings above cover only the ones naming a host in their bytes; \
                 `text_silent` name none, and for those this ingest has no opinion either \
                 way — an app whose origins live in a dataset looks identical here to an app \
                 that needs no network. Check the count against the publisher's own origin \
                 table, not against the warnings."
            );
        }
    }
    Ok(sets)
}

/// Write one already-read app-set into a peer's tree under `/{peer}/apps/{set}/`
/// via the arm-aware [`Peers::seed_write`] router. ⚠ A same-pass read sees it
/// only on a native store (the CLI), which answers a dispatched write in its
/// first poll; in a browser a write is kept before it is seen (`B-178` step 5).
/// Returns the number of bundles written. Native only: each content entity is awaited until kept (`B-165`).
#[cfg(not(target_arch = "wasm32"))]
pub fn write_set_into(peers: &Peers, peer_id: &str, set: &str, ing: &IngestedApps) -> Result<usize, String> {
    peers.seed_write(peer_id, paths::catalog_path(peer_id, set), ing.catalog.to_entity());
    for (id, bundle) in &ing.bundles {
        peers.seed_write(peer_id, paths::bundle_path(peer_id, set, id), bundle.to_entity());
    }
    // Content before the index that names it, so a reader never holds an index
    // whose bytes have not landed yet.
    for b in &ing.assets {
        for e in &b.content {
            crate::domain::feed::feed_read::block_on(peers.seed_content_kept(peer_id, e.clone()))?;
        }
        peers.seed_write(
            peer_id,
            paths::asset_index_path(peer_id, set, &b.app_id, &b.bundle),
            b.index.to_entity(),
        );
    }
    Ok(ing.bundles.len())
}

/// Ingest a `dist/` directory **into a peer's tree** — split it into app-sets
/// and write each under its `/{peer}/apps/{set}/` subgraph. The disk→tree half,
/// mirroring `content_site::ingest::ingest_path`. Returns the total bundle count.
#[cfg(not(target_arch = "wasm32"))]
pub fn ingest_into(peers: &Peers, peer_id: &str, dir: &Path) -> Result<usize, String> {
    let sets = read_dist(dir)?;
    let mut total = 0;
    for (set, ing) in &sets {
        total += write_set_into(peers, peer_id, set, ing)?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write(dir: &Path, name: &str, content: &str) {
        let p = dir.join(name);
        let mut f = std::fs::File::create(p).unwrap();
        f.write_all(content.as_bytes()).unwrap();
    }

    #[test]
    fn reads_and_splits_sets_by_type() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"ttt","name":"Tic","description":"d","saves":true,"type":"canvas-game"},
                {"id":"war","name":"War","description":"w","saves":false,"type":"canvas-game"},
                {"id":"calc","name":"Calc","description":"c","saves":false,"type":"tool"}]"#,
        );
        write(&tmp, "ttt.html", "<html>ttt</html>");
        write(&tmp, "war.html", "<html>war</html>");
        write(&tmp, "calc.html", "<html>calc</html>");

        let sets = read_dist(&tmp).unwrap();
        // canvas-game → games set; tool → apps set.
        let games = sets.get(paths::GAMES_SET).expect("games set present");
        assert_eq!(games.catalog.entries.len(), 2);
        assert!(games.catalog.entries.iter().any(|e| e.id == "ttt"));
        assert_eq!(games.bundles.len(), 2);
        let apps = sets.get(paths::APPS_SET).expect("apps set present");
        assert_eq!(apps.catalog.entries.len(), 1);
        assert_eq!(apps.catalog.entries[0].id, "calc");
        assert_eq!(apps.bundles[0].1.html, "<html>calc</html>");
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// ⭐ The reach census separates the population this instrument can speak
    /// to from the one it cannot.
    ///
    /// Three entries, one of each shape. `radio` is the one that matters: no
    /// declaration and no host in its bytes, because its origins live in a
    /// dataset. **No app in `entity-apps` master is in that state today** — the
    /// fixture is the shape, not a reproduction of their tree — and the counter
    /// exists so that the day one is, the ingest says so instead of going
    /// quiet. `ReachTally`'s note has the measurement.
    #[test]
    fn the_reach_census_counts_what_the_host_grep_cannot_see() {
        let tmp = std::env::temp_dir().join(format!("apps-reach-census-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"declared","name":"D","description":"","type":"tool",
                 "x-reach":{"connect":["https://api.example.org"]}},
                {"id":"provenance","name":"P","description":"","type":"tool"},
                {"id":"radio","name":"R","description":"","type":"tool"}]"#,
        );
        // Declares its reach — not in either undeclared bucket.
        write(&tmp, "declared.html", "<html>fetch('https://api.example.org/x')</html>");
        // Undeclared and names a host — the per-app warning fires. This is the
        // `alpine`/`kolibri`/`tinycore` shape: displayed provenance, no reach.
        write(&tmp, "provenance.html", "<html>source: https://alpinelinux.org</html>");
        // Undeclared and text-silent — the blind spot. Its stations come from
        // an x-assets dataset, so the bytes name no broadcaster.
        write(&tmp, "radio.html", "<html><audio id=s></audio></html>");

        let sets = read_dist(&tmp).unwrap();
        let apps = sets.get(paths::APPS_SET).expect("apps set present");
        assert_eq!(
            apps.reach,
            ReachTally { declared: 1, undeclared: 2, silent: 1 },
            "the census must separate `silent` from the rest — it is the only signal that an \
             app with no reach declaration and no host in its text might still reach"
        );
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// A set in which every app declares its reach produces no summary and no
    /// `silent` count — the quiet case has to stay quiet, or the signal above
    /// is noise that gets ignored.
    #[test]
    fn a_fully_declared_set_has_nothing_undeclared_to_report() {
        let tmp = std::env::temp_dir().join(format!("apps-reach-quiet-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"a","name":"A","description":"","type":"tool","x-reach":{"media":"any"}}]"#,
        );
        write(&tmp, "a.html", "<html>a</html>");
        let sets = read_dist(&tmp).unwrap();
        let apps = sets.get(paths::APPS_SET).unwrap();
        assert_eq!(apps.reach, ReachTally { declared: 1, undeclared: 0, silent: 0 });
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Smoke-test the REAL `../entity-apps/dist` if it's checked out beside us:
    /// every entry declared in `index.json` must resolve to a present,
    /// non-trivial `<id>.html` bundle. This is the guard for "apps keep
    /// flowing through" — when a new app is added but its bundle fails to
    /// build (or `build.py` wasn't re-run), the declared/ingested counts
    /// diverge and this fails, instead of the gap surfacing only at publish.
    /// Skipped (not failed) when the sibling repo is absent, so CI without it
    /// stays green. Mirrors what `make publish-papers --ingest-apps` reads.
    #[test]
    fn real_entity_apps_dist_has_a_bundle_for_every_entry() {
        let dir = Path::new("../entity-apps/dist");
        let index = dir.join("index.json");
        if !index.exists() {
            eprintln!("skip: {} not present (entity-apps not checked out here)", index.display());
            return;
        }
        let txt = std::fs::read_to_string(&index).unwrap();
        let declared = serde_json::from_str::<serde_json::Value>(&txt)
            .expect("entity-apps index.json must be valid JSON")
            .as_array()
            .expect("index.json must be a JSON array")
            .len();
        let sets = read_dist(dir).expect("real entity-apps dist should ingest cleanly");
        let ingested: usize = sets.values().map(|s| s.bundles.len()).sum();
        assert_eq!(
            ingested, declared,
            "every entity-apps index.json entry ({declared}) must have a present <id>.html \
             bundle, but read_dist captured {ingested} — a mismatch means a declared app has a \
             missing/unbuilt bundle file (re-run entity-apps build.py?)"
        );
        for (set_id, apps) in &sets {
            for (id, bundle) in &apps.bundles {
                assert!(
                    bundle.html.len() > 200,
                    "set '{set_id}' app '{id}': bundle HTML is suspiciously small \
                     ({} bytes) — a broken build?",
                    bundle.html.len()
                );
            }
        }
    }

    #[test]
    fn parses_presentation_hints_from_index_json() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-hints-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"audio-lab","name":"Audio Lab","saves":false,"type":"tool",
                 "category":"audio","glyph":"🎛️",
                 "icon":{"type":"svg","body":"<path d='M6 4v16'/>"},
                 "size":{"width":460,"height":600},
                 "tags":["Maturity:Labs","synth",7,"synth"]},
                {"id":"beat-maker","name":"Beat Maker","saves":true,"type":"tool",
                 "size":{"width":680,"height":null},"tags":null},
                {"id":"war","name":"War","saves":true,"type":"canvas-game"}]"#,
        );
        write(&tmp, "audio-lab.html", "<html>al</html>");
        write(&tmp, "beat-maker.html", "<html>bm</html>");
        write(&tmp, "war.html", "<html>war</html>");

        let sets = read_dist(&tmp).unwrap();
        let apps = sets.get(paths::APPS_SET).expect("apps set present");
        let al = apps.catalog.entries.iter().find(|e| e.id == "audio-lab").unwrap();
        assert_eq!(al.category.as_deref(), Some("audio"));
        assert_eq!(al.glyph.as_deref(), Some("🎛️"));
        assert_eq!(al.icon.as_deref(), Some("<path d='M6 4v16'/>"));
        assert_eq!(al.size.unwrap().width, Some(460));
        assert_eq!(al.size.unwrap().height, Some(600));
        // `B-146`: tags read, normalized, non-strings and repeats dropped.
        assert_eq!(al.tags, vec!["maturity:labs".to_string(), "synth".to_string()]);
        // height:null → fill that axis (None), width still capped.
        let bm = apps.catalog.entries.iter().find(|e| e.id == "beat-maker").unwrap();
        assert_eq!(bm.size.unwrap().width, Some(680));
        assert_eq!(bm.size.unwrap().height, None);
        assert!(bm.tags.is_empty(), "a null tags is no tags");
        // No hints at all → all None.
        let games = sets.get(paths::GAMES_SET).expect("games set present");
        let war = &games.catalog.entries[0];
        assert!(war.category.is_none() && war.glyph.is_none() && war.icon.is_none() && war.size.is_none());
        assert!(war.tags.is_empty(), "an absent tags is no tags");
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// §7's reach, ingested from a manifest in the two shapes the corpus
    /// actually has: a per-kind origin list (`weather` — origins in `connect`
    /// *and* `image`, from one source table) and `"any"` (`world-radio`, whose
    /// ~62,000 broadcaster hosts are its dataset, not its source).
    #[test]
    fn a_declared_reach_is_ingested_per_element_kind() {
        use crate::domain::apps::app_reach::Origins;
        let tmp = std::env::temp_dir().join(format!("apps-ingest-reach-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"weather","name":"Weather","type":"tool","reach":{
                  "connect":["https://API.weather.gov","https://api.open-meteo.com:443"],
                  "image":["https://gibs.earthdata.nasa.gov"]}},
                {"id":"world-radio","name":"World Radio","type":"tool","reach":{
                  "media":"any","image":["https://gibs.earthdata.nasa.gov"]}},
                {"id":"x-spelled","name":"X","type":"tool","x-reach":{
                  "connect":["https://api.weather.gov"]}},
                {"id":"calc","name":"Calc","type":"tool"}]"#,
        );
        for id in ["weather", "world-radio", "x-spelled", "calc"] {
            write(&tmp, &format!("{id}.html"), "<html>x</html>");
        }
        let sets = read_dist(&tmp).unwrap();
        let apps = sets.get(paths::APPS_SET).unwrap();
        let get = |id: &str| apps.catalog.entries.iter().find(|e| e.id == id).unwrap().clone();

        let w = get("weather");
        // Normalized on the way in: host lowercased, a default port removed.
        assert_eq!(
            w.reach.connect,
            Some(Origins::Listed(vec![
                "https://api.weather.gov".into(),
                "https://api.open-meteo.com".into()
            ]))
        );
        assert_eq!(
            w.reach.image,
            Some(Origins::Listed(vec!["https://gibs.earthdata.nasa.gov".into()]))
        );
        assert_eq!(w.reach.media, None, "an undeclared kind stays denied");

        let r = get("world-radio");
        assert_eq!(r.reach.media, Some(Origins::Any));
        assert!(r.reach.image.is_some() && r.reach.connect.is_none());

        // And the same declaration under the `x-` family, which is the ONLY
        // spelling `entity-apps`' `build.py` can carry into `index.json`
        // today — an unprefixed `reach:` is dropped by its allowlist before
        // any host sees it. Read, never written.
        let x = get("x-spelled");
        assert_eq!(
            x.reach.connect,
            Some(Origins::Listed(vec!["https://api.weather.gov".into()])),
            "the x- spelling is not read, so a declaration that survives their build is invisible"
        );

        // The default and the majority: no key, no reach, and the policy the
        // player derives contacts nothing.
        let c = get("calc");
        assert!(c.reach.is_offline());
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// The host scan behind the undeclared-reach warning. It must find a real
    /// fetch target and must NOT fire on the four shipped bundles whose only
    /// outside hosts are attribution text — that distinction is why this is a
    /// warning and not a gate.
    #[test]
    fn the_undeclared_reach_scan_finds_hosts_without_judging_them() {
        // weather's shape: an origin table consumed by both `fetch` and tiles.
        let hosts = hosts_named_in(
            "<script>var S={nws:{origin:'https://api.weather.gov'},\
             gibs:{origin:'https://gibs.earthdata.nasa.gov'}};\
             var T='https://api.weather.gov/points';</script>",
        );
        assert_eq!(hosts, vec!["api.weather.gov", "gibs.earthdata.nasa.gov"]);

        // the VMs' shape: a relay the person types, reached over ws.
        assert_eq!(hosts_named_in("new WebSocket('wss://relay.example.net/x')"), vec!["relay.example.net"]);

        // What must NOT be reported: a parser base that is never fetched
        // (`tinycore`), boilerplate, and our own origins.
        for noise in [
            "new URL(String(u),'http://mirror.invalid/').pathname",
            "<html xmlns='http://www.w3.org/1999/xhtml'>",
            "fetch('http://localhost:8081/x')",
            "fetch('http://127.0.0.1:8081/x')",
        ] {
            assert!(hosts_named_in(noise).is_empty(), "reported noise: {noise}");
        }

        // And a bundle with no outside host at all — 33 of the 37 catalogued.
        assert!(hosts_named_in("<script>var x=1</script>").is_empty());
    }

    /// ⛔⛔ **`B-69`.** A `null` is how `entity-apps`' serializer spells *this
    /// app declared nothing* — `build.py` emits every `CATALOG_KEYS` entry for
    /// every app — and reading it as *present and wrong* refused **the whole
    /// 55-app corpus** at the first app alphabetically.
    ///
    /// The gate drives the real shape: a null `reach` beside a real one, and
    /// the null-filled optional hints that come with it.
    #[test]
    fn a_null_catalog_value_is_absent_and_does_not_stop_the_ingest() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-null-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        // Exactly what `{k: m.get(k) for k in CATALOG_KEYS}` produces for an app
        // whose manifest carries none of them.
        write(
            &tmp,
            "index.json",
            r#"[{"id":"algo-art","name":"Algo Art","description":"d","saves":null,"type":"tool",
                 "category":"art","debug":null,"glyph":null,"icon":null,"size":null,"reach":null},
                {"id":"weather","name":"Weather","description":"d","saves":true,"type":"tool",
                 "category":null,"debug":null,"glyph":null,"icon":null,
                 "size":{"width":900,"height":null},
                 "reach":{"connect":["https://api.weather.gov"]}}]"#,
        );
        for id in ["algo-art", "weather"] {
            write(&tmp, &format!("{id}.html"), "<html>x</html>");
        }
        let sets = read_dist(&tmp).expect("a null-filled catalog refused the ingest");
        let apps = sets.get(paths::APPS_SET).unwrap();
        let get = |id: &str| apps.catalog.entries.iter().find(|e| e.id == id).unwrap().clone();

        let a = get("algo-art");
        assert!(a.reach.is_offline(), "a null reach must be DENY, not an error");
        assert!(!a.saves, "a null `saves` is false");
        assert_eq!(a.size, None);
        assert_eq!(a.glyph, None);
        assert_eq!(a.icon, None);
        assert_eq!(a.category.as_deref(), Some("art"));

        // …and the app that DID declare still gets exactly what it wrote.
        let w = get("weather");
        assert_eq!(
            w.reach.connect,
            Some(crate::domain::apps::app_reach::Origins::Listed(vec!["https://api.weather.gov".into()]))
        );
        assert_eq!(w.size.unwrap().width, Some(900));
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Present and wrong stops the ingest — each of these ships a catalog that
    /// silently denies what the publisher meant to allow.
    #[test]
    fn a_misdeclared_reach_stops_the_ingest_rather_than_narrowing_in_silence() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-reach-bad-{}", std::process::id()));
        for (n, reach) in [
            // a path on an origin — §7 says no path
            (0, r#"{"connect":["https://api.weather.gov/points"]}"#),
            // a wildcard inside; "any" is the only way to say everything
            (1, r#"{"connect":["https://*.weather.gov"]}"#),
            // an element kind that does not exist
            (2, r#"{"script":["https://api.weather.gov"]}"#),
            // the wrong container
            (3, r#"["https://api.weather.gov"]"#),
            // a bare string that is not "any"
            (4, r#"{"media":"all"}"#),
        ] {
            let d = tmp.with_extension(n.to_string());
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            write(&d, "index.json", &format!(r#"[{{"id":"w","name":"W","type":"tool","reach":{reach}}}]"#));
            write(&d, "w.html", "<html>w</html>");
            let err = match read_dist(&d) {
                Ok(_) => panic!("ingest ACCEPTED a misdeclared reach and would publish a \
                                 catalog that denies what the publisher meant: {reach}"),
                Err(e) => e,
            };
            assert!(err.contains("reach"), "{err}");
            std::fs::remove_dir_all(&d).ok();
        }
    }

    /// **`AE-1` at the ingest.** `x-eval` is the declaration two apps in the
    /// corpus carry (`iade`, `runner`); it reached this reader and was dropped
    /// with every other unknown key until 2026-11-03, which is why those two
    /// were published under a policy that refuses the one thing they are for.
    ///
    /// Present and wrong is an **error**, and the case that matters is the
    /// truthy-looking non-boolean: `"x-eval": "true"` read as `false` would
    /// deny the capability while looking declared from the publisher's side.
    #[test]
    fn an_eval_declaration_is_ingested_and_a_non_boolean_stops_the_ingest() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-eval-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"runner","name":"Runner","type":"tool","x-eval":true,
                 "reach":{"connect":"any"}},
                {"id":"declined","name":"D","type":"tool","x-eval":false},
                {"id":"calc","name":"Calc","type":"tool"}]"#,
        );
        for id in ["runner", "declined", "calc"] {
            write(&tmp, &format!("{id}.html"), "<html>x</html>");
        }
        let sets = read_dist(&tmp).unwrap();
        let apps = sets.get(paths::APPS_SET).unwrap();
        let get = |id: &str| apps.catalog.entries.iter().find(|e| e.id == id).unwrap().clone();

        assert!(get("runner").requires.eval, "the declaration was dropped at ingest");
        // An explicit `false` and an absent key are the same fact.
        assert!(get("declined").requires.is_plain());
        assert!(get("calc").requires.is_plain());

        // …and the policy the player derives differs in exactly that token —
        // and, since amendment 1, in the SHAPE: the declaring app's scripts are
        // unpinned, the plain app's are pinned to what it ships.
        let hashes = crate::domain::apps::script_pin::script_source_list("<html><script>x()</script></html>");
        let granted = crate::domain::apps::app_reach::csp_for(
            &get("runner").reach,
            &get("runner").requires,
            &crate::domain::apps::app_reach::ScriptSources::for_release(&get("runner").requires, &hashes),
        );
        let plain = crate::domain::apps::app_reach::csp_for(
            &get("calc").reach,
            &get("calc").requires,
            &crate::domain::apps::app_reach::ScriptSources::for_release(&get("calc").requires, &hashes),
        );
        assert!(granted.contains("'unsafe-eval'"), "{granted}");
        assert!(!plain.contains("'unsafe-eval'"), "{plain}");
        // ⚠ `script-src` only — `style-src 'unsafe-inline'` stays, and always
        // will (52/52 bundles are inline style, and a style is not code).
        assert!(
            !plain.contains("script-src 'unsafe-inline'"),
            "the plain app's scripts are pinned: {plain}"
        );
        assert!(plain.contains(&hashes[0]), "{plain}");
        assert!(granted.contains("script-src 'unsafe-inline'"), "{granted}");

        for bad in [r#""true""#, "1", "{}"] {
            let d = tmp.with_extension("bad");
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            write(&d, "index.json", &format!(r#"[{{"id":"r","name":"R","type":"tool","x-eval":{bad}}}]"#));
            write(&d, "r.html", "<html>r</html>");
            let err = match read_dist(&d) {
                Ok(_) => panic!(
                    "ingest ACCEPTED x-eval: {bad} and would publish an app whose console \
                     silently stops evaluating"
                ),
                Err(e) => e,
            };
            assert!(err.contains("x-eval"), "{err}");
            std::fs::remove_dir_all(&d).ok();
        }
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn a_declared_asset_bundle_is_read_from_beside_the_bundle() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("vm.assets/guest/blobs")).unwrap();
        write(&tmp, "index.json", r#"[{"id":"vm","name":"VM","type":"tool","x-assets":["guest"]},
                                      {"id":"calc","name":"C","type":"tool"}]"#);
        write(&tmp, "vm.html", "<html>vm</html>");
        write(&tmp, "calc.html", "<html>calc</html>");
        write(&tmp.join("vm.assets/guest"), "fs.json", "{}");
        write(&tmp.join("vm.assets/guest/blobs"), "abc", "body");

        let sets = read_dist(&tmp).unwrap();
        let apps = sets.get(paths::APPS_SET).unwrap();
        let vm = apps.catalog.entries.iter().find(|e| e.id == "vm").unwrap();
        assert_eq!(vm.assets, vec!["guest".to_string()]);
        assert_eq!(apps.assets.len(), 1, "only the declaring app contributes a bundle");
        let b = &apps.assets[0];
        assert_eq!((b.app_id.as_str(), b.bundle.as_str()), ("vm", "guest"));
        let keys: Vec<&str> = b.index.entries.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["blobs/abc", "fs.json"]);

        // And into a tree: the index at its path, the bytes resolvable from the
        // peer's own content store — the round trip the host serves from.
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        write_set_into(&peers, &me, paths::APPS_SET, apps).expect("the set is kept");
        let ent = peers
            .get_entity(&me, &paths::asset_index_path(&me, paths::APPS_SET, "vm", "guest"))
            .expect("index written");
        let index = crate::domain::apps::assets::AssetIndex::from_entity(&ent).unwrap();
        let bytes = crate::domain::apps::assets::resolve_entry(&index.entries["blobs/abc"], |h| {
            peers.content_by_hash(&me, h)
        })
        .unwrap();
        assert_eq!(bytes, b"body");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn a_declared_bundle_that_is_missing_or_misspelled_stops_the_ingest() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-assets-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        write(&tmp, "vm.html", "<html>vm</html>");

        write(&tmp, "index.json", r#"[{"id":"vm","name":"VM","type":"tool","x-assets":["guest"]}]"#);
        let err = read_dist(&tmp).err().expect("a declared bundle with no directory must fail");
        assert!(err.contains("guest"), "{err}");

        write(&tmp, "index.json", r#"[{"id":"vm","name":"VM","type":"tool","x-assets":["../guest"]}]"#);
        let err = read_dist(&tmp).err().expect("an invalid bundle name must fail");
        assert!(err.contains("invalid bundle name"), "{err}");

        write(&tmp, "index.json", r#"[{"id":"vm","name":"VM","type":"tool","x-assets":"guest"}]"#);
        assert!(read_dist(&tmp).is_err(), "a non-array declaration must fail");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn only_a_json_true_opts_an_app_in_to_files() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-files-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"yes","name":"Y","type":"tool","x-files":true},
                {"id":"str","name":"S","type":"tool","x-files":"true"},
                {"id":"one","name":"O","type":"tool","x-files":1},
                {"id":"off","name":"F","type":"tool","x-files":false},
                {"id":"none","name":"N","type":"tool"}]"#,
        );
        for id in ["yes", "str", "one", "off", "none"] {
            write(&tmp, &format!("{id}.html"), "<html></html>");
        }
        let sets = read_dist(&tmp).unwrap();
        let apps = sets.get(paths::APPS_SET).expect("apps set present");
        let opted: Vec<&str> =
            apps.catalog.entries.iter().filter(|e| e.files).map(|e| e.id.as_str()).collect();
        // A near-miss spelling must not grant a sandboxed app a new channel.
        assert_eq!(opted, vec!["yes"]);
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn skips_entry_with_missing_bundle() {
        let tmp = std::env::temp_dir().join(format!("apps-ingest-miss-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        write(
            &tmp,
            "index.json",
            r#"[{"id":"have","name":"H","saves":false,"type":"canvas-game"},
                {"id":"gone","name":"G","saves":false,"type":"canvas-game"}]"#,
        );
        write(&tmp, "have.html", "<html>have</html>");
        let sets = read_dist(&tmp).unwrap();
        let games = sets.get(paths::GAMES_SET).expect("games set present");
        assert_eq!(games.catalog.entries.len(), 1, "missing bundle entry skipped");
        assert_eq!(games.bundles.len(), 1);
        assert_eq!(games.bundles[0].0, "have");
        std::fs::remove_dir_all(&tmp).ok();
    }
}
